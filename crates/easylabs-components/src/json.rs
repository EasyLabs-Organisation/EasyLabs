//! Strict typed reading of the JSON files of this crate: catalogs and receipts.
//!
//! The typed structures refuse unknown fields and a field written twice. On top, a file has
//! to state its schema version, and a structure written as a list (`["a", 1]` for
//! `{"path": "a", "bytes": 1}`) is refused, which derived decoding would accept.

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

/// Why a JSON file was not read.
#[derive(Debug)]
pub(crate) enum Fault {
    /// The bytes are not one JSON document.
    Syntax(String),
    /// The file states another schema version than the one expected.
    Version(u64),
    /// The document does not have the form of the type.
    Format(String),
}

/// Reads `bytes` as a `T` whose `schema_version` field has to be `expected`.
///
/// The size has to be checked by the caller, before the bytes are read into memory.
pub(crate) fn decode<T: DeserializeOwned + Serialize>(
    bytes: &[u8],
    expected: u32,
) -> Result<T, Fault> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| Fault::Syntax(error.to_string()))?;
    match value.get("schema_version").and_then(Value::as_u64) {
        Some(found) if found != u64::from(expected) => return Err(Fault::Version(found)),
        _ => {}
    }
    // Decoding from the bytes, not from `value`, so that a field written twice is refused:
    // the tree in `value` has kept only one of them.
    let typed: T =
        serde_json::from_slice(bytes).map_err(|error| Fault::Format(error.to_string()))?;
    let rewritten =
        serde_json::to_value(&typed).map_err(|error| Fault::Format(error.to_string()))?;
    match positional_place(&value, &rewritten, "") {
        Some(place) if place.is_empty() => Err(Fault::Format(
            "the file is a list, expected named fields".to_owned(),
        )),
        Some(place) => Err(Fault::Format(format!(
            "{place} is a list, expected named fields"
        ))),
        None => Ok(typed),
    }
}

/// The first place where `original` holds a list and the typed value, written back as
/// `rewritten`, holds named fields.
fn positional_place(original: &Value, rewritten: &Value, place: &str) -> Option<String> {
    match (original, rewritten) {
        (Value::Array(_), Value::Object(_)) => Some(place.to_owned()),
        (Value::Object(original), Value::Object(rewritten)) => {
            rewritten.iter().find_map(|(key, rewritten)| {
                let inner = if place.is_empty() {
                    key.clone()
                } else {
                    format!("{place}.{key}")
                };
                positional_place(original.get(key)?, rewritten, &inner)
            })
        }
        (Value::Array(original), Value::Array(rewritten)) => original
            .iter()
            .zip(rewritten)
            .enumerate()
            .find_map(|(index, (original, rewritten))| {
                positional_place(original, rewritten, &format!("{place}[{index}]"))
            }),
        _ => None,
    }
}

/// The bytes of `value` as a compact JSON file, without spaces or a final line break.
///
/// Compact, because what is written has to be readable again under the size limit it was
/// read with: the compact form of a value is never longer than any other form of it.
pub(crate) fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    serde_json::to_vec(value).map_err(|error| error.to_string())
}
