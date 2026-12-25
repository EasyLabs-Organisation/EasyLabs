//! A JSON reader that refuses what a careless reader silently accepts.

use crate::graph_error::{preview, short_message};
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Number, Value};
use std::{fmt, fs::File, io::Read, path::Path};

/// The largest JSON input [`parse`] and [`load`] accept, in bytes, and the default of
/// [`JsonLimits`].
pub const MAX_JSON_BYTES: usize = 1_000_000;

/// How large a JSON input [`parse_limited`] and [`load_limited`] accept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonLimits {
    /// The largest input in bytes.
    pub max_bytes: usize,
}

impl Default for JsonLimits {
    /// [`MAX_JSON_BYTES`], the limit [`parse`] and [`load`] keep.
    fn default() -> Self {
        Self {
            max_bytes: MAX_JSON_BYTES,
        }
    }
}

/// Why an input was refused. Each kind has a stable code for messages and documentation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    /// The input is larger than the reader accepts.
    #[error("the input is larger than {limit} bytes")]
    TooLarge { limit: usize },
    /// One object holds the same key twice. The key is shortened to
    /// [`PREVIEW_CHARACTERS`](crate::PREVIEW_CHARACTERS) characters, with hidden characters
    /// made visible.
    #[error("the key \"{key}\" appears twice in one object")]
    DuplicateKey { key: String },
    /// The input is not one valid JSON document.
    #[error("the input is not valid JSON: {detail}")]
    Syntax { detail: String },
    /// The file could not be opened or read.
    #[error("the file could not be read: {detail}")]
    File { detail: String },
}

impl ReadError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TooLarge { .. } => "EL-IR-001",
            Self::DuplicateKey { .. } => "EL-IR-002",
            Self::Syntax { .. } => "EL-IR-003",
            Self::File { .. } => "EL-IR-004",
        }
    }
}

/// Marks the message of a duplicate key on its way through the JSON library, which can only
/// carry text. A control character cannot be part of a message the library writes itself.
const DUPLICATE_MARK: &str = "\u{1}duplicate-key\u{1}";
/// What the JSON library appends to every message.
const POSITION_SUFFIX: &str = " at line ";

/// A whole JSON tree, read without accepting a key twice in one object.
struct Strict(Value);

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Strict;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("JSON without a repeated key")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Strict, E> {
        Ok(Strict(Value::Null))
    }
    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Strict, E> {
        Number::from_f64(value)
            .map(|number| Strict(Value::Number(number)))
            .ok_or_else(|| E::custom("a number is not finite"))
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Strict, A::Error> {
        let mut items = Vec::new();
        while let Some(Strict(item)) = access.next_element()? {
            items.push(item);
        }
        Ok(Strict(Value::Array(items)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Strict, A::Error> {
        let mut entries = Map::new();
        while let Some(key) = access.next_key::<String>()? {
            if entries.contains_key(&key) {
                return Err(de::Error::custom(format!("{DUPLICATE_MARK}{key}")));
            }
            let Strict(value) = access.next_value()?;
            entries.insert(key, value);
        }
        Ok(Strict(Value::Object(entries)))
    }
}

/// Turns the JSON library's message into this crate's error.
fn read_error(error: &serde_json::Error) -> ReadError {
    let message = error.to_string();
    match message.strip_prefix(DUPLICATE_MARK) {
        Some(rest) => {
            let key = rest.rfind(POSITION_SUFFIX).map_or(rest, |end| &rest[..end]);
            ReadError::DuplicateKey { key: preview(key) }
        }
        None => ReadError::Syntax {
            detail: short_message(&message),
        },
    }
}

/// Reads one JSON document from `bytes`, of at most [`MAX_JSON_BYTES`] bytes.
///
/// The rules of [`parse_limited`] with [`JsonLimits::default`].
pub fn parse(bytes: &[u8]) -> Result<Value, ReadError> {
    parse_limited(bytes, &JsonLimits::default())
}

/// Reads one JSON document from `bytes`, of at most `limits.max_bytes` bytes.
///
/// Refused are: input over the limit, before it is read; a key that appears twice in one
/// object; a number that is not finite; and anything after the first document.
pub fn parse_limited(bytes: &[u8], limits: &JsonLimits) -> Result<Value, ReadError> {
    if bytes.len() > limits.max_bytes {
        return Err(ReadError::TooLarge {
            limit: limits.max_bytes,
        });
    }
    serde_json::from_slice::<Strict>(bytes)
        .map(|strict| strict.0)
        .map_err(|error| read_error(&error))
}

/// Reads the file at `path`, which may hold at most `max_bytes` bytes.
///
/// At most one byte more than the limit is read, so a huge file costs no memory. The path
/// is taken as it is: links in it are followed, also to a file outside the folder it seems
/// to name. A file that has to be inside a project folder is read with
/// [`read_in_project`](crate::read_in_project), which refuses links.
pub fn read_bounded(path: &Path, max_bytes: u64) -> Result<Vec<u8>, ReadError> {
    let file_error = |error: std::io::Error| ReadError::File {
        detail: error.to_string(),
    };
    let file = File::open(path).map_err(file_error)?;
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(file_error)?;
    if u64::try_from(bytes.len()).is_ok_and(|found| found <= max_bytes) {
        Ok(bytes)
    } else {
        Err(ReadError::TooLarge {
            limit: usize::try_from(max_bytes).unwrap_or(usize::MAX),
        })
    }
}

/// Reads one JSON document from the file at `path`, under the rules of [`parse`].
///
/// At most one byte more than the limit is read, so a huge file costs no memory. Links in
/// the path are followed, as with [`read_bounded`].
pub fn load(path: &Path) -> Result<Value, ReadError> {
    load_limited(path, &JsonLimits::default())
}

/// Reads one JSON document from the file at `path`, under the rules of [`parse_limited`].
///
/// At most one byte more than the limit is read, so a huge file costs no memory. Links in
/// the path are followed, as with [`read_bounded`].
pub fn load_limited(path: &Path, limits: &JsonLimits) -> Result<Value, ReadError> {
    let max_bytes = u64::try_from(limits.max_bytes).unwrap_or(u64::MAX);
    parse_limited(&read_bounded(path, max_bytes)?, limits)
}
