//! The whole set of design values and the ways to read it.

use crate::{
    Motion, Palette, Palettes, Radius, Sizing, Spacing, Strokes, ThemeError, ThemeKind, Typography,
};
use easylabs_ir::{check_toml_levels, read_bounded, short_message};
use serde::Deserialize;
use std::path::Path;

/// The version of the token file this build reads.
pub const TOKENS_SCHEMA_VERSION: u32 = 1;

/// The largest token file, in bytes. The real file is a few kilobytes.
pub const MAX_TOKEN_BYTES: usize = 256 * 1024;

/// The set of values that comes with the program.
const BUILTIN: &str = include_str!("../tokens/tokens.toml");

/// All design values of the interface: colours by role for three themes, type, distances,
/// sizes and motion. Code asks for roles and never holds a colour or a size of its own.
///
/// A value of this type that came from [`DesignTokens::from_toml`], [`DesignTokens::load`]
/// or [`DesignTokens::builtin`] has passed [`DesignTokens::validate`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignTokens {
    /// The version of the file format, [`TOKENS_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The colours of the three themes.
    pub palettes: Palettes,
    /// Distances between things.
    pub spacing: Spacing,
    /// Radii of rounded corners.
    pub radius: Radius,
    /// Widths of lines.
    pub stroke: Strokes,
    /// Sizes of text and the fonts.
    pub typography: Typography,
    /// Sizes of elements.
    pub sizing: Sizing,
    /// How things move.
    pub motion: Motion,
}

/// Only the version of a file, read before the rest so that a file of a newer version is
/// reported as such even if its content has a form this build does not know.
#[derive(Deserialize)]
struct Stated {
    schema_version: u32,
}

/// Turns the TOML library's error into a short message with the place in `text`.
fn format_error(text: &str, error: &toml::de::Error) -> ThemeError {
    let place = error
        .span()
        .and_then(|span| text.get(..span.start))
        .map(|before| {
            let line = before.matches('\n').count() + 1;
            let column = before
                .rsplit('\n')
                .next()
                .map_or(0, |last| last.chars().count())
                + 1;
            format!(" (line {line}, column {column})")
        })
        .unwrap_or_default();
    ThemeError::Format {
        detail: format!("{}{place}", short_message(error.message())),
    }
}

impl DesignTokens {
    /// Reads design values from TOML text and checks them.
    ///
    /// Refused are: text that is not TOML or is over [`MAX_TOKEN_BYTES`], a repeated key,
    /// an unknown field, a missing field or role, a field of the wrong kind, a malformed
    /// colour (all [`ThemeError::Format`]), a version other than [`TOKENS_SCHEMA_VERSION`]
    /// ([`ThemeError::UnsupportedSchemaVersion`], decided before the rest is read), and
    /// values that break a rule of [`DesignTokens::validate`] ([`ThemeError::Invalid`],
    /// with every broken rule listed).
    pub fn from_toml(text: &str) -> Result<Self, ThemeError> {
        if text.len() > MAX_TOKEN_BYTES {
            return Err(ThemeError::Format {
                detail: format!("the text is larger than {MAX_TOKEN_BYTES} bytes"),
            });
        }
        check_toml_levels(text).map_err(|error| ThemeError::Format {
            detail: error.to_string(),
        })?;
        let stated: Stated = toml::from_str(text).map_err(|error| format_error(text, &error))?;
        if stated.schema_version != TOKENS_SCHEMA_VERSION {
            return Err(ThemeError::UnsupportedSchemaVersion {
                found: stated.schema_version,
                supported: TOKENS_SCHEMA_VERSION,
            });
        }
        let tokens: Self = toml::from_str(text).map_err(|error| format_error(text, &error))?;
        let faults = tokens.validate();
        if faults.is_empty() {
            Ok(tokens)
        } else {
            Err(ThemeError::Invalid { faults })
        }
    }

    /// Reads design values from the file at `path`, under the rules of
    /// [`DesignTokens::from_toml`]. At most [`MAX_TOKEN_BYTES`] plus one byte are read.
    pub fn load(path: &Path) -> Result<Self, ThemeError> {
        let bytes =
            read_bounded(path, MAX_TOKEN_BYTES as u64).map_err(|error| ThemeError::File {
                detail: error.to_string(),
            })?;
        let text = String::from_utf8(bytes).map_err(|_| ThemeError::Format {
            detail: "the file is not UTF-8 text".to_owned(),
        })?;
        Self::from_toml(&text)
    }

    /// The values that come with the program (`tokens/tokens.toml` of this crate), read under
    /// the rules of [`DesignTokens::from_toml`]. A test of this crate fails if they do not
    /// pass, so the error is not expected at run time.
    pub fn builtin() -> Result<Self, ThemeError> {
        Self::from_toml(BUILTIN)
    }

    /// The palette of `theme`.
    pub fn palette(&self, theme: ThemeKind) -> &Palette {
        match theme {
            ThemeKind::Dark => &self.palettes.dark,
            ThemeKind::Light => &self.palettes.light,
            ThemeKind::HighContrast => &self.palettes.high_contrast,
        }
    }
}
