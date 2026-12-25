//! Training a BPE tokenizer.
//!
//! The rules, which make the result the same on every run and every machine:
//!
//! 1. The training text is a list of texts. Merges never cross the border between two texts.
//! 2. All texts start as their bytes, one token per byte.
//! 3. The count of a pair is the number of places where its two tokens stand next to each
//!    other, places that overlap included: `aaa` holds the pair `(a, a)` twice.
//! 4. The pair with the highest count is merged. When several pairs have the highest count,
//!    the one with the smallest left token id wins, and then the one with the smallest right
//!    token id. Nothing else, in particular not the order of the text, plays a part.
//! 5. A merge replaces the pair at all its places from left to right without overlap:
//!    `aaa` becomes `(aa) a`. The new token gets the next free id.
//! 6. Pairs below `min_pair_count` are never merged, and neither are pairs whose token would
//!    be longer than `max_token_bytes` or would make all tokens together longer than
//!    `max_vocabulary_bytes`. Training stops at the target size, or when no pair is left to
//!    merge.
//!
//! Counts are kept up to date instead of being recounted: every position of the text is a
//! node of a linked list, each pair knows the positions where it occurs, and a merge only
//! touches the pairs next to the places it changes. The pair to merge comes from a heap.

use super::{
    BpeTokenizer,
    pair_map::PairMap,
    reading::{NONE, read_texts},
    vocabulary::pair_key,
};
use crate::{BYTE_TOKEN_COUNT, ID_CAPACITY, Specials, TokenizerError, TokenizerLimits};
use std::{cmp::Ordering, collections::BinaryHeap, ops::ControlFlow};

/// Marks a position that was merged into its left neighbour.
const DEAD: u32 = u32::MAX;

/// What to train.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BpeConfig {
    /// The size of the vocabulary to reach: 256 bytes, the special tokens and the merges.
    /// Training stops earlier when no pair is left to merge.
    pub vocab_size: usize,
    /// The names of the special tokens.
    pub special_tokens: Vec<String>,
    /// A pair that occurs fewer times is not merged. A merge of a pair that occurs once
    /// only learns the text by heart; 2 is the usual choice, and 1 merges everything
    /// there is. A value of 0 is taken as 1.
    pub min_pair_count: u32,
}

impl BpeConfig {
    /// A configuration for `vocab_size` tokens with no special token and a minimum pair
    /// count of 2.
    pub fn new(vocab_size: usize) -> Self {
        Self {
            vocab_size,
            special_tokens: Vec::new(),
            min_pair_count: 2,
        }
    }
}

/// The stage training is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainStage {
    /// The texts are being read.
    Reading,
    /// The pairs of bytes are being counted.
    Counting,
    /// Merges are being made. Reported before each merge.
    Merging,
}

/// What a progress callback is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrainProgress {
    /// The stage.
    pub stage: TrainStage,
    /// How many merges are done.
    pub merges_done: usize,
    /// How many merges there are to make at most: the target size minus the bytes and the
    /// special tokens.
    pub merges_wanted: usize,
}

/// A pair and its count, ordered so that the best merge comes first out of a max-heap.
#[derive(Debug, PartialEq, Eq)]
struct Candidate {
    count: u32,
    left: u32,
    right: u32,
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.count
            .cmp(&other.count)
            .then(other.left.cmp(&self.left))
            .then(other.right.cmp(&self.right))
    }
}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// How often a pair stands next to each other, and where it did when last looked.
///
/// `positions` may hold places where the pair is gone; they are checked when used. It
/// holds every place where the pair is.
#[derive(Debug, Default)]
struct PairStat {
    count: u32,
    positions: Vec<u32>,
}

/// The texts as a linked list of tokens, and the statistics of their pairs.
struct Trainer {
    ids: Vec<u32>,
    next: Vec<u32>,
    previous: Vec<u32>,
    pairs: PairMap<PairStat>,
    queue: BinaryHeap<Candidate>,
    changed: Vec<u64>,
    lengths: Vec<usize>,
}

impl Trainer {
    fn count(&mut self, left: u32, right: u32, position: u32) {
        crate::work::add(1);
        let key = pair_key(left, right);
        let stat = self.pairs.entry(key).or_default();
        stat.count += 1;
        stat.positions.push(position);
        self.changed.push(key);
    }

