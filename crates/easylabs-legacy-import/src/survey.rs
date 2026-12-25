//! A survey of an old project folder: every file, its format and what EasyLabs can do
//! with it.

use crate::{
    Handling, LegacyError, LegacyLimits, Progress, Stage, Watch,
    detect::detect_open,
    redact::Redaction,
    source::{OldFolder, is_link},
    watch::{nobody, tell},
};
use serde::Serialize;
use std::{
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
};

/// Folders the survey does not enter: build output and version control, which the earlier
/// application did not write as part of a project.
const NOT_ENTERED: [&str; 5] = ["target", ".git", "node_modules", "__pycache__", ".venv"];

/// One file of the survey.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SurveyEntry {
    /// The path inside the old folder, written with `/`.
    pub path: String,
    /// The size in bytes.
    pub bytes: u64,
    /// The format, if the catalog knows it.
    pub format: Option<String>,
    /// What EasyLabs can do with the file.
    pub handling: Handling,
    /// Whether the detector stopped before the end of the file.
    pub cut: bool,
}

impl SurveyEntry {
    /// Whether the file shows that the earlier application wrote into its folder: its
    /// format is one that no other program writes (see
    /// [`FormatSpec::is_own`](crate::FormatSpec::is_own)).
    pub fn is_own(&self) -> bool {
        self.format
            .as_deref()
            .and_then(crate::format)
            .is_some_and(crate::FormatSpec::is_own)
    }
}

/// An entry the survey left out, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkippedEntry {
    /// The path inside the old folder, written with `/` (non-UTF-8 parts shown replaced).
    pub path: String,
    /// Why it was left out.
    pub reason: String,
}

/// Every file of an old project folder, as data.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Survey {
    /// The files, ordered by path.
    pub files: Vec<SurveyEntry>,
    /// What was left out: links, folders the survey does not enter, names that cannot be a
    /// path of a project folder.
    pub skipped: Vec<SkippedEntry>,
}

/// Which files of a survey a migration copies, before it copies any.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CopyPlan {
    /// How many files are copied.
    pub files: usize,
    /// The bytes of the copies together. The files made from them come on top.
    pub bytes: u64,
    /// The files that are larger than [`LegacyLimits::max_copy_bytes`]: they stay in the
    /// old folder.
    pub too_large: Vec<String>,
    /// The files for which [`LegacyLimits::max_output_bytes`] leaves no room after the
    /// copies before them: they stay in the old folder.
    pub past_total: Vec<String>,
}

impl Survey {
    /// The files that show that the earlier application wrote into the folder. A folder
    /// without one is no old project as far as anyone can tell.
    pub fn own_files(&self) -> impl Iterator<Item = &SurveyEntry> {
        self.files.iter().filter(|entry| entry.is_own())
    }

    /// Which of the files [`migrate`](crate::migrate) copies within `limits`, in its order.
    ///
    /// A file that cannot be read stays behind too; that shows only when it is copied, and
    /// its outcome says so.
    pub fn copy_plan(&self, limits: &LegacyLimits) -> CopyPlan {
        let mut plan = CopyPlan::default();
        for entry in &self.files {
            if entry.bytes > limits.max_copy_bytes {
                plan.too_large.push(entry.path.clone());
                continue;
            }
            let bytes = plan.bytes.saturating_add(entry.bytes);
            if bytes > limits.max_output_bytes {
                plan.past_total.push(entry.path.clone());
            } else {
                plan.files += 1;
                plan.bytes = bytes;
            }
        }
        plan
    }
}

/// Surveys the folder `root` and every folder in it.
///
/// No file is changed and no link is followed: a symbolic link, a junction or another
/// redirection is listed as skipped, as are folders of build output and version control
/// and names that cannot be a path of a project folder. Each file is run through
/// [`detect`](crate::detect). The survey fails if it would visit more than
/// [`LegacyLimits::max_folder_entries`] entries or go deeper than
/// [`LegacyLimits::max_folder_depth`] folders.
///
/// Neither an error nor a reason of the survey names a place or a name of this machine: the
/// folder `root` is named `<old folder>`, the folders above it `<above the old folder>`
/// (see [`migrate`](crate::migrate) for the other labels). The paths of the files are their
/// paths inside `root`.
pub fn survey(root: &Path, limits: &LegacyLimits) -> Result<Survey, LegacyError> {
    survey_watched(root, limits, &mut nobody)
}

/// [`survey`], with `watch` told before each entry how many files were recognized so far.
/// It can stop the survey ([`LegacyError::Cancelled`]).
pub fn survey_watched(
    root: &Path,
    limits: &LegacyLimits,
    watch: &mut Watch<'_>,
) -> Result<Survey, LegacyError> {
    let resolved = fs::canonicalize(root).ok();
    let _redaction = Redaction::install(&places(root, resolved.as_deref()));
    survey_folder(&OldFolder::new(root)?, limits, watch)
}

/// The first file found in the folder `root` that shows that the earlier application wrote
/// into it ([`SurveyEntry::is_own`]), by its path inside `root`, or `None` if there is none.
///
/// The folder is walked as by [`survey`], but only until such a file is found, so that a
/// folder that somebody took for a project is recognized quickly. Which one of several is
/// found first is not defined. The bounds count here too; a caller that only wants a hint
/// sets low ones and takes [`LegacyError::Limit`] for "none found".
pub fn recognize(root: &Path, limits: &LegacyLimits) -> Result<Option<String>, LegacyError> {
    let resolved = fs::canonicalize(root).ok();
    let _redaction = Redaction::install(&places(root, resolved.as_deref()));
    let mut first = None;
    walk(
        &OldFolder::new(root)?,
        limits,
        &mut nobody,
        |found| match found {
            Found::File(entry) if entry.is_own() => {
                first = Some(entry.path);
                ControlFlow::Break(())
            }
            _ => ControlFlow::Continue(()),
        },
    )?;
    Ok(first)
}

