//! The disk work of the lessons: reading everything at the start, reading the own lessons
//! again, and saving what changed. Runs only in background tasks.

use super::files::{self, LearnFiles, TaskKey};
use crate::GuiError;
use easylabs_learn::{Catalog, LearnError, LearnLimits, OwnReport, Progress};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The bounds the window reads own lessons and the files of the progress with, unless
/// [`StartArea::with_limits`](super::StartArea::with_limits) sets others.
pub fn default_limits() -> LearnLimits {
    LearnLimits {
        max_file_bytes: 1 << 20,
        max_files: 256,
        max_steps: 256,
        max_answers: 16,
        max_list_entries: 256,
        max_text_bytes: 64 << 10,
        max_identifier_bytes: 128,
    }
}

/// What became of the folder of own lessons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnLessons {
    /// No folder is chosen.
    NoFolder,
    /// The folder was read: what was added and what was refused, file by file.
    Read(OwnReport),
    /// The folder as a whole could not be read; the built-in lessons stay.
    Failed(LearnError),
}

/// Everything read, ready to be shown.
#[derive(Debug, Clone)]
pub struct Ready {
    /// The built-in lessons, the own lessons that were added, and the glossary.
    pub catalog: Catalog,
    /// The progress of the person.
    pub progress: Progress,
    /// Why the progress file could not be read; while set, it is not written over.
    pub progress_fault: Option<LearnError>,
    /// The tasks ticked off by hand.
    pub by_hand: BTreeSet<TaskKey>,
    /// Why the file of tasks ticked off by hand could not be read; while set, it is not
    /// written over.
    pub by_hand_fault: Option<GuiError>,
    /// The folder of own lessons.
    pub own_folder: Option<PathBuf>,
    /// Why the file naming the folder of own lessons could not be read.
    pub own_folder_fault: Option<GuiError>,
    /// What became of the own lessons.
    pub own: OwnLessons,
}

/// What a save could not do: the code and the English message, file by file.
pub type SaveFaults = Vec<(String, String)>;

/// Reads the own lessons of `folder` into `catalog`.
pub fn read_own(
    catalog: &mut Catalog,
    folder: Option<&PathBuf>,
    limits: &LearnLimits,
) -> OwnLessons {
    match folder {
        None => OwnLessons::NoFolder,
        Some(folder) => match catalog.load_own(folder, limits) {
            Ok(report) => OwnLessons::Read(report),
            Err(error) => OwnLessons::Failed(error),
        },
    }
}

/// Reads everything: the built-in lessons, the folder of own lessons and its lessons, the
/// progress and the tasks ticked off by hand. Only a fault of the built-in lessons fails
/// the whole; every other fault is kept beside what could be read.
pub fn load(files: &LearnFiles, limits: &LearnLimits) -> Result<Ready, LearnError> {
    let mut catalog = Catalog::builtin()?;
    let (own_folder, own_folder_fault) =
        match files::read_own_folder(&files.own_folder(), limits.max_file_bytes) {
            Ok(folder) => (folder, None),
            Err(error) => (None, Some(error)),
        };
    let own = read_own(&mut catalog, own_folder.as_ref(), limits);
    let (progress, progress_fault) = match Progress::load(&files.progress(), limits) {
        Ok(progress) => (progress, None),
        Err(error) => (Progress::new(), Some(error)),
    };
    let (by_hand, by_hand_fault) = match files::read_by_hand(
        &files.by_hand(),
        limits.max_file_bytes,
        limits.max_identifier_bytes,
    ) {
        Ok(tasks) => (tasks, None),
        Err(error) => (BTreeSet::new(), Some(error)),
    };
    Ok(Ready {
        catalog,
        progress,
        progress_fault,
        by_hand,
        by_hand_fault,
        own_folder,
        own_folder_fault,
        own,
    })
}

/// Writes what is given; gives what could not be written.
pub fn save(
    files: &LearnFiles,
    limits: &LearnLimits,
    progress: Option<Progress>,
    by_hand: Option<BTreeSet<TaskKey>>,
    folder: Option<Option<PathBuf>>,
) -> SaveFaults {
    let mut faults = Vec::new();
    if let Err(error) = files.make_folder() {
        faults.push((error.code().to_owned(), error.to_string()));
        return faults;
    }
    if let Some(progress) = progress
        && let Err(error) = progress.save(&files.progress(), limits)
    {
        faults.push((error.code().to_owned(), error.to_string()));
    }
    if let Some(tasks) = by_hand
        && let Err(error) = files::write_by_hand(&files.by_hand(), &tasks)
    {
        faults.push((error.code().to_owned(), error.to_string()));
    }
    if let Some(folder) = folder
        && let Err(error) = files::write_own_folder(&files.own_folder(), folder.as_deref())
    {
        faults.push((error.code().to_owned(), error.to_string()));
    }
    faults
}
