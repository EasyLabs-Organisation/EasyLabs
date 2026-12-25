//! Turning the raw parts of a `tokenizer.json` into a checked model, and giving added
//! tokens their ids.

use super::{
    HfLimits,
    added::HfAddedToken,
    byte_level::byte_chars,
    components::ModelSettings,
    json::shown,
    model::{BpeModel, Missing, Unk, find},
    read::RawModel,
};
use crate::{TokenizerError, bpe::pair_map::PairMap};
use std::collections::HashMap;

/// Builds the model from the vocabulary and merges as read, checking that the ids run from
/// 0 to the size without a gap or a second use, that no token is listed twice, that every
/// merge names tokens of the vocabulary and its result is one, and that no pair is merged
/// twice.
pub(crate) fn model(raw: RawModel, settings: &ModelSettings) -> Result<BpeModel, TokenizerError> {
    let mut vocab = raw.vocab;
    vocab.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    if let Some(pair) = vocab.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(TokenizerError::HfDuplicateToken {
            token: shown(&pair[0].0),
        });
    }
    let size = vocab.len();
    let sorted: Vec<u32> = vocab.iter().map(|&(_, id)| id).collect();
    let mut slots: Vec<Option<Box<str>>> = Vec::new();
    slots.resize_with(size, || None);
    for (token, id) in vocab {
        match slots.get_mut(id as usize) {
            None => return Err(TokenizerError::HfIdGap { id, size }),
            Some(Some(_)) => return Err(TokenizerError::HfIdConflict { id }),
            Some(slot) => *slot = Some(token),
        }
    }
    // With as many tokens as places and none outside or twice, every place is filled.
    let tokens: Vec<Box<str>> = slots.into_iter().map(Option::unwrap_or_default).collect();
    // A byte without a token is allowed here (SmolLM2 has none for six control characters
    // and for 0xF1 and 0xF2); see `BpeModel::encode_piece` for what becomes of it.
    let level = byte_chars();
    let mut byte_ids = [None; 256];
    for (byte, slot) in (0..=255u8).zip(byte_ids.iter_mut()) {
        let mut buffer = [0; 4];
        *slot = find(
            &tokens,
            &sorted,
            level[usize::from(byte)].encode_utf8(&mut buffer),
        );
    }
    let missing = missing(&tokens, &sorted, settings);
    let merges = merges(&tokens, &sorted, raw.merges)?;
    Ok(BpeModel::new(
        tokens,
        sorted,
        merges,
        byte_ids,
        missing,
        settings.ignore_merges,
    ))
}

/// What becomes of a byte without a token, from the settings of the model.
fn missing(tokens: &[Box<str>], sorted: &[u32], settings: &ModelSettings) -> Missing {
    let level = byte_chars();
    let fallback = level
        .iter()
        .map(|character| {
            if !settings.byte_fallback {
                return None;
            }
            // The library writes the tokens as `<0xNN>` with two upper-case hex digits, for
            // the bytes of the character as the model sees it: its UTF-8.
            let mut buffer = [0; 4];
            character
                .encode_utf8(&mut buffer)
                .bytes()
                .map(|byte| find(tokens, sorted, &format!("<0x{byte:02X}>")))
                .collect::<Option<Vec<u32>>>()
        })
        .collect();
    let unk = match &settings.unk_token {
        None => Unk::None,
        Some(token) => match find(tokens, sorted, token) {
            Some(id) => Unk::Id(id),
            None => Unk::NotInVocabulary(token.clone()),
        },
    };
    Missing {
        fallback,
        unk,
        fuse_unk: settings.fuse_unk,
    }
}

fn merges(
    tokens: &[Box<str>],
    sorted: &[u32],
    list: Vec<(Box<str>, Box<str>)>,
) -> Result<PairMap<(u32, u32)>, TokenizerError> {
    let mut map: PairMap<(u32, u32)> = PairMap::default();
    let mut joined = String::new();
    for (rank, (left, right)) in list.into_iter().enumerate() {
        let unknown = |token: &str| TokenizerError::HfMergeUnknownToken {
            merge: rank,
            token: shown(token),
        };
        let left_id = find(tokens, sorted, &left).ok_or_else(|| unknown(&left))?;
        let right_id = find(tokens, sorted, &right).ok_or_else(|| unknown(&right))?;
        joined.clear();
        joined.push_str(&left);
        joined.push_str(&right);
        let merged = find(tokens, sorted, &joined).ok_or_else(|| unknown(&joined))?;
        let rank_number = u32::try_from(rank).map_err(|_| TokenizerError::HfTooManyEntries {
            part: "model.merges".to_owned(),
            count: rank,
            limit: u32::MAX as usize,
        })?;
        let key = (u64::from(left_id) << 32) | u64::from(right_id);
        if let Some(&(first, _)) = map.get(&key) {
            return Err(TokenizerError::HfDuplicateMerge {
                merge: rank,
                first: first as usize,
            });
        }
        map.insert(key, (rank_number, merged));
    }
    Ok(map)
}

