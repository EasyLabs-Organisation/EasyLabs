//! The manifest of a media dataset: which files it holds and what each one is.
//!
//! A media dataset `name` is, like a dataset of text, a manifest `data/<name>.json` and a
//! folder `data/<name>`. Its manifest says `"kind": "media"`, which no manifest of text
//! has, so the two are never mistaken for each other: a step on text refuses a media
//! dataset with [`DataError::NotText`], a step on media refuses text with
//! [`DataError::NotMedia`]. The files are copies named by their place in the manifest,
//! `data/<name>/000001.png` and so on, whatever they were called; the name they had below
//! the source folder is kept in the manifest as text.
//!
//! The manifest holds no personal details of the machine: no folder outside the project, no
//! user name, no time of a file. It states for every file its name, kind, format, size,
//! SHA-256 checksum, its label if it has one, width and height where the head of the file
//! states them, and for pictures whether an EXIF or XMP block was found. It says that
//! training with media is not possible yet ([`MediaTraining::NotPossibleYet`]).

use crate::{
    DataError, DataLimits, DatasetRef,
    dataset::{
        DATA_FOLDER, check_name, check_spelling, judge, manifest_file, regular_file, resolve,
    },
    media::{
        names::{NameFault, check_label, check_media_name, printable},
        sniff::{MediaFormat, MediaKind, PhotoDetails},
    },
    unfinished::{self, State},
};
use easylabs_ir::{DatasetManifest, JsonLimits, file_name_key, parse_limited};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
};

/// The version of the format of media manifests this EasyLabs writes and reads.
pub const MEDIA_SCHEMA_VERSION: u32 = 1;

/// The largest width or height a manifest may state, as PNG allows it.
const MAX_SIDE: u32 = 0x7FFF_FFFF;

/// How many bytes of a manifest that is too long to be read are looked at to see whether it is
/// one of media: more than what stands before its files.
const HEAD_BYTES: u64 = 4_096;

/// What kind of dataset a manifest describes; for a media manifest always `media`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManifestKind {
    /// Pictures, sounds and videos.
    Media,
}

/// What a media dataset can be used for in training.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaTraining {
    /// Its files are taken in and checked, but nothing can train on pictures, sounds or
    /// videos yet: EasyLabs does not decode them.
    NotPossibleYet,
}

/// The manifest of a media dataset, `data/<name>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaManifest {
    /// The version of the format, [`MEDIA_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Always [`ManifestKind::Media`].
    pub kind: ManifestKind,
    /// The name of the dataset, the name of its manifest file.
    pub name: String,
    /// What the dataset can be used for in training.
    pub training: MediaTraining,
    /// The files, at least one, in the order of their names.
    pub files: Vec<MediaFile>,
}

/// One file of a media dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaFile {
    /// Its name within the dataset: where it lay below the source folder, written with `/`.
    pub name: String,
    /// Its copy inside the project folder: `data/<dataset>/<number>.<extension>`, the
    /// number its place in the list from 1, the extension that of its format.
    pub file: String,
    /// What it holds, as its content shows.
    pub kind: MediaKind,
    /// Its format, as its content shows.
    pub format: MediaFormat,
    /// Its size in bytes.
    pub bytes: u64,
    /// Its SHA-256 checksum, 64 lower-case hex digits.
    pub sha256: String,
    /// Its label, for example the class of a picture, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Its width in pixels, where the head of the file states it (PNG).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Its height in pixels, where the head of the file states it (PNG).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// For a picture: whether one of the known blocks was found that can hold where, when, by
    /// whom and with which device a photo was made (see [`PhotoDetails`]). The file is kept as
    /// it is; nothing is changed or removed. For a sound or a video nothing is stated, although
    /// it can hold such details too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo_details: Option<PhotoDetails>,
}

/// The manifest of a dataset of either kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnyManifest {
    /// A dataset of text or JSON Lines.
    Text(DatasetManifest),
    /// A media dataset.
    Media(MediaManifest),
}