    fn uncount(&mut self, left: u32, right: u32) {
        let key = pair_key(left, right);
        if let Some(stat) = self.pairs.get_mut(&key) {
            stat.count = stat.count.saturating_sub(1);
            self.changed.push(key);
        }
    }

    /// The best pair that may still be merged, taken off the heap. A pair whose token would
    /// be longer than `max_token_bytes`, or longer than the `room` the vocabulary has left,
    /// is dropped: the room only shrinks, so it would never fit later.
    fn best(&mut self, min_count: u32, max_token_bytes: usize, room: usize) -> Option<(u32, u32)> {
        while let Some(candidate) = self.queue.pop() {
            crate::work::add(1);
            let current = self
                .pairs
                .get(&pair_key(candidate.left, candidate.right))
                .map_or(0, |stat| stat.count);
            if current != candidate.count {
                // Stale: the count changed after the entry was pushed, and the pair was
                // pushed again with its new count.
                continue;
            }
            if current < min_count {
                return None;
            }
            let length = |id: u32| {
                usize::try_from(id)
                    .ok()
                    .and_then(|index| self.lengths.get(index))
                    .copied()
                    .unwrap_or(usize::MAX)
            };
            let merged = length(candidate.left).saturating_add(length(candidate.right));
            if merged > max_token_bytes || merged > room {
                continue;
            }
            return Some((candidate.left, candidate.right));
        }
        None
    }

    /// Replaces the pair `(left, right)` by `merged` everywhere, from the left.
    fn merge(&mut self, left: u32, right: u32, merged: u32) {
        let key = pair_key(left, right);
        let mut positions = self
            .pairs
            .get_mut(&key)
            .map(|stat| std::mem::take(&mut stat.positions))
            .unwrap_or_default();
        // Places are normally added in ascending order already; the sort makes the left to right
        // order of rule 5 independent of that.
        positions.sort_unstable();
        positions.dedup();
        for position in positions {
            crate::work::add(1);
            let at = position as usize;
            if self.ids[at] != left {
                continue;
            }
            let second = self.next[at];
            if second == NONE || self.ids[second as usize] != right {
                continue;
            }
            let before = self.previous[at];
            let after = self.next[second as usize];
            if before != NONE {
                let neighbour = self.ids[before as usize];
                self.uncount(neighbour, left);
                self.count(neighbour, merged, before);
            }
            if after != NONE {
                let neighbour = self.ids[after as usize];
                self.uncount(right, neighbour);
                self.count(merged, neighbour, position);
            }
            self.uncount(left, right);
            self.ids[at] = merged;
            self.ids[second as usize] = DEAD;
            self.next[at] = after;
            if after != NONE {
                self.previous[after as usize] = position;
            }
        }
        self.refresh();
    }

    /// Puts every pair whose count changed back on the heap with its new count, and drops
    /// the pairs that are gone.
    fn refresh(&mut self) {
        let mut changed = std::mem::take(&mut self.changed);
        changed.sort_unstable();
        changed.dedup();
        for key in changed.iter().copied() {
            crate::work::add(1);
            let Some(stat) = self.pairs.get(&key) else {
                continue;
            };
            if stat.count == 0 {
                self.pairs.remove(&key);
            } else {
                self.queue.push(Candidate {
                    count: stat.count,
                    left: (key >> 32) as u32,
                    right: key as u32,
                });
            }
        }
        changed.clear();
        self.changed = changed;
    }
}

