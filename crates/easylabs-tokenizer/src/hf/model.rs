//! The BPE model of a `tokenizer.json`: the vocabulary, the merges and the rule by which
//! they are applied to one piece of text.

use super::byte_level::occurs_in_utf8;
use crate::bpe::pair_map::PairMap;
use std::{cmp::Reverse, collections::BinaryHeap};

/// The key of a pair of ids in a [`PairMap`].
fn key(left: u32, right: u32) -> u64 {
    (u64::from(left) << 32) | u64::from(right)
}

/// The `unk_token` of the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unk {
    /// The model names none.
    None,
    /// The id of the named token.
    Id(u32),
    /// The model names a token that is not in its vocabulary. The library fails on the
    /// first text that needs it.
    NotInVocabulary(String),
}

/// What the model does with a byte whose character has no token: the settings
/// `byte_fallback`, `unk_token` and `fuse_unk` of the file.
#[derive(Debug, Clone)]
pub(crate) struct Missing {
    /// For each byte, the ids of the tokens `<0xNN>` for the bytes of the UTF-8 of its
    /// byte-level character, if `byte_fallback` is set and the vocabulary has them all.
    pub(crate) fallback: Vec<Option<Vec<u32>>>,
    /// The `unk_token`.
    pub(crate) unk: Unk,
    /// Whether characters without a token in a row become one `unk_token`.
    pub(crate) fuse_unk: bool,
}

/// Why a piece could not be encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unencodable {
    /// The byte has no token and the caller asked to refuse such text.
    Byte(u8),
    /// A character needs the `unk_token`, which is not in the vocabulary.
    UnkNotInVocabulary(String),
}

/// How [`BpeModel::encode_piece`] treats one piece.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rules<'b> {
    /// Whether a byte without a token is an error instead of being treated as the library
    /// treats it.
    pub(crate) refuse: bool,
    /// The ids the model may not write, sorted.
    pub(crate) barred: &'b [u32],
}

/// The model: token texts by id, an index to find an id by its text, the merges, and the
/// token of each byte.
#[derive(Debug, Clone)]
pub(crate) struct BpeModel {
    /// The text of each token of the model, by id (`0..len`).
    tokens: Vec<Box<str>>,
    /// The ids, sorted by the text of their token.
    sorted: Vec<u32>,
    /// For each pair that a merge joins: its rank (the place in the list) and the id of the
    /// merged token.
    merges: PairMap<(u32, u32)>,
    /// The id of the token of each byte; `None` for a byte without a token.
    byte_ids: [Option<u32>; 256],
    /// What is done with a byte without a token.
    missing: Missing,
    /// Whether a piece that is a token as a whole is taken as it is, without merging.
    ignore_merges: bool,
}

impl BpeModel {
    /// A model from checked parts: `tokens` hold distinct texts, `sorted` orders their ids by
    /// text, and every merge names tokens of the model.
    pub(crate) fn new(
        tokens: Vec<Box<str>>,
        sorted: Vec<u32>,
        merges: PairMap<(u32, u32)>,
        byte_ids: [Option<u32>; 256],
        missing: Missing,
        ignore_merges: bool,
    ) -> Self {
        Self {
            tokens,
            sorted,
            merges,
            byte_ids,
            missing,
            ignore_merges,
        }
    }

    /// The number of tokens of the model.
    pub(crate) fn len(&self) -> usize {
        self.tokens.len()
    }

    /// The text of a token of the model.
    pub(crate) fn token(&self, id: u32) -> Option<&str> {
        self.tokens.get(id as usize).map(|token| &**token)
    }

    /// The id of the token with this text.
    pub(crate) fn id(&self, token: &str) -> Option<u32> {
        find(&self.tokens, &self.sorted, token)
    }

    /// The bytes that can occur in UTF-8 text and have no token of their own.
    pub(crate) fn missing_bytes(&self) -> Vec<u8> {
        (0..=255u8)
            .zip(self.byte_ids.iter())
            .filter(|(byte, id)| id.is_none() && occurs_in_utf8(*byte))
            .map(|(byte, _)| byte)
            .collect()
    }