/// The path of the copy of the `number`-th file (from 1) of the media dataset `name`, of
/// `format`, inside the project folder.
pub(crate) fn media_file(name: &str, number: usize, format: MediaFormat) -> String {
    format!("{DATA_FOLDER}/{name}/{}", stored_name(number, format))
}

/// The file name of the copy of the `number`-th file of `format`.
fn stored_name(number: usize, format: MediaFormat) -> String {
    format!("{number:06}.{}", format.extension())
}

/// Whether `file_name` has the form of the name of a copy in a media dataset: at least six
/// digits, a dot and the extension of a format.
pub(crate) fn is_stored_name(file_name: &str) -> bool {
    file_name
        .split_once('.')
        .is_some_and(|(number, extension)| {
            number.len() >= 6
                && number.bytes().all(|byte| byte.is_ascii_digit())
                && MediaFormat::from_extension(extension).is_some()
        })
}

impl MediaManifest {
    /// The manifest as the JSON text that is written, with a line break at the end.
    pub fn to_json(&self) -> Result<Vec<u8>, DataError> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|error| DataError::Unwritable {
            what: "media manifest",
            detail: error.to_string(),
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Fails with [`DataError::MediaBeyondLimits`] if the dataset has more files, or more bytes
    /// together, than `limits` allow.
    pub(crate) fn check_size(&self, limits: &DataLimits) -> Result<(), DataError> {
        let media = &limits.media;
        let bytes = self
            .files
            .iter()
            .fold(0_u64, |total, file| total.saturating_add(file.bytes));
        if self.files.len() <= media.max_files && bytes <= media.max_total_bytes {
            return Ok(());
        }
        Err(DataError::MediaBeyondLimits {
            dataset: self.name.clone(),
            files: self.files.len() as u64,
            bytes,
            max_files: media.max_files as u64,
            max_bytes: media.max_total_bytes,
        })
    }

    /// Checks the values of the manifest of the dataset `dataset` against `limits`, and
    /// returns what is wrong; how much it holds is for [`Self::check_size`]. Whether the files
    /// match is checked where they are read.
    pub(crate) fn check(&self, dataset: &str, limits: &DataLimits) -> Result<(), String> {
        let media = &limits.media;
        if self.files.is_empty() {
            return Err("it lists no file".to_owned());
        }
        let mut keys = BTreeSet::new();
        for (index, file) in self.files.iter().enumerate() {
            let place = format!("file {} (\"{}\")", index + 1, printable(&file.name));
            let fault = |what: &str| format!("{place}: {what}");
            check_media_name(&file.name, media).map_err(|error| match error {
                NameFault::TooLong { limit } => {
                    fault(&format!("the name is longer than {limit} bytes"))
                }
                NameFault::Invalid { reason } => fault(&format!("the name {reason}")),
                NameFault::Deceptive { character } => fault(&format!(
                    "the name holds the deceptive character {character}"
                )),
            })?;
            if !keys.insert(file_name_key(&file.name)) {
                return Err(fault(
                    "the name is listed twice, or differs only in upper and lower case from another",
                ));
            }
            if file.file != media_file(dataset, index + 1, file.format) {
                return Err(fault(&format!(
                    "its copy has to be \"{}\"",
                    media_file(dataset, index + 1, file.format)
                )));
            }
            if file.kind != file.format.kind() {
                return Err(fault("its kind does not fit its format"));
            }
            if file.bytes == 0 || file.bytes > media.max_file_bytes {
                return Err(fault(&format!(
                    "its size is not between 1 and {} bytes",
                    media.max_file_bytes
                )));
            }
            let hex = file.sha256.len() == 64
                && file
                    .sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
            if !hex {
                return Err(fault("its checksum is not 64 lower-case hex digits"));
            }
            if let Some(label) = &file.label {
                check_label(label, media)
                    .map_err(|reason| fault(&format!("its label: {reason}")))?;
            }
            let sides = match (file.width, file.height) {
                (Some(width), Some(height)) => {
                    (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height)
                }
                (None, None) => true,
                _ => false,
            };
            let stated = file.width.is_some() == (file.format == MediaFormat::Png);
            if !sides || !stated {
                return Err(fault(
                    "width and height are stated for a PNG only, both, and from 1 to 2147483647",
                ));
            }
            if file.photo_details.is_some() != (file.kind == MediaKind::Image) {
                return Err(fault("photo details are stated for pictures only"));
            }
        }
        Ok(())
    }
}

/// The most bytes a media manifest may have under `limits`.
fn max_manifest_bytes(limits: &DataLimits) -> u64 {
    limits.media.max_manifest_bytes(&limits.project)
}

/// Reads the JSON value of the manifest at `path`, shown as `shown`, of at most `most`
/// bytes.
fn read_value(path: &Path, shown: &str, most: u64) -> Result<serde_json::Value, DataError> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(most.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(|error| DataError::io_at(shown, "reading the manifest", &error))?;
    if bytes.len() as u64 > most {
        return Err(DataError::MediaManifest {
            file: shown.to_owned(),
            reason: format!("it is longer than the {most} bytes a media manifest can have"),
        });
    }
    parse_limited(
        &bytes,
        &JsonLimits {
            max_bytes: bytes.len(),
        },
    )
    .map_err(|error| DataError::MediaManifest {
        file: shown.to_owned(),
        reason: format!("it is not valid JSON: {error}"),
    })
}

/// Whether the manifest at `path` declares a media dataset (`"kind": "media"`). A file
/// that cannot be read as JSON does not. One that is too long to be read under `limits` does
/// if it begins as EasyLabs writes a media manifest.
pub(crate) fn declares_media(path: &Path, limits: &DataLimits) -> bool {
    let most = max_manifest_bytes(limits);
    if path
        .symlink_metadata()
        .is_ok_and(|found| found.len() > most)
    {
        return begins_as_media(path);
    }
    read_value(path, "", most)
        .is_ok_and(|value| value.get("kind").and_then(|kind| kind.as_str()) == Some("media"))
}

/// Whether the file at `path` begins as EasyLabs writes a media manifest, which states its
/// kind before its files.
fn begins_as_media(path: &Path) -> bool {
    let mut head = Vec::new();
    let read = File::open(path).and_then(|file| file.take(HEAD_BYTES).read_to_end(&mut head));
    let text: String = String::from_utf8_lossy(&head).split_whitespace().collect();
    let before_files = text.split("\"files\"").next().unwrap_or_default();
    read.is_ok()
        && before_files.starts_with("{\"schema_version\":")
        && before_files.contains("\"kind\":\"media\"")
}

/// Reads the manifest of the media dataset `dataset` and checks it: its form, its version,
/// its values under `limits` (names, the paths of the copies, sizes, checksums), and that it
/// names the dataset its file name says. Whether the files match is checked where they are
/// read: [`check_media`](crate::check_media) and every other step on the files.
///
/// A manifest of text is [`DataError::NotMedia`]; a manifest of a later version of the format
/// is [`DataError::MediaManifest`]; one of a dataset larger than `limits` allow is
/// [`DataError::MediaBeyondLimits`]. A name that differs only in case from a dataset, journal
/// or folder in `data` is [`DataError::NameCase`]. Like [`load_manifest`], it tells a stopped
/// import ([`DataError::Unfinished`]) and something else of the name that is no dataset
/// ([`DataError::Foreign`]) from a manifest that is missing or broken, and it reads no file
/// of the dataset.
///
/// [`load_manifest`]: crate::load_manifest
pub fn load_media_manifest(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<MediaManifest, DataError> {
    limits.check()?;
    check_name(dataset.name, limits)?;
    let state = unfinished::state(dataset.project, dataset.name, limits)?;
    match state {
        State::Missing | State::Finished => read_media_manifest(dataset, limits),
        State::Unfinished => Err(unfinished::not_finished(
            dataset.project,
            dataset.name,
            limits,
        )),
        State::Foreign(path) => Err(DataError::Foreign { path }),
    }
}

/// [`load_media_manifest`] without the check of the spelling, for a caller that checked it.
pub(crate) fn read_media_manifest(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<MediaManifest, DataError> {
    let file = manifest_file(dataset.name);
    check_name(dataset.name, limits)?;
    let path = resolve(dataset.project, &file, limits)?;
    match path.symlink_metadata() {
        Ok(_) => regular_file(&path, &file)?,
        Err(error) if easylabs_ir::nothing_at(&path, &error) => {
            return Err(DataError::io_at(&file, "reading the manifest", &error));
        }
        Err(error) => return Err(DataError::io_at(&file, "reading its metadata", &error)),
    }
    let value = read_value(&path, &file, max_manifest_bytes(limits))?;
    if value.get("kind").and_then(|kind| kind.as_str()) != Some("media") {
        return Err(DataError::NotMedia {
            dataset: dataset.name.to_owned(),
        });
    }
    let refused = |reason: String| DataError::MediaManifest {
        file: file.clone(),
        reason,
    };
    match value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
    {
        Some(version) if version == u64::from(MEDIA_SCHEMA_VERSION) => {}
        Some(version) if version > u64::from(MEDIA_SCHEMA_VERSION) => {
            return Err(refused(format!(
                "it was written in version {version} of the format by a later EasyLabs; this one reads version {MEDIA_SCHEMA_VERSION}"
            )));
        }
        _ => {
            return Err(refused(format!(
                "it states no version of the format this EasyLabs reads ({MEDIA_SCHEMA_VERSION})"
            )));
        }
    }
    let manifest: MediaManifest =
        serde_json::from_value(value).map_err(|error| refused(error.to_string()))?;
    if manifest.name != dataset.name {
        return Err(DataError::ManifestName {
            file,
            found: manifest.name,
        });
    }
    manifest.check_size(limits)?;
    manifest.check(dataset.name, limits).map_err(refused)?;
    Ok(manifest)
}

/// Reads the manifest of `dataset`, of either kind, without the check of the spelling.
pub(crate) fn read_any_manifest(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<AnyManifest, DataError> {
    judge_any(State::Finished, dataset, limits)
}

/// What a name stands for in `data`, given its `state`, as [`judge`] decides it, with the
/// manifest of a finished dataset of either kind: listing the datasets judges every name
/// here, so that it says what [`load_manifest`](crate::load_manifest) and
/// [`load_media_manifest`] say for the same state.
pub(crate) fn judge_any(
    state: State,
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<AnyManifest, DataError> {
    match judge(state, dataset, limits) {
        Ok(manifest) => Ok(AnyManifest::Text(manifest)),
        Err(DataError::NotText { .. }) => {
            read_media_manifest(dataset, limits).map(AnyManifest::Media)
        }
        Err(error) => Err(error),
    }
}

/// The paths inside the project folder of the manifest of `dataset` and of every file it
/// names, of either kind.
pub(crate) fn dataset_files(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<BTreeSet<String>, DataError> {
    check_spelling(dataset.project, dataset.name, limits)?;
    let mut files = BTreeSet::from([manifest_file(dataset.name)]);
    match read_any_manifest(dataset, limits)? {
        AnyManifest::Text(manifest) => {
            files.extend(manifest.splits.into_iter().map(|split| split.file))
        }
        AnyManifest::Media(manifest) => {
            files.extend(manifest.files.into_iter().map(|file| file.file))
        }
    }
    Ok(files)
}

/// The files of `manifest` by the file name of their copy.
pub(crate) fn by_stored_name(manifest: &MediaManifest) -> BTreeMap<&str, &MediaFile> {
    manifest
        .files
        .iter()
        .filter_map(|file| file.file.rsplit_once('/').map(|(_, stored)| (stored, file)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_numbered_and_recognised_by_their_form() {
        assert_eq!(
            media_file("pets", 1, MediaFormat::Png),
            "data/pets/000001.png"
        );
        assert_eq!(
            media_file("pets", 1_234_567, MediaFormat::Jpeg),
            "data/pets/1234567.jpg"
        );
        for name in ["000001.png", "1234567.jpg", "000042.m4a"] {
            assert!(is_stored_name(name), "{name}");
        }
        for name in [
            "00001.png",
            "000001.PNG",
            "000001.txt",
            "00000a.png",
            "000001",
            "train.txt",
        ] {
            assert!(!is_stored_name(name), "{name}");
        }
    }
}
