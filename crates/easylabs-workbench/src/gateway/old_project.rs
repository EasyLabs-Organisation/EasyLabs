//! Taking a project of the earlier application over into a new one.

use super::ProjectInfo;
use crate::Msg;
pub use easylabs_legacy_import::{
    CopyPlan, FileOutcome, FileProblem, Handling, ImportReport, Migration, REPORT_FILE, ReportItem,
    SkippedEntry, Survey, SurveyEntry,
};
use std::path::PathBuf;

/// What a folder of the earlier application holds and what becomes of it: what the user sees
/// before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldProject {
    /// The old folder. It is only read.
    pub folder: PathBuf,
    /// Every file with its format and what is lost of it, and what was left out.
    pub survey: Survey,
    /// Which files are copied, and which are too large for it.
    pub plan: CopyPlan,
}

/// The state of a folder an old project may be taken over into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFolder {
    /// It is empty or does not exist yet.
    Free,
    /// It holds a take-over that stopped part way. The next one clears away what that one
    /// wrote and starts again.
    Unfinished,
}

/// An old project that was taken over.
#[derive(Debug, Clone, PartialEq)]
pub struct OldProjectTaken {
    /// What became of every old file. The same stands in the file [`REPORT_FILE`] of the new
    /// project.
    pub migration: Migration,
    /// The new project, open for reading only until the user approves it.
    pub project: ProjectInfo,
}

/// What a folder that does not open as a project may be instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoProject {
    /// A folder of the earlier application.
    OldProject,
    /// A new project whose take-over stopped part way.
    Unfinished,
    /// The new folder of a take-over that runs now, in another window or on the command line.
    Running,
    /// None of these, as far as a quick look tells.
    Unknown,
}

/// The part of its work a task on an old project is in, for the note of its progress. The
/// progress counts files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldProjectStage {
    /// The files of the old folder are looked for; how many there are is not known yet.
    Looking,
    /// Every old file is copied unchanged.
    Copying,
    /// New files are made of the old ones.
    Converting,
    /// The report and the project file are written.
    Finishing,
}

impl OldProjectStage {
    /// The note to report with the progress ([`TaskContext::report`](crate::TaskContext::report)),
    /// from the texts of `easylabs-i18n`.
    pub fn note(self) -> Msg {
        Msg::new(match self {
            Self::Looking => "legacy_import.stage_looking",
            Self::Copying => "legacy_import.stage_copying",
            Self::Converting => "legacy_import.stage_converting",
            Self::Finishing => "legacy_import.stage_finishing",
        })
    }
}
