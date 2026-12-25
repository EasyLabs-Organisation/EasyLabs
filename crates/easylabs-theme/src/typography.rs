//! Type: sizes of text and the fonts it is set in.

use serde::Deserialize;

/// The size of one kind of text.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontRole {
    /// Height of the letters, in logical pixels.
    pub size: f32,
    /// Distance between two lines of this text, in logical pixels.
    pub line_height: f32,
}

/// Where a font comes from.
///
/// In a token file: `{ source = "builtin" }` or
/// `{ source = "file", path = "fonts/name.ttf", license = "OFL-1.1" }`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawFontSource")]
pub enum FontSource {
    /// The font that comes with the interface library.
    Builtin,
    /// A font file inside the crate.
    File {
        /// Path of the file, relative to the folder of the crate, with `/` as separator.
        path: String,
        /// The licence of the font file, for example an SPDX name. Required: a font without
        /// a licence is not shipped.
        license: String,
    },
}

/// The kinds of font source a file can name.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum SourceKind {
    Builtin,
    File,
}

/// A font source as it stands in the file. Read into this first, because the derived reader
/// of a tagged enum lets an extra field of a unit variant pass.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFontSource {
    source: SourceKind,
    path: Option<String>,
    license: Option<String>,
}

impl TryFrom<RawFontSource> for FontSource {
    type Error = String;

    fn try_from(raw: RawFontSource) -> Result<Self, String> {
        match (raw.source, raw.path, raw.license) {
            (SourceKind::Builtin, None, None) => Ok(Self::Builtin),
            (SourceKind::Builtin, _, _) => {
                Err("a builtin font has no `path` and no `license`".to_owned())
            }
            (SourceKind::File, Some(path), Some(license)) => Ok(Self::File { path, license }),
            (SourceKind::File, None, _) => Err("missing field `path` of a font file".to_owned()),
            (SourceKind::File, Some(_), None) => {
                Err("missing field `license` of a font file".to_owned())
            }
        }
    }
}

/// The fonts of the two families, in the order they are tried.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontFamilies {
    /// For running text and controls. At least one entry.
    pub proportional: Vec<FontSource>,
    /// For source code and numbers. At least one entry.
    pub monospace: Vec<FontSource>,
}

/// The kinds of text of the interface.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Typography {
    /// Running text.
    pub body: FontRole,
    /// Captions and notes.
    pub small: FontRole,
    /// The label of a button.
    pub button: FontRole,
    /// The title of a section.
    pub heading: FontRole,
    /// The title of a page.
    pub title: FontRole,
    /// Source code and numbers.
    pub mono: FontRole,
    /// The fonts the text is set in.
    pub families: FontFamilies,
}