/// The old folder `root` and its resolved path, with the label that replaces both.
fn places<'a>(root: &'a Path, resolved: Option<&'a Path>) -> Vec<(&'a Path, &'static str)> {
    std::iter::once(root)
        .chain(resolved)
        .map(|place| (place, "<old folder>"))
        .collect()
}

/// [`survey_watched`] of the old folder `old`.
pub(crate) fn survey_folder(
    old: &OldFolder,
    limits: &LegacyLimits,
    watch: &mut Watch<'_>,
) -> Result<Survey, LegacyError> {
    let mut result = Survey::default();
    walk(old, limits, watch, |found| {
        match found {
            Found::File(entry) => result.files.push(entry),
            Found::Skipped(entry) => result.skipped.push(entry),
        }
        ControlFlow::Continue(())
    })?;
    result.files.sort_by(|a, b| a.path.cmp(&b.path));
    result.skipped.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(result)
}

/// What a walk through an old folder came upon.
enum Found {
    File(SurveyEntry),
    Skipped(SkippedEntry),
}

/// Walks through the folder `old` and every folder in it and hands each file and each entry
/// left out to `each`, in no defined order, until `each` answers to stop.
fn walk(
    old: &OldFolder,
    limits: &LegacyLimits,
    watch: &mut Watch<'_>,
    mut each: impl FnMut(Found) -> ControlFlow<()>,
) -> Result<(), LegacyError> {
    let root = old.root();
    let mut visited = 0_usize;
    let mut files = 0_usize;
    let mut pending: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    while let Some((folder, prefix, depth)) = pending.pop() {
        let shown = || {
            if prefix.is_empty() {
                crate::error::Place::described("(the old folder)")
            } else {
                crate::error::Place::inside(&prefix)
            }
        };
        let entries = fs::read_dir(&folder).map_err(|error| LegacyError::Read {
            path: shown(),
            detail: error.to_string().into(),
        })?;
        for entry in entries {
            tell(
                watch,
                Progress {
                    stage: Stage::Survey,
                    files,
                    all_files: None,
                },
            )?;
            let entry = entry.map_err(|error| LegacyError::Read {
                path: shown(),
                detail: error.to_string().into(),
            })?;
            visited += 1;
            if visited > limits.max_folder_entries {
                return Err(LegacyError::Limit {
                    what: "entries",
                    limit: u64::try_from(limits.max_folder_entries).unwrap_or(u64::MAX),
                });
            }
            let found = match look_at(old, &entry, &prefix, limits)? {
                Looked::Folder(_) if depth + 1 > limits.max_folder_depth => {
                    return Err(LegacyError::Limit {
                        what: "levels",
                        limit: u64::try_from(limits.max_folder_depth).unwrap_or(u64::MAX),
                    });
                }
                Looked::Folder(path) => {
                    pending.push((entry.path(), path, depth + 1));
                    continue;
                }
                Looked::Found(found) => found,
            };
            if matches!(found, Found::File(_)) {
                files += 1;
            }
            if each(found).is_break() {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// What one entry of a folder turned out to be.
enum Looked {
    /// A folder to enter, by its path inside the old folder.
    Folder(String),
    /// A file, or an entry that is left out.
    Found(Found),
}

/// What `entry` of the folder `prefix` of `old` is.
fn look_at(
    old: &OldFolder,
    entry: &fs::DirEntry,
    prefix: &str,
    limits: &LegacyLimits,
) -> Result<Looked, LegacyError> {
    let name = entry.file_name();
    let path = join(prefix, &name.to_string_lossy());
    let skip = |reason: &str| {
        Ok(Looked::Found(Found::Skipped(SkippedEntry {
            path: crate::report::shorten(&path),
            reason: reason.to_owned(),
        })))
    };
    let Some(name) = name.to_str() else {
        return skip("the name is not valid Unicode");
    };
    let metadata = entry.metadata().map_err(|error| LegacyError::Read {
        path: crate::error::Place::inside(&path),
        detail: error.to_string().into(),
    })?;
    if is_link(&metadata) {
        return skip("a link is not followed");
    }
    if easylabs_ir::check_relative_path(&path, usize::MAX).is_err() {
        return skip("the name cannot be a path of a project folder");
    }
    if metadata.is_dir() {
        if NOT_ENTERED.contains(&name) {
            return skip("build output or version control");
        }
        return Ok(Looked::Folder(path));
    }
    if !metadata.is_file() {
        return skip("neither a file nor a folder");
    }
    let (file, length) = match old.open(&path) {
        Ok(opened) => opened,
        Err(error) => {
            return skip(&format!(
                "it cannot be opened as a plain file ({})",
                error.code()
            ));
        }
    };
    let detection = detect_open(name, file, length, limits);
    Ok(Looked::Found(Found::File(SurveyEntry {
        path,
        bytes: length,
        format: detection.format_id().map(str::to_owned),
        handling: detection.handling,
        cut: detection.cut,
    })))
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}
