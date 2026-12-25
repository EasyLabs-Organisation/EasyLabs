//! The visible graph editor of EasyLabs: an egui canvas for a graph of the core.
//!
//! [`GraphCanvas`] draws a [`GraphDoc`](easylabs_graph_model::GraphDoc) and its editing
//! session, and hands what the person does with pointer and keyboard to the editor of
//! `easylabs-graph-model`. It never changes the document itself: every edit comes back in
//! the [`CanvasOutput`] for the caller to commit to its history, together with what was
//! announced to the screen reader and what the model asks of the area around the canvas.
//!
//! The canvas is one stop in the Tab order. Inside it the arrows, Enter and Esc move
//! between nodes, ports, wires and the places of the model output node; every element is
//! in the accessibility tree with its name, its role and, where it is in sight, its place.
//! Colours come only from the theme in force ([`easylabs_egui_kit::theme`]), so the theme
//! can change while the canvas runs.
//!
//! What a person may want differently is a setting in [`ViewSettings`]: flow direction,
//! wire shape, notation of tensor shapes, names of nodes, grid, overview map, block tags, the
//! small distribution at a node and live values at the wires. What the canvas shows beyond the
//! graph (block tags, values of a run) comes in a [`CanvasDecor`]; groups of nodes are part
//! of the document. Texts come from [`CanvasTexts`].
//!
//! [`SpaceView`] is a second view of the same document: the graph as boxes in space, turned
//! and zoomed by the person, sharing selection and focus with the canvas and changing
//! nothing else.
//!
//! Large graphs: the canvas draws only what is in sight, skips measuring and syncing in
//! frames where nothing changed, and above [`ViewSettings::a11y_full_below`] nodes puts
//! only what is near the view (and the focus) into the accessibility tree. Nodes out of
//! sight stay reachable with the arrow keys and through
//! [`find_nodes`](easylabs_graph_model::find_nodes) and
//! [`EditorState::focus_node`](easylabs_graph_model::EditorState::focus_node).
//!
//! # Error codes
//!
//! Every error of this crate has a stable code `EL-GVIEW-<NNN>` through
//! [`ViewError::code`]: 001 and 002.

#![warn(missing_docs)]

mod a11y_cache;
mod a11y_tree;
mod canvas;
mod decor;
mod dispatch;
mod error;
mod flow;
mod gather;
mod group_texts;
mod groups;
mod input_map;
mod intercept;
mod layout_job;
mod minimap;
mod paint_nodes;
mod paint_overlay;
mod paint_ports;
mod paint_wires;
mod prepare;
mod scene;
mod settings;
mod shared_titles;
mod sizing;
mod space_paint;
mod space_view;
mod text_cache;
mod texts;
mod view_commands;
mod wire_path;

pub use canvas::{
    CanvasOutput, CanvasStats, GraphCanvas, ViewRequest, canvas_id, canvas_rect, jump_to_node,
};
pub use decor::{BlockLook, BlockTag, CanvasDecor, WireMetric};
pub use dispatch::handle_command;
pub use easylabs_graph_model::NodeGroup;
pub use error::ViewError;
pub use flow::{Projection, arrange, metrics_for, switch_flow};
pub use layout_job::{Installed, LayoutJob, PreparedLayout, Replaced};
pub use settings::{
    FlowDirection, GridStyle, NodeNames, ShapeLabels, ShapeNotation, ViewSettings, WireShape,
    shape_text,
};
pub use sizing::editor_sizing;
pub use space_view::{SpaceOutput, SpaceView, refit_space, space_id};
pub use texts::{CanvasTexts, LOCALE_DE, LOCALE_EN, SPACE_LOCALE_DE, SPACE_LOCALE_EN};
