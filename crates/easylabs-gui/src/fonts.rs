//! The fonts the window draws with.
//!
//! The typefaces of the design (Inter for text, in a heavier cut for headings and for words that
//! stand out, JetBrains Mono for code) ship as files in `assets/fonts`. The window gets them
//! through [`FontStore`], so a test, a package without the files or a later embedded build can
//! each bring its own; without them, egui's built-in fonts stand in.

use crate::GuiError;
use egui::{FontData, FontDefinitions, FontFamily};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The name of the egui font family for headings.
pub const HEADING_FAMILY: &str = "easylabs.heading";

/// The name of the egui font family for words that stand out in running text.
pub const STRONG_FAMILY: &str = "easylabs.strong";

/// The largest font file read, in bytes.
pub const MAX_FONT_BYTES: u64 = 16 * 1024 * 1024;

/// What a font is used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontUse {
    /// Running text and controls.
    Text,
    /// Words that stand out in running text, and headings without a font of their own.
    Strong,
    /// Headings. The bundle has no font for them alone.
    Heading,
    /// Source code, numbers and shapes.
    Code,
}

/// One font file, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFile {
    /// A name, unique among the fonts.
    pub name: String,
    /// What the font is for.
    pub used_for: FontUse,
    /// The content of the file (TrueType or OpenType).
    pub bytes: Vec<u8>,
}

/// Where the fonts come from.
pub trait FontStore: Send + Sync {
    /// Reads the fonts. Called once when the window is made, not while a frame is drawn.
    /// An empty list means: the built-in fonts.
    fn load(&self) -> Result<Vec<FontFile>, GuiError>;
}

/// No fonts of its own: egui's built-in fonts.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoFonts;

impl FontStore for NoFonts {
    fn load(&self) -> Result<Vec<FontFile>, GuiError> {
        Ok(Vec::new())
    }
}

/// The fonts of `assets/fonts`, read from a folder of that layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledFonts {
    folder: PathBuf,
}

/// The files of the bundle, relative to its folder, in the order they are tried.
const BUNDLE: &[(&str, &str, FontUse)] = &[
    ("inter", "inter/Inter-Regular.ttf", FontUse::Text),
    (
        "inter-semibold",
        "inter/Inter-SemiBold.ttf",
        FontUse::Strong,
    ),
    (
        "jetbrains-mono",
        "jetbrains-mono/JetBrainsMono-Regular.ttf",
        FontUse::Code,
    ),
];

impl BundledFonts {
    /// The bundle in `folder`.
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    /// The bundle beside the program: `EASYLABS_FONTS` if set, else the first folder
    /// `assets/fonts` found among the files that come with the program
    /// ([`own_files`](easylabs_core::own_files)) and then from its folder upwards.
    pub fn beside_program() -> Option<Self> {
        if let Some(folder) = std::env::var_os("EASYLABS_FONTS") {
            return Some(Self::new(folder));
        }
        let program = easylabs_core::own_program().ok()?;
        let own = easylabs_core::own_files(&program);
        std::iter::once(own.as_path())
            .chain(program.ancestors().skip(1))
            .map(|folder| folder.join("assets").join("fonts"))
            .find(|folder| folder.is_dir())
            .map(Self::new)
    }

