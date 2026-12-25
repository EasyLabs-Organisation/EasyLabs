//! The whole set of lessons and the glossary, checked as one.

use crate::{
    Condition, Glossary, LearnError, LearnLimits, Lesson, Origin, StepKind,
    builtin::{GLOSSARY, GLOSSARY_SOURCE, LESSONS},
    read::{read_builtin_lesson, read_glossary},
    validate::{check_glossary, check_terms, first_circle, unknown_prerequisite},
};
use easylabs_api::CommandRegistry;
use easylabs_ir::BlockId;
use std::collections::BTreeSet;

/// Every lesson and the glossary, checked as a whole.
///
/// The built-in content is read with [`Catalog::builtin`]. Own lessons from a folder join
/// with [`Catalog::load_own`]; they come after the built-in lessons and never replace one.
#[derive(Debug, Clone)]
pub struct Catalog {
    pub(crate) glossary: Glossary,
    pub(crate) lessons: Vec<Lesson>,
}

fn unknown_lesson(source: &str, index: usize, id: &str) -> LearnError {
    LearnError::UnknownReference {
        file: source.to_owned(),
        place: format!("requires[{index}]"),
        what: "lesson",
        id: id.to_owned(),
    }
}

impl Catalog {
    /// The lessons and the glossary that ship with this crate.
    pub fn builtin() -> Result<Self, LearnError> {
        Self::from_sources(GLOSSARY, &LESSONS)
    }

    /// Reads a glossary and lessons from the texts of their files and checks them as a
    /// whole: unique ids, references that lead somewhere, no circle among prerequisites.
    /// The lessons count as built in. Each lesson is given as (name of the file, text).
    pub fn from_sources(glossary: &str, lessons: &[(&str, &str)]) -> Result<Self, LearnError> {
        let glossary = read_glossary(GLOSSARY_SOURCE, glossary)?;
        check_glossary(GLOSSARY_SOURCE, &glossary)?;
        let mut read: Vec<Lesson> = Vec::with_capacity(lessons.len());
        for (source, text) in lessons {
            let lesson = read_builtin_lesson(source, text)?;
            if read.iter().any(|known| known.id == lesson.id) {
                return Err(LearnError::Duplicate {
                    file: (*source).to_owned(),
                    what: "lesson",
                    id: lesson.id,
                });
            }
            check_terms(source, &lesson, &glossary)?;
            read.push(lesson);
        }
        for ((source, _), lesson) in lessons.iter().zip(&read) {
            let exists = |id: &str| read.iter().any(|known| known.id == id);
            if let Some((index, id)) = unknown_prerequisite(lesson, exists) {
                return Err(unknown_lesson(source, index, id));
            }
        }
        if let Some(lessons) = first_circle(&read.iter().collect::<Vec<_>>()) {
            return Err(LearnError::PrerequisiteCycle { lessons });
        }
        Ok(Self {
            glossary,
            lessons: read,
        })
    }

    /// Every lesson: the built-in ones in their order, then the own ones in the order of
    /// their file names.
    pub fn lessons(&self) -> &[Lesson] {
        &self.lessons
    }

    /// The lesson with this id.
    pub fn lesson(&self, id: &str) -> Option<&Lesson> {
        self.lessons.iter().find(|lesson| lesson.id == id)
    }

    /// The glossary.
    pub fn glossary(&self) -> &Glossary {
        &self.glossary
    }

    /// The ids of the commands that the tasks of all lessons wait for, sorted, each once.
    pub fn commands_used(&self) -> Vec<&str> {
        let used: BTreeSet<&str> = self
            .lessons
            .iter()
            .flat_map(|lesson| &lesson.steps)
            .filter_map(|step| match &step.kind {
                StepKind::Task {
                    condition: Condition::CommandRan { command },
                    ..
                } => Some(command.as_str()),
                _ => None,
            })
            .collect();
        used.into_iter().collect()
    }

    /// Checks that every command a task waits for is in `registry`, the command registry of
    /// the app. Returns one problem per unknown command; empty if all are known.
    pub fn check_commands<Handler>(&self, registry: &CommandRegistry<Handler>) -> Vec<LearnError> {
        let mut problems = Vec::new();
        for lesson in &self.lessons {
            for (index, step) in lesson.steps.iter().enumerate() {
                if let StepKind::Task {
                    condition: Condition::CommandRan { command },
                    ..
                } = &step.kind
                    && registry.get(command).is_none()
                {
                    problems.push(LearnError::UnknownReference {
                        file: format!("lesson {}", lesson.id),
                        place: format!("steps[{index}].condition.command"),
                        what: "command",
                        id: command.clone(),
                    });
                }
            }
        }
        problems
    }

    /// Checks every block a task waits for, and every block the glossary explains, with
    /// `is_known`, which answers from the block registry of the app. Returns one problem per
    /// unknown block; empty if all are known.
    pub fn check_blocks(&self, is_known: impl Fn(&BlockId) -> bool) -> Vec<LearnError> {
        let mut problems = Vec::new();
        let mut unknown = |source: String, place: String, block: &BlockId| {
            if !is_known(block) {
                problems.push(LearnError::UnknownReference {
                    file: source,
                    place,
                    what: "block",
                    id: block.as_str().to_owned(),
                });
            }
        };
        for lesson in &self.lessons {
            for (index, step) in lesson.steps.iter().enumerate() {
                if let StepKind::Task {
                    condition: Condition::GraphHasBlock { block, .. },
                    ..
                } = &step.kind
                {
                    let place = format!("steps[{index}].condition.block");
                    unknown(format!("lesson {}", lesson.id), place, block);
                }
            }
        }
        for (index, entry) in self.glossary.entries.iter().enumerate() {
            for (at, block) in entry.blocks.iter().enumerate() {
                let place = format!("entries[{index}].blocks[{at}]");
                unknown(GLOSSARY_SOURCE.to_owned(), place, block);
            }
        }
        problems
    }

    /// Replaces the own lessons by those in `folder`; see [`crate::own`].
    pub fn load_own(
        &mut self,
        folder: &std::path::Path,
        limits: &LearnLimits,
    ) -> Result<OwnReport, LearnError> {
        let candidates = crate::own::read_folder(folder, limits)?;
        let built_in: Vec<Lesson> = self
            .lessons
            .iter()
            .filter(|lesson| lesson.origin == Origin::BuiltIn)
            .cloned()
            .collect();
        let (accepted, refused) = crate::own::admit(&built_in, &self.glossary, candidates);
        let added = accepted.iter().map(|lesson| lesson.id.clone()).collect();
        self.lessons = built_in;
        self.lessons.extend(accepted);
        Ok(OwnReport { added, refused })
    }
}

/// What became of the files in the folder of own lessons.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OwnReport {
    /// The ids of the lessons that were added, in the order of their file names.
    pub added: Vec<String>,
    /// The files that were refused, in the order of their names, each with the reason.
    pub refused: Vec<Refused>,
}

/// An own lesson file that was not added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The name of the file, without its folder.
    pub file: String,
    /// Why it was refused.
    pub error: LearnError,
}

/// The text of the built-in glossary file, for tests and tools that build their own
/// [`Catalog`] around it with [`Catalog::from_sources`].
pub fn builtin_glossary_source() -> &'static str {
    GLOSSARY
}
