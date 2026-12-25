//! The file format of a tokenizer.

use crate::TokenizerError;
use easylabs_ir::{
    MAX_JSON_BYTES, ReadError, SCHEMA_VERSION, fingerprint_json, migrate, parse, preview,
    read_bounded, short_message, stated_version,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::Path;

/// What kind of tokenizer a file describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenizerKind {
    /// One token per byte, plus the special tokens.
    Byte,
    /// Byte-level byte-pair encoding: the bytes, the special tokens and the merges.
    Bpe,
}

/// The content of a tokenizer file, as plain data.
///
/// ```json
/// {"schema_version":1,"kind":"bpe","special_tokens":["<eos>"],"merges":[[97,98],[257,99]]}
/// ```
///
/// Token ids are laid out as `0..256` for the bytes, then one id per special token, then
/// one id per merge in the order listed: with one special token, merge 0 makes token 257
/// and merge 1 token 258. A merge is a pair of ids of tokens that exist before it.
///
/// Reading checks the form only (see [`TokenizerFile::from_json`]); whether the values make
/// a tokenizer is checked when a tokenizer is built from it, for example with
/// [`crate::AnyTokenizer::from_file`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenizerFile {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// What kind of tokenizer this is.
    pub kind: TokenizerKind,
    /// The names of the special tokens, in id order.
    pub special_tokens: Vec<String>,
    /// The merges in order: the two token ids each merge joins. Empty for a byte tokenizer.
    pub merges: Vec<[u32; 2]>,
}

impl TokenizerFile {
    /// A file for the current schema version.
    pub fn new(kind: TokenizerKind, special_tokens: Vec<String>, merges: Vec<[u32; 2]>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            kind,
            special_tokens,
            merges,
        }
    }

    /// Reads the bytes of a file: through the strict reader of `easylabs-ir` (a key twice, a
    /// document that is cut off or followed by anything else, and input over its size
    /// bound are refused), then the migration chain, then the typed form. A field that is
    /// missing, unknown or of the wrong kind is refused, as is a file that is not a JSON
    /// object.
    pub fn from_json(bytes: &[u8]) -> Result<Self, TokenizerError> {
        Self::from_value(parse(bytes)?)
    }

    /// Reads the bytes of a file of at most `max_bytes` bytes, under the rules of
    /// [`TokenizerFile::from_json`] but without the size bound of the reader of
    /// `easylabs-ir`: more bytes than `max_bytes` are refused with
    /// [`TokenizerError::FileTooLarge`], whatever else they hold.
    ///
    /// A file of up to [`MAX_JSON_BYTES`] bytes is read exactly as by
    /// [`TokenizerFile::from_json`]. A larger one is read straight into the typed form,
    /// without a JSON tree, with the same checks and the same error codes. Only a file of an
    /// older schema version, which has to be migrated as a tree, keeps the bound of
    /// [`MAX_JSON_BYTES`].
    pub fn from_json_within(bytes: &[u8], max_bytes: u64) -> Result<Self, TokenizerError> {
        if u64::try_from(bytes.len()).map_or(true, |found| found > max_bytes) {
            return Err(TokenizerError::FileTooLarge {
                bytes: bytes.len(),
                limit: usize::try_from(max_bytes).unwrap_or(usize::MAX),
            });
        }
        if bytes.len() <= MAX_JSON_BYTES {
            return Self::from_json(bytes);
        }
        large(bytes)
    }

    /// Reads the file at `path`, which may hold at most `max_bytes` bytes, under the rules
    /// of [`TokenizerFile::from_json_within`].
    pub fn load(path: &Path, max_bytes: u64) -> Result<Self, TokenizerError> {
        Self::from_json_within(&read_bounded(path, max_bytes)?, max_bytes)
    }

    fn from_value(value: Value) -> Result<Self, TokenizerError> {
        // A derived reader would take a list as the fields in order, so the shape is checked
        // first. The fields hold lists of their own, which are real lists.
        if !value.is_object() {
            return Err(TokenizerError::NotThisFormat {
                detail: "the file is not a JSON object".to_owned(),
            });
        }
        let from = stated_version(&value)?;
        let current = migrate(value, from)?;
        serde_json::from_value(current).map_err(|error| TokenizerError::NotThisFormat {
            detail: short_message(&error.to_string()),
        })
    }

    /// The bytes of the file: one line of JSON with a final line break, as compact as the
    /// format allows.
    pub fn to_json_bytes(&self) -> Result<Vec<u8>, TokenizerError> {
        let mut bytes = serde_json::to_vec(self).map_err(serialize_error)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// The identity of the content: SHA-256 over its canonical JSON form, as 64 lower-case
    /// hex digits. Spacing and the order of keys in a file do not change it.
    pub fn fingerprint(&self) -> Result<String, TokenizerError> {
        serde_json::to_value(self)
            .map(|value| fingerprint_json(&value))
            .map_err(serialize_error)
    }
}

fn serialize_error(error: serde_json::Error) -> TokenizerError {
    TokenizerError::Serialize {
        detail: error.to_string(),
    }
}

/// Only the schema version of a file; every other field is skipped without being kept.
#[derive(Deserialize)]
struct Version {
    schema_version: Option<Value>,
}

/// Reads a file larger than [`MAX_JSON_BYTES`] straight into the typed form.
///
/// The typed reader refuses what the strict reader of `easylabs-ir` refuses: a field twice,
/// an unknown field, anything after the document. Its errors are turned into the same
/// codes. A list is taken by a derived reader as the fields in order, so the shape is
/// checked first, as for a small file.
fn large(bytes: &[u8]) -> Result<TokenizerFile, TokenizerError> {
    let first = bytes.iter().find(|byte| !byte.is_ascii_whitespace());
    if first != Some(&b'{') {
        // Anything but an object: the strict reader of the start tells a syntax error from
        // a value of the wrong kind.
        return match serde_json::from_slice::<serde::de::IgnoredAny>(bytes) {
            Err(error) => Err(read_error(&error)),
            Ok(_) => Err(TokenizerError::NotThisFormat {
                detail: "the file is not a JSON object".to_owned(),
            }),
        };
    }
    let version = serde_json::from_slice::<Version>(bytes).map_err(|error| read_error(&error))?;
    let mut stated = Map::new();
    if let Some(value) = version.schema_version {
        stated.insert("schema_version".to_owned(), value);
    }
    let from = stated_version(&Value::Object(stated))?;
    if from != SCHEMA_VERSION {
        // A newer version or one without a path is refused as for a small file; an older
        // one with a path has to be migrated as a tree, which is bounded.
        migrate(Value::Object(Map::new()), from)?;
        return Err(ReadError::TooLarge {
            limit: MAX_JSON_BYTES,
        }
        .into());
    }
    serde_json::from_slice::<TokenizerFile>(bytes).map_err(|error| read_error(&error))
}

/// The error of the typed reader as the strict reader of `easylabs-ir` and the typed step
/// of [`TokenizerFile::from_json`] report it: a field twice as a duplicate key, broken JSON
/// as a syntax error, anything else as a file of another form.
fn read_error(error: &serde_json::Error) -> TokenizerError {
    use serde_json::error::Category;
    let message = short_message(&error.to_string());
    if let Some(rest) = message.strip_prefix("duplicate field `") {
        let key = rest.split('`').next().unwrap_or_default();
        return ReadError::DuplicateKey { key: preview(key) }.into();
    }
    match error.classify() {
        Category::Syntax | Category::Eof | Category::Io => {
            ReadError::Syntax { detail: message }.into()
        }
        Category::Data => TokenizerError::NotThisFormat { detail: message },
    }
}