    /// The folder of the bundle.
    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

impl FontStore for BundledFonts {
    fn load(&self) -> Result<Vec<FontFile>, GuiError> {
        BUNDLE
            .iter()
            .map(|(name, file, used_for)| {
                let path = self.folder.join(file);
                read_font(&path).map(|bytes| FontFile {
                    name: (*name).to_owned(),
                    used_for: *used_for,
                    bytes,
                })
            })
            .collect()
    }
}

fn read_font(path: &Path) -> Result<Vec<u8>, GuiError> {
    let metadata = std::fs::metadata(path).map_err(|error| {
        if easylabs_ir::nothing_at(path, &error) {
            GuiError::FontMissing {
                path: path.to_owned(),
            }
        } else {
            GuiError::FontRead {
                path: path.to_owned(),
                reason: error.to_string(),
            }
        }
    })?;
    if !metadata.is_file() {
        return Err(GuiError::FontMissing {
            path: path.to_owned(),
        });
    }
    if metadata.len() > MAX_FONT_BYTES {
        return Err(GuiError::FontTooLarge {
            path: path.to_owned(),
            bytes: metadata.len(),
            limit: MAX_FONT_BYTES,
        });
    }
    std::fs::read(path).map_err(|error| GuiError::FontRead {
        path: path.to_owned(),
        reason: error.to_string(),
    })
}

/// egui's font definitions with `fonts` in front of the built-in ones: text fonts first in
/// the proportional family, code fonts first in the monospace family, and two families that
/// fall back to the text fonts: [`STRONG_FAMILY`] starts with the fonts that stand out,
/// [`HEADING_FAMILY`] with the heading fonts and after them those that stand out.
pub fn font_definitions(fonts: &[FontFile]) -> FontDefinitions {
    let mut definitions = FontDefinitions::default();
    let names = |wanted: FontUse| -> Vec<String> {
        fonts
            .iter()
            .filter(|font| font.used_for == wanted)
            .map(|font| font.name.clone())
            .collect()
    };
    for font in fonts {
        definitions.font_data.insert(
            font.name.clone(),
            Arc::new(FontData::from_owned(font.bytes.clone())),
        );
    }
    let built_in = |family: FontFamily, definitions: &FontDefinitions| {
        definitions
            .families
            .get(&family)
            .cloned()
            .unwrap_or_default()
    };
    let proportional: Vec<String> = names(FontUse::Text)
        .into_iter()
        .chain(built_in(FontFamily::Proportional, &definitions))
        .collect();
    let monospace: Vec<String> = names(FontUse::Code)
        .into_iter()
        .chain(built_in(FontFamily::Monospace, &definitions))
        .collect();
    let strong: Vec<String> = names(FontUse::Strong)
        .into_iter()
        .chain(proportional.iter().cloned())
        .collect();
    let heading: Vec<String> = names(FontUse::Heading)
        .into_iter()
        .chain(strong.iter().cloned())
        .collect();
    definitions
        .families
        .insert(FontFamily::Proportional, proportional);
    definitions
        .families
        .insert(FontFamily::Monospace, monospace);
    definitions
        .families
        .insert(FontFamily::Name(HEADING_FAMILY.into()), heading);
    definitions
        .families
        .insert(FontFamily::Name(STRONG_FAMILY.into()), strong);
    definitions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_the_files_says_which_is_missing() {
        let folder = std::env::temp_dir().join("easylabs-gui-no-fonts-here");
        let error = BundledFonts::new(&folder).load().unwrap_err();
        assert_eq!(error.code(), "EL-GUI-005");
        assert!(error.to_string().contains("Inter-Regular.ttf"));
    }

    #[test]
    fn without_fonts_the_built_in_ones_stay_and_the_own_families_exist() {
        let definitions = font_definitions(&[]);
        assert_eq!(
            definitions.families.get(&FontFamily::Proportional),
            FontDefinitions::default()
                .families
                .get(&FontFamily::Proportional)
        );
        for family in [HEADING_FAMILY, STRONG_FAMILY] {
            let family = FontFamily::Name(family.into());
            assert!(definitions.families.contains_key(&family), "{family:?}");
        }
    }

    #[test]
    fn headings_have_their_own_font_first_and_else_the_one_that_stands_out() {
        let font = |name: &str, used_for| FontFile {
            name: name.to_owned(),
            used_for,
            bytes: Vec::new(),
        };
        let first = |fonts: &[FontFile], count: usize| -> Vec<String> {
            let definitions = font_definitions(fonts);
            let heading = FontFamily::Name(HEADING_FAMILY.into());
            let names = definitions.families.get(&heading).unwrap();
            names.iter().take(count).cloned().collect()
        };
        let mut fonts = vec![
            font("text", FontUse::Text),
            font("semibold", FontUse::Strong),
        ];
        assert_eq!(first(&fonts, 2), ["semibold", "text"]);
        fonts.push(font("display", FontUse::Heading));
        assert_eq!(first(&fonts, 3), ["display", "semibold", "text"]);
    }
}
