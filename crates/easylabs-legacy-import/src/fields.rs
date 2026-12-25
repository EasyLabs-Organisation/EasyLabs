//! Reading the fields of an old file one by one, so that every field that is not read is
//! found and reported.

use crate::{ImportReport, LegacyError, LegacyLimits, error::Place, redact::Redaction};
use serde_json::{Map, Value};
use std::{collections::BTreeSet, path::Path};

/// Reads the JSON file at `path` under the rules of the strict reader of `easylabs-ir`
/// (no key twice in one object, no number that is not finite, nothing after the document),
/// with at most [`LegacyLimits::max_file_bytes`] bytes. A link is refused
/// ([`LegacyError::Path`]): it is not followed. An error names the file by its name only,
/// and names no place of this machine, also where it quotes the file.
pub fn read_json(path: &Path, limits: &LegacyLimits) -> Result<Value, LegacyError> {
    let _redaction = Redaction::of_file(path);
    let bytes = read_file(path, limits.json_bytes())?;
    parse_json(&bytes)
}

/// Reads one JSON document from `bytes` under the rules of the strict reader of
/// `easylabs-ir`.
pub fn parse_json(bytes: &[u8]) -> Result<Value, LegacyError> {
    easylabs_ir::parse(bytes).map_err(|error| LegacyError::Json {
        detail: format!("{} ({})", error, error.code()).into(),
    })
}

/// Reads the file at `path`, which may hold at most `limit` bytes. An error names the file
/// by its name only.
pub(crate) fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, LegacyError> {
    let shown = || Place::file(path);
    // A link is not followed: what it points to is no file the caller named.
    if std::fs::symlink_metadata(path).is_ok_and(|found| crate::source::is_link(&found)) {
        return Err(LegacyError::Path {
            path: shown(),
            reason: "it is a link; a link is not followed".into(),
        });
    }
    easylabs_ir::read_bounded(path, limit).map_err(|error| match error {
        easylabs_ir::ReadError::TooLarge { .. } => LegacyError::TooLarge {
            path: shown(),
            limit,
        },
        other => LegacyError::Read {
            path: shown(),
            detail: other.to_string().into(),
        },
    })
}

/// The `schema` text of a JSON object, if it has one.
pub(crate) fn schema_of(value: &Value) -> Option<&str> {
    value.get("schema").and_then(Value::as_str)
}

/// Refuses `value` unless its `schema` is one of `expected`, and returns the one it is.
pub(crate) fn expect_schema<'a>(
    value: &'a Value,
    expected: &[&str],
) -> Result<&'a str, LegacyError> {
    match schema_of(value) {
        Some(found) if expected.contains(&found) => Ok(found),
        Some(found) => Err(LegacyError::UnknownFormat {
            found: format!(
                "it states {}, this function reads {}",
                crate::report::preview(&Value::from(found)),
                expected.join(", ")
            )
            .into(),
        }),
        None => Err(LegacyError::UnknownFormat {
            found: format!(
                "it has no text field \"schema\", this function reads {}",
                expected.join(", ")
            )
            .into(),
        }),
    }
}

/// One object of an old file, read field by field.
///
/// Every field that is read is marked; [`Object::finish`] lists every field that was not
/// read as lost, so that a reader that forgets a field still reports it.
pub(crate) struct Object<'a> {
    format: String,
    place: String,
    map: &'a Map<String, Value>,
    used: BTreeSet<&'a str>,
}

impl<'a> Object<'a> {
    /// The object `value` of a `format` file, found at `place` (empty for the whole file).
    pub(crate) fn new(format: &str, value: &'a Value, place: &str) -> Result<Self, LegacyError> {
        let map = value.as_object().ok_or_else(|| {
            let shown = if place.is_empty() { "the file" } else { place };
            LegacyError::malformed(format, shown, "expected an object with named fields")
        })?;
        Ok(Self {
            format: format.into(),
            place: place.to_owned(),
            map,
            used: BTreeSet::new(),
        })
    }