impl BpeTokenizer {
    /// Trains a tokenizer on `texts`, for example the lines or documents of a data set.
    ///
    /// The result depends only on the texts (and their order, only through where a text
    /// ends) and on `config`: the same input gives the same tokenizer and the same
    /// fingerprint on every run and every machine. The rules:
    ///
    /// 1. Merges never cross the border between two texts.
    /// 2. Every text starts as its bytes, one token per byte.
    /// 3. The count of a pair is the number of places where its two tokens stand next to
    ///    each other, overlapping places included: `aaa` holds the pair `(a, a)` twice.
    /// 4. The pair with the highest count is merged. Among pairs with the same highest
    ///    count, the one with the smallest left token id wins, then the one with the
    ///    smallest right token id. Nothing else decides, not even where in the text a pair
    ///    first occurs.
    /// 5. A merge replaces the pair at all its places from left to right without overlap:
    ///    `aaa` becomes `(aa) a`. The new token gets the next free id.
    /// 6. A pair with fewer than `min_pair_count` places is never merged, nor is a pair
    ///    whose token would be longer than `limits.max_token_bytes` or would make all tokens
    ///    together longer than `limits.max_vocabulary_bytes`. Training stops at the target
    ///    size or when no pair is left to merge.
    ///
    /// Counts are kept up to date instead of being recounted after each merge, so the work
    /// follows the places a merge changes, not the size of the whole text.
    ///
    /// `progress` is called when the reading and the counting start, and before each
    /// merge. It may return [`ControlFlow::Break`] to stop the training, which then ends
    /// with [`TokenizerError::Cancelled`]; nothing is kept of a stopped training.
    ///
    /// The bounds of `limits` apply: the texts together may not be larger than
    /// `max_text_bytes`, the target size not larger than `max_vocab_size`, no token is made
    /// longer than `max_token_bytes`, and the tokens together take at most
    /// `max_vocabulary_bytes`.
    pub fn train<'a>(
        texts: impl IntoIterator<Item = &'a str>,
        config: &BpeConfig,
        limits: &TokenizerLimits,
        progress: &mut dyn FnMut(&TrainProgress) -> ControlFlow<()>,
    ) -> Result<Self, TokenizerError> {
        let specials = Specials::new(&config.special_tokens, limits)?;
        let base = BYTE_TOKEN_COUNT + specials.len();
        if config.vocab_size < base {
            return Err(TokenizerError::VocabularyTooSmall {
                requested: config.vocab_size,
                minimum: base,
            });
        }
        let capacity = limits.max_vocab_size.min(ID_CAPACITY);
        if config.vocab_size > capacity {
            return Err(TokenizerError::VocabularyTooLarge {
                size: config.vocab_size,
                limit: capacity,
            });
        }
        let wanted = config.vocab_size - base;
        let mut merges_done = 0_usize;
        let mut report = |stage: TrainStage, done: usize| {
            let state = TrainProgress {
                stage,
                merges_done: done,
                merges_wanted: wanted,
            };
            match progress(&state) {
                ControlFlow::Continue(()) => Ok(()),
                ControlFlow::Break(()) => Err(TokenizerError::Cancelled { merges_done: done }),
            }
        };

        report(TrainStage::Reading, 0)?;
        let text_list = read_texts(texts, limits, || report(TrainStage::Reading, 0))?;
        report(TrainStage::Counting, 0)?;
        let mut trainer = Trainer {
            ids: text_list.ids,
            next: text_list.next,
            previous: text_list.previous,
            pairs: PairMap::default(),
            queue: BinaryHeap::new(),
            changed: Vec::new(),
            lengths: Vec::new(),
        };
        trainer
            .lengths
            .extend((0..base).map(|id| usize::from(id < BYTE_TOKEN_COUNT)));
        for position in 0..trainer.ids.len() {
            let following = trainer.next[position];
            if following != NONE {
                let (left, right) = (trainer.ids[position], trainer.ids[following as usize]);
                trainer.count(left, right, position as u32);
            }
        }
        trainer.refresh();

        let min_count = config.min_pair_count.max(1);
        let first_merged = specials.end_id();
        let mut merges: Vec<[u32; 2]> = Vec::new();
        let mut vocabulary_bytes = BYTE_TOKEN_COUNT;
        while merges_done < wanted {
            report(TrainStage::Merging, merges_done)?;
            let room = limits.max_vocabulary_bytes.saturating_sub(vocabulary_bytes);
            let Some((left, right)) = trainer.best(min_count, limits.max_token_bytes, room) else {
                break;
            };
            let merged = u32::try_from(merges_done)
                .ok()
                .and_then(|done| first_merged.checked_add(done))
                .ok_or(TokenizerError::VocabularyTooLarge {
                    size: config.vocab_size,
                    limit: capacity,
                })?;
            let length = |id: u32| {
                trainer
                    .lengths
                    .get(id as usize)
                    .copied()
                    .unwrap_or(usize::MAX)
            };
            let merged_length = length(left).saturating_add(length(right));
            trainer.merge(left, right, merged);
            trainer.lengths.push(merged_length);
            vocabulary_bytes = vocabulary_bytes.saturating_add(merged_length);
            merges.push([left, right]);
            merges_done += 1;
        }
        Self::assemble(specials, merges, limits)
    }
}
