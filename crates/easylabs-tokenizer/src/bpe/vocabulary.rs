//! The table of a BPE vocabulary: the bytes of every token and the merge lookup.

use super::pair_map::PairMap;
use crate::{BYTE_TOKEN_COUNT, ID_CAPACITY, Specials, TokenizerError, TokenizerLimits};
use std::ops::Range;

/// The key of a pair of token ids in the merge lookup.
pub(crate) fn pair_key(left: u32, right: u32) -> u64 {
    (u64::from(left) << 32) | u64::from(right)
}

/// What every token stands for, and which pair makes which token.
///
/// The bytes of all tokens lie in one buffer; `ends[id]` is where token `id` ends, and it
/// starts where token `id - 1` ends. Special tokens take no bytes.
#[derive(Debug, Clone)]
pub(crate) struct Vocabulary {
    data: Vec<u8>,
    ends: Vec<usize>,
    lookup: PairMap<u32>,
}

impl Vocabulary {
    /// Builds the table from the merges and checks them: every token a merge names has to
    /// exist before the merge, not be special, no pair may be merged twice, no token may
    /// grow beyond `limits.max_token_bytes`, and all tokens together not beyond
    /// `limits.max_vocabulary_bytes`. The checks run before any bytes are copied for the
    /// token, and the memory is reserved with an error path, so a damaged file cannot make
    /// the table grow without bound.
    pub(crate) fn build(
        specials: &Specials,
        merges: &[[u32; 2]],
        limits: &TokenizerLimits,
    ) -> Result<Self, TokenizerError> {
        let size = BYTE_TOKEN_COUNT
            .saturating_add(specials.len())
            .saturating_add(merges.len());
        let capacity = limits.max_vocab_size.min(ID_CAPACITY);
        if size > capacity {
            return Err(TokenizerError::VocabularyTooLarge {
                size,
                limit: capacity,
            });
        }
        if BYTE_TOKEN_COUNT > limits.max_vocabulary_bytes {
            return Err(TokenizerError::VocabularyBytesTooLarge {
                bytes: BYTE_TOKEN_COUNT,
                limit: limits.max_vocabulary_bytes,
            });
        }
        let mut table = Self {
            data: Vec::with_capacity(
                BYTE_TOKEN_COUNT
                    .saturating_add(merges.len().saturating_mul(2))
                    .min(limits.max_vocabulary_bytes),
            ),
            ends: Vec::with_capacity(size),
            lookup: PairMap::with_capacity_and_hasher(merges.len(), Default::default()),
        };
        for byte in 0..=u8::MAX {
            table.data.push(byte);
            table.ends.push(table.data.len());
        }
        table
            .ends
            .resize(BYTE_TOKEN_COUNT + specials.len(), table.data.len());
        let first = specials.end_id();
        for (index, pair) in merges.iter().enumerate() {
            let too_large = || TokenizerError::VocabularyTooLarge {
                size,
                limit: capacity,
            };
            let id = u32::try_from(index)
                .ok()
                .and_then(|index| first.checked_add(index))
                .ok_or_else(too_large)?;
            let mut spans = [0..0, 0..0];
            for (slot, &token) in pair.iter().enumerate() {
                if token >= id {
                    let unknown = usize::try_from(token).is_ok_and(|token| token >= size);
                    return Err(if unknown {
                        TokenizerError::MergeUnknownToken {
                            merge: index,
                            token,
                        }
                    } else {
                        TokenizerError::MergeCycle {
                            merge: index,
                            token,
                        }
                    });
                }
                if specials.contains_id(token) {
                    return Err(TokenizerError::MergeSpecialToken {
                        merge: index,
                        token,
                    });
                }
                spans[slot] = table.span(token).ok_or(TokenizerError::MergeUnknownToken {
                    merge: index,
                    token,
                })?;
            }
            if let Some(earlier) = table.lookup.insert(pair_key(pair[0], pair[1]), id) {
                return Err(TokenizerError::DuplicateMerge {
                    merge: index,
                    first: usize::try_from(earlier - first).unwrap_or(usize::MAX),
                });
            }
            let bytes = spans[0].len().saturating_add(spans[1].len());
            if bytes > limits.max_token_bytes {
                return Err(TokenizerError::TokenTooLong {
                    merge: index,
                    bytes,
                    limit: limits.max_token_bytes,
                });
            }
            let total = table.data.len().saturating_add(bytes);
            let too_many_bytes = TokenizerError::VocabularyBytesTooLarge {
                bytes: total,
                limit: limits.max_vocabulary_bytes,
            };
            if total > limits.max_vocabulary_bytes {
                return Err(too_many_bytes);
            }
            if table.data.capacity() < total {
                // Grows like a `Vec` does, but never past the bound of the caller.
                let wanted = total
                    .max(table.data.capacity().saturating_mul(2))
                    .min(limits.max_vocabulary_bytes);
                table
                    .data
                    .try_reserve_exact(wanted - table.data.len())
                    .map_err(|_| too_many_bytes)?;
            }
            let [left, right] = spans;
            table.data.extend_from_within(left);
            table.data.extend_from_within(right);
            table.ends.push(table.data.len());
        }
        Ok(table)
    }

    fn span(&self, id: u32) -> Option<Range<usize>> {
        let index = usize::try_from(id).ok()?;
        let end = *self.ends.get(index)?;
        let start = match index.checked_sub(1) {
            Some(before) => *self.ends.get(before)?,
            None => 0,
        };
        Some(start..end)
    }

    /// The bytes of a token; empty for a special token; `None` outside the vocabulary.
    pub(crate) fn token(&self, id: u32) -> Option<&[u8]> {
        self.data.get(self.span(id)?)
    }

    /// The token a pair makes, if the pair is a merge.
    pub(crate) fn merged(&self, left: u32, right: u32) -> Option<u32> {
        self.lookup.get(&pair_key(left, right)).copied()
    }

    /// Whether there is no merge at all.
    pub(crate) fn has_no_merges(&self) -> bool {
        self.lookup.is_empty()
    }
}
