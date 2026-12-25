//! [`HfTokenizer`]: a byte-level BPE tokenizer read from a `tokenizer.json` of the Hugging
//! Face library `tokenizers`.

use super::{
    HfLimits,
    added::HfAddedToken,
    build::{self, AddedTokens, Source},
    byte_level::byte_chars,
    components::{self, Pipeline, Step},
    config::TokenizerConfig,
    json::{Budget, shown},
    model::{BpeModel, Rules, Unencodable},
    pattern::SplitPattern,
    read::read_tokenizer,
};
use crate::TokenizerError;
use std::{borrow::Cow, ops::Range, path::Path};
mod decode;
mod derived;
mod origin;

use derived::{Derived, normalize};
use origin::NormTrace;

/// Where [`HfTokenizer::pre_tokenize`] writes the bytes each id came from.
struct Sink<'s, 't> {
    /// One range of the text per id.
    spans: &'s mut Vec<Range<usize>>,
    /// Where the bytes of the normalized piece came from.
    trace: &'t NormTrace,
    /// Where the piece given to the pre-tokenizer starts in the normalized piece.
    offset: usize,
}

pub use decode::HfDecodeOptions;

/// How the text of a special token is treated when it stands in the text to encode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialTokenText {
    /// It becomes the special token, as `tokenizers` does by default. Use this for text
    /// made by a chat template.
    Recognize,
    /// It is encoded as plain text, as `tokenizers` does with `encode_special_tokens`. Use
    /// this for text from a user, so that it cannot smuggle in a special token. Added tokens
    /// that are not special are still recognised.
    ///
    /// The result never holds the id of a special token, also where the library would
    /// give one: many models have their special tokens in the vocabulary of the model as
    /// well, where the model could reach them as a whole (`ignore_merges`) or by merges.
    /// Here the model treats such text as if its special tokens were not in its vocabulary:
    /// the text is merged into ordinary tokens, a byte whose only token is special counts
    /// as a byte without a token, and a byte fallback or `unk_token` that is special is not
    /// used ([`HfUnknownBytes::LikeReference`] then leaves the byte out). For texts that do
    /// not reach a special token, the ids are those of the library.
    AsText,
}

/// What [`HfTokenizer::encode`] does with a byte that has no token of its own in the
/// vocabulary of the model (SmolLM2, for example, has none for six control characters and
/// for the bytes 0xF1 and 0xF2; see [`HfTokenizer::missing_bytes`]).
///
/// The default refuses such a text, so that no character of a valid text is lost or
/// replaced without the caller knowing. Where the ids must be exactly those of the library,
/// whatever it does with such bytes, the caller chooses [`HfUnknownBytes::LikeReference`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HfUnknownBytes {
    /// As the library `tokenizers` does: the tokens `<0xNN>` of the bytes if the model sets
    /// `byte_fallback` and has them, else the `unk_token` of the model if it names one
    /// (several in a row as one with `fuse_unk`), else the byte is left out without a word
    /// and its neighbours are merged as if it were not there. The ids are those of the
    /// library. If the model names an `unk_token` that is not in its vocabulary, a text that
    /// needs it is an error (`EL-TOK-217`), as in the library.
    ///
    /// A left-out byte is lost: `a\u{4}b` comes back as `ab`, and a character of four bytes
    /// whose first byte is left out comes back as three bytes that are no UTF-8. A byte
    /// that a byte fallback or the `unk_token` stands for comes back as the text of those
    /// tokens: `a\u{4}b` as `a<0xC4><0x84>b` or `a<unk>b`.
    LikeReference,
    /// A text with such a byte is refused (`EL-TOK-212`, which names the byte), so that no
    /// character is lost or replaced unnoticed. Texts without such a byte get the same ids
    /// as with [`HfUnknownBytes::LikeReference`]. The default.
    #[default]
    Refuse,
}

