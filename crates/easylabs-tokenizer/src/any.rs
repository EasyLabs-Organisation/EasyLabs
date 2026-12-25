//! A tokenizer of either kind, as a file describes it.

use crate::{
    BpeTokenizer, ByteTokenizer, DecodeOptions, Specials, Tokenizer, TokenizerError, TokenizerFile,
    TokenizerKind, TokenizerLimits,
};
use std::path::Path;

/// A byte tokenizer or a BPE tokenizer: what loading a file gives, when the file says which
/// kind it holds.
#[derive(Debug, Clone)]
pub enum AnyTokenizer {
    /// A [`ByteTokenizer`].
    Byte(ByteTokenizer),
    /// A [`BpeTokenizer`].
    Bpe(BpeTokenizer),
}

impl AnyTokenizer {
    /// Builds the tokenizer a file describes and checks its values: names of special tokens,
    /// merges, and the bounds of `limits`. A damaged file is refused here, not when the
    /// tokenizer is first used.
    pub fn from_file(
        file: &TokenizerFile,
        limits: &TokenizerLimits,
    ) -> Result<Self, TokenizerError> {
        match file.kind {
            TokenizerKind::Byte => ByteTokenizer::from_file(file, limits).map(Self::Byte),
            TokenizerKind::Bpe => BpeTokenizer::from_file(file, limits).map(Self::Bpe),
        }
    }

    /// Reads and checks the bytes of a tokenizer file of at most `limits.max_file_bytes`
    /// bytes; see [`TokenizerFile::from_json_within`] and [`AnyTokenizer::from_file`].
    pub fn from_json(bytes: &[u8], limits: &TokenizerLimits) -> Result<Self, TokenizerError> {
        Self::from_file(
            &TokenizerFile::from_json_within(bytes, limits.max_file_bytes)?,
            limits,
        )
    }

    /// Reads and checks the tokenizer file at `path`. A file larger than
    /// `limits.max_file_bytes` is refused before it is parsed.
    pub fn load(path: &Path, limits: &TokenizerLimits) -> Result<Self, TokenizerError> {
        Self::from_file(&TokenizerFile::load(path, limits.max_file_bytes)?, limits)
    }

    /// Which kind of tokenizer this is.
    pub fn kind(&self) -> TokenizerKind {
        match self {
            Self::Byte(_) => TokenizerKind::Byte,
            Self::Bpe(_) => TokenizerKind::Bpe,
        }
    }

    fn inner(&self) -> &dyn Tokenizer {
        match self {
            Self::Byte(tokenizer) => tokenizer,
            Self::Bpe(tokenizer) => tokenizer,
        }
    }
}

impl Tokenizer for AnyTokenizer {
    fn vocab_size(&self) -> usize {
        self.inner().vocab_size()
    }

    fn specials(&self) -> &Specials {
        self.inner().specials()
    }

    fn encode(&self, text: &str) -> Vec<u32> {
        self.inner().encode(text)
    }

    fn decode_with(&self, ids: &[u32], options: &DecodeOptions) -> Result<String, TokenizerError> {
        self.inner().decode_with(ids, options)
    }

    fn decode_within(
        &self,
        ids: &[u32],
        options: &DecodeOptions,
        max_bytes: usize,
    ) -> Result<String, TokenizerError> {
        self.inner().decode_within(ids, options, max_bytes)
    }

    fn fingerprint(&self) -> &str {
        self.inner().fingerprint()
    }

    fn to_file(&self) -> TokenizerFile {
        self.inner().to_file()
    }
}
