//! Every pair of colours the interface draws one on the other, and the contrast each pair
//! needs.
//!
//! [`CONTRAST_RULES`](crate::CONTRAST_RULES) is the floor a design file has to keep to be
//! read at all. This list is longer: it names each foreground the window, the building
//! blocks and the graph canvas draw, on each ground it is drawn on, including the
//! translucent selection over a surface. [`drawn_contrasts`] works them out for a palette,
//! so that a test can hold the shipped design to all of them.
//!
//! Exempt, and not listed: `text_disabled` (WCAG exempts what cannot be used; the interface
//! never shows information in it), `border` and `canvas_grid` (decoration, never the only
//! edge of a control), and the diagram series (they have [`PLOT_SERIES_MIN`] of their own).
//!
//! [`PLOT_SERIES_MIN`]: crate::PLOT_SERIES_MIN

use crate::{
    NON_TEXT_MIN, NON_TEXT_MIN_HIGH_CONTRAST, Palette, Rgba8, Role, TEXT_MIN,
    TEXT_MIN_HIGH_CONTRAST, ThemeKind, color::contrast,
};

/// What the foreground of a pair is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ink {
    /// Text of any size: 4.5 to 1, and 7 to 1 in the high contrast theme.
    Text,
    /// A line, an edge, a port, a mark or a sign that carries meaning: 3 to 1, and 4.5 to 1
    /// in the high contrast theme (WCAG 2.x, 1.4.11).
    Graphic,
}

impl Ink {
    /// The least contrast ratio in `theme`.
    pub fn minimum(self, theme: ThemeKind) -> f32 {
        match (self, theme) {
            (Self::Text, ThemeKind::HighContrast) => TEXT_MIN_HIGH_CONTRAST,
            (Self::Text, _) => TEXT_MIN,
            (Self::Graphic, ThemeKind::HighContrast) => NON_TEXT_MIN_HIGH_CONTRAST,
            (Self::Graphic, _) => NON_TEXT_MIN,
        }
    }
}

/// One pair of colours the interface draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DrawnPair {
    /// The colour drawn on top.
    pub fg: Role,
    /// The ground it is drawn on. It may be translucent when `over` is given.
    pub bg: Role,
    /// The opaque surface under a translucent `bg`, such as a pane under the selection.
    pub over: Option<Role>,
    /// What the foreground is.
    pub ink: Ink,
}

impl DrawnPair {
    /// The ground as it shows: `bg`, or `bg` laid over `over`.
    pub fn ground(&self, palette: &Palette) -> Rgba8 {
        let bg = palette.color(self.bg);
        match self.over {
            Some(under) => bg.over(palette.color(under)),
            None => bg,
        }
    }

    /// The contrast of the pair in `palette`.
    pub fn ratio(&self, palette: &Palette) -> f64 {
        contrast(palette.color(self.fg), self.ground(palette))
    }
}

/// Surfaces of the window that text stands on.
const TEXT_SURFACES: [Role; 9] = [
    Role::WindowBg,
    Role::PaneBg,
    Role::HeaderBg,
    Role::InsetBg,
    Role::RaisedBg,
    Role::HoverBg,
    Role::AccentMuted,
    Role::NodeBg,
    Role::NodeHeaderBg,
];

/// Surfaces the translucent selection is drawn on.
const SELECTED_SURFACES: [Role; 5] = [
    Role::PaneBg,
    Role::RaisedBg,
    Role::InsetBg,
    Role::HeaderBg,
    Role::NodeBg,
];

/// Colours that are written as text: body text, quiet text, the accent as a link or chip,
/// and the colours of a state (message cards, notices, lesson steps, canvas hints).
const TEXT_INKS: [Role; 7] = [
    Role::Text,
    Role::TextMuted,
    Role::Accent,
    Role::Success,
    Role::Warning,
    Role::Danger,
    Role::Info,
];

/// Every pair the interface draws, without repeats, in a fixed order.
pub fn drawn_pairs() -> Vec<DrawnPair> {
    let text = |fg, bg| DrawnPair {
        fg,
        bg,
        over: None,
        ink: Ink::Text,
    };
    let graphic = |fg, bg| DrawnPair {
        fg,
        bg,
        over: None,
        ink: Ink::Graphic,
    };
    let mut pairs = Vec::new();
    for fg in TEXT_INKS {
        for bg in TEXT_SURFACES {
            pairs.push(text(fg, bg));
        }
        // On the canvas: shapes at wires, notes, problems, the drop hints.
        pairs.push(text(fg, Role::CanvasBg));
        for under in SELECTED_SURFACES {
            pairs.push(DrawnPair {
                fg,
                bg: Role::SelectionBg,
                over: Some(under),
                ink: Ink::Text,
            });
        }
    }
    pairs.push(text(Role::TextOnAccent, Role::Accent));

    // The edge of a control, a card, a field, a frame of a group.
    for bg in [
        Role::WindowBg,
        Role::PaneBg,
        Role::HeaderBg,
        Role::InsetBg,
        Role::RaisedBg,
        Role::CanvasBg,
    ] {
        pairs.push(graphic(Role::BorderStrong, bg));
    }
    // The focus ring, wherever the focus can be.
    for bg in [
        Role::WindowBg,
        Role::PaneBg,
        Role::HeaderBg,
        Role::InsetBg,
        Role::RaisedBg,
        Role::HoverBg,
        Role::AccentMuted,
        Role::CanvasBg,
        Role::NodeBg,
    ] {
        pairs.push(graphic(Role::FocusRing, bg));
    }
    // The graph: nodes, wires, ports, marks.
    for fg in [
        Role::NodeBorder,
        Role::NodeSelected,
        Role::Wire,
        Role::WireSelected,
        Role::WireInvalid,
        Role::Warning,
        Role::PortWired,
        Role::PortBatch,
        Role::PortOpen,
        Role::Accent,
        Role::Danger,
    ] {
        pairs.push(graphic(fg, Role::CanvasBg));
    }
    for fg in [Role::PortWired, Role::PortBatch, Role::PortOpen] {
        pairs.push(graphic(fg, Role::NodeBg));
    }
    // The minimap: nodes and the visible part on a raised surface.
    pairs.push(graphic(Role::NodeBorder, Role::RaisedBg));
    pairs.push(graphic(Role::Accent, Role::RaisedBg));
    // A progress bar and the edge of a field with a problem.
    pairs.push(graphic(Role::Accent, Role::InsetBg));
    pairs.push(graphic(Role::Danger, Role::InsetBg));
    // The edge of a pressed control.
    pairs.push(graphic(Role::Accent, Role::PaneBg));

    let mut seen = std::collections::BTreeSet::new();
    pairs.retain(|pair| seen.insert(*pair));
    pairs
}

/// One worked-out pair: its contrast in a theme and what it needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnContrast {
    /// The theme.
    pub theme: ThemeKind,
    /// The pair.
    pub pair: DrawnPair,
    /// The contrast ratio, not rounded.
    pub ratio: f64,
    /// The least ratio the pair needs in this theme.
    pub min: f32,
}

impl DrawnContrast {
    /// Whether the pair holds its minimum.
    pub fn holds(&self) -> bool {
        self.ratio >= f64::from(self.min)
    }
}

/// Every pair of [`drawn_pairs`] worked out for `palette` of `theme`.
pub fn drawn_contrasts(theme: ThemeKind, palette: &Palette) -> Vec<DrawnContrast> {
    drawn_pairs()
        .into_iter()
        .map(|pair| DrawnContrast {
            theme,
            pair,
            ratio: pair.ratio(palette),
            min: pair.ink.minimum(theme),
        })
        .collect()
}