    /// Encodes one piece of text, given as raw bytes, and appends the ids to `out`.
    ///
    /// The rule is the one of `BPE::merge_word` and `Word::merge_all` in `tokenizers`
    /// 0.23 (`src/models/bpe/model.rs` and `word.rs`). Each byte is one character of the
    /// byte-level alphabet and becomes the token of that character. A character without a
    /// token becomes, in this order: the tokens `<0xNN>` of the bytes of its UTF-8 if
    /// `byte_fallback` is set and they all exist; else the `unk_token` if one is set (several
    /// in a row as one with `fuse_unk`; a pending `unk_token` is written before the next
    /// character that has a token, so tokens from the byte fallback that come between go
    /// before it); else nothing, and its neighbours meet. With `refuse`, such a byte is
    /// the error instead.
    ///
    /// Then, as long as any neighbouring pair has a merge, the pair whose merge has the
    /// lowest rank is joined, the leftmost one on a tie. A pair that changed since it was
    /// queued is passed over, and the pairs with the new neighbours are queued.
    ///
    /// The ids in `barred` (sorted) are never written: the model works as if their tokens
    /// were not in its vocabulary. A piece that is such a token as a whole is merged as any
    /// other, a merge that would make one is not made, a byte whose token it is has no
    /// token, and a byte fallback or `unk_token` that is one is not there. Text from a user
    /// is encoded with the special ids barred, so that it cannot become a special token
    /// through the model either.
    pub(crate) fn encode_piece(
        &self,
        piece: &[u8],
        level: &[char; 256],
        rules: Rules<'_>,
        out: &mut Vec<u32>,
    ) -> Result<(), Unencodable> {
        let barred = |id: u32| rules.barred.binary_search(&id).is_ok();
        if self.ignore_merges {
            crate::work::add(piece.len());
            let text: String = piece.iter().map(|&byte| level[usize::from(byte)]).collect();
            if let Some(id) = self.id(&text).filter(|&id| !barred(id)) {
                out.push(id);
                return Ok(());
            }
        }
        let mut ids: Vec<u32> = Vec::with_capacity(piece.len());
        let mut pending_unk: Option<u32> = None;
        for &byte in piece {
            crate::work::add(1);
            if let Some(id) = self.byte_ids[usize::from(byte)].filter(|&id| !barred(id)) {
                ids.extend(pending_unk.take());
                ids.push(id);
                continue;
            }
            if rules.refuse {
                return Err(Unencodable::Byte(byte));
            }
            if let Some(Some(fallback)) = self.missing.fallback.get(usize::from(byte))
                && !fallback.iter().any(|&id| barred(id))
            {
                ids.extend_from_slice(fallback);
                continue;
            }
            match &self.missing.unk {
                Unk::None => {}
                Unk::Id(unk) if barred(*unk) => {}
                Unk::NotInVocabulary(token) => {
                    return Err(Unencodable::UnkNotInVocabulary(token.clone()));
                }
                Unk::Id(unk) => {
                    if !self.missing.fuse_unk {
                        ids.extend(pending_unk.take());
                    }
                    pending_unk = Some(*unk);
                }
            }
        }
        ids.extend(pending_unk);
        self.merge_all(&mut ids, &barred);
        out.extend_from_slice(&ids);
        Ok(())
    }

    /// Applies the merges to `ids` in place, by rank, the leftmost first on a tie. A merge
    /// whose result is `barred` is not made.
    fn merge_all(&self, ids: &mut Vec<u32>, barred: &dyn Fn(u32) -> bool) {
        let merge = |left: u32, right: u32| {
            self.merges
                .get(&key(left, right))
                .copied()
                .filter(|&(_, merged)| !barred(merged))
        };
        let count = ids.len();
        let mut alive = vec![true; count];
        let mut prev: Vec<usize> = (0..count).map(|at| at.wrapping_sub(1)).collect();
        let mut next: Vec<usize> = (1..=count).collect();
        let mut queue: BinaryHeap<Reverse<(u32, usize, u32)>> = BinaryHeap::new();
        for at in 1..count {
            if let Some((rank, merged)) = merge(ids[at - 1], ids[at]) {
                queue.push(Reverse((rank, at - 1, merged)));
            }
        }
        while let Some(Reverse((_, at, merged))) = queue.pop() {
            crate::work::add(1);
            let right = next[at];
            if !alive[at] || right >= count {
                continue;
            }
            let still = merge(ids[at], ids[right]).is_some_and(|(_, now)| now == merged);
            if !still {
                continue;
            }
            ids[at] = merged;
            alive[right] = false;
            let after = next[right];
            next[at] = after;
            if after < count {
                prev[after] = at;
            }
            let before = prev[at];
            if before < count
                && let Some((rank, joined)) = merge(ids[before], merged)
            {
                queue.push(Reverse((rank, before, joined)));
            }
            if after < count
                && let Some((rank, joined)) = merge(merged, ids[after])
            {
                queue.push(Reverse((rank, at, joined)));
            }
        }
        let mut kept = 0;
        for at in 0..count {
            if alive[at] {
                ids[kept] = ids[at];
                kept += 1;
            }
        }
        ids.truncate(kept);
    }
}

/// The id of `token` among `tokens`, found through `sorted`, the ids in the order of their
/// text.
pub(crate) fn find(tokens: &[Box<str>], sorted: &[u32], token: &str) -> Option<u32> {
    let text = |id: u32| tokens.get(id as usize).map_or("", |text| &**text);
    sorted
        .binary_search_by(|&id| text(id).cmp(token))
        .ok()
        .and_then(|at| sorted.get(at).copied())
}
