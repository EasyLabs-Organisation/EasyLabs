//! Telling which format of the earlier application a file is, without loading it whole.

use crate::{
    FormatSpec, LegacyError, LegacyLimits, Support, catalog,
    probe::{JsonProbe, Shape, probe_json},
    report::{shorten, shorten_key},
    tensors::{header_length, parse_header},
};
use serde::Serialize;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
};

/// What EasyLabs can do with a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Handling {
    /// Carried over completely; `assumed` says which values the file does not state.
    Full {
        /// What is assumed.
        assumed: String,
    },
    /// Carried over in part; `lost` says what has no place.
    Partial {
        /// What is lost.
        lost: String,
    },
    /// Shown as a summary only.
    ViewOnly {
        /// Why nothing more.
        reason: String,
    },
    /// Recognized, but not read.
    Unsupported {
        /// Why not.
        reason: String,
    },
    /// No format of the earlier application.
    Unknown {
        /// What the detector found instead.
        reason: String,
    },
}

/// What a file is and what EasyLabs can do with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Detection {
    /// The format, if the file is of one the catalog knows.
    pub format: Option<&'static FormatSpec>,
    /// What EasyLabs can do with the file. A damaged file of a known format is
    /// [`Handling::Unsupported`] with the damage as its reason.
    pub handling: Handling,
    /// What is wrong with the file, if it is damaged.
    pub damage: Option<String>,
    /// Whether the detector stopped at [`LegacyLimits::max_probe_bytes`] before the end of
    /// the file. The format is then taken from what was read.
    pub cut: bool,
}

impl Detection {
    fn known(spec: &'static FormatSpec) -> Self {
        let note = spec.note.to_owned();
        let handling = match spec.support {
            Support::Full => Handling::Full { assumed: note },
            Support::Partial => Handling::Partial { lost: note },
            Support::ViewOnly => Handling::ViewOnly { reason: note },
            Support::Unsupported => Handling::Unsupported { reason: note },
        };
        Self {
            format: Some(spec),
            handling,
            damage: None,
            cut: false,
        }
    }

    fn unknown(reason: impl Into<String>) -> Self {
        Self {
            format: None,
            handling: Handling::Unknown {
                reason: reason.into(),
            },
            damage: None,
            cut: false,
        }
    }

    /// The detection of a damaged file. The damage may quote the file or an error of a lower
    /// layer, which may name a place of this machine: it is shown as every reason is
    /// (see the module `redact`), with control characters escaped.
    fn damaged(mut self, damage: impl Into<String>) -> Self {
        let damage = crate::report::shorten_reason(&damage.into());
        self.handling = Handling::Unsupported {
            reason: format!("the file is damaged: {damage}"),
        };
        self.damage = Some(damage);
        self
    }

    /// The name of the format, or `None`.
    pub fn format_id(&self) -> Option<&'static str> {
        self.format.map(|spec| spec.id)
    }
}

/// Says which format of the earlier application the file at `path` is, and what EasyLabs
/// can do with it.
///
/// At most [`LegacyLimits::max_probe_bytes`] bytes are read, as a stream: a JSON file is
/// recognized by its top field `schema`, by the `schema` of an object one level down (a
/// checkpoint keeps it under `payload`), by its top fields or by its name; a safetensors
/// file by its header, which is checked against the size of the file; a JSON lines file by
/// the fields of its first line; other files by their name. A file that cannot be read is
/// an error, named by its file name only, and so is a link ([`LegacyError::Path`]): it is
/// not followed. A damaged file is a detection with [`Detection::damage`]. Neither an error
/// nor what the detection says names a place or a name of this machine: the folder of the
/// file is named `<old folder>`, the folders above it `<above the old folder>` (see
/// [`migrate`](crate::migrate) for the other labels).
///
/// A detection is not a check of the whole file: of a JSON lines file only the first line
/// is read, and of a JSON file only the first [`LegacyLimits::max_probe_bytes`] bytes
/// ([`Detection::cut`] says so, also when those bytes alone are a whole document). Only a
/// file that is carried is read whole, by the reader of its format.
pub fn detect(path: &Path, limits: &LegacyLimits) -> Result<Detection, LegacyError> {
    // What the detection says names no place of this machine, also where it quotes the
    // file: the folder of the file is replaced as the old folder.
    let _redaction = crate::redact::Redaction::of_file(path);
    let shown = || crate::error::Place::file(path);
    let read_error = |error: std::io::Error| LegacyError::Read {
        path: shown(),
        detail: error.to_string().into(),
    };
    // A link is not followed: what it points to is no file of the old folder.
    if std::fs::symlink_metadata(path).is_ok_and(|found| crate::source::is_link(&found)) {
        return Err(LegacyError::Path {
            path: shown(),
            reason: "it is a link; a link is not followed".into(),
        });
    }
    let file = File::open(path).map_err(read_error)?;
    let length = file.metadata().map_err(read_error)?.len();
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(detect_open(&name, file, length, limits))
}

