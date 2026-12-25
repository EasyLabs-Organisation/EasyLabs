//! Reading JSON under the bounds of the caller.
//!
//! The files are read with `serde_json` visitors that count as they go: entries, bytes of
//! tokens, values of the descriptions. A bound is checked before the memory for what was
//! read is taken, so a hostile file stops with an error, not with an allocation the size of
//! its claims. A visitor can only return the text errors of `serde`; the typed error is kept
//! in the [`Budget`] and taken out when reading stops.

use super::limits::HfLimits;
use crate::TokenizerError;
use easylabs_ir::{ReadError, preview, printable, short_message};
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::{
    cell::{Cell, RefCell},
    fmt,
};

/// The most characters of a token or key that an error message repeats.
const SHOWN_CHARS: usize = 60;

/// A text for an error message, cut after [`SHOWN_CHARS`] characters, with characters that
/// steer a terminal or turn the direction of writing made visible.
pub(crate) fn shown(text: &str) -> String {
    match text.char_indices().nth(SHOWN_CHARS) {
        Some((at, _)) => format!("{}...", printable(&text[..at])),
        None => printable(text),
    }
}

/// What has been counted while one file is read, and the first error.
pub(crate) struct Budget<'l> {
    /// The bounds of the caller.
    pub(crate) limits: &'l HfLimits,
    /// The JSON values of descriptions read so far.
    components: Cell<usize>,
    /// The bytes of token texts read so far.
    vocabulary_bytes: Cell<usize>,
    /// The first error found.
    error: RefCell<Option<TokenizerError>>,
}

impl<'l> Budget<'l> {
    /// A budget with nothing counted yet.
    pub(crate) fn new(limits: &'l HfLimits) -> Self {
        Self {
            limits,
            components: Cell::new(0),
            vocabulary_bytes: Cell::new(0),
            error: RefCell::new(None),
        }
    }

    /// Keeps `error` (unless an earlier one is kept) and gives the text error that stops
    /// the JSON reader.
    pub(crate) fn fail<E: de::Error>(&self, error: TokenizerError) -> E {
        let message = error.to_string();
        self.error.borrow_mut().get_or_insert(error);
        E::custom(message)
    }

    /// Counts one more value of a description.
    fn count_component<E: de::Error>(&self) -> Result<(), E> {
        let count = self.components.get().saturating_add(1);
        self.components.set(count);
        if count > self.limits.max_components {
            return Err(self.fail(TokenizerError::HfTooManyEntries {
                part: "components".to_owned(),
                count,
                limit: self.limits.max_components,
            }));
        }
        Ok(())
    }

    /// Checks one token text against the bound on one token and counts it against the
    /// bound on all tokens.
    pub(crate) fn count_token<E: de::Error>(&self, token: &str) -> Result<(), E> {
        if token.len() > self.limits.max_token_bytes {
            return Err(self.fail(TokenizerError::HfTokenTooLong {
                bytes: token.len(),
                limit: self.limits.max_token_bytes,
            }));
        }
        let total = self.vocabulary_bytes.get().saturating_add(token.len());
        self.vocabulary_bytes.set(total);
        if total > self.limits.max_vocabulary_bytes {
            return Err(self.fail(TokenizerError::VocabularyBytesTooLarge {
                bytes: total,
                limit: self.limits.max_vocabulary_bytes,
            }));
        }
        Ok(())
    }

    /// Checks one more entry of the list or map `part`, of which `count` are read.
    pub(crate) fn count_entry<E: de::Error>(
        &self,
        part: &str,
        count: usize,
        limit: usize,
    ) -> Result<(), E> {
        if count > limit {
            return Err(self.fail(TokenizerError::HfTooManyEntries {
                part: part.to_owned(),
                count,
                limit,
            }));
        }
        Ok(())
    }

    /// The error that stopped the reader: the kept one, or one made from the text of
    /// `serde_json`.
    pub(crate) fn finish(&self, error: &serde_json::Error) -> TokenizerError {
        if let Some(kept) = self.error.borrow_mut().take() {
            return kept;
        }
        match error.classify() {
            serde_json::error::Category::Data => TokenizerError::HfNotThisFormat {
                detail: short_message(&error.to_string()),
            },
            _ => TokenizerError::Read(ReadError::Syntax {
                detail: short_message(&error.to_string()),
            }),
        }
    }
}

