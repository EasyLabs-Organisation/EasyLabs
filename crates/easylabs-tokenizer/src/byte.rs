//! The byte tokenizer: one token per byte.

use crate::{
    BYTE_TOKEN_COUNT, DecodeOptions, Specials, Tokenizer, TokenizerError, TokenizerFile,
    TokenizerKind, TokenizerLimits,
    tokenizer::{bytes_to_text, decode_counted, special_in_text},
};

/// Every byte once, in order, so that the byte of an id can be lent as a slice.
static ALL_BYTES: [u8; 256] = {
    let mut bytes = [0_u8; 256];
    let mut index = 0;
    while index < 256 {
        bytes[index] = index as u8;
        index += 1;
    }
    bytes
};

/// One token per byte of the UTF-8 text, plus the special tokens.
///
/// The ids `0..256` are the bytes, then come the special tokens. Every text, valid UTF-8 by
/// the type of `&str`, is encoded without loss; there is nothing to train. It is the
/// simplest tokenizer and the one to start with: the vocabulary is tiny, and the model
/// learns spelling itself, at the cost of long sequences.
#[derive(Debug, Clone)]
pub struct ByteTokenizer {
    specials: Specials,
    fingerprint: String,
}

impl ByteTokenizer {
    /// A byte tokenizer with the special tokens `special_tokens`, which may be none. The
    /// names are checked as [`Specials::new`] does.
    pub fn new<S: AsRef<str>>(
        special_tokens: &[S],
        limits: &TokenizerLimits,
    ) -> Result<Self, TokenizerError> {
        Self::from_specials(Specials::new(special_tokens, limits)?)
    }

    /// Builds the tokenizer a file describes. The file has to be of kind
    /// [`TokenizerKind::Byte`] and list no merge.
    pub fn from_file(
        file: &TokenizerFile,
        limits: &TokenizerLimits,
    ) -> Result<Self, TokenizerError> {
        if file.kind != TokenizerKind::Byte {
            return Err(TokenizerError::NotThisFormat {
                detail: "the file describes a different kind of tokenizer".to_owned(),
            });
        }
        if !file.merges.is_empty() {
            return Err(TokenizerError::ByteWithMerges {
                merges: file.merges.len(),
            });
        }
        Self::new(&file.special_tokens, limits)
    }

    fn from_specials(specials: Specials) -> Result<Self, TokenizerError> {
        let file = TokenizerFile::new(TokenizerKind::Byte, specials.names().to_vec(), Vec::new());
        Ok(Self {
            fingerprint: file.fingerprint()?,
            specials,
        })
    }
}

impl Tokenizer for ByteTokenizer {
    fn vocab_size(&self) -> usize {
        BYTE_TOKEN_COUNT + self.specials.len()
    }

    fn specials(&self) -> &Specials {
        &self.specials
    }

    fn encode(&self, text: &str) -> Vec<u32> {
        text.bytes().map(u32::from).collect()
    }

    fn decode_with(&self, ids: &[u32], options: &DecodeOptions) -> Result<String, TokenizerError> {
        let mut bytes = Vec::with_capacity(ids.len());
        for &id in ids {
            if let Ok(byte) = u8::try_from(id) {
                bytes.push(byte);
            } else if self.specials.contains_id(id) {
                special_in_text(options, id)?;
            } else {
                return Err(TokenizerError::UnknownId {
                    id,
                    vocabulary_size: self.vocab_size(),
                });
            }
        }
        bytes_to_text(bytes, options)
    }

    fn decode_within(
        &self,
        ids: &[u32],
        options: &DecodeOptions,
        max_bytes: usize,
    ) -> Result<String, TokenizerError> {
        decode_counted(ids, options, max_bytes, |id| {
            if let Some(byte) = ALL_BYTES.get(id as usize) {
                Ok(Some(std::slice::from_ref(byte)))
            } else if self.specials.contains_id(id) {
                special_in_text(options, id)?;
                Ok(None)
            } else {
                Err(TokenizerError::UnknownId {
                    id,
                    vocabulary_size: self.vocab_size(),
                })
            }
        })
    }

    fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    fn to_file(&self) -> TokenizerFile {
        TokenizerFile::new(
            TokenizerKind::Byte,
            self.specials.names().to_vec(),
            Vec::new(),
        )
    }
}
