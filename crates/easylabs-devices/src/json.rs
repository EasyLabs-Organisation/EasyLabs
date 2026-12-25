//! Reading and writing the JSON forms of this crate.
//!
//! Reading is strict: a document larger than [`MAX_JSON_BYTES`] is refused before it is
//! parsed, unknown and repeated fields are refused by the types, and every object has to
//! be written with its field names. The JSON reader would also take an object written as
//! the list of its values (`[true, 2, 1]`); such a document is refused.

use crate::DevicesError;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

/// The largest document read, in bytes. Inventories and rules are a few kilobytes.
pub(crate) const MAX_JSON_BYTES: usize = 1 << 20;

/// Only the schema version, read before the whole document so that a document of another
/// version gets its own error and not a confusing field error.
#[derive(Deserialize)]
struct Head {
    schema_version: Option<u64>,
}

/// Reads a `what` of a schema version in `supported` from `text`.
pub(crate) fn read<T: DeserializeOwned + Serialize>(
    text: &str,
    what: &'static str,
    supported: std::ops::RangeInclusive<u32>,
) -> Result<T, DevicesError> {
    let refused = |detail: String| DevicesError::Json { what, detail };
    if text.len() > MAX_JSON_BYTES {
        return Err(refused(format!(
            "the text has {} bytes; at most {MAX_JSON_BYTES} are read",
            text.len()
        )));
    }
    let head: Head = serde_json::from_str(text).map_err(|error| refused(error.to_string()))?;
    if let Some(found) = head.schema_version
        && !u32::try_from(found).is_ok_and(|found| supported.contains(&found))
    {
        return Err(DevicesError::UnsupportedSchemaVersion {
            what,
            found,
            supported: *supported.end(),
        });
    }
    let value: T = serde_json::from_str(text).map_err(|error| refused(error.to_string()))?;
    // What was read, written back, shows where the text used a list for an object.
    let given: Value = serde_json::from_str(text).map_err(|error| refused(error.to_string()))?;
    let written = serde_json::to_value(&value).map_err(|error| refused(error.to_string()))?;
    if let Some(path) = list_for_object(&given, &written, String::new()) {
        return Err(refused(format!(
            "{path} is a list where an object with named fields belongs"
        )));
    }
    Ok(value)
}

/// The path of the first place where `given` holds a list and `written`, the same value
/// written by this crate, holds something else. Fields that `given` leaves out (and that
/// were filled with their default) are not looked at.
fn list_for_object(given: &Value, written: &Value, path: String) -> Option<String> {
    match (given, written) {
        (Value::Array(given), Value::Array(written)) => given
            .iter()
            .zip(written)
            .enumerate()
            .find_map(|(index, (given, written))| {
                list_for_object(given, written, format!("{path}[{index}]"))
            }),
        (Value::Array(_), _) => Some(if path.is_empty() {
            "the document".to_owned()
        } else {
            path
        }),
        (Value::Object(given), Value::Object(written)) => given.iter().find_map(|(key, given)| {
            let written = written.get(key)?;
            let path = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            list_for_object(given, written, path)
        }),
        _ => None,
    }
}

/// Writes `value` as indented JSON.
pub(crate) fn write<T: Serialize>(value: &T) -> Result<String, DevicesError> {
    serde_json::to_string_pretty(value).map_err(|error| DevicesError::NotWritable {
        detail: error.to_string(),
    })
}
