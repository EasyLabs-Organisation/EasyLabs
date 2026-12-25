//! The files of the area Start in the EasyLabs folder, under `learning/`: the progress of
//! the lessons (written by `easylabs-learn`), the tasks ticked off by hand, and the folder
//! of own lessons. Every function here reads or writes a file and runs in a background
//! task, never while a frame is drawn.

use crate::GuiError;
use easylabs_ir::{WriteOptions, check_identifier, read_bounded, write_atomic};
use easylabs_workbench::EasyLabsHome;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The first lines of the file of tasks ticked off by hand.
const BY_HAND_HEADER: &str = "# Tasks of EasyLabs lessons that were ticked off by hand, \
without an automatic check.\n# One task per line: the id of the lesson, a space, the id of \
the step.\n";

/// A task of a lesson: the id of the lesson and the id of the step.
pub type TaskKey = (String, String);

/// Where the files of the area Start lie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnFiles {
    folder: PathBuf,
}

impl LearnFiles {
    /// The files in the EasyLabs folder `home`.
    pub fn in_home(home: &EasyLabsHome) -> Self {
        Self {
            folder: home.root().join("learning"),
        }
    }

    /// The progress of the lessons.
    pub fn progress(&self) -> PathBuf {
        self.folder.join("progress.toml")
    }

    /// The tasks ticked off by hand.
    pub fn by_hand(&self) -> PathBuf {
        self.folder.join("ticked-off-by-hand.txt")
    }

    /// The folder of own lessons.
    pub fn own_folder(&self) -> PathBuf {
        self.folder.join("own-lessons-folder.txt")
    }

    /// Makes the folder of the files if it is not there.
    pub fn make_folder(&self) -> Result<(), GuiError> {
        std::fs::create_dir_all(&self.folder).map_err(|error| GuiError::LearningFile {
            path: self.folder.clone(),
            reason: error.to_string(),
        })
    }
}

fn damaged(path: &Path, reason: impl Into<String>) -> GuiError {
    GuiError::LearningFile {
        path: path.to_owned(),
        reason: reason.into(),
    }
}

/// The text of the small file at `path`, or `None` if there is none.
fn read_text(path: &Path, max_bytes: u64) -> Result<Option<String>, GuiError> {
    match read_bounded(path, max_bytes) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| damaged(path, "the file is not UTF-8 text")),
        Err(_) if !path.exists() => Ok(None),
        Err(error) => Err(damaged(path, error.to_string())),
    }
}

/// Reads the tasks ticked off by hand; an absent file holds none.
pub fn read_by_hand(
    path: &Path,
    max_bytes: u64,
    max_identifier_bytes: usize,
) -> Result<BTreeSet<TaskKey>, GuiError> {
    let Some(text) = read_text(path, max_bytes)? else {
        return Ok(BTreeSet::new());
    };
    let mut tasks = BTreeSet::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fault = |why: String| damaged(path, format!("line {}: {why}", number + 1));
        let mut parts = line.split(' ');
        let (Some(lesson), Some(step), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(fault("it does not hold two ids".to_owned()));
        };
        for id in [lesson, step] {
            check_identifier(id, max_identifier_bytes)
                .map_err(|why| fault(format!("\"{id}\" is not an id: {why}")))?;
        }
        tasks.insert((lesson.to_owned(), step.to_owned()));
    }
    Ok(tasks)
}

/// Writes the tasks ticked off by hand in one step.
pub fn write_by_hand(path: &Path, tasks: &BTreeSet<TaskKey>) -> Result<(), GuiError> {
    let mut text = BY_HAND_HEADER.to_owned();
    for (lesson, step) in tasks {
        text.push_str(lesson);
        text.push(' ');
        text.push_str(step);
        text.push('\n');
    }
    write_atomic(path, text.as_bytes(), WriteOptions { overwrite: true })
        .map(|_| ())
        .map_err(|error| damaged(path, error.to_string()))
}

/// Reads the folder of own lessons; an absent or empty file names none.
pub fn read_own_folder(path: &Path, max_bytes: u64) -> Result<Option<PathBuf>, GuiError> {
    let Some(text) = read_text(path, max_bytes)? else {
        return Ok(None);
    };
    let folder = text.trim_end_matches(['\r', '\n']);
    if folder.contains(['\r', '\n']) {
        return Err(damaged(path, "the file holds more than one line"));
    }
    Ok((!folder.trim().is_empty()).then(|| PathBuf::from(folder)))
}

/// Writes the folder of own lessons, or that there is none, in one step. A folder whose
/// name is not Unicode text cannot be written.
pub fn write_own_folder(path: &Path, folder: Option<&Path>) -> Result<(), GuiError> {
    let text = match folder {
        None => String::new(),
        Some(folder) => folder
            .to_str()
            .ok_or_else(|| damaged(path, "the name of the folder is not Unicode text"))?
            .to_owned(),
    };
    write_atomic(path, text.as_bytes(), WriteOptions { overwrite: true })
        .map(|_| ())
        .map_err(|error| damaged(path, error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "easylabs-gui-start-files-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn tasks_ticked_off_by_hand_come_back_as_they_were_written() {
        let folder = scratch("by-hand");
        let path = folder.join("by-hand.txt");
        assert!(read_by_hand(&path, 10_000, 64).unwrap().is_empty());
        let tasks: BTreeSet<TaskKey> = [("first-model", "train"), ("own-loss", "create")]
            .into_iter()
            .map(|(lesson, step)| (lesson.to_owned(), step.to_owned()))
            .collect();
        write_by_hand(&path, &tasks).unwrap();
        assert_eq!(read_by_hand(&path, 10_000, 64).unwrap(), tasks);
        std::fs::write(&path, "first-model train extra\n").unwrap();
        let error = read_by_hand(&path, 10_000, 64).unwrap_err();
        assert_eq!(error.code(), "EL-GUI-009");
        std::fs::write(&path, "first-model tr@in\n").unwrap();
        assert!(read_by_hand(&path, 10_000, 64).is_err());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_folder_of_own_lessons_comes_back_as_it_was_written() {
        let folder = scratch("own-folder");
        let path = folder.join("own.txt");
        assert_eq!(read_own_folder(&path, 10_000).unwrap(), None);
        let lessons = folder.join("Meine Lektionen");
        write_own_folder(&path, Some(&lessons)).unwrap();
        assert_eq!(read_own_folder(&path, 10_000).unwrap(), Some(lessons));
        write_own_folder(&path, None).unwrap();
        assert_eq!(read_own_folder(&path, 10_000).unwrap(), None);
        std::fs::write(&path, "one\ntwo\n").unwrap();
        assert!(read_own_folder(&path, 10_000).is_err());
        let _ = std::fs::remove_dir_all(folder);
    }
}
