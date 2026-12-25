//! Reading a `tokenizer.json` into its raw parts, under the bounds of the caller.
//!
//! The large parts (the vocabulary, the merges, the added tokens) are read by visitors that
//! count and check each entry as it comes; the small parts (normalizer, pre-tokenizer, ...)
//! are read as bounded JSON values and checked in `components`.

use super::{
    added::HfAddedToken,
    json::{Bounded, Budget, KnownKey, first_time, read_document},
    merges::Merges,
};
use crate::TokenizerError;
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

/// The keys of a `tokenizer.json`.
const TOP_KEYS: &[&str] = &[
    "version",
    "truncation",
    "padding",
    "added_tokens",
    "normalizer",
    "pre_tokenizer",
    "post_processor",
    "decoder",
    "model",
];
/// The keys of a BPE model.
const MODEL_KEYS: &[&str] = &[
    "type",
    "dropout",
    "unk_token",
    "continuing_subword_prefix",
    "end_of_word_suffix",
    "fuse_unk",
    "byte_fallback",
    "ignore_merges",
    "vocab",
    "merges",
];
/// The keys of an added token.
pub(crate) const ADDED_KEYS: &[&str] = &[
    "id",
    "content",
    "single_word",
    "lstrip",
    "rstrip",
    "normalized",
    "special",
];

/// A `tokenizer.json` as read, before its parts are checked against each other.
pub(crate) struct RawTokenizer {
    /// The small parts by key: `version`, `truncation`, `padding`, `normalizer`,
    /// `pre_tokenizer`, `post_processor`, `decoder`.
    pub(crate) settings: Map<String, Value>,
    /// The added tokens with the ids the file states, in the order of the file.
    pub(crate) added: Vec<HfAddedToken>,
    /// The model.
    pub(crate) model: RawModel,
}

/// The model as read.
pub(crate) struct RawModel {
    /// The small fields by key, such as `type` and `dropout`.
    pub(crate) settings: Map<String, Value>,
    /// The tokens and their ids, in the order of the file.
    pub(crate) vocab: Vec<(Box<str>, u32)>,
    /// The two halves of each merge, in the order of the file.
    pub(crate) merges: Vec<(Box<str>, Box<str>)>,
}

/// Reads a `tokenizer.json`.
pub(crate) fn read_tokenizer(
    bytes: &[u8],
    budget: &Budget<'_>,
) -> Result<RawTokenizer, TokenizerError> {
    read_document(bytes, budget, Top(budget))
}

/// The error for a field that is missing.
fn missing<E: de::Error>(budget: &Budget<'_>, what: &str) -> E {
    budget.fail(TokenizerError::HfNotThisFormat {
        detail: format!("{what} is missing"),
    })
}

struct Top<'b, 'l>(&'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for Top<'_, '_> {
    type Value = RawTokenizer;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<RawTokenizer, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Top<'_, '_> {
    type Value = RawTokenizer;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object with the parts of a tokenizer")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<RawTokenizer, A::Error> {
        let budget = self.0;
        let mut seen = [false; TOP_KEYS.len()];
        let mut settings = Map::new();
        let mut added = None;
        let mut model = None;
        while let Some(index) = map.next_key_seed(KnownKey {
            budget,
            known: TOP_KEYS,
            part: "tokenizer.json",
        })? {
            first_time(budget, &mut seen, index, TOP_KEYS)?;
            match TOP_KEYS.get(index).copied() {
                Some("added_tokens") => added = Some(map.next_value_seed(AddedList(budget))?),
                Some("model") => model = Some(map.next_value_seed(Model(budget))?),
                Some(key) => {
                    let value = map.next_value_seed(Bounded(budget))?;
                    settings.insert(key.to_owned(), value);
                }
                None => {}
            }
        }
        Ok(RawTokenizer {
            settings,
            added: added.unwrap_or_default(),
            model: model.ok_or_else(|| missing(budget, "the key \"model\""))?,
        })
    }
}

struct Model<'b, 'l>(&'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for Model<'_, '_> {
    type Value = RawModel;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<RawModel, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Model<'_, '_> {
    type Value = RawModel;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object describing the model")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<RawModel, A::Error> {
        let budget = self.0;
        let mut seen = [false; MODEL_KEYS.len()];
        let mut settings = Map::new();
        let (mut vocab, mut merges) = (None, None);
        while let Some(index) = map.next_key_seed(KnownKey {
            budget,
            known: MODEL_KEYS,
            part: "model",
        })? {
            first_time(budget, &mut seen, index, MODEL_KEYS)?;
            match MODEL_KEYS.get(index).copied() {
                Some("vocab") => vocab = Some(map.next_value_seed(Vocab(budget))?),
                Some("merges") => merges = Some(map.next_value_seed(Merges(budget))?),
                Some(key) => {
                    let value = map.next_value_seed(Bounded(budget))?;
                    settings.insert(key.to_owned(), value);
                }
                None => {}
            }
        }
        Ok(RawModel {
            settings,
            vocab: vocab.ok_or_else(|| missing(budget, "the vocabulary of the model"))?,
            merges: merges.ok_or_else(|| missing(budget, "the merges of the model"))?,
        })
    }
}