/// [`detect`] for the open file `file` of `length` bytes, called `name`.
pub(crate) fn detect_open(name: &str, file: File, length: u64, limits: &LegacyLimits) -> Detection {
    let name = name.to_owned();
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    let reader = BufReader::new(file.take(limits.max_probe_bytes.saturating_add(1)));
    match extension.as_str() {
        "safetensors" => detect_safetensors(&name, reader, length, limits),
        "sqlite" | "sqlite3" => detect_sqlite(&name, reader),
        "jsonl" => detect_lines(&name, reader, limits),
        "json" | "ipynb" => detect_json(&name, reader, limits),
        _ => catalog::by_file_name(&name).map_or_else(
            || {
                Detection::unknown(
                    "no file of this name or extension was written by the old program",
                )
            },
            Detection::known,
        ),
    }
}

fn detect_json(name: &str, reader: impl Read, limits: &LegacyLimits) -> Detection {
    let probe = probe_json(reader, limits.max_probe_bytes);
    let mut detection = classify(name, &probe);
    detection.cut = probe.cut;
    if let Some(field) = &probe.duplicate {
        return detection.damaged(format!(
            "the top field \"{}\" appears twice",
            shorten_key(field)
        ));
    }
    if let Some(broken) = &probe.broken {
        return detection.damaged(format!("not valid JSON: {}", shorten(broken)));
    }
    detection
}

/// The format `probe` points to.
fn classify(name: &str, probe: &JsonProbe) -> Detection {
    if let Some(schema) = &probe.schema {
        return catalog::by_schema(schema).map_or_else(
            || {
                Detection::unknown(format!(
                    "it states the schema {}, which the old program did not write",
                    crate::report::preview(&serde_json::Value::from(schema.as_str()))
                ))
            },
            Detection::known,
        );
    }
    let inner = probe
        .inner
        .iter()
        .find_map(|(field, schema)| catalog::by_inner(field, schema));
    let fields: Vec<&str> = probe.fields.iter().map(String::as_str).collect();
    let by_fields = (probe.shape == Shape::Object)
        .then(|| catalog::by_fields(&fields))
        .flatten();
    let by_extension = name.to_ascii_lowercase().ends_with(".ipynb")
        && fields.contains(&"cells")
        && fields.contains(&"nbformat");
    let spec = inner
        .or(by_fields)
        .or_else(|| catalog::by_file_name(name))
        .or_else(|| by_extension.then(|| catalog::by_extension(name)).flatten());
    match spec {
        Some(spec) => Detection::known(spec),
        None if probe.cut => Detection::unknown(
            "the file is larger than the detector reads, and what it read names no format",
        ),
        None => Detection::unknown("a JSON file without a schema the old program wrote"),
    }
}

fn detect_lines(name: &str, mut reader: impl BufRead, limits: &LegacyLimits) -> Detection {
    let by_name = catalog::by_file_name(name);
    let mut first = Vec::new();
    let read = reader.read_until(b'\n', &mut first);
    let cut = u64::try_from(first.len()).unwrap_or(u64::MAX) > limits.max_probe_bytes;
    let fields = match read {
        Ok(_) if cut => None,
        Ok(_) => crate::fields::parse_json(&first).ok().and_then(|value| {
            value
                .as_object()
                .map(|map| map.keys().cloned().collect::<Vec<_>>())
        }),
        Err(_) => None,
    };
    let by_fields = fields.as_ref().and_then(|fields| {
        let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
        catalog::by_fields(&fields)
    });
    let mut detection = match by_fields.or(by_name) {
        Some(spec) => Detection::known(spec),
        None => Detection::unknown("JSON lines of no kind the old program wrote"),
    };
    detection.cut = cut;
    if !cut && fields.is_none() && !first.iter().all(u8::is_ascii_whitespace) {
        return detection.damaged("the first line is not a JSON object");
    }
    detection
}

fn detect_safetensors(
    name: &str,
    mut reader: impl Read,
    length: u64,
    limits: &LegacyLimits,
) -> Detection {
    let Some(spec) = catalog::by_extension(name) else {
        return Detection::unknown("no safetensors format in the catalog");
    };
    let detection = Detection::known(spec);
    let mut first = [0_u8; 8];
    if reader.read_exact(&mut first).is_err() {
        return detection.damaged("the file is shorter than eight bytes");
    }
    let header = match header_length(&first, limits) {
        Ok(header) => header,
        Err(error) => return detection.damaged(error.to_string()),
    };
    let Some(data) = length
        .checked_sub(8)
        .and_then(|rest| rest.checked_sub(header))
    else {
        return detection.damaged("the file ends inside the header");
    };
    if header > limits.max_probe_bytes {
        let mut detection = detection;
        detection.cut = true;
        return detection;
    }
    let mut text = Vec::new();
    match reader.take(header).read_to_end(&mut text) {
        Ok(_) if u64::try_from(text.len()).ok() == Some(header) => {}
        _ => return detection.damaged("the header could not be read whole"),
    }
    match parse_header(&text, data) {
        Ok(_) => detection,
        Err(error) => detection.damaged(error.to_string()),
    }
}

/// The first bytes of every SQLite database file.
const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

fn detect_sqlite(name: &str, mut reader: impl Read) -> Detection {
    let Some(spec) = catalog::by_extension(name) else {
        return Detection::unknown("no database format in the catalog");
    };
    let mut magic = [0_u8; 16];
    let detection = Detection::known(spec);
    match reader.read_exact(&mut magic) {
        Ok(()) if &magic == SQLITE_MAGIC => detection,
        _ => detection.damaged("the file does not start like a SQLite database"),
    }
}
