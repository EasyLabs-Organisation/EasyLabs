//! Text from a stream of tokens, one piece per token, without broken characters.

use crate::DecodeError;
use easylabs_tokenizer::Tokenizer;

/// The bytes every token of a tokenizer stands for.
///
/// The [`Tokenizer`] trait decodes whole sequences only. A stream needs the bytes of each
/// token on its own, so they are rebuilt from the file of the tokenizer
/// ([`Tokenizer::to_file`]): ids `0..256` are the bytes, then come the special tokens, which
/// stand for no bytes, then one token per merge, standing for the bytes of the two tokens
/// it joins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenBytes {
    tokens: Vec<Option<Box<[u8]>>>,
}

impl TokenBytes {
    /// The bytes of every token of `tokenizer`. Refused is a file that does not describe
    /// a vocabulary of the size the tokenizer states.
    pub fn of(tokenizer: &dyn Tokenizer) -> Result<Self, DecodeError> {
        let mismatch = |reason: String| DecodeError::TokenizerMismatch { reason };
        let file = tokenizer.to_file();
        let specials = file.special_tokens.len();
        if specials != tokenizer.specials().len() {
            return Err(mismatch(format!(
                "its file lists {specials} special tokens, the tokenizer {}",
                tokenizer.specials().len()
            )));
        }
        let mut tokens: Vec<Option<Box<[u8]>>> =
            (0..=u8::MAX).map(|byte| Some(Box::from([byte]))).collect();
        tokens.extend((0..specials).map(|_| None));
        for (merge, [left, right]) in file.merges.iter().enumerate() {
            let part = |id: &u32| {
                tokens
                    .get(*id as usize)
                    .and_then(Option::as_deref)
                    .ok_or_else(|| {
                        mismatch(format!(
                            "merge {merge} names the token {id}, which stands for no bytes \
                             before it"
                        ))
                    })
            };
            let joined: Box<[u8]> = [part(left)?, part(right)?].concat().into();
            tokens.push(Some(joined));
        }
        if tokens.len() != tokenizer.vocab_size() {
            return Err(mismatch(format!(
                "its file describes {} tokens, the tokenizer counts {}",
                tokens.len(),
                tokenizer.vocab_size()
            )));
        }
        Ok(Self { tokens })
    }

    /// The number of tokens.
    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    /// Whether there is no token.
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// The bytes token `id` stands for; `None` for a special token.
    pub fn get(&self, id: u32) -> Result<Option<&[u8]>, DecodeError> {
        self.tokens
            .get(id as usize)
            .map(Option::as_deref)
            .ok_or(DecodeError::UnknownToken {
                id,
                vocabulary: self.tokens.len(),
            })
    }
}

/// Turns bytes that arrive piece by piece into text, character by character.
///
/// A character whose bytes have not all arrived is held back until they have; it is never
/// shown as U+FFFD. Bytes that can never become a character (for example a lead byte
/// followed by a letter) are left out and counted. Text that was given out is never taken
/// back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Utf8Stream {
    pending: Vec<u8>,
    dropped: usize,
}

impl Utf8Stream {
    /// A stream that holds nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `bytes` and returns the text that became complete with them, possibly empty.
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut text = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(whole) => {
                    text.push_str(whole);
                    self.pending.clear();
                    return text;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    if let Some(Ok(prefix)) = self.pending.get(..valid).map(std::str::from_utf8) {
                        text.push_str(prefix);
                    }
                    match error.error_len() {
                        // The bytes after `valid` may still become a character.
                        None => {
                            self.pending.drain(..valid);
                            return text;
                        }
                        Some(invalid) => {
                            self.dropped += invalid;
                            let end = (valid + invalid).min(self.pending.len());
                            self.pending.drain(..end);
                        }
                    }
                }
            }
        }
    }

    /// The number of bytes held back: the start of a character that is not complete yet.
    pub fn held_back_bytes(&self) -> usize {
        self.pending.len()
    }

    /// The number of bytes left out because they can never become a character.
    pub fn dropped_invalid_bytes(&self) -> usize {
        self.dropped
    }
}
