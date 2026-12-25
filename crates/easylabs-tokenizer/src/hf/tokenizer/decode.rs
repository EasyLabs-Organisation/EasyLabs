//! Turning ids back into text.

use super::HfTokenizer;
use crate::{InvalidUtf8, TokenizerError};

/// How ids are turned back into text by [`HfTokenizer::decode_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HfDecodeOptions {
    /// Whether special tokens are left out.
    pub skip_special_tokens: bool,
    /// What to do with bytes that are not valid UTF-8.
    pub invalid_utf8: InvalidUtf8,
}

impl HfTokenizer {
    /// Turns ids back into text, as the byte-level decoder of `tokenizers` does. An id
    /// outside the vocabulary is an error (the library leaves it out silently). The output,
    /// counted with each U+FFFD as 3 bytes, is held to `max_decoded_bytes` of the limits
    /// given on loading before it is built.
    pub fn decode_with(
        &self,
        ids: &[u32],
        options: &HfDecodeOptions,
    ) -> Result<String, TokenizerError> {
        let mut total = 0_usize;
        for &id in ids {
            let (start, end) = self.span(id)?;
            if options.skip_special_tokens && self.is_special(id) {
                continue;
            }
            total = total.saturating_add(end - start);
            if total > self.limits.max_decoded_bytes {
                return Err(self.too_large(total));
            }
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(total)
            .map_err(|_| self.too_large(total))?;
        for &id in ids {
            if options.skip_special_tokens && self.is_special(id) {
                continue;
            }
            let (start, end) = self.span(id)?;
            bytes.extend_from_slice(self.derived.decoded.get(start..end).unwrap_or_default());
        }
        match options.invalid_utf8 {
            InvalidUtf8::Error => {
                String::from_utf8(bytes).map_err(|error| TokenizerError::InvalidUtf8 {
                    valid_up_to: error.utf8_error().valid_up_to(),
                })
            }
            InvalidUtf8::Replace => {
                // Each invalid sequence becomes U+FFFD, which takes 3 bytes: count before
                // the text is built.
                let lossy = bytes.utf8_chunks().fold(0_usize, |sum, chunk| {
                    let replaced = if chunk.invalid().is_empty() { 0 } else { 3 };
                    sum.saturating_add(chunk.valid().len())
                        .saturating_add(replaced)
                });
                if lossy > self.limits.max_decoded_bytes {
                    return Err(self.too_large(lossy));
                }
                Ok(String::from_utf8_lossy(&bytes).into_owned())
            }
        }
    }

    /// Turns ids back into text with the special tokens kept and invalid UTF-8 replaced by
    /// U+FFFD: the default of the library.
    pub fn decode(&self, ids: &[u32]) -> Result<String, TokenizerError> {
        self.decode_with(
            ids,
            &HfDecodeOptions {
                skip_special_tokens: false,
                invalid_utf8: InvalidUtf8::Replace,
            },
        )
    }

    fn too_large(&self, bytes: usize) -> TokenizerError {
        TokenizerError::DecodedTooLarge {
            bytes,
            limit: self.limits.max_decoded_bytes,
        }
    }

    /// Where the decoded bytes of `id` lie in `decoded`.
    fn span(&self, id: u32) -> Result<(usize, usize), TokenizerError> {
        let index = id as usize;
        let end = self.derived.ends.get(index).copied();
        let start = if index == 0 {
            Some(0)
        } else {
            self.derived.ends.get(index - 1).copied()
        };
        match (start, end) {
            (Some(start), Some(end)) => Ok((start, end)),
            _ => Err(TokenizerError::UnknownId {
                id,
                vocabulary_size: self.vocab_size(),
            }),
        }
    }
}
