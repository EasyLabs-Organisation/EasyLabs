//! Own lessons: files a person puts into a folder. They are untrusted input.
//!
//! The rules:
//!
//! - Only files directly in the folder whose name ends in `.toml` are lessons. Folders and
//!   other files are passed over; a link is refused, because it could lead anywhere.
//! - If the folder holds more lesson files than [`LearnLimits::max_files`], nothing is read.
//! - Each file is read on its own, under the limits of the caller. A broken file is refused
//!   with its reason; the others are still read.
//! - An own lesson may not have the id of a built-in lesson, nor of an own lesson in a file
//!   whose name comes earlier.
//! - Its prerequisites may be built-in or own lessons. One whose prerequisites cannot all be
//!   added, or form a circle, is refused.
//! - A folder that does not exist holds no lessons.

use crate::{
    Glossary, LearnError, LearnLimits, Lesson, Refused, read_lesson,
    validate::{check_terms, circle_from},
};
use easylabs_ir::{ReadError, read_bounded};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

/// One file of the folder: its name and either the lesson read from it or why it was not.
pub(crate) type Candidate = (String, Result<Lesson, LearnError>);

fn file_error(source: &str, detail: impl Into<String>) -> LearnError {
    LearnError::File {
        file: source.to_owned(),
        detail: detail.into(),
    }
}

/// Reads every lesson file of `folder`, sorted by name. Fails as a whole only if the folder
/// cannot be listed or holds too many lesson files.
pub(crate) fn read_folder(
    folder: &Path,
    limits: &LearnLimits,
) -> Result<Vec<Candidate>, LearnError> {
    const FOLDER: &str = "the folder of own lessons";
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(folder, &error) => return Ok(Vec::new()),
        Err(error) => return Err(file_error(FOLDER, error.to_string())),
    };
    let mut files: Vec<(String, Option<std::path::PathBuf>)> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| file_error(FOLDER, error.to_string()))?;
        let path = entry.path();
        let lossy = entry.file_name().to_string_lossy().into_owned();
        if !lossy.to_ascii_lowercase().ends_with(".toml") {
            continue;
        }
        let kind = entry
            .file_type()
            .map_err(|error| file_error(&lossy, error.to_string()))?;
        if kind.is_dir() {
            continue;
        }
        files.push((lossy, kind.is_file().then_some(path)));
        if files.len() > limits.max_files {
            return Err(LearnError::TooManyFiles {
                limit: limits.max_files,
            });
        }
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(files
        .into_iter()
        .map(|(name, path)| {
            let lesson = match path {
                None => Err(file_error(
                    &name,
                    "it is a link, and links are not followed",
                )),
                Some(path) => read_file(&name, &path, limits),
            };
            (name, lesson)
        })
        .collect())
}

fn read_file(name: &str, path: &Path, limits: &LearnLimits) -> Result<Lesson, LearnError> {
    let bytes = read_bounded(path, limits.max_file_bytes).map_err(|error| match error {
        ReadError::TooLarge { .. } => LearnError::TooLarge {
            file: name.to_owned(),
            place: "the file".to_owned(),
            found: limits.max_file_bytes.saturating_add(1),
            limit: limits.max_file_bytes,
        },
        other => file_error(name, other.to_string()),
    })?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|error| file_error(name, format!("the file is not UTF-8 text: {error}")))?;
    read_lesson(name, text, limits)
}

/// Decides which of the read lessons join the built-in ones. Returns the added lessons in
/// file order and the refused files with their reasons, in file order.
pub(crate) fn admit(
    built_in: &[Lesson],
    glossary: &Glossary,
    candidates: Vec<Candidate>,
) -> (Vec<Lesson>, Vec<Refused>) {
    let mut refused: Vec<Refused> = Vec::new();
    let mut waiting: Vec<(String, Lesson)> = Vec::new();
    for (file, lesson) in candidates {
        let checked = lesson.and_then(|lesson| {
            if built_in.iter().any(|known| known.id == lesson.id) {
                return Err(LearnError::ShadowsBuiltIn {
                    file: file.clone(),
                    id: lesson.id,
                });
            }
            if waiting.iter().any(|(_, known)| known.id == lesson.id) {
                return Err(LearnError::Duplicate {
                    file: file.clone(),
                    what: "lesson",
                    id: lesson.id,
                });
            }
            check_terms(&file, &lesson, glossary)?;
            Ok(lesson)
        });
        match checked {
            Ok(lesson) => waiting.push((file, lesson)),
            Err(error) => refused.push(Refused { file, error }),
        }
    }

    // Add lessons whose prerequisites are all present, until no more can be added.
    let mut present: BTreeSet<String> = built_in.iter().map(|lesson| lesson.id.clone()).collect();
    let mut added = vec![false; waiting.len()];
    loop {
        let mut changed = false;
        for (index, (_, lesson)) in waiting.iter().enumerate() {
            if !added[index] && lesson.requires.iter().all(|id| present.contains(id)) {
                added[index] = true;
                present.insert(lesson.id.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // What is left needs a lesson that is missing, refused, or part of a circle.
    let left: BTreeMap<&str, Vec<&str>> = waiting
        .iter()
        .zip(&added)
        .filter(|(_, added)| !**added)
        .map(|((_, lesson), _)| {
            let needs = lesson
                .requires
                .iter()
                .map(String::as_str)
                .filter(|id| !present.contains(*id))
                .collect();
            (lesson.id.as_str(), needs)
        })
        .collect();
    let mut problems: Vec<(String, LearnError)> = Vec::new();
    for ((file, lesson), was_added) in waiting.iter().zip(&added) {
        if *was_added {
            continue;
        }
        let missing = lesson
            .requires
            .iter()
            .enumerate()
            .find(|(_, id)| !present.contains(*id) && !left.contains_key(id.as_str()));
        let error = match (missing, circle_from(&lesson.id, &left)) {
            (None, Some(lessons)) => LearnError::PrerequisiteCycle { lessons },
            (Some((index, id)), _) => unknown_requirement(file, index, id),
            (None, None) => {
                let (index, id) = lesson
                    .requires
                    .iter()
                    .enumerate()
                    .find(|(_, id)| !present.contains(*id))
                    .map_or((0, ""), |(index, id)| (index, id.as_str()));
                unknown_requirement(file, index, id)
            }
        };
        problems.push((file.clone(), error));
    }
    refused.extend(
        problems
            .into_iter()
            .map(|(file, error)| Refused { file, error }),
    );
    refused.sort_by(|left, right| left.file.cmp(&right.file));
    let accepted = waiting
        .into_iter()
        .zip(added)
        .filter(|(_, added)| *added)
        .map(|((_, lesson), _)| lesson)
        .collect();
    (accepted, refused)
}

fn unknown_requirement(file: &str, index: usize, id: &str) -> LearnError {
    LearnError::UnknownReference {
        file: file.to_owned(),
        place: format!("requires[{index}]"),
        what: "lesson that can be added",
        id: id.to_owned(),
    }
}
