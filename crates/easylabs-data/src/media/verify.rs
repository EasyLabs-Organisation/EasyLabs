//! Checking a media dataset against its manifest, and describing it.
//!
//! Every step that reads the files of a media dataset goes through [`verify`]: the folder of
//! the dataset has to hold exactly the copies the manifest names, nothing more, and each
//! copy has to have the size and the SHA-256 checksum the manifest states, and the format,
//! width, height and photo details its head shows. A file that was changed, removed or added
//! after the import is noticed by every such step: [`check_media`], [`describe_media`] and
//! [`remove_media`](crate::remove_media), which removes only copies that still match.

use crate::{
    DataError, DataLimits, DatasetRef,
    dataset::{is_link, resolve},
    media::{
        import::DetailsCount,
        manifest::{MediaFile, MediaManifest, MediaTraining, by_stored_name, load_media_manifest},
        names::printable,
        sniff::{HEAD_BYTES, Head, MediaFormat, MediaKind, Sniffed, sniff},
    },
    progress::{ProgressFn, Reporter, Stage},
    unfinished::dataset_folder,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{ErrorKind, Read},
    path::Path,
};

/// What a check of a media dataset found: every file as its manifest states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaCheckReport {
    /// The manifest, checked.
    pub manifest: MediaManifest,
    /// The number of files checked.
    pub files: u64,
    /// Their size together, in bytes.
    pub bytes: u64,
}

/// What is in a media dataset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaDescription {
    /// The number of files.
    pub files: u64,
    /// Their size together, in bytes.
    pub bytes: u64,
    /// The number of files of each kind that occurs, in the order of [`MediaKind::ALL`].
    pub kinds: Vec<(MediaKind, u64)>,
    /// The number of files of each format that occurs, in the order of
    /// [`MediaFormat::ALL`].
    pub formats: Vec<(MediaFormat, u64)>,
    /// The labels with the number of files of each, the most frequent first (equal counts in
    /// the order of the labels), at most `limits.max_listed`.
    pub labels: Vec<(String, u64)>,
    /// The number of different labels, all of them.
    pub label_count: u64,
    /// Files without a label.
    pub unlabeled: u64,
    /// Files whose content is the same as that of a file before them in the list.
    pub duplicates: u64,
    /// Files whose extension does not fit their content.
    pub mismatched: u64,
    /// How many pictures carry details about where and with which device they were made.
    pub photo_details: DetailsCount,
    /// The smallest and the largest width of the pictures whose width is known.
    pub widths: Option<(u32, u32)>,
    /// The smallest and the largest height of the pictures whose height is known.
    pub heights: Option<(u32, u32)>,
    /// What the dataset can be used for in training.
    pub training: MediaTraining,
}

