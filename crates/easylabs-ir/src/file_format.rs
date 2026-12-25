//! Reading and writing the typed files of a project folder.

use crate::{
    MigrateError, ReadError, fingerprint_json, graph_error::short_message, migrate,
    named::decode_named, read_toml, stated_version, strict,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{fmt, path::Path};

/// The kinds of file a project folder holds, apart from graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// `easylabs.toml`: what the project is called and how it is run.
    Project,
    /// `models.lock.toml`: where each model file came from and what it has to hash to.
    ModelsLock,
    /// The recipe of a training run.
    Recipe,
    /// The record of the environment a run was made in.
    RunManifest,
    /// The description of a dataset.
    Dataset,
}

impl fmt::Display for FileKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Project => "project file (easylabs.toml)",
            Self::ModelsLock => "models lock (models.lock.toml)",
            Self::Recipe => "recipe",
            Self::RunManifest => "run manifest",
            Self::Dataset => "dataset manifest",
        })
    }
}

/// Why a file of a project folder was refused. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    /// The file could not be read, or it is not JSON the strict reader accepts. The code is
    /// the code of the [`ReadError`].
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The file is of a schema version this build cannot bring up to date. The code is the
    /// code of the [`MigrateError`].
    #[error(transparent)]
    Migrate(#[from] MigrateError),
    /// The file is not TOML, for example because it was cut off while being written.
    #[error("the {file} is not valid TOML: {detail}")]
    Toml {
        /// The kind of file that was expected.
        file: FileKind,
        /// What the TOML reader found.
        detail: String,
    },
    /// The file can be read, but a field is missing, unknown or of the wrong kind.
    #[error("the file is not a {file}: {detail}")]
    NotThisFormat {
        /// The kind of file that was expected.
        file: FileKind,
        /// What was found and what was expected.
        detail: String,
    },
    /// The file has the right form, but a value in it is not allowed.
    #[error("the {file} is not valid: {field}: {reason}")]
    Invalid {
        /// The kind of file.
        file: FileKind,
        /// The field that holds the value, for example `splits[1].sha256`.
        field: String,
        /// What is wrong with the value.
        reason: String,
    },
    /// The value cannot be written, for example because a number in it is not finite.
    #[error("the {file} cannot be written: {detail}")]
    NotWritable {
        /// The kind of file.
        file: FileKind,
        /// What the writer found.
        detail: String,
    },
}

impl FormatError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Read(error) => error.code(),
            Self::Migrate(error) => error.code(),
            Self::Toml { .. } => "EL-IR-201",
            Self::NotThisFormat { .. } => "EL-IR-202",
            Self::Invalid { .. } => "EL-IR-203",
            Self::NotWritable { .. } => "EL-IR-204",
        }
    }
}

/// Brings `value` to the current schema version and decodes it as a `T`.
fn decode<T: DeserializeOwned + Serialize>(file: FileKind, value: Value) -> Result<T, FormatError> {
    let from = stated_version(&value)?;
    let current = migrate(value, from)?;
    decode_named(&current).map_err(|detail| FormatError::NotThisFormat {
        file,
        detail: short_message(&detail),
    })
}

fn not_writable(file: FileKind, error: impl fmt::Display) -> FormatError {
    FormatError::NotWritable {
        file,
        detail: error.to_string(),
    }
}

/// A file format that is stored as JSON.
///
/// Reading goes through the strict reader and the migration chain, and refuses a missing
/// field, an unknown field, a value of the wrong kind and a structure written as a list.
/// Reading checks the form only; each format has a `check` for its values.
pub trait JsonFile: Serialize + DeserializeOwned + Sized {
    /// The kind of file, for messages.
    const KIND: FileKind;

    /// Reads the format from the bytes of a JSON file.
    fn from_json(bytes: &[u8]) -> Result<Self, FormatError> {
        decode(Self::KIND, strict::parse(bytes)?)
    }

    /// Reads the format from the JSON file at `path`.
    fn load(path: &Path) -> Result<Self, FormatError> {
        decode(Self::KIND, strict::load(path)?)
    }

    /// The value as the bytes of a JSON file: indented, with a final line break.
    fn to_json(&self) -> Result<Vec<u8>, FormatError> {
        let value = serde_json::to_value(self).map_err(|error| not_writable(Self::KIND, error))?;
        let mut bytes =
            serde_json::to_vec_pretty(&value).map_err(|error| not_writable(Self::KIND, error))?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// The identity of the value: SHA-256 over its canonical JSON form, so that spacing and
    /// the order of keys in a file do not change it.
    fn fingerprint(&self) -> Result<String, FormatError> {
        serde_json::to_value(self)
            .map(|value| fingerprint_json(&value))
            .map_err(|error| not_writable(Self::KIND, error))
    }
}

/// A file format that is stored as TOML.
///
/// Reading follows the rules of [`JsonFile`]; a key written twice is refused by the TOML
/// reader itself.
pub trait TomlFile: Serialize + DeserializeOwned + Sized {
    /// The kind of file, for messages.
    const KIND: FileKind;