/// Reads one JSON document from `bytes` with `seed`, and checks that nothing follows it.
pub(crate) fn read_document<'de, S: DeserializeSeed<'de>>(
    bytes: &'de [u8],
    budget: &Budget<'_>,
    seed: S,
) -> Result<S::Value, TokenizerError> {
    if u64::try_from(bytes.len()).map_or(true, |size| size > budget.limits.max_file_bytes) {
        return Err(TokenizerError::Read(ReadError::TooLarge {
            limit: usize::try_from(budget.limits.max_file_bytes).unwrap_or(usize::MAX),
        }));
    }
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    seed.deserialize(&mut reader)
        .and_then(|value| reader.end().map(|()| value))
        .map_err(|error| budget.finish(&error))
}

/// Reads a key and gives its place in `known`; a key not in `known` is refused as a part
/// that is not supported.
pub(crate) struct KnownKey<'b, 'l> {
    /// The budget for the error.
    pub(crate) budget: &'b Budget<'l>,
    /// The keys that may stand here.
    pub(crate) known: &'static [&'static str],
    /// The part the keys belong to, for the error.
    pub(crate) part: &'static str,
}

impl<'de> DeserializeSeed<'de> for KnownKey<'_, '_> {
    type Value = usize;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<usize, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for KnownKey<'_, '_> {
    type Value = usize;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "a key of {}", self.part)
    }

    fn visit_str<E: de::Error>(self, key: &str) -> Result<usize, E> {
        self.known
            .iter()
            .position(|known| *known == key)
            .ok_or_else(|| {
                self.budget.fail(TokenizerError::HfUnsupported {
                    part: self.part.to_owned(),
                    found: format!("the key \"{}\"", shown(key)),
                })
            })
    }
}

/// Marks a key as seen, and refuses it if it was seen before.
pub(crate) fn first_time<E: de::Error>(
    budget: &Budget<'_>,
    seen: &mut [bool],
    index: usize,
    known: &[&str],
) -> Result<(), E> {
    match seen.get_mut(index) {
        Some(true) => Err(budget.fail(TokenizerError::Read(ReadError::DuplicateKey {
            key: known.get(index).copied().unwrap_or_default().to_owned(),
        }))),
        Some(flag) => {
            *flag = true;
            Ok(())
        }
        None => Ok(()),
    }
}

/// Reads any JSON value as a [`Value`], counting each value against `max_components` and
/// each string against `max_pattern_bytes`, and refusing a key given twice in one object.
#[derive(Clone, Copy)]
pub(crate) struct Bounded<'b, 'l>(pub(crate) &'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for Bounded<'_, '_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl Bounded<'_, '_> {
    /// Checks a string before it is copied.
    fn string<E: de::Error>(&self, text: &str) -> Result<String, E> {
        let limit = self.0.limits.max_pattern_bytes;
        if text.len() > limit {
            return Err(self.0.fail(TokenizerError::HfPatternTooLong {
                bytes: text.len(),
                limit,
            }));
        }
        Ok(text.to_owned())
    }
}

impl<'de> Visitor<'de> for Bounded<'_, '_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
        self.0.count_component()?;
        Ok(Value::Bool(value))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
        self.0.count_component()?;
        Ok(Value::Number(value.into()))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
        self.0.count_component()?;
        Ok(Value::Number(value.into()))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
        self.0.count_component()?;
        Ok(Number::from_f64(value).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        self.0.count_component()?;
        Ok(Value::String(self.string(value)?))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        self.0.count_component()?;
        Ok(Value::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        self.visit_unit()
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        self.0.count_component()?;
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(self)? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        self.0.count_component()?;
        let mut object = Map::new();
        while let Some(key) = map.next_key_seed(BoundedKey(self))? {
            if object.contains_key(&key) {
                let key = preview(&key);
                return Err(self
                    .0
                    .fail(TokenizerError::Read(ReadError::DuplicateKey { key })));
            }
            let value = map.next_value_seed(self)?;
            object.insert(key, value);
        }
        Ok(Value::Object(object))
    }
}

/// A key of an object read by [`Bounded`]: checked against `max_pattern_bytes` before it is
/// copied.
pub(crate) struct BoundedKey<'b, 'l>(pub(crate) Bounded<'b, 'l>);

impl<'de> DeserializeSeed<'de> for BoundedKey<'_, '_> {
    type Value = String;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<String, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for BoundedKey<'_, '_> {
    type Value = String;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a key")
    }

    fn visit_str<E: de::Error>(self, key: &str) -> Result<String, E> {
        self.0.string(key)
    }
}
