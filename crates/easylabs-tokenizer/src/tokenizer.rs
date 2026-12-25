//! The interface every tokenizer has.

use crate::{Specials, TokenizerError, TokenizerFile, TokenizerLimits};
use easylabs_ir::{WriteOptions, Written, write_atomic};
use std::path::Path;

/// What decoding does with bytes that are not valid UTF-8.
///
/// Token ids can be any sequence, for example what a model generates, and a character that
/// is spread over several tokens can be cut off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidUtf8 {
    /// Report it as [`TokenizerError::InvalidUtf8`].
    Error,
    /// Put U+FFFD in place of each invalid sequence, as `String::from_utf8_lossy` does.
    Replace,
}

/// What decoding does with the id of a special token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialDecoding {
    /// Leave it out: a special token stands for no text.
    Skip,
    /// Report it as [`TokenizerError::SpecialTokenInText`].
    Error,
}

/// How [`Tokenizer::decode_with`] treats what it cannot turn into text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeOptions {
    /// What to do with bytes that are not valid UTF-8.
    pub invalid_utf8: InvalidUtf8,
    /// What to do with special tokens.
    pub specials: SpecialDecoding,
}

impl Default for DecodeOptions {
    /// Report invalid bytes, skip special tokens.
    fn default() -> Self {
        Self {
            invalid_utf8: InvalidUtf8::Error,
            specials: SpecialDecoding::Skip,
        }
    }
}

/// Text to token ids and back.
///
/// An id of an unknown token is always an error, never a panic or a silent gap.
pub trait Tokenizer {
    /// The number of tokens: ids are `0..vocab_size()`.
    fn vocab_size(&self) -> usize;

    /// The special tokens.
    fn specials(&self) -> &Specials;

    /// The ids of `text`. Never contains the id of a special token, and
    /// `decode(&encode(text))` gives `text` back for every `text`.
    fn encode(&self, text: &str) -> Vec<u32>;

    /// The text of `ids`, treating invalid bytes and special tokens as `options` say.
    fn decode_with(&self, ids: &[u32], options: &DecodeOptions) -> Result<String, TokenizerError>;

    /// [`Tokenizer::decode_with`] for a text of at most `max_bytes` bytes, counted with each
    /// U+FFFD that replaces invalid bytes as its 3 bytes. A longer text is refused with
    /// [`TokenizerError::DecodedTooLarge`].
    ///
    /// The tokenizers of this crate count before they build the text, so a short list of
    /// ids of long tokens costs no memory. This default, for other implementations, builds
    /// the text first and then compares.
    fn decode_within(
        &self,
        ids: &[u32],
        options: &DecodeOptions,
        max_bytes: usize,
    ) -> Result<String, TokenizerError> {
        let text = self.decode_with(ids, options)?;
        if text.len() > max_bytes {
            return Err(TokenizerError::DecodedTooLarge {
                bytes: text.len(),
                limit: max_bytes,
            });
        }
        Ok(text)
    }

    /// The identity of the tokenizer: SHA-256 over the canonical form of its file, as 64
    /// lower-case hex digits. A run records it to say which tokenizer it used.
    fn fingerprint(&self) -> &str;

    /// The content of the file this tokenizer is saved as.
    fn to_file(&self) -> TokenizerFile;

    /// The text of `ids`: invalid bytes are an error, special tokens are skipped.
    fn decode(&self, ids: &[u32]) -> Result<String, TokenizerError> {
        self.decode_with(ids, &DecodeOptions::default())
    }

    /// The text of `ids`, with U+FFFD for invalid bytes; special tokens are skipped. An id
    /// outside the vocabulary is still an error.
    fn decode_lossy(&self, ids: &[u32]) -> Result<String, TokenizerError> {
        let options = DecodeOptions {
            invalid_utf8: InvalidUtf8::Replace,
            ..DecodeOptions::default()
        };
        self.decode_with(ids, &options)
    }

    /// The id of the special token called `name`.
    fn special_id(&self, name: &str) -> Option<u32> {
        self.specials().id(name)
    }

