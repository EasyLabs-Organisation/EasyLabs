//! Errors of the canvas.

use thiserror::Error;

/// What can go wrong when the canvas is set up. Each kind has a stable code
/// ([`ViewError::code`]). Drawing itself never fails: a missing text shows as a visible
/// marker, a missing colour as the colour of the theme in force.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ViewError {
    /// A source of texts is not a readable TOML table.
    #[error("the texts are not a readable table: {reason}")]
    TextSource {
        /// What the reader found.
        reason: String,
    },
    /// A value in a source of texts is not a text.
    #[error("the entry \"{key}\" of the texts is not a text")]
    NotText {
        /// The key of the entry.
        key: String,
    },
}

impl ViewError {
    /// The stable code of the error: `EL-GVIEW-001` and up.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::TextSource { .. } => "EL-GVIEW-001",
            Self::NotText { .. } => "EL-GVIEW-002",
        }
    }
}
