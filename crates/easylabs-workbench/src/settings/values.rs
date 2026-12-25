//! The choices a setting can take.

use easylabs_theme::{Rgba8, ThemeKind};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The look of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    /// Light text on dark surfaces.
    #[default]
    Dark,
    /// Dark text on light surfaces.
    Light,
    /// The strongest contrast.
    HighContrast,
}

impl ThemeChoice {
    /// The theme of the design values this choice stands for.
    pub const fn kind(self) -> ThemeKind {
        match self {
            Self::Dark => ThemeKind::Dark,
            Self::Light => ThemeKind::Light,
            Self::HighContrast => ThemeKind::HighContrast,
        }
    }
}

/// The colour that marks what is active, chosen or important.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    /// The accent of the theme.
    #[default]
    Theme,
    /// A colour of the user's choice, written `#RRGGBB`. It must be opaque. Whether text
    /// on it is readable depends on the theme; the drawing layer checks the contrast and
    /// falls back to the accent of the theme where it is too weak.
    Custom(#[serde(with = "hex_colour")] Rgba8),
}

/// How much room the interface leaves between things.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    /// Less room: more fits on the screen.
    Compact,
    /// The room of the design.
    #[default]
    Comfortable,
    /// More room: easier to hit and to read.
    Spacious,
}

/// A font family.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontChoice {
    /// The family of the design.
    #[default]
    Default,
    /// A family by name. It must be one the program ships or can load; the drawing layer
    /// falls back to the default where it cannot.
    Named(String),
}

/// How round the corners of panels, buttons and nodes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corners {
    /// Square corners.
    Square,
    /// The small radius of the design.
    Small,
    /// The medium radius of the design.
    #[default]
    Medium,
    /// The large radius of the design.
    Large,
}

/// How much the interface moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Animation {
    /// Every animation of the design.
    #[default]
    Full,
    /// Only what helps to follow a change (shorter, no sliding).
    Reduced,
    /// Nothing moves on its own.
    Off,
}

/// The direction data flows in the graph editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowDirection {
    /// Inputs on the left, outputs on the right.
    #[default]
    LeftToRight,
    /// Inputs at the top, outputs at the bottom.
    TopToBottom,
    /// Inputs on the right, outputs on the left.
    RightToLeft,
    /// Inputs at the bottom, outputs at the top.
    BottomToTop,
}

/// How a connection between two nodes is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireStyle {
    /// A smooth curve.
    #[default]
    Curved,
    /// A straight line.
    Straight,
    /// Straight pieces at right angles.
    Angled,
}

/// The grid behind the graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridStyle {
    /// No grid.
    Off,
    /// Dots at the crossings.
    #[default]
    Dots,
    /// Lines.
    Lines,
}

/// When the tensor shape stands at a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeLabels {
    /// Never at the connection; still in the description and the inspector.
    Never,
    /// Only at the connection under the pointer, in focus or chosen.
    OnFocus,
    /// Also at every connection once the view is zoomed in far enough.
    #[default]
    WhenZoomedIn,
    /// At every connection.
    Always,
}

/// Where the areas are chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Navigation {
    /// In a bar along the left edge.
    #[default]
    Rail,
    /// In the bar at the top.
    TopBar,
}

/// Reads and writes an [`Rgba8`] as `#RRGGBB` (or `#RRGGBBAA`).
mod hex_colour {
    use super::{Deserialize, Deserializer, Rgba8, Serializer};

    pub(super) fn serialize<S: Serializer>(
        colour: &Rgba8,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_str(colour)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Rgba8, D::Error> {
        let text = String::deserialize(deserializer)?;
        Rgba8::parse(&text).map_err(serde::de::Error::custom)
    }
}