    /// [`Tokenizer::encode`] for a text of at most `limits.max_text_bytes` bytes.
    fn encode_within(
        &self,
        text: &str,
        limits: &TokenizerLimits,
    ) -> Result<Vec<u32>, TokenizerError> {
        if text.len() > limits.max_text_bytes {
            return Err(TokenizerError::TextTooLarge {
                bytes: text.len(),
                limit: limits.max_text_bytes,
            });
        }
        Ok(self.encode(text))
    }

    /// Writes the tokenizer to `path` in one step (see [`easylabs_ir::write_atomic`]); an
    /// existing file is replaced only with `options.overwrite`. Returns what the write did,
    /// with the temporary file that could not be removed in [`Written::left_over`]; a
    /// failed write names it in the [`WriteError`](easylabs_ir::WriteError) of
    /// [`TokenizerError::Write`].
    ///
    /// A file that could not be loaded again under the same limits is not written: it has
    /// to fit `limits.max_file_bytes`.
    fn save(
        &self,
        path: &Path,
        limits: &TokenizerLimits,
        options: WriteOptions,
    ) -> Result<Written, TokenizerError> {
        let bytes = self.to_file().to_json_bytes()?;
        let limit = usize::try_from(limits.max_file_bytes).unwrap_or(usize::MAX);
        if bytes.len() > limit {
            return Err(TokenizerError::FileTooLarge {
                bytes: bytes.len(),
                limit,
            });
        }
        Ok(write_atomic(path, &bytes, options)?)
    }
}

/// What to do with a special id met while decoding.
pub(crate) fn special_in_text(options: &DecodeOptions, id: u32) -> Result<(), TokenizerError> {
    match options.specials {
        SpecialDecoding::Skip => Ok(()),
        SpecialDecoding::Error => Err(TokenizerError::SpecialTokenInText { id }),
    }
}

/// The text of decoded bytes, as `options` say.
pub(crate) fn bytes_to_text(
    bytes: Vec<u8>,
    options: &DecodeOptions,
) -> Result<String, TokenizerError> {
    match String::from_utf8(bytes) {
        Ok(text) => Ok(text),
        Err(error) => match options.invalid_utf8 {
            InvalidUtf8::Error => Err(TokenizerError::InvalidUtf8 {
                valid_up_to: error.utf8_error().valid_up_to(),
            }),
            InvalidUtf8::Replace => Ok(String::from_utf8_lossy(error.as_bytes()).into_owned()),
        },
    }
}

/// Decodes `ids` into at most `max_bytes` bytes of text, counting before the text is built.
///
/// `token` gives the bytes an id stands for, `None` for an id that is left out (a skipped
/// special token), or the error of the id. Each U+FFFD that replaces invalid bytes counts
/// as its 3 bytes.
pub(crate) fn decode_counted<'a>(
    ids: &[u32],
    options: &DecodeOptions,
    max_bytes: usize,
    token: impl Fn(u32) -> Result<Option<&'a [u8]>, TokenizerError>,
) -> Result<String, TokenizerError> {
    let too_large = |bytes: usize| TokenizerError::DecodedTooLarge {
        bytes,
        limit: max_bytes,
    };
    let mut total = 0_usize;
    for &id in ids {
        if let Some(bytes) = token(id)? {
            total = total.saturating_add(bytes.len());
            if total > max_bytes {
                return Err(too_large(total));
            }
        }
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(total)
        .map_err(|_| too_large(total))?;
    for &id in ids {
        if let Some(token) = token(id)? {
            bytes.extend_from_slice(token);
        }
    }
    if options.invalid_utf8 == InvalidUtf8::Replace {
        let lossy = bytes.utf8_chunks().fold(0_usize, |sum, chunk| {
            let replaced = if chunk.invalid().is_empty() { 0 } else { 3 };
            sum.saturating_add(chunk.valid().len())
                .saturating_add(replaced)
        });
        if lossy > max_bytes {
            return Err(too_large(lossy));
        }
    }
    bytes_to_text(bytes, options)
}
