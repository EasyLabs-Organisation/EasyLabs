//! Progress: which steps a person has done, kept in a file of its own.
//!
//! # The file
//!
//! ```toml
//! schema_version = 1
//! completed = ["first-model"]
//!
//! [done]
//! first-model = ["start", "design", "data", "train"]
//! ```
//!
//! It holds ids and nothing else: no times, no names, no answers. It is written in one step
//! ([`easylabs_ir::write_atomic`]), so a crash leaves the old file or the new one.
//!
//! # When the lessons change
//!
//! Progress is recorded by the ids of lessons and steps, so it stays valid when a newer
//! version of the lessons changes texts. When steps are added or removed:
//!
//! - A step that was **added** is open. A lesson that was complete stays complete (it stays
//!   in `completed`, so lessons that build on it stay open); the new step is shown as open.
//! - A step that was **removed** no longer counts. Its record stays in the file, so that
//!   nothing is lost if it comes back. If every remaining step is done, the lesson counts as
//!   complete.
//! - Records of lessons that no longer exist stay in the file and are ignored.

use crate::{
    AppState, Catalog, ConditionStatus, Grade, LearnError, LearnLimits, Lesson, Opened,
    SCHEMA_VERSION, StepKind, decode::decode,
};
use easylabs_ir::{
    ReadError, RetryLimits, WriteError, WriteOptions, check_identifier, look_patiently,
    read_bounded, rename_file, write_atomic,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// How a lesson stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessonStatus {
    /// No step is done.
    NotStarted,
    /// Some steps are done.
    InProgress {
        /// The steps of the current lesson that are done.
        done: usize,
        /// The steps of the current lesson.
        total: usize,
    },
    /// The lesson is complete.
    Completed {
        /// Steps a newer version added after the lesson was completed and that are not done.
        open: usize,
    },
}

/// The progress file as it is written.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgressFile {
    schema_version: i64,
    completed: BTreeSet<String>,
    done: BTreeMap<String, BTreeSet<String>>,
}

/// Which steps are done and which lessons are complete.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Progress {
    completed: BTreeSet<String>,
    done: BTreeMap<String, BTreeSet<String>>,
}

/// What a progress file looks like to the reader: missing, readable, or damaged.
fn read_file(path: &Path, limits: &LearnLimits) -> Result<Option<Progress>, LearnError> {
    let damaged = |detail: String| LearnError::ProgressDamaged { detail };
    let bytes = match read_bounded(path, limits.max_file_bytes) {
        Ok(bytes) => bytes,
        // Only a file that is surely missing is empty progress: one another window saves
        // right now, or one that cannot be reached, would be replaced later.
        Err(error @ ReadError::File { .. }) => match look_patiently(path) {
            Err(look) if look.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(damaged(error.to_string())),
            Ok(_) => read_bounded(path, limits.max_file_bytes)
                .map_err(|error| damaged(error.to_string()))?,
        },
        Err(error) => return Err(damaged(error.to_string())),
    };
    let text = std::str::from_utf8(&bytes)
        .map_err(|error| damaged(format!("the file is not UTF-8 text: {error}")))?;
    Progress::from_toml(text, limits).map(Some)
}

impl Progress {
    /// No step done.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads progress from the text of a progress file. A file of another schema version is
    /// refused with its own code; every other fault is [`LearnError::ProgressDamaged`].
    pub fn from_toml(text: &str, limits: &LearnLimits) -> Result<Self, LearnError> {
        let damaged = |detail: String| LearnError::ProgressDamaged { detail };
        if u64::try_from(text.len()).unwrap_or(u64::MAX) > limits.max_file_bytes {
            return Err(damaged(format!(
                "the file is larger than {} bytes",
                limits.max_file_bytes
            )));
        }
        let file: ProgressFile = match decode("progress", text) {
            Ok(file) => file,
            Err(error @ LearnError::UnsupportedVersion { .. }) => return Err(error),
            Err(error) => return Err(damaged(error.to_string())),
        };
        let check = |id: &str| {
            check_identifier(id, limits.max_identifier_bytes).map_err(|fault| {
                damaged(format!(
                    "\"{}\" is not an id: {fault}",
                    crate::decode::printable(id)
                ))
            })
        };
        for id in &file.completed {
            check(id)?;
        }
        for (lesson, steps) in &file.done {
            check(lesson)?;
            for step in steps {
                check(step)?;
            }
        }
        Ok(Self {
            completed: file.completed,
            done: file.done,
        })
    }