/// A byte-level BPE tokenizer read from the files of the Hugging Face library
/// `tokenizers`, such as the ones of SmolLM2 and Qwen3.5.
///
/// It gives the same ids as `Tokenizer.from_file("tokenizer.json")` of the Python library
/// `tokenizers` (after [`HfTokenizer::add_config_tokens`]: plus the tokens of
/// `tokenizer_config.json` added with `add_tokens`) for the parts it supports; every other
/// part is refused when the file is loaded, so no id is silently different. The supported
/// parts are listed in the documentation of the module `hf` of this crate.
///
/// It does not implement [`crate::Tokenizer`]: that trait lays ids out as bytes, specials
/// and merges and writes its own file format, which a Hugging Face vocabulary does not fit.
/// The methods carry the same names where they mean the same.
#[derive(Debug, Clone)]
pub struct HfTokenizer {
    model: BpeModel,
    pipeline: Pipeline,
    added: AddedTokens,
    /// The matchers, the decoded bytes and the special ids, built from `model` and `added`.
    derived: Derived,
    /// The bytes all token texts take: the tokens of the model and the added tokens.
    vocabulary_bytes: usize,
    /// What is done with a byte without a token.
    unknown_bytes: HfUnknownBytes,
    level: [char; 256],
    limits: HfLimits,
    fingerprint: String,
}

impl HfTokenizer {
    /// Reads and checks a `tokenizer.json` from its bytes. The bytes are held to
    /// `limits.max_file_bytes`, and every list in it to the bounds of `limits`, while it is
    /// read. The limits on text and decoded output are kept for later calls.
    pub fn from_json(bytes: &[u8], limits: &HfLimits) -> Result<Self, TokenizerError> {
        let budget = Budget::new(limits);
        let raw = read_tokenizer(bytes, &budget)?;
        let pipeline = components::pipeline(&raw.settings)?;
        let settings = components::model(&raw.model.settings)?;
        let model = build::model(raw.model, &settings)?;
        let mut added = AddedTokens::default();
        added.add(&raw.added, &model, Source::TokenizerFile, limits)?;
        let derived = Derived::build(&model, pipeline.normalizer, &added)?;
        let vocabulary_bytes = (0..model.len())
            .map(|id| model.token(id as u32).map_or(0, str::len))
            .chain(added.list.iter().map(|token| token.content.len()))
            .fold(0_usize, usize::saturating_add);
        Ok(Self {
            model,
            pipeline,
            added,
            derived,
            vocabulary_bytes,
            unknown_bytes: HfUnknownBytes::default(),
            level: byte_chars(),
            limits: *limits,
            fingerprint: easylabs_ir::fingerprint(bytes),
        })
    }

    /// Reads and checks the `tokenizer.json` at `path`. A file larger than
    /// `limits.max_file_bytes` is refused before it is parsed.
    pub fn load(path: &Path, limits: &HfLimits) -> Result<Self, TokenizerError> {
        let bytes = easylabs_ir::read_bounded(path, limits.max_file_bytes)?;
        Self::from_json(&bytes, limits)
    }

    /// Adds the tokens of `added_tokens_decoder` in `tokenizer_config.json`, in the order of
    /// their ids, as the library `transformers` hands them to `add_tokens`. A token already
    /// present must have the same flags; each token must get the id the config states. If a
    /// token was new, the fingerprint changes to cover it.
    ///
    /// The new tokens are held to the bounds given on loading: `max_token_bytes` each,
    /// `max_vocab_size` for all ids and `max_vocabulary_bytes` for the texts of all tokens,
    /// those of the model and of `tokenizer.json` included.
    ///
    /// The call is all or nothing: if it fails, the tokenizer is left exactly as it was,
    /// with the same ids, lookups and fingerprint.
    pub fn add_config_tokens(&mut self, config: &TokenizerConfig) -> Result<(), TokenizerError> {
        // Everything is built on copies first; `self` changes only at the end, where
        // nothing can fail any more.
        let mut added = self.added.clone();
        let new = added.add(
            &config.added_tokens,
            &self.model,
            Source::Config,
            &self.limits,
        )?;
        if new.is_empty() {
            return Ok(());
        }
        let mut vocabulary_bytes = self.vocabulary_bytes;
        for token in &new {
            vocabulary_bytes = vocabulary_bytes.saturating_add(token.content.len());
            if vocabulary_bytes > self.limits.max_vocabulary_bytes {
                return Err(TokenizerError::VocabularyBytesTooLarge {
                    bytes: vocabulary_bytes,
                    limit: self.limits.max_vocabulary_bytes,
                });
            }
        }
        let derived = Derived::build(&self.model, self.pipeline.normalizer, &added)?;
        let mut description = self.fingerprint.clone();
        for token in &new {
            description.push_str(&format!(
                "\n{}\t{}\t{}{}{}{}{}",
                token.id,
                token.content,
                u8::from(token.single_word),
                u8::from(token.lstrip),
                u8::from(token.rstrip),
                u8::from(token.normalized),
                u8::from(token.special)
            ));
        }
        self.added = added;
        self.derived = derived;
        self.vocabulary_bytes = vocabulary_bytes;
        self.fingerprint = easylabs_ir::fingerprint(description.as_bytes());
        Ok(())
    }