/// Checks every file of the media dataset `dataset` against its manifest (see the top of
/// this module), reporting to `progress`, which can cancel.
///
/// A file the manifest names that is missing is [`DataError::MediaMissing`]; one of another
/// size [`DataError::SizeMismatch`]; one with other content [`DataError::ChecksumMismatch`];
/// anything in the folder the manifest does not name [`DataError::MediaExtra`]; a manifest
/// whose format, width, height or photo details do not fit the content
/// [`DataError::MediaManifest`]. A dataset of text is [`DataError::NotMedia`].
pub fn check_media(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<MediaCheckReport, DataError> {
    let manifest = verify(dataset, limits, Stage::Checking, progress)?;
    Ok(MediaCheckReport {
        files: manifest.files.len() as u64,
        bytes: manifest.files.iter().map(|file| file.bytes).sum(),
        manifest,
    })
}

/// Describes the media dataset `dataset`: how many files of each kind and format, their
/// size, the labels and how often each occurs, repeated files, extensions that do not fit,
/// and how many pictures carry an EXIF or XMP block. Every file is checked first as
/// [`check_media`] does, so a description never describes files that changed.
pub fn describe_media(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<MediaDescription, DataError> {
    let manifest = verify(dataset, limits, Stage::Describing, progress)?;
    let mut kinds: BTreeMap<MediaKind, u64> = BTreeMap::new();
    let mut formats: BTreeMap<MediaFormat, u64> = BTreeMap::new();
    let mut labels: BTreeMap<&str, u64> = BTreeMap::new();
    let mut contents = BTreeSet::new();
    let mut description = MediaDescription {
        files: manifest.files.len() as u64,
        bytes: 0,
        kinds: Vec::new(),
        formats: Vec::new(),
        labels: Vec::new(),
        label_count: 0,
        unlabeled: 0,
        duplicates: 0,
        mismatched: 0,
        photo_details: DetailsCount::default(),
        widths: None,
        heights: None,
        training: manifest.training,
    };
    let range = |found: Option<(u32, u32)>, value: u32| {
        Some(found.map_or((value, value), |(low, high)| {
            (low.min(value), high.max(value))
        }))
    };
    for file in &manifest.files {
        description.bytes = description.bytes.saturating_add(file.bytes);
        *kinds.entry(file.kind).or_default() += 1;
        *formats.entry(file.format).or_default() += 1;
        match &file.label {
            Some(label) => *labels.entry(label).or_default() += 1,
            None => description.unlabeled += 1,
        }
        if !contents.insert(file.sha256.as_str()) {
            description.duplicates += 1;
        }
        let extension = Path::new(&file.name)
            .extension()
            .and_then(|extension| extension.to_str());
        if extension.is_some_and(|extension| !file.format.fits_extension(extension)) {
            description.mismatched += 1;
        }
        description.photo_details.add(file.photo_details);
        if let (Some(width), Some(height)) = (file.width, file.height) {
            description.widths = range(description.widths, width);
            description.heights = range(description.heights, height);
        }
    }
    description.kinds = kinds.into_iter().collect();
    description.formats = formats.into_iter().collect();
    description.label_count = labels.len() as u64;
    let mut ranked: Vec<(&str, u64)> = labels.into_iter().collect();
    ranked.sort_by(|one, other| other.1.cmp(&one.1).then(one.0.cmp(other.0)));
    description.labels = ranked
        .into_iter()
        .take(limits.max_listed)
        .map(|(label, count)| (label.to_owned(), count))
        .collect();
    Ok(description)
}

/// Loads the manifest of `dataset` and checks the folder and every file against it (see the
/// top of this module), reporting to `progress` in `stage`.
pub(crate) fn verify(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
    stage: Stage,
    progress: &mut ProgressFn<'_>,
) -> Result<MediaManifest, DataError> {
    let manifest = load_media_manifest(dataset, limits)?;
    check_folder(dataset, &manifest, limits)?;
    let total = manifest
        .files
        .iter()
        .fold(0_u64, |total, file| total.saturating_add(file.bytes));
    let mut reporter = Reporter::new(progress, stage, total);
    reporter.report(0)?;
    let mut done = 0_u64;
    let mut head = Vec::with_capacity(HEAD_BYTES);
    let mut buffer = vec![0; 64 * 1024];
    for file in &manifest.files {
        check_file(dataset, file, limits, &mut head, &mut buffer, &mut |read| {
            reporter.advance(done.saturating_add(read))
        })?;
        done = done.saturating_add(file.bytes);
    }
    reporter.report(total)?;
    Ok(manifest)
}

/// Checks that the folder of `dataset` holds nothing but the copies `manifest` names.
fn check_folder(
    dataset: &DatasetRef<'_>,
    manifest: &MediaManifest,
    limits: &DataLimits,
) -> Result<(), DataError> {
    let folder_shown = dataset_folder(dataset.name);
    let folder = resolve(dataset.project, &folder_shown, limits)?;
    match folder.symlink_metadata() {
        Ok(found) if found.is_dir() && !is_link(&found) => {}
        Ok(_) => return Err(DataError::NotAFolder { path: folder_shown }),
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => {
            // Every file is missing; the first is named.
            return Err(DataError::MediaMissing {
                file: manifest
                    .files
                    .first()
                    .map_or(folder_shown, |file| file.file.clone()),
            });
        }
        Err(error) => {
            return Err(DataError::io_at(
                &folder_shown,
                "reading its metadata",
                &error,
            ));
        }
    }
    let expected = by_stored_name(manifest);
    let listing = fs::read_dir(&folder)
        .map_err(|error| DataError::io_at(&folder_shown, "listing the folder", &error))?;
    for entry in listing {
        let entry =
            entry.map_err(|error| DataError::io_at(&folder_shown, "listing the folder", &error))?;
        let file_name = entry.file_name();
        let known = file_name
            .to_str()
            .is_some_and(|name| expected.contains_key(name));
        if !known {
            return Err(DataError::MediaExtra {
                path: format!("{folder_shown}/{}", printable(&file_name.to_string_lossy())),
            });
        }
    }
    Ok(())
}

/// Checks the copy of `file` against what the manifest states: size, checksum, and what its
/// head shows. `advance` is told how many bytes of the file have been read.
fn check_file(
    dataset: &DatasetRef<'_>,
    file: &MediaFile,
    limits: &DataLimits,
    head: &mut Vec<u8>,
    buffer: &mut [u8],
    advance: &mut dyn FnMut(u64) -> Result<(), DataError>,
) -> Result<(), DataError> {
    use sha2::{Digest, Sha256};
    let shown = file.file.as_str();
    let path = resolve(dataset.project, shown, limits)?;
    let found = match path.symlink_metadata() {
        Ok(found) => found,
        Err(error) if easylabs_ir::nothing_at(&path, &error) => {
            return Err(DataError::MediaMissing {
                file: shown.to_owned(),
            });
        }
        Err(error) => return Err(DataError::io_at(shown, "reading its metadata", &error)),
    };
    if !found.is_file() || is_link(&found) {
        return Err(DataError::NotAFile {
            path: shown.to_owned(),
        });
    }
    if found.len() != file.bytes {
        return Err(DataError::SizeMismatch {
            file: shown.to_owned(),
            expected: file.bytes,
            found: found.len(),
        });
    }
    let mut reader = File::open(&path)
        .map_err(|error| DataError::io_at(shown, "opening the file", &error))?
        .take(file.bytes.saturating_add(1));
    head.clear();
    reader
        .by_ref()
        .take(HEAD_BYTES as u64)
        .read_to_end(head)
        .map_err(|error| DataError::io_at(shown, "reading the file", &error))?;
    let mut hasher = Sha256::new();
    hasher.update(&head[..]);
    let mut read = head.len() as u64;
    loop {
        let count = match reader.read(buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(DataError::io_at(shown, "reading the file", &error)),
        };
        hasher.update(buffer.get(..count).unwrap_or_default());
        read = read.saturating_add(count as u64);
        advance(read)?;
    }
    if read != file.bytes {
        return Err(DataError::SizeMismatch {
            file: shown.to_owned(),
            expected: file.bytes,
            found: read,
        });
    }
    let sha256 = format!("{:x}", hasher.finalize());
    if sha256 != file.sha256 {
        return Err(DataError::ChecksumMismatch {
            file: shown.to_owned(),
            expected: file.sha256.clone(),
            found: sha256,
        });
    }
    let stated = Sniffed::Media(Head {
        format: file.format,
        size: file.width.zip(file.height),
        details: file.photo_details,
    });
    if sniff(head, file.bytes) != stated {
        return Err(DataError::MediaManifest {
            file: crate::dataset::manifest_file(dataset.name),
            reason: format!(
                "it states a format, size or photo details for \"{}\" that its content does not show",
                printable(&file.name)
            ),
        });
    }
    Ok(())
}
