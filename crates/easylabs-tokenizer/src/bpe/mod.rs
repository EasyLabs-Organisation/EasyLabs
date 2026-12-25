//! The byte-level BPE tokenizer.

mod encode;
pub(crate) mod pair_map;
mod reading;
mod train;
mod vocabulary;

pub use train::{BpeConfig, TrainProgress, TrainStage};

use crate::{
    DecodeOptions, Specials, Tokenizer, TokenizerError, TokenizerFile, TokenizerKind,
    TokenizerLimits,
    tokenizer::{bytes_to_text, decode_counted, special_in_text},
};
use vocabulary::Vocabulary;

/// Byte-level byte-pair encoding.
///
/// The tokens are the 256 bytes, the special tokens, and one token per merge, each standing
/// for the bytes of the two tokens it joins. Encoding starts from the bytes of the text and
/// applies the merges in the order they were learned, so every text can be encoded, also
/// text the training never saw, and `decode(encode(text)) == text` holds for every text.
///
/// Train one with [`BpeTokenizer::train`], or build one from a list of merges with
/// [`BpeTokenizer::from_merges`] or from a file with [`crate::AnyTokenizer::load`]. Every
/// way of building one checks the merges, so a tokenizer in memory is always sound.
///
/// There is no pre-splitting of the text into words: a merge may join bytes across a space
/// or a line break, so common phrases can become one token.
#[derive(Debug, Clone)]
pub struct BpeTokenizer {
    specials: Specials,
    merges: Vec<[u32; 2]>,
    vocabulary: Vocabulary,
    fingerprint: String,
}

impl BpeTokenizer {
    /// A tokenizer from special token names and merges, checked as a file is checked: a
    /// merge may only name tokens that exist before it (bytes, or earlier merges), never a
    /// special token; no pair may appear twice; and no token may be longer than
    /// `limits.max_token_bytes`.
    ///
    /// The token of merge `i` has the id `256 + special_tokens.len() + i`.
    pub fn from_merges<S: AsRef<str>>(
        special_tokens: &[S],
        merges: &[[u32; 2]],
        limits: &TokenizerLimits,
    ) -> Result<Self, TokenizerError> {
        Self::assemble(
            Specials::new(special_tokens, limits)?,
            merges.to_vec(),
            limits,
        )
    }

    /// Builds the tokenizer a file describes, which has to be of kind
    /// [`TokenizerKind::Bpe`], under the rules of [`BpeTokenizer::from_merges`].
    pub fn from_file(
        file: &TokenizerFile,
        limits: &TokenizerLimits,
    ) -> Result<Self, TokenizerError> {
        if file.kind != TokenizerKind::Bpe {
            return Err(TokenizerError::NotThisFormat {
                detail: "the file describes a different kind of tokenizer".to_owned(),
            });
        }
        Self::from_merges(&file.special_tokens, &file.merges, limits)
    }

    fn assemble(
        specials: Specials,
        merges: Vec<[u32; 2]>,
        limits: &TokenizerLimits,
    ) -> Result<Self, TokenizerError> {
        let vocabulary = Vocabulary::build(&specials, &merges, limits)?;
        let file = TokenizerFile::new(
            TokenizerKind::Bpe,
            specials.names().to_vec(),
            merges.clone(),
        );
        Ok(Self {
            fingerprint: file.fingerprint()?,
            specials,
            merges,
            vocabulary,
        })
    }

    /// The merges in order: the two token ids each joins. Merge `i` makes the token with
    /// the id `256 + specials().len() + i`.
    pub fn merges(&self) -> &[[u32; 2]] {
        &self.merges
    }

    /// The bytes token `id` stands for. `None` for a special token, which stands for no
    /// bytes, and for an id outside the vocabulary.
    pub fn token_bytes(&self, id: u32) -> Option<&[u8]> {
        if self.specials.contains_id(id) {
            return None;
        }
        self.vocabulary.token(id)
    }
}

impl Tokenizer for BpeTokenizer {
    fn vocab_size(&self) -> usize {
        crate::BYTE_TOKEN_COUNT + self.specials.len() + self.merges.len()
    }

    fn specials(&self) -> &Specials {
        &self.specials
    }

    fn encode(&self, text: &str) -> Vec<u32> {
        encode::encode_bytes(&self.vocabulary, text.as_bytes())
    }

    fn decode_with(&self, ids: &[u32], options: &DecodeOptions) -> Result<String, TokenizerError> {
        let mut bytes = Vec::with_capacity(ids.len());
        for &id in ids {
            if self.specials.contains_id(id) {
                special_in_text(options, id)?;
            } else if let Some(token) = self.vocabulary.token(id) {
                bytes.extend_from_slice(token);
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
            if self.specials.contains_id(id) {
                special_in_text(options, id)?;
                return Ok(None);
            }
            self.vocabulary
                .token(id)
                .map(Some)
                .ok_or_else(|| TokenizerError::UnknownId {
                    id,
                    vocabulary_size: self.vocab_size(),
                })
        })
    }

    fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    fn to_file(&self) -> TokenizerFile {
        TokenizerFile::new(
            TokenizerKind::Bpe,
            self.specials.names().to_vec(),
            self.merges.clone(),
        )
    }
}