    /// Reads the format from the text of a TOML file.
    ///
    /// A byte order mark at the start is refused, as in a JSON file, and so is a number
    /// that is not finite (`nan`, `inf`): no field of a format holds one. A text nested
    /// more deeply than [`MAX_TOML_LEVELS`](crate::MAX_TOML_LEVELS) is refused as well.
    fn from_toml(text: &str) -> Result<Self, FormatError> {
        let refused = |detail: String| FormatError::Toml {
            file: Self::KIND,
            detail,
        };
        if text.starts_with('\u{feff}') {
            return Err(refused("the text begins with a byte order mark".to_owned()));
        }
        let table: toml::Table = read_toml(text).map_err(refused)?;
        let table = toml::Value::Table(table);
        if let Some(field) = non_finite(&table) {
            return Err(refused(format!(
                "the field {} holds a number that is not finite",
                short_message(&field)
            )));
        }
        let value = serde_json::to_value(&table)
            .map_err(|error| refused(short_message(&error.to_string())))?;
        decode(Self::KIND, value)
    }

    /// Reads the format from the TOML file at `path`, which may hold at most `max_bytes`
    /// bytes.
    fn load(path: &Path, max_bytes: u64) -> Result<Self, FormatError> {
        let bytes = strict::read_bounded(path, max_bytes)?;
        let text = std::str::from_utf8(&bytes).map_err(|error| FormatError::Toml {
            file: Self::KIND,
            detail: format!("the file is not UTF-8 text: {error}"),
        })?;
        Self::from_toml(text)
    }

    /// The value as the text of a TOML file.
    fn to_toml(&self) -> Result<String, FormatError> {
        toml::to_string(self).map_err(|error| not_writable(Self::KIND, error))
    }
}

/// The first field below `value` that holds a number that is not finite, as `table.key` or
/// `list[2]`. Its name is only put together once it is found: made anew for each key, a long
/// name above many keys would cost time by the square of the file.
fn non_finite(value: &toml::Value) -> Option<String> {
    let mut steps = Vec::new();
    if !find_non_finite(value, &mut steps) {
        return None;
    }
    // The steps were noted on the way back, from the field to the table it stands in.
    let mut field = String::new();
    for step in steps.iter().rev() {
        match step {
            FieldStep::Item(index) => field.push_str(&format!("[{index}]")),
            FieldStep::Key(key) => {
                if !field.is_empty() {
                    field.push('.');
                }
                field.push_str(key);
            }
        }
    }
    Some(field)
}

/// One step from a value to a value in it.
enum FieldStep<'a> {
    /// The value of a key.
    Key(&'a str),
    /// An item of a list.
    Item(usize),
}

/// Whether `value` holds a number that is not finite; if so, `steps` gets the steps to the
/// first one, the last step first.
fn find_non_finite<'a>(value: &'a toml::Value, steps: &mut Vec<FieldStep<'a>>) -> bool {
    let step = match value {
        toml::Value::Float(number) => return !number.is_finite(),
        toml::Value::Array(items) => items
            .iter()
            .position(|item| find_non_finite(item, steps))
            .map(FieldStep::Item),
        toml::Value::Table(table) => table
            .iter()
            .find(|(_, item)| find_non_finite(item, steps))
            .map(|(key, _)| FieldStep::Key(key)),
        _ => None,
    };
    let found = step.is_some();
    steps.extend(step);
    found
}

#[cfg(test)]
mod tests {
    use super::non_finite;

    #[test]
    fn a_number_that_is_not_finite_is_named_by_its_place() {
        for (text, field) in [
            ("a = 1.5\nb = nan", Some("b")),
            ("a = [1.0, [2.0, inf]]", Some("a[1][1]")),
            ("[a.b]\nc = [{d = 1}, {e = -inf}]", Some("a.b.c[1].e")),
            ("[a.b]\nc = [{d = 1}, {e = 2.0}]", None),
        ] {
            let table: toml::Table = toml::from_str(text).unwrap();
            let found = non_finite(&toml::Value::Table(table));
            assert_eq!(found.as_deref(), field, "{text}");
        }
    }
}
