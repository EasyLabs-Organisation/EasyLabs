//! Special tokens: names chosen by the user that stand for no text.

use crate::{TokenizerError, TokenizerLimits};
use easylabs_ir::preview;
use std::collections::HashSet;

/// The number of byte tokens: ids `0..256` are the bytes `0..=255`.
pub const BYTE_TOKEN_COUNT: usize = 256;

/// The id of the first special token, right after the bytes.
pub const FIRST_SPECIAL_ID: u32 = 256;

/// The most tokens a vocabulary can hold: a token id is a `u32`, and `u32::MAX` itself is
/// kept free as a marker inside the algorithms.
pub const ID_CAPACITY: usize = u32::MAX as usize;

/// The special tokens of a tokenizer, for example a start, an end, a padding and an unknown
/// token.
///
/// They are data: the user chooses how many there are and what they are called. Their ids
/// are `256`, `257`, ... in the order given, directly after the 256 byte tokens and before
/// any merged token, so adding merges never moves them.
///
/// Encoding text never produces them: the text `"<eos>"` is encoded as the bytes of its
/// characters, however the user named the token. Only the caller puts a special id into a
/// sequence, by looking it up with [`Specials::id`]. A merge never involves one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Specials {
    names: Vec<String>,
}

impl Specials {
    /// Checks and keeps the names.
    ///
    /// Refused are an empty name, a name twice, a name longer than
    /// `limits.max_special_name_bytes`, and more names than a vocabulary of
    /// `limits.max_vocab_size` tokens can hold next to the 256 bytes.
    pub fn new<S: AsRef<str>>(
        names: &[S],
        limits: &TokenizerLimits,
    ) -> Result<Self, TokenizerError> {
        let size = BYTE_TOKEN_COUNT.saturating_add(names.len());
        let capacity = limits.max_vocab_size.min(ID_CAPACITY);
        if size > capacity {
            return Err(TokenizerError::VocabularyTooLarge {
                size,
                limit: capacity,
            });
        }
        let mut seen = HashSet::with_capacity(names.len());
        for (index, name) in names.iter().enumerate() {
            let name = name.as_ref();
            if name.is_empty() {
                return Err(TokenizerError::SpecialTokenEmpty { index });
            }
            if name.len() > limits.max_special_name_bytes {
                return Err(TokenizerError::SpecialTokenTooLong {
                    index,
                    bytes: name.len(),
                    limit: limits.max_special_name_bytes,
                });
            }
            if !seen.insert(name) {
                return Err(TokenizerError::SpecialTokenDuplicate {
                    name: preview(name),
                });
            }
        }
        Ok(Self {
            names: names.iter().map(|name| name.as_ref().to_owned()).collect(),
        })
    }

    /// The names, in id order.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// How many special tokens there are.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Whether there is no special token.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The id of the special token called `name`.
    pub fn id(&self, name: &str) -> Option<u32> {
        let index = self.names.iter().position(|known| known == name)?;
        FIRST_SPECIAL_ID.checked_add(u32::try_from(index).ok()?)
    }

    /// The name of the special token with this id; `None` for any other id.
    pub fn name(&self, id: u32) -> Option<&str> {
        let index = usize::try_from(id.checked_sub(FIRST_SPECIAL_ID)?).ok()?;
        self.names.get(index).map(String::as_str)
    }

    /// Whether `id` is the id of a special token.
    pub fn contains_id(&self, id: u32) -> bool {
        self.name(id).is_some()
    }

    /// The ids with their names, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &str)> {
        self.names.iter().enumerate().filter_map(|(index, name)| {
            let id = FIRST_SPECIAL_ID.checked_add(u32::try_from(index).ok()?)?;
            Some((id, name.as_str()))
        })
    }

    /// The first id after the special tokens: the id of the first merged token.
    pub fn end_id(&self) -> u32 {
        // `new` keeps the vocabulary within `ID_CAPACITY`, so the sum fits.
        let count = u32::try_from(self.names.len()).unwrap_or(u32::MAX);
        FIRST_SPECIAL_ID.saturating_add(count)
    }
}
