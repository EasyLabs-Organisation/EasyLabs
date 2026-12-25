//! What a tokenizer derives from its model and its added tokens: the two matchers for the
//! added tokens, the decoded bytes of every id and the sorted special ids.
//!
//! They are built together into a new value and only then put in place, so that a call that
//! fails half-way leaves the tokenizer as it was.

use crate::{
    TokenizerError,
    hf::{
        added::HfAddedToken, build::AddedTokens, byte_level::token_bytes, components::Normalizer,
        json::shown, matcher::Matcher, model::BpeModel,
    },
};
use std::borrow::Cow;
use unicode_normalization_alignments::UnicodeNormalization;

/// The parts of a tokenizer that follow from its model and its added tokens.
#[derive(Debug, Clone)]
pub(super) struct Derived {
    /// Finds the added tokens that are looked for in the text as given.
    pub(super) raw: Matcher,
    /// Finds the added tokens that are looked for in the normalized text.
    pub(super) normalized: Matcher,
    /// The decoded bytes of every id, one after the other; `ends[id]` is where those of
    /// `id` end.
    pub(super) decoded: Vec<u8>,
    /// See `decoded`.
    pub(super) ends: Vec<usize>,
    /// The special ids, sorted.
    pub(super) special: Vec<u32>,
}

/// `text` normalized as the tokenizer's normalizer does it.
pub(super) fn normalize(normalizer: Normalizer, text: &str) -> Cow<'_, str> {
    crate::work::add(text.len());
    match normalizer {
        Normalizer::None => Cow::Borrowed(text),
        Normalizer::Nfc => Cow::Owned(text.nfc().map(|(character, _)| character).collect()),
    }
}

/// The text an added token is looked for as, and decoded from: its content, normalized if
/// the token is a normalized one.
fn pattern_of(normalizer: Normalizer, token: &HfAddedToken) -> Cow<'_, str> {
    if token.normalized {
        normalize(normalizer, &token.content)
    } else {
        Cow::Borrowed(&token.content)
    }
}

impl Derived {
    /// Builds the parts for `model` with the added tokens `added`. Two added tokens that are
    /// looked for as the same text are refused: the library `tokenizers` cannot build its
    /// matcher from them either.
    pub(super) fn build(
        model: &BpeModel,
        normalizer: Normalizer,
        added: &AddedTokens,
    ) -> Result<Self, TokenizerError> {
        let patterns: Vec<(Cow<'_, str>, bool)> = added
            .list
            .iter()
            .map(|token| (pattern_of(normalizer, token), token.normalized))
            .collect();
        let pick = |normalized: bool| {
            Matcher::new(
                patterns
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, wanted))| *wanted == normalized)
                    .map(|(index, (pattern, _))| (&**pattern, index)),
            )
            .map_err(|pattern| TokenizerError::HfDuplicateToken {
                token: shown(pattern),
            })
        };
        let raw = pick(false)?;
        let normalized = pick(true)?;
        let total = model.len() + added.beyond(model.len());
        let mut decoded = Vec::new();
        let mut ends = Vec::with_capacity(total);
        for id in 0..total {
            let id = u32::try_from(id).unwrap_or(u32::MAX);
            let text: Cow<'_, str> = match added.by_id.get(&id) {
                Some(&index) => added
                    .list
                    .get(index)
                    .map_or(Cow::Borrowed(""), |token| pattern_of(normalizer, token)),
                None => Cow::Borrowed(model.token(id).unwrap_or("")),
            };
            decoded.extend_from_slice(&token_bytes(&text));
            ends.push(decoded.len());
        }
        let mut special: Vec<u32> = added
            .list
            .iter()
            .filter(|token| token.special)
            .map(|token| token.id)
            .collect();
        special.sort_unstable();
        Ok(Self {
            raw,
            normalized,
            decoded,
            ends,
            special,
        })
    }
}