    /// Encodes `text`. Added tokens are found first (special ones as `specials` says), the
    /// rest is normalized, cut by the pre-tokenizer and merged by the model. Text longer
    /// than `max_text_bytes` of the limits given on loading is refused.
    ///
    /// With [`SpecialTokenText::AsText`] the result never holds a special id: the text is
    /// treated as text from a user, and the result is checked for that before it is given
    /// out ([`TokenizerError::HfSpecialTokenFromText`] if a special id came out all the
    /// same, which would be a fault of this crate).
    ///
    /// `decode(encode(text))` gives `text` back, with these exceptions:
    ///
    /// - the normalizer may change it (NFC);
    /// - with [`HfUnknownBytes::LikeReference`] a character whose byte has no token comes
    ///   back as the text of the tokens that stand in for it, or not at all: `"a\u{4}b"`
    ///   comes back as `"a<0xC4><0x84>b"` with `byte_fallback` (the tokens of the UTF-8 of
    ///   its byte-level character), as `"a<unk>b"` with the `unk_token` `<unk>`, and as
    ///   `"ab"` without either;
    /// - the white space an added token with `lstrip` or `rstrip` takes is not written back
    ///   (`"<a>\t b"` comes back as `"<a>b"` if `<a>` has `rstrip`);
    /// - a byte-level step with `add_prefix_space` puts a space before each piece that does
    ///   not start with one (`"hello"` comes back as `" hello"`);
    /// - an added token whose text is written wholly in the alphabet of the byte-level step
    ///   is decoded like a token of the model, as the bytes its characters stand for: an
    ///   added token `"Ġthe"` comes back as `" the"`, an added token `"ć"` as `"\u{7}"`.
    ///   Added tokens with any other character come back as they are written.
    ///
    /// The library `tokenizers` behaves the same.
    pub fn encode(
        &self,
        text: &str,
        specials: SpecialTokenText,
    ) -> Result<Vec<u32>, TokenizerError> {
        self.check_size(text)?;
        match specials {
            SpecialTokenText::Recognize => self.encode_into(text, false, &[], None),
            SpecialTokenText::AsText => {
                let ids = self.encode_into(text, true, &[], None)?;
                match self.stray_special(&ids, None, &[]) {
                    None => Ok(ids),
                    Some(stray) => Err(TokenizerError::HfSpecialTokenFromText {
                        token: shown(self.token(stray.id()).unwrap_or_default()),
                    }),
                }
            }
        }
    }

    /// Refuses a text longer than `max_text_bytes`.
    fn check_size(&self, text: &str) -> Result<(), TokenizerError> {
        if text.len() > self.limits.max_text_bytes {
            return Err(TokenizerError::TextTooLarge {
                bytes: text.len(),
                limit: self.limits.max_text_bytes,
            });
        }
        Ok(())
    }

