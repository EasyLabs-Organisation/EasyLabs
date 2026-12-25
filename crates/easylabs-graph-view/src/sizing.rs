//! The sizes of the editor from the design values and the text size in force.

use easylabs_egui_kit::KitTheme;
use easylabs_graph_model::EditorSizing;
use easylabs_theme::DesignTokens;

/// The sizes of the editor at zoom 1, from `tokens` and the text size of `theme`.
///
/// The header of a node is never lower than a line of its title, and a row never lower
/// than a line of the name of a port, each with a small gap: larger text makes nodes
/// grow instead of running out of them. At the design text size the sizes are the ones of
/// the design.
pub fn editor_sizing(tokens: &DesignTokens, theme: &KitTheme) -> EditorSizing {
    let sizing = &tokens.sizing;
    let factor = theme.settings().text_size.factor();
    let line = tokens.typography.body.line_height * factor + theme.metrics().gap_xs;
    EditorSizing {
        node_min_width: sizing.node_min_width,
        node_header_height: sizing.node_header_height.max(line),
        node_row_height: sizing.node_row_height.max(line),
        port_radius: sizing.port_radius,
        port_hit_radius: sizing.port_hit_radius,
        wire_width: sizing.wire_width,
        wire_hit_tolerance: sizing.wire_hit_tolerance,
        grid_step: sizing.grid_step,
    }
}
