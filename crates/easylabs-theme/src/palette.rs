//! The colour roles and the palettes that give them colours.

use crate::Rgba8;
use serde::Deserialize;
use std::fmt;

/// The three looks of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ThemeKind {
    /// Light text on dark surfaces.
    Dark,
    /// Dark text on light surfaces.
    Light,
    /// The strongest contrast: the rules of [`CONTRAST_RULES`](crate::CONTRAST_RULES) ask for more.
    HighContrast,
}

impl ThemeKind {
    /// Every theme, in the order `validate` reports them.
    pub const ALL: [ThemeKind; 3] = [Self::Dark, Self::Light, Self::HighContrast];

    /// The name of the theme as it appears in the token file and in messages.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::HighContrast => "high_contrast",
        }
    }
}

impl fmt::Display for ThemeKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// Declares the palette, the list of its roles and the way to read one by role from a
/// single list, so that the three cannot drift apart.
macro_rules! palette {
    ($($(#[$doc:meta])* $field:ident => $role:ident),+ $(,)?) => {
        /// One colour for each [`Role`], and the colours of the diagram series.
        ///
        /// A palette is complete or it is not read: a role that the file leaves out is an
        /// error, and so is a field this crate does not know.
        #[derive(Debug, Clone, PartialEq, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct Palette {
            $($(#[$doc])* pub $field: Rgba8,)+
            /// Colours of the series of a diagram, in the order they are used. At least
            /// eight, each different from the others and visible on `pane_bg`.
            pub plot_series: Vec<Rgba8>,
        }

        /// A colour a palette holds, named by its job. The code asks for a role, never for a
        /// colour.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Role {
            $($(#[$doc])* $role,)+
        }

        impl Role {
            /// Every role, in the order of the fields of [`Palette`].
            pub const ALL: &'static [Role] = &[$(Self::$role),+];

            /// The name of the role: the key of its colour in the token file.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$role => stringify!($field),)+
                }
            }
        }

        impl Palette {
            /// The colour of a role.
            pub fn color(&self, role: Role) -> Rgba8 {
                match role {
                    $(Role::$role => self.$field,)+
                }
            }
        }
    };
}

palette! {
    /// The window behind everything.
    window_bg => WindowBg,
    /// The ground of a pane.
    pane_bg => PaneBg,
    /// The strip with the title of a pane or an area.
    header_bg => HeaderBg,
    /// A recessed field, such as a text input.
    inset_bg => InsetBg,
    /// A surface lifted above its pane, such as a card or a menu.
    raised_bg => RaisedBg,
    /// A surface under the pointer.
    hover_bg => HoverBg,
    /// A quiet line between surfaces.
    border => Border,
    /// A line that has to be seen: the edge of a control.
    border_strong => BorderStrong,
    /// Body text.
    text => Text,
    /// Secondary text.
    text_muted => TextMuted,
    /// Text of something that cannot be used now; exempt from the contrast rules.
    text_disabled => TextDisabled,
    /// Text on the accent colour.
    text_on_accent => TextOnAccent,
    /// The colour of the main action and of what is selected.
    accent => Accent,
    /// A quiet form of the accent colour, for backgrounds.
    accent_muted => AccentMuted,
    /// The outline of the element that has the keyboard focus.
    focus_ring => FocusRing,
    /// The fill behind selected text and selected rows; usually translucent.
    selection_bg => SelectionBg,
    /// Something went well.
    success => Success,
    /// Something needs attention.
    warning => Warning,
    /// Something is wrong.
    danger => Danger,
    /// A hint.
    info => Info,
    /// The ground of the graph editor.
    canvas_bg => CanvasBg,
    /// The dots or lines of the grid of the graph editor.
    canvas_grid => CanvasGrid,
    /// The body of a node.
    node_bg => NodeBg,
    /// The title strip of a node.
    node_header_bg => NodeHeaderBg,
    /// The edge of a node.
    node_border => NodeBorder,
    /// The edge of a selected node.
    node_selected => NodeSelected,
    /// A connection between two nodes.
    wire => Wire,
    /// A selected connection.
    wire_selected => WireSelected,
    /// A connection that does not fit, for example by its shape.
    wire_invalid => WireInvalid,
    /// A port that has a connection.
    port_wired => PortWired,
    /// A port that reads from the batch of data.
    port_batch => PortBatch,
    /// A port that has no connection yet.
    port_open => PortOpen,
}

impl fmt::Display for Role {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// The palettes of the three themes.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palettes {
    /// The dark theme.
    pub dark: Palette,
    /// The light theme.
    pub light: Palette,
    /// The theme of the strongest contrast.
    pub high_contrast: Palette,
}