/// The added tokens of a tokenizer and the ids beyond the model they take.
#[derive(Debug, Clone, Default)]
pub(crate) struct AddedTokens {
    /// The tokens, in the order they were added.
    pub(crate) list: Vec<HfAddedToken>,
    /// The place in `list` of each content.
    pub(crate) by_content: HashMap<Box<str>, usize>,
    /// The place in `list` of each id.
    pub(crate) by_id: HashMap<u32, usize>,
}

/// Where a list of added tokens comes from; it decides what a repeated token means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// `added_tokens` of `tokenizer.json`: a token listed twice is an error.
    TokenizerFile,
    /// `added_tokens_decoder` of `tokenizer_config.json`: a token already added with the
    /// same flags is passed over; with other flags it is refused.
    Config,
}

impl AddedTokens {
    /// Adds `tokens` as `AddedVocabulary::add_tokens` of `tokenizers` 0.23 does, in one call:
    /// a token already in the vocabulary of the model keeps its id there; a new one gets
    /// the next id, which starts after the highest added id if that is beyond the model,
    /// else at the size of the model. The id each token states must be the id it gets.
    /// Returns the tokens that were new.
    ///
    /// An empty token, a token longer than `limits.max_token_bytes` and more ids than
    /// `limits.max_vocab_size` are refused. On an error, `self` may hold part of the tokens:
    /// callers that must stay unchanged work on a copy.
    pub(crate) fn add(
        &mut self,
        tokens: &[HfAddedToken],
        model: &BpeModel,
        source: Source,
        limits: &HfLimits,
    ) -> Result<Vec<HfAddedToken>, TokenizerError> {
        let max_ids = limits.max_vocab_size;
        let part = match source {
            Source::TokenizerFile => "added_tokens",
            Source::Config => "tokenizer_config.json",
        };
        let size = model.len();
        let mut next = match self.by_id.keys().max() {
            Some(&max) if max as usize >= size || size == 0 => max as usize + 1,
            _ => size,
        };
        let mut new = Vec::new();
        for token in tokens {
            if token.content.is_empty() {
                return Err(TokenizerError::HfNotThisFormat {
                    detail: "an added token is empty".to_owned(),
                });
            }
            if token.content.len() > limits.max_token_bytes {
                return Err(TokenizerError::HfTokenTooLong {
                    bytes: token.content.len(),
                    limit: limits.max_token_bytes,
                });
            }
            if token.single_word {
                return Err(TokenizerError::HfUnsupported {
                    part: part.to_owned(),
                    found: format!("single_word for \"{}\"", shown(&token.content)),
                });
            }
            if let Some(&index) = self.by_content.get(token.content.as_str()) {
                let known = self
                    .list
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| token.clone());
                match source {
                    Source::Config if known.same_flags(token) => {
                        check_id(token, known.id)?;
                        continue;
                    }
                    Source::Config => {
                        return Err(TokenizerError::HfUnsupported {
                            part: part.to_owned(),
                            found: format!(
                                "the flags of \"{}\" differ from tokenizer.json",
                                shown(&token.content)
                            ),
                        });
                    }
                    Source::TokenizerFile => {
                        return Err(TokenizerError::HfDuplicateToken {
                            token: shown(&token.content),
                        });
                    }
                }
            }
            let id = match model.id(&token.content) {
                Some(id) => id,
                None => {
                    let id = next;
                    next += 1;
                    if next > max_ids {
                        return Err(TokenizerError::HfTooManyEntries {
                            part: "ids".to_owned(),
                            count: next,
                            limit: max_ids,
                        });
                    }
                    u32::try_from(id).map_err(|_| TokenizerError::HfTooManyEntries {
                        part: "ids".to_owned(),
                        count: id,
                        limit: u32::MAX as usize,
                    })?
                }
            };
            check_id(token, id)?;
            let token = HfAddedToken {
                id,
                ..token.clone()
            };
            self.by_content
                .insert(token.content.clone().into_boxed_str(), self.list.len());
            self.by_id.insert(id, self.list.len());
            self.list.push(token.clone());
            new.push(token);
        }
        Ok(new)
    }

    /// The number of ids beyond the model.
    pub(crate) fn beyond(&self, model_size: usize) -> usize {
        self.by_id
            .keys()
            .filter(|&&id| id as usize >= model_size)
            .count()
    }
}

fn check_id(token: &HfAddedToken, expected: u32) -> Result<(), TokenizerError> {
    if token.id == expected {
        Ok(())
    } else {
        Err(TokenizerError::HfAddedTokenId {
            token: shown(&token.content),
            stated: token.id,
            expected,
        })
    }
}