    /// The text of the progress file.
    pub fn to_toml(&self) -> Result<String, LearnError> {
        let file = ProgressFile {
            schema_version: i64::from(SCHEMA_VERSION),
            completed: self.completed.clone(),
            done: self.done.clone(),
        };
        toml::to_string(&file).map_err(|error| LearnError::ProgressDamaged {
            detail: format!("the progress cannot be written: {error}"),
        })
    }

    /// Reads the progress file at `path`. A file that does not exist is empty progress; a
    /// file that cannot be used is an error, and the file is left as it is.
    pub fn load(path: &Path, limits: &LearnLimits) -> Result<Self, LearnError> {
        Ok(read_file(path, limits)?.unwrap_or_default())
    }

    /// Writes the progress file at `path` in one step.
    ///
    /// If a file is there that cannot be read as progress, it is not replaced: the call
    /// fails with [`LearnError::WouldReplaceDamaged`]. Move it out of the way with
    /// [`Progress::set_aside`] first, so that nothing is lost.
    pub fn save(&self, path: &Path, limits: &LearnLimits) -> Result<(), LearnError> {
        if let Err(error) = read_file(path, limits) {
            return Err(LearnError::WouldReplaceDamaged {
                detail: error.to_string(),
            });
        }
        let text = self.to_toml()?;
        write_atomic(path, text.as_bytes(), WriteOptions { overwrite: true })?;
        Ok(())
    }

    /// Renames the file at `path` to a free name beside it, `<name>.damaged-<n>`, and gives
    /// that name. Nothing is deleted, and nothing is replaced: a name that is taken, also
    /// by another program a moment before and also on a file system without hard links,
    /// makes the next number be tried ([`easylabs_ir::rename_file`]). If the move cannot
    /// be finished, the file stays where it was.
    pub fn set_aside(path: &Path) -> Result<PathBuf, LearnError> {
        let fail = |detail: String| LearnError::File {
            file: "the progress file".to_owned(),
            detail,
        };
        let name = path
            .file_name()
            .ok_or_else(|| fail("the path does not name a file".to_owned()))?
            .to_string_lossy()
            .into_owned();
        let mut number: u32 = 1;
        loop {
            let target = path.with_file_name(format!("{name}.damaged-{number}"));
            let keep = WriteOptions { overwrite: false };
            match rename_file(path, &target, keep, &RetryLimits::default()) {
                Ok(()) => return Ok(target),
                Err(WriteError::Exists { .. }) => {}
                Err(error) => return Err(fail(error.to_string())),
            }
            number = number
                .checked_add(1)
                .ok_or_else(|| fail("no free name was found".to_owned()))?;
        }
    }

    /// Whether the step `step` of the lesson `lesson` is recorded as done.
    pub fn is_step_done(&self, lesson: &str, step: &str) -> bool {
        self.done
            .get(lesson)
            .is_some_and(|steps| steps.contains(step))
    }

    /// Whether `lesson` is complete: it was completed once, or every one of its current
    /// steps is done.
    pub fn is_completed(&self, lesson: &Lesson) -> bool {
        self.completed.contains(&lesson.id)
            || lesson
                .steps
                .iter()
                .all(|step| self.is_step_done(&lesson.id, &step.id))
    }

    /// How `lesson` stands.
    pub fn status(&self, lesson: &Lesson) -> LessonStatus {
        let total = lesson.steps.len();
        let done = lesson
            .steps
            .iter()
            .filter(|step| self.is_step_done(&lesson.id, &step.id))
            .count();
        if self.is_completed(lesson) {
            LessonStatus::Completed { open: total - done }
        } else if done == 0 {
            LessonStatus::NotStarted
        } else {
            LessonStatus::InProgress { done, total }
        }
    }

