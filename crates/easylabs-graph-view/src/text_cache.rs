//! Texts of the canvas: laid out through egui, measured once per block.
//!
//! egui keeps a laid-out text while it is used in every frame and drops it with the font
//! atlas, so the canvas lays out through egui and keeps no laid-out text itself: a kept
//! text would point into an atlas that egui may have rebuilt. Texts are laid out without a
//! colour; the colour comes when they are drawn, so a change of theme costs no new layout.
//!
//! What the canvas keeps is the width a node needs for the texts of its block, measured once
//! per block and kept until the fonts, the sizes or the language change.

use easylabs_ir::{BlockId, Language};
use egui::text::{LayoutJob, TextWrapping};
use egui::{Color32, Context, FontId, Galley};
use std::collections::HashMap;
use std::sync::Arc;

/// What node widths were measured with.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WidthStyle {
    /// The sizes and distances the widths depend on, in eighths of a pixel.
    pub(crate) sizes: Vec<u32>,
    /// The language of the texts.
    pub(crate) language: Language,
    /// The ports and titles of the blocks, as the stamp of their catalog.
    pub(crate) catalog: u64,
    /// Whether tags are drawn.
    pub(crate) tags: bool,
}

/// A length as a whole number, an eighth of a pixel exact, for comparing styles.
pub(crate) fn eighths(length: f32) -> u32 {
    let eighths = (length * 8.0).round();
    if eighths.is_finite() && eighths > 0.0 {
        eighths as u32
    } else {
        0
    }
}

/// What stands where letters of a text are left out.
const LEFT_OUT: char = '…';

/// The width the texts of a block need in each of its nodes at zoom 1, from left to right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BlockWidth {
    /// In the title row: the title and the tag.
    pub(crate) title_row: f32,
    /// In the widest row of ports.
    pub(crate) ports: f32,
}

impl BlockWidth {
    /// The width of a node that is `least` wide or wider. What stands in its title row besides
    /// takes `more`, and makes the node wider by no more than `most`.
    pub(crate) fn with(self, more: f32, least: f32, most: f32) -> f32 {
        let alone = self.title_row.max(self.ports).max(least);
        (self.title_row + more).min(alone + most).max(alone).ceil()
    }
}

/// Measured widths of nodes. Kept in the memory of the context between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct TextCache {
    widths: HashMap<BlockId, BlockWidth>,
    width_style: Option<WidthStyle>,
}

impl TextCache {
    /// `text` laid out in one line in `font`; cut with an ellipsis at `cut_at` pixels if
    /// given. Draw it with a colour.
    pub(crate) fn galley(
        &mut self,
        ctx: &Context,
        text: &str,
        font: &FontId,
        cut_at: Option<f32>,
    ) -> Arc<Galley> {
        // Titles and notes may come from a file of someone else: nothing hidden is drawn.
        let shown = easylabs_egui_kit::display::one_line(text).into_owned();
        let mut job = LayoutJob::simple_singleline(shown, font.clone(), Color32::PLACEHOLDER);
        if let Some(width) = cut_at {
            job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
        }
        ctx.fonts_mut(|fonts| fonts.layout_job(job))
    }

    /// The width of `text` in `font`.
    pub(crate) fn width(&mut self, ctx: &Context, text: &str, font: &FontId) -> f32 {
        self.galley(ctx, text, font, None).size().x
    }

    /// The name `text` in one line, no wider than `room`. Of a longer one the middle is left out:
    /// names often differ in nothing but the number at their end.
    pub(crate) fn name(
        &mut self,
        ctx: &Context,
        text: &str,
        font: &FontId,
        room: f32,
    ) -> Arc<Galley> {
        let whole = self.galley(ctx, text, font, None);
        if whole.size().x <= room {
            return whole;
        }
        let letters: Vec<char> = text.chars().collect();
        let mut found = self.galley(ctx, &LEFT_OUT.to_string(), font, None);
        // So many letters fit, and so many do not.
        let (mut fit, mut too_many) = (0, letters.len());
        while too_many - fit > 1 {
            let kept = fit + (too_many - fit) / 2;
            let at_the_end = kept.div_ceil(2);
            let mut shorter: String = letters[..kept - at_the_end].iter().collect();
            shorter.push(LEFT_OUT);
            shorter.extend(&letters[letters.len() - at_the_end..]);
            let laid_out = self.galley(ctx, &shorter, font, None);
            if laid_out.size().x <= room {
                fit = kept;
                found = laid_out;
            } else {
                too_many = kept;
            }
        }
        found
    }

    /// Forgets the measured widths if they were measured with another style.
    pub(crate) fn use_width_style(&mut self, style: WidthStyle) {
        if self.width_style.as_ref() != Some(&style) {
            self.widths.clear();
            self.width_style = Some(style);
        }
    }

    /// The measured width of the texts of `block`, measured with `measure` the first time.
    pub(crate) fn block_width(
        &mut self,
        block: &BlockId,
        measure: impl FnOnce(&mut Self) -> BlockWidth,
    ) -> BlockWidth {
        if let Some(width) = self.widths.get(block) {
            return *width;
        }
        let width = measure(self);
        self.widths.insert(block.clone(), width);
        width
    }
}
