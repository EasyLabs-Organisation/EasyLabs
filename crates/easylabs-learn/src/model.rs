//! Lessons and the glossary as the rest of the program sees them: read, checked, complete in
//! both languages.

use crate::{Condition, LearnError, Text};
use easylabs_ir::BlockId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Where a lesson comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    /// It ships with EasyLabs.
    BuiltIn,
    /// A person put it into the folder of own lessons. It is shown as "own" and cannot
    /// replace a built-in lesson.
    Own,
}

/// Where in the window a step takes place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// The area Start.
    Start,
    /// The area Design.
    Design,
    /// The area Data.
    Data,
    /// The area Train.
    Train,
    /// The area Compare.
    Compare,
    /// The area Library.
    Library,
    /// The window "Try it".
    TryOut,
    /// Not in the window: with pencil and paper.
    Paper,
}

impl Place {
    /// The key of the name of this place in the texts of `easylabs-i18n`, such as
    /// `area.train`. Paper has no key there yet.
    pub fn text_key(self) -> Option<&'static str> {
        match self {
            Self::Start => Some("area.start"),
            Self::Design => Some("area.design"),
            Self::Data => Some("area.data"),
            Self::Train => Some("area.train"),
            Self::Compare => Some("area.compare"),
            Self::Library => Some("area.library"),
            Self::TryOut => Some("window.try_out"),
            Self::Paper => None,
        }
    }
}

/// One answer to a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The answer.
    pub text: Text,
    /// Whether it is right.
    pub correct: bool,
    /// Why it is right or wrong; shown after the question was answered. That it is right or
    /// wrong is said before it, so the reason begins with the why.
    pub reason: Text,
}

/// A question that checks understanding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The question.
    pub text: Text,
    /// How many of the answers are right. The reader checks that exactly this many are.
    pub correct_answers: usize,
    /// The answers, at least two, at least one of them wrong.
    pub answers: Vec<Answer>,
}

/// The result of answering a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grade {
    /// Whether exactly the right answers were chosen.
    pub passed: bool,
    /// The chosen answers that are wrong, in rising order.
    pub chosen_wrong: Vec<usize>,
    /// The right answers that were not chosen, in rising order.
    pub missed: Vec<usize>,
}

impl Question {
    /// Grades the chosen answers, counted from 0. Choosing an answer twice counts once.
    pub fn grade(&self, chosen: &[usize]) -> Result<Grade, LearnError> {
        let count = self.answers.len();
        if let Some(index) = chosen.iter().find(|index| **index >= count) {
            return Err(LearnError::NoSuchAnswer {
                index: *index,
                count,
            });
        }
        let chosen: BTreeSet<usize> = chosen.iter().copied().collect();
        let right = |index: &usize| {
            self.answers
                .get(*index)
                .is_some_and(|answer| answer.correct)
        };
        let chosen_wrong: Vec<usize> = chosen
            .iter()
            .copied()
            .filter(|index| !right(index))
            .collect();
        let missed: Vec<usize> = (0..count)
            .filter(|index| right(index) && !chosen.contains(index))
            .collect();
        Ok(Grade {
            passed: chosen_wrong.is_empty() && missed.is_empty(),
            chosen_wrong,
            missed,
        })
    }
}

/// What a step is, and how it is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepKind {
    /// Text to read. It is done when the person confirms it.
    Explain {
        /// The text.
        text: Text,
    },
    /// Glossary entries worth reading now. Done when the person confirms it.
    Terms {
        /// An optional introduction.
        text: Option<Text>,
        /// The ids of the glossary entries.
        terms: Vec<String>,
    },
    /// Something to do in the window. It is done when its condition holds.
    Task {
        /// What to do.
        text: Text,
        /// How the program tells that it was done.
        condition: Condition,
    },
    /// A question. It is done when exactly the right answers are chosen.
    Question(Question),
}

impl StepKind {
    /// The name of the kind as it is written in a file: `explain`, `terms`, `task`,
    /// `question`.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Explain { .. } => "explain",
            Self::Terms { .. } => "terms",
            Self::Task { .. } => "task",
            Self::Question(_) => "question",
        }
    }
}