    /// The encoding behind [`HfTokenizer::encode`] and [`HfTokenizer::encode_traced`].
    ///
    /// With `as_text`, special added tokens are not looked for and the model may not write
    /// a special id (see [`BpeModel::encode_piece`]). With `spans`, the bytes of `text` each
    /// id came from are written there, one range per id; `bounds` are the places where
    /// parts of different origin meet (see [`origin::NormTrace`]).
    fn encode_into(
        &self,
        text: &str,
        as_text: bool,
        bounds: &[usize],
        mut spans: Option<&mut Vec<Range<usize>>>,
    ) -> Result<Vec<u32>, TokenizerError> {
        let skip = |token: &HfAddedToken| as_text && token.special;
        let rules = Rules {
            refuse: self.unknown_bytes == HfUnknownBytes::Refuse,
            barred: if as_text { &self.derived.special } else { &[] },
        };
        let mut out = Vec::new();
        for raw in self.derived.raw.pieces(text, &self.added.list, skip) {
            if let Some(token) = raw.token.and_then(|index| self.added.list.get(index)) {
                out.push(token.id);
                if let Some(spans) = spans.as_deref_mut() {
                    spans.push(raw.core.clone());
                }
                continue;
            }
            let normalized = normalize(self.pipeline.normalizer, &text[raw.start..raw.end]);
            let trace = spans.is_some().then(|| {
                NormTrace::new(
                    self.pipeline.normalizer,
                    text,
                    raw.start..raw.end,
                    &normalized,
                    bounds,
                )
            });
            for found in self
                .derived
                .normalized
                .pieces(&normalized, &self.added.list, skip)
            {
                if let Some(token) = found.token.and_then(|index| self.added.list.get(index)) {
                    out.push(token.id);
                    if let (Some(spans), Some(trace)) = (spans.as_deref_mut(), &trace) {
                        spans.push(trace.map(found.core.clone()));
                    }
                    continue;
                }
                let sink = match (spans.as_deref_mut(), &trace) {
                    (Some(spans), Some(trace)) => Some(Sink {
                        spans,
                        trace,
                        offset: found.start,
                    }),
                    _ => None,
                };
                self.pre_tokenize(&normalized[found.start..found.end], rules, &mut out, sink)
                    .map_err(|why| match why {
                        Unencodable::Byte(byte) => TokenizerError::HfMissingByte { byte },
                        Unencodable::UnkNotInVocabulary(token) => {
                            TokenizerError::HfUnkNotInVocabulary {
                                token: shown(&token),
                            }
                        }
                    })?;
            }
        }
        Ok(out)
    }

