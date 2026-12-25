//! Why design values were refused.

use crate::TokenFault;

/// The number of characters of refused text that an error repeats.
pub const PREVIEW_CHARACTERS: usize = 32;

/// Why design values, a colour or a size setting were refused. Each kind has a stable code
/// for messages and documentation.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ThemeError {
    /// The text is not a design file: it is not TOML, or a field is missing, unknown or of
    /// the wrong kind, or a colour in it is malformed, or the text is too large.
    #[error("the design file is not valid: {detail}")]
    Format {
        /// What was found and what was expected, with its place in the file.
        detail: String,
    },
    /// The text is not a colour of the form `#RRGGBB` or `#RRGGBBAA`.
    #[error("\"{text}\" is not a colour; write #RRGGBB or #RRGGBBAA with hexadecimal digits")]
    Colour {
        /// The refused text, shortened to [`PREVIEW_CHARACTERS`] characters.
        text: String,
    },
    /// A size setting is outside the range the interface supports.
    #[error("a size of {percent}% is not supported; choose {min}% to {max}%")]
    ScaleOutOfRange {
        /// The refused percentage.
        percent: u16,
        /// The smallest supported percentage.
        min: u16,
        /// The largest supported percentage.
        max: u16,
    },
    /// The file was read, but its values break rules of the design.
    #[error("the design values break {} rule(s), the first: {}", .faults.len(), first(.faults))]
    Invalid {
        /// Every rule that is broken, in the order of [`DesignTokens::validate`](crate::DesignTokens::validate).
        faults: Vec<TokenFault>,
    },
    /// The file was written for another version of the format.
    #[error(
        "the design file has schema version {found}, this build reads version {supported}; \
         a newer file needs a newer EasyLabs"
    )]
    UnsupportedSchemaVersion {
        /// The version the file states.
        found: u32,
        /// The version this build reads.
        supported: u32,
    },
    /// The file could not be opened or read, or it is too large.
    #[error("the design file could not be read: {detail}")]
    File {
        /// What the operating system or the reader said.
        detail: String,
    },
}

impl ThemeError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Format { .. } => "EL-THEME-001",
            Self::Colour { .. } => "EL-THEME-002",
            Self::ScaleOutOfRange { .. } => "EL-THEME-003",
            Self::Invalid { .. } => "EL-THEME-004",
            Self::UnsupportedSchemaVersion { .. } => "EL-THEME-005",
            Self::File { .. } => "EL-THEME-006",
        }
    }
}

/// The first fault as text, for the message of [`ThemeError::Invalid`].
fn first(faults: &[TokenFault]) -> String {
    faults.first().map(ToString::to_string).unwrap_or_default()
}
