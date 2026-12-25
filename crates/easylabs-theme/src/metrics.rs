//! Spacing, corner radii, line widths, element sizes and motion. All lengths are in logical
//! pixels.

use serde::Deserialize;

/// Distances between things.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spacing {
    /// The base unit the other distances are multiples of; the grid of the layout.
    pub unit: f32,
    /// Extra small.
    pub xs: f32,
    /// Small.
    pub s: f32,
    /// Medium.
    pub m: f32,
    /// Large.
    pub l: f32,
    /// Extra large.
    pub xl: f32,
    /// Space between the edge of a pane and its content.
    pub pane_padding: f32,
    /// Space between neighbouring items of a list or a form.
    pub item_gap: f32,
}

/// Radii of rounded corners; 0 is a square corner.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Radius {
    /// Small: fields and buttons.
    pub s: f32,
    /// Medium: cards and nodes.
    pub m: f32,
    /// Large: dialogs and menus.
    pub l: f32,
}

/// Widths of lines.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strokes {
    /// The finest line.
    pub hairline: f32,
    /// The usual line.
    pub normal: f32,
    /// A line that stands out.
    pub strong: f32,
    /// The focus ring.
    pub focus: f32,
}

/// Sizes of elements of the interface and of the graph editor.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sizing {
    /// The smallest width and height of anything that can be clicked or touched.
    pub min_interactive: f32,
    /// Height of the header of a pane.
    pub header_height: f32,
    /// Height of a bar of tabs.
    pub tab_bar_height: f32,
    /// Width of the bar of areas at the side.
    pub rail_width: f32,
    /// The narrowest a node is drawn.
    pub node_min_width: f32,
    /// Height of the title strip of a node.
    pub node_header_height: f32,
    /// Height of one row of ports of a node.
    pub node_row_height: f32,
    /// Radius of the dot of a port.
    pub port_radius: f32,
    /// Radius around a port within which a pointer counts as on it.
    pub port_hit_radius: f32,
    /// Width of a connection.
    pub wire_width: f32,
    /// Distance from a connection within which a pointer counts as on it.
    pub wire_hit_tolerance: f32,
    /// Distance between two lines or dots of the grid of the editor.
    pub grid_step: f32,
}

/// How things move.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    /// How long a transition takes, in seconds; 0 turns animation off.
    pub animation_seconds: f32,
}