    /// The full name of the field `key` of this object, for messages and reports, unique
    /// within the file (see the module `path`).
    pub(crate) fn field(&self, key: &str) -> String {
        let position = self.map.keys().position(|name| name == key).unwrap_or(0);
        crate::path::key(&self.place, key, position)
    }

    /// A [`LegacyError::Malformed`] for the field `key`.
    pub(crate) fn malformed(&self, key: &str, detail: impl AsRef<str>) -> LegacyError {
        LegacyError::malformed(&self.format, &self.field(key), detail)
    }

    /// The value of `key`, if there is one; the field counts as read.
    pub(crate) fn get(&mut self, key: &str) -> Option<&'a Value> {
        let (name, value) = self.map.get_key_value(key)?;
        self.used.insert(name.as_str());
        Some(value)
    }

    /// The value of `key`, which has to be there.
    pub(crate) fn require(&mut self, key: &str) -> Result<&'a Value, LegacyError> {
        self.get(key)
            .ok_or_else(|| self.malformed(key, "the field is missing"))
    }

    /// The text of `key`.
    pub(crate) fn text(&mut self, key: &str) -> Result<&'a str, LegacyError> {
        let value = self.require(key)?;
        value
            .as_str()
            .ok_or_else(|| self.malformed(key, found("a text", value)))
    }

    /// The whole number of `key`, at least 0.
    pub(crate) fn whole(&mut self, key: &str) -> Result<u64, LegacyError> {
        let value = self.require(key)?;
        value
            .as_u64()
            .ok_or_else(|| self.malformed(key, found("a whole number of at least 0", value)))
    }

    /// The finite number of `key`.
    pub(crate) fn number(&mut self, key: &str) -> Result<f64, LegacyError> {
        let value = self.require(key)?;
        value
            .as_f64()
            .filter(|number| number.is_finite())
            .ok_or_else(|| self.malformed(key, found("a finite number", value)))
    }

    /// The switch of `key`.
    pub(crate) fn switch(&mut self, key: &str) -> Result<bool, LegacyError> {
        let value = self.require(key)?;
        value
            .as_bool()
            .ok_or_else(|| self.malformed(key, found("true or false", value)))
    }

    /// The list of `key`.
    pub(crate) fn list(&mut self, key: &str) -> Result<&'a [Value], LegacyError> {
        let value = self.require(key)?;
        value
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| self.malformed(key, found("a list", value)))
    }

    /// The object of `key`, to be read field by field.
    pub(crate) fn object(&mut self, key: &str) -> Result<Object<'a>, LegacyError> {
        let value = self.require(key)?;
        Object::new(&self.format, value, &self.field(key))
    }

    /// The SHA-256 checksum of `key`: 64 lower-case hex digits.
    pub(crate) fn sha256(&mut self, key: &str) -> Result<&'a str, LegacyError> {
        let text = self.text(key)?;
        if is_sha256(text) {
            Ok(text)
        } else {
            Err(self.malformed(key, "expected 64 lower-case hex digits"))
        }
    }

    /// Lists every field that was not read as lost, with `reason`.
    pub(crate) fn finish(self, report: &mut ImportReport, reason: &str) {
        for (position, (key, value)) in self.map.iter().enumerate() {
            if !self.used.contains(key.as_str()) {
                report.lose(crate::path::key(&self.place, key, position), value, reason);
            }
        }
    }

    /// Fails with the first field that was not read: for formats whose writer always wrote
    /// a fixed set of fields, any other field means the file is not what it claims to be.
    pub(crate) fn finish_strict(self) -> Result<(), LegacyError> {
        match self
            .map
            .keys()
            .find(|key| !self.used.contains(key.as_str()))
        {
            Some(key) => Err(LegacyError::malformed(
                &self.format,
                &self.field(key),
                "the earlier application never wrote this field",
            )),
            None => Ok(()),
        }
    }
}

/// Whether `text` is a SHA-256 checksum written as 64 lower-case hex digits.
pub(crate) fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// "expected …, found …" for a value of the wrong kind.
pub(crate) fn found(expected: &str, value: &Value) -> String {
    format!(
        "expected {expected}, found {}",
        crate::report::preview(value)
    )
}
