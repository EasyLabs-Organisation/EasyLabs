//! The rules a design can break.

use crate::{Role, ThemeKind};

/// One rule that design values break. [`DesignTokens::validate`](crate::DesignTokens::validate)
/// lists all of them at once, so that a design is corrected in one pass. Each kind has a
/// stable code for messages and documentation.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TokenFault {
    /// A colour does not stand out enough from its surface.
    #[error(
        "{theme}: {fg} on {bg} has a contrast of {ratio:.2}:1, at least {min:.2}:1 is required"
    )]
    Contrast {
        /// The theme the palette belongs to.
        theme: ThemeKind,
        /// The role that has to stand out.
        fg: Role,
        /// The role of the surface.
        bg: Role,
        /// The contrast the colours have.
        ratio: f32,
        /// The contrast the rule asks for in this theme.
        min: f32,
    },
    /// A surface that a contrast rule is measured against is translucent, so its colour on
    /// screen is not known.
    #[error("{theme}: {role} is translucent; a surface has to be opaque to be checked")]
    TranslucentBackground {
        /// The theme the palette belongs to.
        theme: ThemeKind,
        /// The role of the surface.
        role: Role,
    },
    /// A palette has fewer diagram series than the rule asks for.
    #[error("{theme}: plot_series has {found} colours, at least {min} are required")]
    TooFewPlotSeries {
        /// The theme the palette belongs to.
        theme: ThemeKind,
        /// How many colours the palette has.
        found: usize,
        /// How many it needs.
        min: usize,
    },
    /// A diagram series does not stand out enough from `pane_bg`.
    #[error(
        "{theme}: plot_series[{index}] has a contrast of {ratio:.2}:1 on pane_bg, \
         at least {min:.2}:1 is required"
    )]
    PlotSeriesContrast {
        /// The theme the palette belongs to.
        theme: ThemeKind,
        /// Place of the colour in `plot_series`, from 0.
        index: usize,
        /// The contrast the colour has.
        ratio: f32,
        /// The contrast the rule asks for.
        min: f32,
    },
    /// Controls would be smaller than a finger or a pointer can reliably hit.
    #[error("sizing.min_interactive is {found} px, at least {min} px is required")]
    InteractiveTooSmall {
        /// The value of the design.
        found: f32,
        /// The floor.
        min: f32,
    },
    /// Running text would be too small to read.
    #[error("typography.body.size is {found} px, at least {min} px is required")]
    BodyTooSmall {
        /// The value of the design.
        found: f32,
        /// The floor.
        min: f32,
    },
    /// A font file does not name its licence.
    #[error("typography.families.{family}[{index}] is a font file without a licence")]
    FontWithoutLicense {
        /// `proportional` or `monospace`.
        family: &'static str,
        /// Place of the font in the list, from 0.
        index: usize,
    },
    /// A font path is empty, absolute, names a drive, or leaves the folder of the crate.
    #[error("typography.families.{family}[{index}] has a path that is not inside the crate")]
    FontPathUnsafe {
        /// `proportional` or `monospace`.
        family: &'static str,
        /// Place of the font in the list, from 0.
        index: usize,
    },
    /// A family has no font at all.
    #[error("typography.families.{family} lists no font")]
    EmptyFontFamily {
        /// `proportional` or `monospace`.
        family: &'static str,
    },
    /// A length is not a finite number, or is negative, or is zero where it has to be positive.
    #[error(
        "{field} is {value}; a length has to be a finite number, not negative, and not zero where a size is needed"
    )]
    BadNumber {
        /// The name of the value, such as `spacing.m`.
        field: &'static str,
        /// The value of the design.
        value: f32,
    },
    /// The line of a kind of text is lower than its letters, so lines would overlap.
    #[error("{field} is {line_height}, lower than the size {size} of its letters")]
    LineTooLow {
        /// The name of the line height, such as `typography.body.line_height`.
        field: &'static str,
        /// The size of the letters.
        size: f32,
        /// The height of a line.
        line_height: f32,
    },
}

impl TokenFault {
    /// The stable code of this kind of fault.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Contrast { .. } => "EL-THEME-101",
            Self::TranslucentBackground { .. } => "EL-THEME-102",
            Self::TooFewPlotSeries { .. } => "EL-THEME-103",
            Self::PlotSeriesContrast { .. } => "EL-THEME-104",
            Self::InteractiveTooSmall { .. } => "EL-THEME-105",
            Self::BodyTooSmall { .. } => "EL-THEME-106",
            Self::FontWithoutLicense { .. } => "EL-THEME-107",
            Self::FontPathUnsafe { .. } => "EL-THEME-108",
            Self::EmptyFontFamily { .. } => "EL-THEME-109",
            Self::BadNumber { .. } => "EL-THEME-110",
            Self::LineTooLow { .. } => "EL-THEME-111",
        }
    }
}