/// One step of a lesson.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The id, unique within the lesson. Progress is recorded under it, so it stays the same
    /// when the text of the step changes.
    pub id: String,
    /// Where in the window the step takes place, if anywhere in particular.
    pub place: Option<Place>,
    /// What the step is.
    pub kind: StepKind,
}

/// A lesson.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lesson {
    /// The id, unique among all lessons.
    pub id: String,
    /// Where the lesson comes from.
    pub origin: Origin,
    /// The title.
    pub title: Text,
    /// The goal in one sentence.
    pub goal: Text,
    /// What a person can do after the lesson.
    pub outcomes: Vec<Text>,
    /// What a person needs before starting.
    pub needs: Text,
    /// The ids of the lessons that have to be complete first.
    pub requires: Vec<String>,
    /// The steps, in order.
    pub steps: Vec<Step>,
}

impl Lesson {
    /// The step with this id.
    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|step| step.id == id)
    }

    /// The places in the window where the steps of the lesson take place, each once, in the
    /// order they first appear. Paper is left out, because it needs nothing from the window.
    pub fn places(&self) -> Vec<Place> {
        let mut places = Vec::new();
        for place in self.steps.iter().filter_map(|step| step.place) {
            if place != Place::Paper && !places.contains(&place) {
                places.push(place);
            }
        }
        places
    }

    /// The places of the lesson that the window cannot show yet, in the order of
    /// [`Lesson::places`]; `ready` says whether the window has built a place.
    ///
    /// A lesson with such places can only be read as a preview there: the window says so,
    /// and its tasks can be ticked off by hand.
    pub fn missing_places(&self, ready: impl Fn(Place) -> bool) -> Vec<Place> {
        self.places()
            .into_iter()
            .filter(|place| !ready(*place))
            .collect()
    }
}

/// A topic the glossary entries are grouped by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The id.
    pub id: String,
    /// The name of the topic.
    pub title: Text,
}

/// One entry of the glossary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlossaryEntry {
    /// The id, unique in the glossary.
    pub id: String,
    /// The id of its group.
    pub group: String,
    /// The word that is explained.
    pub term: Text,
    /// One sentence in everyday language.
    pub summary: Text,
    /// A few sentences with more detail.
    pub detail: Text,
    /// The ids of related entries.
    pub see_also: Vec<String>,
    /// The blocks this entry explains, for "What is this?" on a block.
    pub blocks: Vec<BlockId>,
    /// The error codes this entry explains, for "What is this?" on an error.
    pub codes: Vec<String>,
}

/// The glossary: topics and entries, in the order they are shown.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Glossary {
    /// The topics.
    pub groups: Vec<Group>,
    /// The entries.
    pub entries: Vec<GlossaryEntry>,
}

impl Glossary {
    /// The entry with this id.
    pub fn entry(&self, id: &str) -> Option<&GlossaryEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// The group with this id.
    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(word: &str) -> Text {
        Text::new(word.to_owned(), word.to_owned())
    }

    fn question(rights: &[bool]) -> Question {
        Question {
            text: text("?"),
            correct_answers: rights.iter().filter(|right| **right).count(),
            answers: rights
                .iter()
                .map(|correct| Answer {
                    text: text("a"),
                    correct: *correct,
                    reason: text("r"),
                })
                .collect(),
        }
    }

    #[test]
    fn a_question_with_two_right_answers_needs_both() {
        let question = question(&[true, false, true]);
        let one = question.grade(&[0]).expect("graded");
        assert!(!one.passed);
        assert_eq!(one.missed, [2]);
        let both = question.grade(&[2, 0]).expect("graded");
        assert!(both.passed);
        let none = question.grade(&[]).expect("graded");
        assert_eq!(none.missed, [0, 2]);
        assert!(question.grade(&[3]).is_err());
    }

    #[test]
    fn every_place_but_paper_has_a_text_key() {
        assert_eq!(Place::Train.text_key(), Some("area.train"));
        assert_eq!(Place::TryOut.text_key(), Some("window.try_out"));
        assert_eq!(Place::Paper.text_key(), None);
    }
}
