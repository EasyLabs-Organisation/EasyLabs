//! Taking a text or JSON Lines file from anywhere into the project folder.

use crate::{
    Content, DataError, DataLimits, LeftOver,
    content::EntryChecker,
    dataset::{self, DATA_FOLDER, check_names, manifest_file, resolve, split_file},
    progress::{ProgressFn, Stage},
    publish::{NewFiles, finish_file},
    scan::{self, Source},
    unfinished,
};
use easylabs_ir::{DatasetFormat, DatasetManifest, DatasetSplit, JsonFile, SCHEMA_VERSION};
use std::{fs, path::Path};

/// What to import.
#[derive(Debug, Clone, Copy)]
pub struct ImportRequest<'a> {
    /// The file to take in, anywhere on the machine. It is read, never changed.
    pub source: &'a Path,
    /// The project folder.
    pub project: &'a Path,
    /// The name of the new dataset; an identifier.
    pub name: &'a str,
    /// The name of the split the file becomes, for example `train`; an identifier.
    pub split: &'a str,
    /// How the file is to be read.
    pub format: DatasetFormat,
    /// What its entries have to hold.
    pub content: &'a Content,
}

/// What an import made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// The manifest of the new dataset, as written.
    pub manifest: DatasetManifest,
    /// The path of the manifest inside the project folder, `data/<name>.json`.
    pub manifest_file: String,
    /// The number of lines of the file.
    pub lines: u64,
    /// The number of entries the training reader hands out: every line of JSON Lines,
    /// every line of text that is not blank.
    pub entries: u64,
    /// Temporary files that could not be removed once the files had their names, for
    /// example because another program held them open, each with the reason.
    /// Each is a second name of a file of the dataset, no part of it, and takes room on the
    /// disk until [`remove_left_over`](crate::remove_left_over) removes it. The journal of the
    /// step stays as their proof, and is listed here itself if it cannot be removed. Usually
    /// empty.
    pub left_over: Vec<LeftOver>,
}

/// Copies `request.source` into the project as the dataset `request.name` and writes its
/// manifest.
///
/// The file becomes `data/<name>/<split>.txt` or `.jsonl`, the manifest `data/<name>.json`
/// with the size and SHA-256 checksum of the copy. The file is read once, as a stream: it is
/// copied, hashed and checked line by line at the same time, so a large file never sits in
/// memory. A file over `limits.max_file_bytes` is refused before anything is written.
///
/// Nothing is ever replaced: an existing manifest of that name is [`DataError::Exists`], the
/// journal of an import or split of that name that was stopped [`DataError::Unfinished`]
/// (see [`remove_unfinished`](crate::remove_unfinished)), and anything else of that name in
/// `data`, such as a folder of the user, [`DataError::Foreign`]. Before anything else the
/// import writes its journal `data/.<name>.journal`, which names every file before it is
/// created. The copy gets its name in one step, and the manifest is written last, so a
/// dataset with a manifest is always complete. After an error or a cancel through
/// `progress`, nothing of the import is left in the project folder.
pub fn import_dataset(
    request: &ImportRequest<'_>,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<ImportReport, DataError> {
    limits.check()?;
    let ImportRequest {
        source,
        project,
        name,
        split,
        format,
        content,
    } = *request;
    check_names(name, &[split], format, limits)?;
    let mut checker = EntryChecker::new(format, content, limits.max_line_bytes)?;
    let shown_source = outside_file(source, limits)?;
    let manifest_shown = manifest_file(name);
    unfinished::refuse_taken(project, name, limits)?;

    let (data_folder, made) = dataset::ensure_project_folder(project, DATA_FOLDER, limits)?;
    let mut created = NewFiles::begin(project, name, made.then_some(data_folder), limits)?;
    // A temporary file that stays is named with the error of a step that fails.
    let step = (|| -> Result<ImportReport, DataError> {
        let folder_shown = format!("{DATA_FOLDER}/{name}");
        created.create_folder(&resolve(project, &folder_shown, limits)?, &folder_shown)?;
        let file_shown = split_file(name, split, format);
        let target = resolve(project, &file_shown, limits)?;
        let temporary = created.temporary(&target, &file_shown)?;
        let summary = scan::scan(
            Source {
                file: scan::open(source, &shown_source)?,
                shown: &shown_source,
                expected: None,
                copy: Some(temporary.file),
                stage: Stage::Copying,
            },
            &mut checker,
            limits,
            progress,
            &mut scan::ignore,
        )?;
        if let Some(writer) = summary.copy {
            finish_file(writer, &file_shown)?;
        }
        created.written(&temporary.shown, summary.bytes, &summary.sha256)?;
        created.publish(&temporary.path, &temporary.shown, &target, &file_shown)?;
        let manifest = DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: name.to_owned(),
            title: None,
            format,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: vec![DatasetSplit {
                name: split.to_owned(),
                file: file_shown,
                sha256: summary.sha256,
                bytes: summary.bytes,
            }],
        };
        dataset::check_new_manifest(&manifest, limits)?;
        let bytes = manifest.to_json().map_err(|source| DataError::Manifest {
            file: manifest_shown.clone(),
            source,
        })?;
        created.write_small(
            &resolve(project, &manifest_shown, limits)?,
            &bytes,
            &manifest_shown,
        )?;
        Ok(ImportReport {
            manifest,
            manifest_file: manifest_shown,
            lines: summary.lines,
            entries: summary.entries,
            left_over: Vec::new(),
        })
    })();
    match step {
        Ok(mut report) => {
            report.left_over = created.keep()?;
            Ok(report)
        }
        Err(error) => Err(error.leaving(created.abandon())),
    }
}

/// Checks that `source`, a file outside the project, is a regular file within `limits`, and
/// returns how messages name it ([`outside_name`]).
pub(crate) fn outside_file(source: &Path, limits: &DataLimits) -> Result<String, DataError> {
    let shown = outside_name(source);
    let metadata = fs::metadata(source)
        .map_err(|error| DataError::io_at(&shown, "reading its metadata", &error))?;
    if !metadata.is_file() {
        return Err(DataError::NotAFile { path: shown });
    }
    if metadata.len() > limits.max_file_bytes {
        return Err(DataError::TooLarge {
            file: shown,
            limit: limits.max_file_bytes,
        });
    }
    Ok(shown)
}

/// How messages name `path`, a file outside the project: by its file name only, so that no
/// message shows the folders of the machine above it.
fn outside_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || "the source file".to_owned(),
        |name| easylabs_ir::printable(&name.to_string_lossy()),
    )
}
