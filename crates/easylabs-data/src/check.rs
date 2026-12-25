//! Checking a dataset of the project against its manifest.

use crate::{
    Content, DataError, DataLimits, DatasetRef, Entry,
    content::EntryChecker,
    dataset::{SplitFile, load_manifest, locate_split},
    lines::Line,
    progress::{ProgressFn, Stage},
    scan::{self, Expected, Source, Summary},
};
use easylabs_ir::{DatasetManifest, DatasetSplit};

/// The result of checking one split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitCheck {
    /// The name of the split.
    pub name: String,
    /// Its file inside the project folder.
    pub file: String,
    /// The size of the file in bytes.
    pub bytes: u64,
    /// The number of lines.
    pub lines: u64,
    /// The number of entries the training reader hands out: every line of JSON Lines,
    /// every line of text that is not blank.
    pub entries: u64,
}

/// The result of checking a whole dataset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    /// The manifest the files were checked against.
    pub manifest: DatasetManifest,
    /// One result per split, in the order of the manifest.
    pub splits: Vec<SplitCheck>,
}

/// Checks every split of `dataset` against its manifest.
///
/// Neither the manifest nor the files are trusted. The manifest has to pass
/// [`load_manifest`]; each file has to lie inside the project folder and be reached through
/// no link, be a regular file within `limits`, have the size and SHA-256 checksum its
/// manifest states, be UTF-8 text, and, for JSON Lines, hold one JSON object per line that
/// meets `content`. The first problem ends the check; it names the file and, for an entry,
/// the line. Each file is read once, as a stream.
pub fn check_dataset(
    dataset: &DatasetRef<'_>,
    content: &Content,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<CheckReport, DataError> {
    limits.check()?;
    let manifest = load_manifest(dataset, limits)?;
    let mut splits = Vec::with_capacity(manifest.splits.len());
    for split in &manifest.splits {
        splits.push(check_split(
            dataset, &manifest, split, content, limits, progress,
        )?);
    }
    Ok(CheckReport { manifest, splits })
}

/// Checks every split of `dataset` as [`check_dataset`] does, but each by itself: a problem of
/// one split does not hide how the others are. The results stand in the order of the manifest.
/// Only a manifest that is refused and a cancelled check end the whole.
pub fn check_each_split(
    dataset: &DatasetRef<'_>,
    content: &Content,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<Vec<Result<SplitCheck, DataError>>, DataError> {
    limits.check()?;
    let manifest = load_manifest(dataset, limits)?;
    let mut checks = Vec::with_capacity(manifest.splits.len());
    for split in &manifest.splits {
        match check_split(dataset, &manifest, split, content, limits, progress) {
            Err(DataError::Cancelled) => return Err(DataError::Cancelled),
            checked => checks.push(checked),
        }
    }
    Ok(checks)
}

/// Checks `split` of `dataset`, whose manifest is `manifest`.
fn check_split(
    dataset: &DatasetRef<'_>,
    manifest: &DatasetManifest,
    split: &DatasetSplit,
    content: &Content,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<SplitCheck, DataError> {
    let found = locate_split(dataset, manifest.format, split, limits)?;
    let summary = scan_split(
        &found,
        content,
        limits,
        Stage::Checking,
        progress,
        &mut scan::ignore,
    )?;
    Ok(SplitCheck {
        name: split.name.clone(),
        file: split.file.clone(),
        bytes: summary.bytes,
        lines: summary.lines,
        entries: summary.entries,
    })
}

/// Reads the file of `found` once against its manifest and hands every entry to `visit`.
pub(crate) fn scan_split(
    found: &SplitFile,
    content: &Content,
    limits: &DataLimits,
    stage: Stage,
    progress: &mut ProgressFn<'_>,
    visit: &mut dyn FnMut(&Line<'_>, &Entry) -> Result<(), DataError>,
) -> Result<Summary, DataError> {
    let mut checker = EntryChecker::new(found.format, content, limits.max_line_bytes)?;
    scan::scan(
        Source {
            file: scan::open(&found.path, &found.split.file)?,
            shown: &found.split.file,
            expected: Some(Expected {
                bytes: found.split.bytes,
                sha256: &found.split.sha256,
            }),
            copy: None,
            stage,
        },
        &mut checker,
        limits,
        progress,
        visit,
    )
}
