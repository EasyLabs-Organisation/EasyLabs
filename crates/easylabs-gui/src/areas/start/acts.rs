//! What the person asks for while a page of the area Start is drawn, done after the frame.

use super::ShellRequest;
use std::path::PathBuf;

/// A step of a lesson: the lesson and the index of the step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonPlace {
    /// The id of the lesson.
    pub lesson: String,
    /// The index of the step, counted from 0.
    pub step: usize,
}

/// What the person asked for while a page was drawn; done after the frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Show the overview.
    ShowOverview,
    /// Go on with the project in this folder: open it, unless it is open, and show its model.
    ContinueProject(PathBuf),
    /// Open a lesson at its first open step.
    OpenLesson(String),
    /// Show another step of the lesson shown.
    Step(usize),
    /// Go back to a step of a lesson.
    BackToLesson(LessonPlace),
    /// Record an explanation or a list of words as read.
    Confirm {
        /// The lesson.
        lesson: String,
        /// The step.
        step: String,
        /// Whether to show the next step afterwards.
        next: bool,
    },
    /// Make a project from the first template, as a task of a lesson asks for: the question
    /// what it is to be called comes over the lesson.
    MakeModel,
    /// Record a task whose condition holds.
    Record {
        /// The lesson.
        lesson: String,
        /// The step.
        step: String,
    },
    /// Let the open project count for a task of the first lesson.
    TakeProject {
        /// The lesson.
        lesson: String,
        /// The step.
        step: String,
    },
    /// Count the finished runs of the open project.
    CountRuns {
        /// Count again even when the count is known.
        again: bool,
    },
    /// Tick a task off by hand.
    ByHand {
        /// The lesson.
        lesson: String,
        /// The step.
        step: String,
    },
    /// Grade the chosen answers of a question.
    Answer {
        /// The lesson.
        lesson: String,
        /// The step.
        step: String,
        /// The answers chosen, counted from 0.
        chosen: Vec<usize>,
    },
    /// Forget everything done in a lesson.
    StartOver(String),
    /// Show the glossary, at an entry, coming from a lesson.
    OpenGlossary {
        /// The entry to show.
        entry: Option<String>,
        /// The step of the lesson to go back to.
        back: Option<LessonPlace>,
    },
    /// Show another entry of the glossary.
    GlossaryEntry(String),
    /// Let the person choose the folder of own lessons.
    ChooseOwnFolder,
    /// Read the own lessons again.
    ReadOwnAgain,
    /// Stop using the folder of own lessons.
    StopOwnFolder,
    /// Put damaged files of the progress aside.
    SetAside,
    /// Ask the window frame for something.
    Shell(ShellRequest),
}
