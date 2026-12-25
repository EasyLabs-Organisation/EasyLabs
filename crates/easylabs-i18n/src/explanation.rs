//! The explanation of an error: what happened, why, and what to do.

use std::fmt;

/// The explanation of an error code, in the language of the [`Translator`](crate::Translator)
/// that made it.
///
/// It has the three parts every error message of EasyLabs has: what happened, why it
/// happened, and what the person can do. The words are everyday language; technical
/// details of the error, if there are any, are not part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explanation {
    /// The code that was explained, as it was asked for.
    pub code: String,
    /// Whether the code has an entry of its own. If not, the three parts are the general
    /// message for unknown codes.
    pub known: bool,
    /// What happened.
    pub what: String,
    /// Why it happened.
    pub why: String,
    /// What to do about it.
    pub fix: String,
}

impl fmt::Display for Explanation {
    /// The three parts as three paragraphs, without labels. The labels are the texts
    /// `error_part.what`, `error_part.why` and `error_part.fix`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}\n\n{}\n\n{}", self.what, self.why, self.fix)
    }
}
