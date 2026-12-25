//! How large own lesson files and the progress file may be.

use serde::{Deserialize, Serialize};

/// The bounds for reading files that come from the user: own lessons and the progress file.
///
/// No bound is built into this crate; the caller chooses the values, for example from the
/// safety profile of the project. The built-in content is checked by the tests of this
/// crate and is not held to these bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearnLimits {
    /// The largest size of one file in bytes: an own lesson or the progress file.
    pub max_file_bytes: u64,
    /// The largest number of lesson files in the folder of own lessons.
    pub max_files: usize,
    /// The largest number of steps of one lesson.
    pub max_steps: usize,
    /// The largest number of answers of one question.
    pub max_answers: usize,
    /// The largest number of entries of any other list in a lesson: prerequisites, outcomes,
    /// glossary terms of a step.
    pub max_list_entries: usize,
    /// The largest length of one text in one language, in bytes.
    pub max_text_bytes: usize,
    /// The largest length of an identifier in bytes: a lesson, step, command or block name.
    pub max_identifier_bytes: usize,
}