    /// Runs the steps of the pre-tokenizer on one piece, and the model on what comes out.
    ///
    /// Each step is applied to all pieces the steps before it made, one step after the other
    /// (as the library does with a `Sequence`), so a long list of steps needs no deep calls.
    /// The last step is always the byte-level one, which hands each piece to the model.
    /// With `sink`, each id gets the bytes of the piece the model was given.
    fn pre_tokenize(
        &self,
        text: &str,
        rules: Rules<'_>,
        out: &mut Vec<u32>,
        mut sink: Option<Sink<'_, '_>>,
    ) -> Result<(), Unencodable> {
        let mut pieces: Vec<(usize, usize)> = vec![(0, text.len())];
        let mut cut: Vec<(usize, usize)> = Vec::new();
        for step in &self.pipeline.steps {
            cut.clear();
            match *step {
                Step::Split(pattern) => {
                    for &(start, end) in &pieces {
                        let found = pattern.split(&text[start..end]);
                        cut.extend(found.into_iter().map(|(a, b)| (start + a, start + b)));
                    }
                }
                Step::Digits { individual } => {
                    for &(start, end) in &pieces {
                        let found = digits(&text[start..end], individual);
                        cut.extend(found.into_iter().map(|(a, b)| (start + a, start + b)));
                    }
                }
                Step::ByteLevel {
                    add_prefix_space,
                    use_regex,
                } => {
                    for &(start, end) in &pieces {
                        let before = out.len();
                        let piece = &text[start..end];
                        let piece: Cow<'_, str> = if add_prefix_space && !piece.starts_with(' ') {
                            Cow::Owned(format!(" {piece}"))
                        } else {
                            Cow::Borrowed(piece)
                        };
                        if use_regex {
                            for (from, to) in SplitPattern::Gpt2.split(&piece) {
                                let bytes = &piece.as_bytes()[from..to];
                                self.model.encode_piece(bytes, &self.level, rules, out)?;
                            }
                        } else {
                            self.model
                                .encode_piece(piece.as_bytes(), &self.level, rules, out)?;
                        }
                        if let Some(sink) = sink.as_mut() {
                            let span = sink.trace.map(sink.offset + start..sink.offset + end);
                            let count = out.len() - before;
                            sink.spans.extend(std::iter::repeat_n(span, count));
                        }
                    }
                    return Ok(());
                }
            }
            std::mem::swap(&mut pieces, &mut cut);
        }
        Ok(())
    }

    /// The bytes that can occur in UTF-8 text but have no token of their own in the
    /// vocabulary. What encoding does with them is set by
    /// [`HfTokenizer::set_unknown_bytes`]. SmolLM2 has eight: six control characters,
    /// `0xF1` and `0xF2`.
    pub fn missing_bytes(&self) -> Vec<u8> {
        self.model.missing_bytes()
    }

    /// Sets what [`HfTokenizer::encode`] does with a byte that has no token; the default is
    /// [`HfUnknownBytes::Refuse`]. The fingerprint does not change: both rules give
    /// the same ids for every text that [`HfUnknownBytes::Refuse`] accepts.
    pub fn set_unknown_bytes(&mut self, rule: HfUnknownBytes) {
        self.unknown_bytes = rule;
    }

    /// What [`HfTokenizer::encode`] does with a byte that has no token.
    pub fn unknown_bytes(&self) -> HfUnknownBytes {
        self.unknown_bytes
    }

    /// The number of ids: the tokens of the model and the added tokens beyond them.
    pub fn vocab_size(&self) -> usize {
        self.derived.ends.len()
    }

    /// The text of a token as the files write it: byte-level characters for the tokens of
    /// the model (`Ġthe`), the content for an added token.
    pub fn token(&self, id: u32) -> Option<&str> {
        match self.added.by_id.get(&id) {
            Some(&index) => self
                .added
                .list
                .get(index)
                .map(|token| token.content.as_str()),
            None => self.model.token(id),
        }
    }

    /// The id of a token, given as the files write it; added tokens are looked up first.
    pub fn id(&self, token: &str) -> Option<u32> {
        match self.added.by_content.get(token) {
            Some(&index) => self.added.list.get(index).map(|token| token.id),
            None => self.model.id(token),
        }
    }

    /// The added tokens, in the order they were added.
    pub fn added_tokens(&self) -> &[HfAddedToken] {
        &self.added.list
    }

    /// Whether `id` is a special added token.
    pub fn is_special(&self, id: u32) -> bool {
        self.derived.special.binary_search(&id).is_ok()
    }

    /// The SHA-256 of the `tokenizer.json` this tokenizer was read from, as 64 lower-case
    /// hex digits; after [`HfTokenizer::add_config_tokens`] added tokens, the SHA-256 of
    /// that value followed by a line per new token.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The limits given on loading.
    pub fn limits(&self) -> &HfLimits {
        &self.limits
    }

    /// The steps of the pre-tokenizer.
    pub(crate) fn steps(&self) -> &[Step] {
        &self.pipeline.steps
    }

    /// The special tokens [`HfTokenizer::encode`] finds in `text` before it is normalized,
    /// with the byte range each takes, white space taken by `lstrip` and `rstrip` included.
    #[cfg(test)]
    pub(crate) fn raw_special_matches(&self, text: &str) -> Vec<(u32, std::ops::Range<usize>)> {
        self.derived
            .raw
            .split(text, &self.added.list, |_| false)
            .into_iter()
            .filter_map(|(index, start, end)| {
                let token = self.added.list.get(index?)?;
                token.special.then_some((token.id, start..end))
            })
            .collect()
    }
}

/// Cuts out digits as the `Digits` pre-tokenizer does, with `char::is_numeric`: each digit
/// alone if `individual`, else each run of digits; the text between is a piece too.
fn digits(text: &str, individual: bool) -> Vec<(usize, usize)> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut in_digits = false;
    for (at, character) in text.char_indices() {
        crate::work::add(1);
        let digit = character.is_numeric();
        if at > start && (digit != in_digits || (digit && individual)) {
            pieces.push((start, at));
            start = at;
        }
        in_digits = digit;
    }
    if start < text.len() {
        pieces.push((start, text.len()));
    }
    pieces
}
