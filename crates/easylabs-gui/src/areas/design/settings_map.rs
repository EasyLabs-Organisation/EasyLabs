//! From the settings of the window ([`CanvasSettings`]) to the settings of the canvas
//! ([`ViewSettings`]) and of the editor ([`EditorConfig`]).
//!
//! The two crates name some things differently. The mapping, setting by setting:
//!
//! - Connections: `Curved` and `Straight` are drawn curved (the canvas has no straight
//!   connections), `Angled` at right angles.
//! - Shapes at connections: `Always` and `WhenZoomedIn` show them (the zoom from which they
//!   show is `shape_labels_from_percent`), `OnFocus` only at the element pointed at,
//!   `Never` not at all. In the expert arrangement they always stand at every port. They are
//!   written as in the inspector, without the type of the numbers.
//! - Flow: the direction of the open document wins; the setting is where a new graph
//!   starts.
//! - Overview map: where the setting wants it, it comes only while a part of the graph is out
//!   of sight.
//! - Names of nodes with the same title: in the expert arrangement they all say them, else only
//!   the chosen one does.

use easylabs_graph_model::{EditorConfig, EditorSizing, FlowDirection, WireShape, ZoomRange};
use easylabs_graph_view::{GridStyle, NodeNames, ShapeLabels, ShapeNotation, ViewSettings};
use easylabs_workbench::{CanvasSettings, GridStyle as WbGrid, ShapeLabels as WbShapes, WireStyle};

/// The settings of the canvas for a document in `flow`.
pub fn view_settings(canvas: &CanvasSettings, expert: bool, flow: FlowDirection) -> ViewSettings {
    let shape_labels = if expert {
        ShapeLabels::Always
    } else {
        match canvas.shapes_on_wires {
            WbShapes::Always | WbShapes::WhenZoomedIn => ShapeLabels::Always,
            WbShapes::OnFocus => ShapeLabels::Pointed,
            WbShapes::Never => ShapeLabels::Never,
        }
    };
    ViewSettings {
        flow,
        wire_shape: match canvas.wires {
            WireStyle::Curved | WireStyle::Straight => WireShape::Curved,
            WireStyle::Angled => WireShape::Orthogonal,
        },
        notation: ShapeNotation::ShapeOnly,
        shape_labels,
        node_names: if expert {
            NodeNames::Always
        } else {
            NodeNames::Chosen
        },
        grid: match canvas.grid {
            WbGrid::Off => GridStyle::Off,
            WbGrid::Dots => GridStyle::Dots,
            WbGrid::Lines => GridStyle::Lines,
        },
        minimap: canvas.minimap,
        minimap_when_needed: true,
        // The toolbar says how current the check is.
        stale_note: false,
        ..ViewSettings::default()
    }
}

/// The flow direction a new graph starts in.
pub fn start_flow(canvas: &CanvasSettings) -> FlowDirection {
    match canvas.flow {
        easylabs_workbench::FlowDirection::TopToBottom
        | easylabs_workbench::FlowDirection::BottomToTop => FlowDirection::TopToBottom,
        easylabs_workbench::FlowDirection::LeftToRight
        | easylabs_workbench::FlowDirection::RightToLeft => FlowDirection::LeftToRight,
    }
}

/// A percentage as a factor, never below one percent.
fn factor(percent: u32) -> f32 {
    // Percentages of zoom are small numbers; the conversion is exact.
    percent.max(1) as f32 / 100.0
}

/// The settings of the editor: the sizes of the design values, the zoom and the history of
/// the settings.
pub fn editor_config(canvas: &CanvasSettings, sizing: &EditorSizing) -> EditorConfig {
    let mut config = EditorConfig::from_sizing(sizing);
    let min = factor(canvas.zoom_min_percent);
    let max = factor(canvas.zoom_max_percent).max(min * 1.01);
    config.zoom = ZoomRange { min, max };
    config.history_limit = usize::try_from(canvas.history_limit.max(1)).unwrap_or(1);
    config.lod_hide_port_labels = factor(canvas.port_labels_from_percent);
    config.lod_blocks_only =
        factor(canvas.blocks_only_below_percent).min(config.lod_hide_port_labels);
    config.lod_shape_labels = factor(canvas.shape_labels_from_percent);
    if config.validate().is_err() {
        // Settings are checked when they are saved; a broken file falls back to the design.
        return EditorConfig::from_sizing(sizing);
    }
    config
}

/// The sizes of the editor from the design values in force.
pub fn sizing_of(tokens: Option<&easylabs_theme::DesignTokens>) -> EditorSizing {
    match tokens {
        Some(tokens) => {
            let sizing = &tokens.sizing;
            EditorSizing {
                node_min_width: sizing.node_min_width,
                node_header_height: sizing.node_header_height,
                node_row_height: sizing.node_row_height,
                port_radius: sizing.port_radius,
                port_hit_radius: sizing.port_hit_radius,
                wire_width: sizing.wire_width,
                wire_hit_tolerance: sizing.wire_hit_tolerance,
                grid_step: sizing.grid_step,
            }
        }
        None => EditorSizing {
            node_min_width: 160.0,
            node_header_height: 28.0,
            node_row_height: 28.0,
            port_radius: 6.0,
            port_hit_radius: 14.0,
            wire_width: 2.0,
            wire_hit_tolerance: 8.0,
            grid_step: 24.0,
        },
    }
}
