//! Taking over the settings of the earlier application (`KI-Baukasten`).
//!
//! The earlier application kept its settings in `KI-Baukasten\Native-Preferences.json` in
//! the local application data, as one JSON object with exactly six fields (schema
//! `kb-native-preferences-v1`) of at most 4096 bytes. This module reads that file the way
//! the earlier application did and refuses what it refused. It never writes, moves or
//! deletes anything there.

use crate::{Arrangement, ThemeChoice, WbError};
use easylabs_i18n::Language;
use serde_json::{Map, Value};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read},
    path::Path,
};

/// The folder of the earlier application inside the local application data.
pub const LEGACY_FOLDER: &str = "KI-Baukasten";
/// The settings file of the earlier application.
pub const LEGACY_FILE: &str = "Native-Preferences.json";
/// The largest settings file the earlier application wrote and read.
pub const LEGACY_MAX_BYTES: u64 = 4096;
const LEGACY_SCHEMA: &str = "kb-native-preferences-v1";
/// The fields of the old file: `schema`, the four that are taken over, and `compute`.
const LEGACY_FIELDS: [&str; 6] = [
    "schema",
    "expert",
    "english",
    "theme",
    "scale_percent",
    "compute",
];
/// The scale bounds of the earlier application, which equal those of this one.
const LEGACY_SCALE: (u64, u64) = (75, 200);

/// What was taken over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacySettings {
    /// From `expert`.
    pub arrangement: Arrangement,
    /// From `english`; the earlier application spoke German unless told otherwise.
    pub language: Language,
    /// From `theme` (`dark` or `light`).
    pub theme: ThemeChoice,
    /// From `scale_percent`.
    pub scale_percent: u16,
}

/// The result of looking for the earlier settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LegacyResult {
    /// What was taken over; `None` if there was no file.
    pub imported: Option<LegacySettings>,
    /// The fields of the old file that were not taken over, by name.
    pub ignored: Vec<&'static str>,
}

/// Looks for the settings of the earlier application below `local_app_data` (on Windows
/// `%LOCALAPPDATA%`) and reads them.
///
/// No folder or no file is not an error: the result then holds nothing. A file that is
/// there but cannot be used is an error with its code; the file is left as it is. The
/// compute budget of the old file is not taken over, because the safety profile of each
/// project decides that now; it is listed in [`LegacyResult::ignored`].
pub fn import_legacy_settings(local_app_data: &Path) -> Result<LegacyResult, WbError> {
    let folder = local_app_data.join(LEGACY_FOLDER);
    match plain(&folder)? {
        Some(found) if found.is_dir() => {}
        Some(_) => return Err(WbError::LegacyNotAFile),
        None => return Ok(LegacyResult::default()),
    }
    let path = folder.join(LEGACY_FILE);
    match plain(&path)? {
        Some(found) if found.is_file() => {}
        Some(_) => return Err(WbError::LegacyNotAFile),
        None => return Ok(LegacyResult::default()),
    }
    let bytes = read_small(&path)?;
    let value = easylabs_ir::parse(&bytes).map_err(|error| WbError::LegacyMalformed {
        detail: error.to_string(),
    })?;
    let imported = decode(&value)?;
    Ok(LegacyResult {
        imported: Some(imported),
        ignored: vec!["compute"],
    })
}

/// The metadata of `path` without following a link; `None` if nothing is there. A link
/// or another redirection is refused, as the earlier application refused it.
fn plain(path: &Path) -> Result<Option<Metadata>, WbError> {
    match fs::symlink_metadata(path) {
        Ok(found) if redirected(&found) => Err(WbError::LegacyNotAFile),
        Ok(found) => Ok(Some(found)),
        Err(error) if easylabs_ir::nothing_at(path, &error) => Ok(None),
        Err(error) => Err(WbError::LegacyUnreadable {
            detail: error.to_string(),
        }),
    }
}

/// Whether `found` is a link or, on Windows, another reparse point.
fn redirected(found: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if found.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    found.file_type().is_symlink()
}

/// Reads at most one byte more than the old limit, so a huge file costs no memory.
fn read_small(path: &Path) -> Result<Vec<u8>, WbError> {
    let unreadable = |error: io::Error| WbError::LegacyUnreadable {
        detail: error.to_string(),
    };
    let file = File::open(path).map_err(unreadable)?;
    if !file.metadata().map_err(unreadable)?.is_file() {
        return Err(WbError::LegacyNotAFile);
    }
    let mut bytes = Vec::new();
    file.take(LEGACY_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() as u64 > LEGACY_MAX_BYTES {
        return Err(WbError::LegacyTooLarge {
            limit: LEGACY_MAX_BYTES,
        });
    }
    Ok(bytes)
}

/// The rules of `Preferences::decode` of the earlier application.
fn decode(value: &Value) -> Result<LegacySettings, WbError> {
    let fields = value
        .as_object()
        .filter(|fields| has_exactly(fields, &LEGACY_FIELDS))
        .ok_or(WbError::LegacyUnknownSchema)?;
    if fields.get("schema").and_then(Value::as_str) != Some(LEGACY_SCHEMA) {
        return Err(WbError::LegacyUnknownSchema);
    }
    let flag = |name: &'static str| {
        fields
            .get(name)
            .and_then(Value::as_bool)
            .ok_or(WbError::LegacyValue { field: name })
    };
    let theme = match fields.get("theme").and_then(Value::as_str) {
        Some("dark") => ThemeChoice::Dark,
        Some("light") => ThemeChoice::Light,
        _ => return Err(WbError::LegacyValue { field: "theme" }),
    };
    let scale_percent = fields
        .get("scale_percent")
        .and_then(Value::as_u64)
        .filter(|scale| (LEGACY_SCALE.0..=LEGACY_SCALE.1).contains(scale))
        .and_then(|scale| u16::try_from(scale).ok())
        .ok_or(WbError::LegacyValue {
            field: "scale_percent",
        })?;
    Ok(LegacySettings {
        arrangement: if flag("expert")? {
            Arrangement::Expert
        } else {
            Arrangement::Simple
        },
        language: if flag("english")? {
            Language::En
        } else {
            Language::De
        },
        theme,
        scale_percent,
    })
}

fn has_exactly(fields: &Map<String, Value>, names: &[&str]) -> bool {
    fields.len() == names.len() && names.iter().all(|name| fields.contains_key(*name))
}
