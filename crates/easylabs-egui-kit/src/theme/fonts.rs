//! The fonts of the design values.

use crate::KitError;
use easylabs_theme::{FontSource, Typography};
use egui::{Context, FontDefinitions};

/// Installs the fonts that `typography` names: once at the start, and again only if the
/// design values change.
///
/// [`FontSource::Builtin`] is egui's built-in font of the family. A [`FontSource::File`]
/// cannot be drawn yet, because no font file is embedded in the program; the built-in font
/// stands in for it and the first such file is
/// returned as [`KitError::FontFileNotEmbedded`]. Text is drawable either way.
pub fn install_fonts(ctx: &Context, typography: &Typography) -> Result<(), KitError> {
    ctx.set_fonts(FontDefinitions::default());
    let families = &typography.families;
    let file = families
        .proportional
        .iter()
        .chain(&families.monospace)
        .find_map(|source| match source {
            FontSource::File { path, .. } => Some(path.clone()),
            FontSource::Builtin => None,
        });
    match file {
        Some(path) => Err(KitError::FontFileNotEmbedded { path }),
        None => Ok(()),
    }
}
