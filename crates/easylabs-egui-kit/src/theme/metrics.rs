//! Distances, sizes, radii, line widths and type sizes, resolved from the design values and
//! the user's settings.
//!
//! Lengths are logical points before the user's [`Scale`](easylabs_theme::Scale): egui's
//! zoom factor multiplies them all at once.

use crate::{TextSize, ThemeSettings};
use easylabs_theme::{DesignTokens, MIN_BODY_PX, MIN_INTERACTIVE_PX, MIN_TEXT_PX, Typography};

/// Every length the building blocks draw with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// Extra small distance.
    pub gap_xs: f32,
    /// Small distance.
    pub gap_s: f32,
    /// Medium distance.
    pub gap_m: f32,
    /// Large distance.
    pub gap_l: f32,
    /// Extra large distance.
    pub gap_xl: f32,
    /// Space between the edge of a pane and its content.
    pub pane_padding: f32,
    /// Space between neighbouring items.
    pub item_gap: f32,
    /// The smallest width and height of anything that can be clicked; never below
    /// [`MIN_INTERACTIVE_PX`].
    pub min_interactive: f32,
    /// Height of the header of a pane; at least [`Metrics::min_interactive`].
    pub header_height: f32,
    /// Small corner radius: fields and buttons.
    pub radius_s: f32,
    /// Medium corner radius: cards.
    pub radius_m: f32,
    /// Large corner radius: dialogs and menus.
    pub radius_l: f32,
    /// The finest line.
    pub hairline: f32,
    /// The usual line.
    pub stroke: f32,
    /// A line that stands out.
    pub strong_stroke: f32,
    /// Width of the ring around the element with the keyboard focus.
    pub focus_width: f32,
    /// Distance between an element and its focus ring.
    pub focus_gap: f32,
    /// Width of the coloured stripe that marks the kind of a message card.
    pub stripe_width: f32,
    /// Height of a progress bar.
    pub progress_height: f32,
    /// How long a transition takes, in seconds; 0 when motion is reduced.
    pub animation_seconds: f32,
}

impl Metrics {
    /// The lengths of `tokens` under `settings`: distances and control heights follow the
    /// density, radii the corner rounding. Line widths stay as designed.
    ///
    /// Heights also follow the text: a control is never lower than a line of its label,
    /// and the header of a pane never lower than a line of its title with a small gap, so
    /// that larger text makes them grow instead of running out of them.
    pub fn resolve(tokens: &DesignTokens, settings: &ThemeSettings) -> Self {
        let density = settings.density.factor();
        let corners = settings.corners.factor();
        let spacing = &tokens.spacing;
        let lines = LineHeights::resolve(&tokens.typography, settings.text_size);
        let min_interactive = (tokens.sizing.min_interactive * density)
            .max(MIN_INTERACTIVE_PX)
            .max(lines.button);
        let header_line = lines.body + spacing.xs * density;
        Self {
            gap_xs: spacing.xs * density,
            gap_s: spacing.s * density,
            gap_m: spacing.m * density,
            gap_l: spacing.l * density,
            gap_xl: spacing.xl * density,
            pane_padding: spacing.pane_padding * density,
            item_gap: spacing.item_gap * density,
            min_interactive,
            header_height: (tokens.sizing.header_height * density)
                .max(min_interactive)
                .max(header_line),
            radius_s: tokens.radius.s * corners,
            radius_m: tokens.radius.m * corners,
            radius_l: tokens.radius.l * corners,
            hairline: tokens.stroke.hairline,
            stroke: tokens.stroke.normal,
            strong_stroke: tokens.stroke.strong,
            focus_width: tokens.stroke.focus,
            // The design keeps the ring as far from the element as the ring is wide.
            focus_gap: tokens.stroke.focus,
            stripe_width: spacing.xs,
            progress_height: spacing.s,
            animation_seconds: if settings.reduce_motion {
                0.0
            } else {
                tokens.motion.animation_seconds
            },
        }
    }
}

/// The size of each kind of text, in logical points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontSizes {
    /// Captions and notes.
    pub small: f32,
    /// Running text.
    pub body: f32,
    /// Labels of buttons.
    pub button: f32,
    /// Titles of sections.
    pub heading: f32,
    /// Titles of pages, see [`TITLE_STYLE`](crate::TITLE_STYLE).
    pub title: f32,
    /// Source code and numbers.
    pub mono: f32,
}

impl FontSizes {
    /// The type sizes of `typography` at `text_size`, never below the floors of the design:
    /// [`MIN_BODY_PX`] for running text, [`MIN_TEXT_PX`] for every other kind.
    pub fn resolve(typography: &Typography, text_size: TextSize) -> Self {
        let factor = text_size.factor();
        let sized = |size: f32| (size * factor).max(MIN_TEXT_PX);
        Self {
            small: sized(typography.small.size),
            body: (typography.body.size * factor).max(MIN_BODY_PX),
            button: sized(typography.button.size),
            heading: sized(typography.heading.size),
            title: sized(typography.title.size),
            mono: sized(typography.mono.size),
        }
    }
}

/// The height of a line of each kind of text the heights of controls depend on, in logical
/// points at the text size in force.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LineHeights {
    body: f32,
    button: f32,
}

impl LineHeights {
    fn resolve(typography: &Typography, text_size: TextSize) -> Self {
        let factor = text_size.factor();
        Self {
            body: typography.body.line_height * factor,
            button: typography.button.line_height * factor,
        }
    }
}
