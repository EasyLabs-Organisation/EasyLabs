//! The contrast rules and the other floors that every design has to keep.

use crate::{Role, ThemeKind};

/// Least contrast of text against the surface it stands on (WCAG 2.x, level AA).
pub const TEXT_MIN: f32 = 4.5;
/// Least contrast of text in the high contrast theme (WCAG 2.x, level AAA).
pub const TEXT_MIN_HIGH_CONTRAST: f32 = 7.0;
/// Least contrast of lines, ports and outlines against their ground (WCAG 2.x, 1.4.11).
pub const NON_TEXT_MIN: f32 = 3.0;
/// Least contrast of lines, ports and outlines in the high contrast theme.
pub const NON_TEXT_MIN_HIGH_CONTRAST: f32 = 4.5;
/// Least contrast of each diagram series against `pane_bg`, in every theme.
pub const PLOT_SERIES_MIN: f32 = 3.0;
/// The smallest number of diagram series a palette has to hold.
pub const MIN_PLOT_SERIES: usize = 8;
/// The smallest value of `sizing.min_interactive`, in logical pixels (WCAG 2.2, 2.5.8).
pub const MIN_INTERACTIVE_PX: f32 = 24.0;
/// The smallest value of `typography.body.size`, in logical pixels.
pub const MIN_BODY_PX: f32 = 12.0;
/// The smallest size of any other kind of text, in logical pixels, whatever the text size.
pub const MIN_TEXT_PX: f32 = 11.0;
/// The smallest text size a person can choose, in percent of the design sizes.
pub const MIN_TEXT_SIZE_PERCENT: u16 = 85;
/// The largest text size a person can choose, in percent of the design sizes.
pub const MAX_TEXT_SIZE_PERCENT: u16 = 200;

/// One contrast the design has to hold: the colour of role `fg` drawn on the colour of role
/// `bg`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContrastRule {
    /// The role of the colour that has to stand out: the text, the line, the ring.
    pub fg: Role,
    /// The role of the surface it stands on. It has to be opaque.
    pub bg: Role,
    /// The least contrast ratio in the dark and the light theme.
    pub min: f32,
    /// The least contrast ratio in the high contrast theme.
    pub min_high_contrast: f32,
}

impl ContrastRule {
    /// A rule for text: 4.5 to 1, and 7 to 1 in the high contrast theme.
    const fn text(fg: Role, bg: Role) -> Self {
        Self {
            fg,
            bg,
            min: TEXT_MIN,
            min_high_contrast: TEXT_MIN_HIGH_CONTRAST,
        }
    }

    /// A rule for a line, a port or an outline: 3 to 1, and 4.5 to 1 in the high contrast
    /// theme.
    const fn graphic(fg: Role, bg: Role) -> Self {
        Self {
            fg,
            bg,
            min: NON_TEXT_MIN,
            min_high_contrast: NON_TEXT_MIN_HIGH_CONTRAST,
        }
    }

    /// The least contrast ratio in `theme`.
    pub fn minimum(&self, theme: ThemeKind) -> f32 {
        match theme {
            ThemeKind::HighContrast => self.min_high_contrast,
            ThemeKind::Dark | ThemeKind::Light => self.min,
        }
    }
}

/// Every contrast a palette has to hold, in the order faults are reported.
///
/// - `text` and `text_muted` on each surface that text stands on: `window_bg`, `pane_bg`,
///   `header_bg`, `inset_bg`, `raised_bg`, `node_bg` and `node_header_bg`.
/// - `text_on_accent` on `accent`.
/// - `wire`, `wire_invalid`, `port_wired`, `port_batch`, `port_open` and `node_selected` on
///   `canvas_bg`.
/// - `border_strong` and `focus_ring` on `pane_bg`.
///
/// `text_disabled` is exempt, as WCAG exempts what cannot be used. The diagram series have
/// a rule of their own ([`PLOT_SERIES_MIN`]).
pub const CONTRAST_RULES: &[ContrastRule] = &[
    ContrastRule::text(Role::Text, Role::WindowBg),
    ContrastRule::text(Role::Text, Role::PaneBg),
    ContrastRule::text(Role::Text, Role::HeaderBg),
    ContrastRule::text(Role::Text, Role::InsetBg),
    ContrastRule::text(Role::Text, Role::RaisedBg),
    ContrastRule::text(Role::Text, Role::NodeBg),
    ContrastRule::text(Role::Text, Role::NodeHeaderBg),
    ContrastRule::text(Role::TextMuted, Role::WindowBg),
    ContrastRule::text(Role::TextMuted, Role::PaneBg),
    ContrastRule::text(Role::TextMuted, Role::HeaderBg),
    ContrastRule::text(Role::TextMuted, Role::InsetBg),
    ContrastRule::text(Role::TextMuted, Role::RaisedBg),
    ContrastRule::text(Role::TextMuted, Role::NodeBg),
    ContrastRule::text(Role::TextMuted, Role::NodeHeaderBg),
    ContrastRule::text(Role::TextOnAccent, Role::Accent),
    ContrastRule::graphic(Role::Wire, Role::CanvasBg),
    ContrastRule::graphic(Role::WireInvalid, Role::CanvasBg),
    ContrastRule::graphic(Role::PortWired, Role::CanvasBg),
    ContrastRule::graphic(Role::PortBatch, Role::CanvasBg),
    ContrastRule::graphic(Role::PortOpen, Role::CanvasBg),
    ContrastRule::graphic(Role::NodeSelected, Role::CanvasBg),
    ContrastRule::graphic(Role::BorderStrong, Role::PaneBg),
    ContrastRule::graphic(Role::FocusRing, Role::PaneBg),
];