    /// The first step of `lesson` that is not done.
    pub fn next_step<'a>(&self, lesson: &'a Lesson) -> Option<&'a crate::Step> {
        lesson
            .steps
            .iter()
            .find(|step| !self.is_step_done(&lesson.id, &step.id))
    }

    /// Removes every record of the lesson `lesson`, so that it starts over.
    pub fn forget(&mut self, lesson: &str) {
        self.completed.remove(lesson);
        self.done.remove(lesson);
    }

    /// The lesson and step, if they exist, the lesson is open, and the step is of the kind
    /// `expected` names.
    fn find<'a>(
        catalog: &'a Catalog,
        lesson: &str,
        step: &str,
        progress: &Self,
        expected: &'static [&'static str],
    ) -> Result<(&'a Lesson, &'a crate::Step), LearnError> {
        let found = catalog
            .lesson(lesson)
            .ok_or_else(|| LearnError::UnknownLesson {
                lesson: lesson.to_owned(),
            })?;
        let missing: Vec<String> = catalog
            .missing_prerequisites(found, progress)
            .into_iter()
            .map(|required| required.id.clone())
            .collect();
        if !missing.is_empty() {
            return Err(LearnError::Locked {
                lesson: lesson.to_owned(),
                missing,
            });
        }
        let step_found = found.step(step).ok_or_else(|| LearnError::UnknownStep {
            lesson: lesson.to_owned(),
            step: step.to_owned(),
        })?;
        let kind = step_found.kind.name();
        if !expected.contains(&kind) {
            return Err(LearnError::WrongStepKind {
                lesson: lesson.to_owned(),
                step: step.to_owned(),
                expected: expected.first().copied().unwrap_or("another kind"),
                found: kind,
            });
        }
        Ok((found, step_found))
    }

    /// Records a step as done, and the lesson as complete once all its steps are.
    fn record(&mut self, lesson: &Lesson, step: &str) {
        self.done
            .entry(lesson.id.clone())
            .or_default()
            .insert(step.to_owned());
        if lesson
            .steps
            .iter()
            .all(|step| self.is_step_done(&lesson.id, &step.id))
        {
            self.completed.insert(lesson.id.clone());
        }
    }

    /// Confirms a step that is read: an explanation or a list of glossary entries.
    pub fn confirm(
        &mut self,
        catalog: &Catalog,
        lesson: &str,
        step: &str,
    ) -> Result<(), LearnError> {
        let (found, _) = Self::find(catalog, lesson, step, self, &["explain", "terms"])?;
        self.record(found, step);
        Ok(())
    }

    /// Checks the condition of a task against the app, and records the task as done if it
    /// holds. A task that was done stays done, even if its condition no longer holds.
    pub fn check_task(
        &mut self,
        catalog: &Catalog,
        lesson: &str,
        step: &str,
        app: &dyn AppState,
    ) -> Result<ConditionStatus, LearnError> {
        let (found, step_found) = Self::find(catalog, lesson, step, self, &["task"])?;
        let StepKind::Task { condition, .. } = &step_found.kind else {
            return Ok(ConditionStatus::Unknown);
        };
        let status = condition.evaluate(app);
        if status == ConditionStatus::Met {
            self.record(found, step);
        }
        Ok(status)
    }

    /// Checks the task `step` of `lesson` like [`Progress::check_task`], counting only what
    /// happened since the step was opened, as `opened` recorded it
    /// ([`Condition::evaluate_since`](crate::Condition::evaluate_since)); records it if it
    /// holds.
    pub fn check_task_since(
        &mut self,
        catalog: &Catalog,
        lesson: &str,
        step: &str,
        app: &dyn AppState,
        opened: &Opened,
    ) -> Result<ConditionStatus, LearnError> {
        let (found, step_found) = Self::find(catalog, lesson, step, self, &["task"])?;
        let StepKind::Task { condition, .. } = &step_found.kind else {
            return Ok(ConditionStatus::Unknown);
        };
        let status = condition.evaluate_since(app, opened);
        if status == ConditionStatus::Met {
            self.record(found, step);
        }
        Ok(status)
    }

    /// Records a task as done without checking its condition, because the person says they
    /// did it: for a task whose condition the app cannot check yet. Like every other step,
    /// only a task of an open lesson can be recorded. That it was ticked off by hand is not
    /// kept here; an app that shows it keeps its own note.
    pub fn confirm_by_hand(
        &mut self,
        catalog: &Catalog,
        lesson: &str,
        step: &str,
    ) -> Result<(), LearnError> {
        let (found, _) = Self::find(catalog, lesson, step, self, &["task"])?;
        self.record(found, step);
        Ok(())
    }

    /// Grades the chosen answers of a question, counted from 0, and records the question as
    /// done if exactly the right ones were chosen. Which answers were chosen is not kept.
    pub fn answer(
        &mut self,
        catalog: &Catalog,
        lesson: &str,
        step: &str,
        chosen: &[usize],
    ) -> Result<Grade, LearnError> {
        let (found, step_found) = Self::find(catalog, lesson, step, self, &["question"])?;
        let StepKind::Question(question) = &step_found.kind else {
            return Err(LearnError::UnknownStep {
                lesson: lesson.to_owned(),
                step: step.to_owned(),
            });
        };
        let grade = question.grade(chosen)?;
        if grade.passed {
            self.record(found, step);
        }
        Ok(grade)
    }
}
