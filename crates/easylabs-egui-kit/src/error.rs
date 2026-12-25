//! Errors of the kit.

use thiserror::Error;

/// What can go wrong in the kit. Each kind has a stable code ([`KitError::code`]).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum KitError {
    /// A display setting of the user lies outside its range.
    #[error("the {setting} of {value} % is outside {min} % to {max} %")]
    SettingOutOfRange {
        /// Which setting: `density`, `corner rounding` or `text size`.
        setting: &'static str,
        /// The percentage that was asked for.
        value: u16,
        /// The smallest percentage.
        min: u16,
        /// The largest percentage.
        max: u16,
    },
    /// The design values name a font file. The kit draws only with the built-in fonts until
    /// font files are embedded; the built-in font stands in for it.
    #[error("the font file {path} is not embedded; the built-in font is used instead")]
    FontFileNotEmbedded {
        /// The path of the font file as the design values give it.
        path: String,
    },
}

impl KitError {
    /// The stable code of the error: `EL-KIT-001` and up.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::SettingOutOfRange { .. } => "EL-KIT-001",
            Self::FontFileNotEmbedded { .. } => "EL-KIT-002",
        }
    }
}