/// A token text, checked and counted before it is copied.
pub(crate) struct TokenText<'b, 'l>(pub(crate) &'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for TokenText<'_, '_> {
    type Value = Box<str>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Box<str>, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for TokenText<'_, '_> {
    type Value = Box<str>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the text of a token")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Box<str>, E> {
        self.0.count_token(text)?;
        Ok(text.into())
    }
}

struct Vocab<'b, 'l>(&'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for Vocab<'_, '_> {
    type Value = Vec<(Box<str>, u32)>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Vocab<'_, '_> {
    type Value = Vec<(Box<str>, u32)>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a map from token to id")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let budget = self.0;
        let mut vocab = Vec::new();
        while let Some(token) = map.next_key_seed(TokenText(budget))? {
            let limit = budget.limits.max_vocab_size;
            budget.count_entry("model.vocab", vocab.len() + 1, limit)?;
            let id: u32 = map.next_value()?;
            vocab.push((token, id));
        }
        Ok(vocab)
    }
}

struct AddedList<'b, 'l>(&'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for AddedList<'_, '_> {
    type Value = Vec<HfAddedToken>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for AddedList<'_, '_> {
    type Value = Vec<HfAddedToken>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a list of added tokens")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let budget = self.0;
        let mut tokens = Vec::new();
        while let Some(token) = seq.next_element_seed(Added {
            budget,
            part: "added_tokens",
            with_id: true,
        })? {
            budget.count_entry(
                "added_tokens",
                tokens.len() + 1,
                budget.limits.max_vocab_size,
            )?;
            tokens.push(token);
        }
        Ok(tokens)
    }
}

/// One added token: an object with the keys in [`ADDED_KEYS`]; `id` only if `with_id`.
pub(crate) struct Added<'b, 'l> {
    /// The budget.
    pub(crate) budget: &'b Budget<'l>,
    /// The part, for errors.
    pub(crate) part: &'static str,
    /// Whether the object holds its id.
    pub(crate) with_id: bool,
}

impl<'de> DeserializeSeed<'de> for Added<'_, '_> {
    type Value = HfAddedToken;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<HfAddedToken, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Added<'_, '_> {
    type Value = HfAddedToken;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an added token")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<HfAddedToken, A::Error> {
        let budget = self.budget;
        let mut seen = [false; ADDED_KEYS.len()];
        let mut id = None;
        let mut content: Option<Box<str>> = None;
        let mut flags = [false; 5];
        while let Some(index) = map.next_key_seed(KnownKey {
            budget,
            known: ADDED_KEYS,
            part: self.part,
        })? {
            first_time(budget, &mut seen, index, ADDED_KEYS)?;
            match index {
                0 if self.with_id => id = Some(map.next_value::<u32>()?),
                0 => {
                    return Err(budget.fail(TokenizerError::HfUnsupported {
                        part: self.part.to_owned(),
                        found: "the key \"id\"".to_owned(),
                    }));
                }
                1 => content = Some(map.next_value_seed(TokenText(budget))?),
                flag => {
                    if let Some(slot) = flags.get_mut(flag - 2) {
                        *slot = map.next_value()?;
                    }
                }
            }
        }
        let wanted = if self.with_id { 0 } else { 1 };
        if let Some(absent) = (wanted..ADDED_KEYS.len()).find(|&key| !seen[key]) {
            let name = ADDED_KEYS.get(absent).copied().unwrap_or_default();
            return Err(missing(
                budget,
                &format!("the key \"{name}\" of an added token"),
            ));
        }
        let content = String::from(content.unwrap_or_default());
        if content.is_empty() {
            return Err(budget.fail(TokenizerError::HfNotThisFormat {
                detail: "an added token is empty".to_owned(),
            }));
        }
        let [single_word, lstrip, rstrip, normalized, special] = flags;
        Ok(HfAddedToken {
            id: id.unwrap_or(0),
            content,
            single_word,
            lstrip,
            rstrip,
            normalized,
            special,
        })
    }
}
