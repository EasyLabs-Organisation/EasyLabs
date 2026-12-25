//! The graph editor of EasyLabs as plain logic, without a window.
//!
//! The editor works on a [`GraphDoc`]: a [`Graph`](easylabs_ir::Graph) of the core with a
//! [`GraphLayout`] that places its nodes. Every change is an [`Edit`] that carries what its
//! inverse needs; [`History`] undoes and redoes them without copying the graph. The ports
//! the editor draws for a node come from a [`PortCatalog`].
//!
//! Everything spatial is plain arithmetic: canvas and screen space have their own types
//! and only a [`ViewTransform`] maps between them; [`layout_node`] gives the shape of a
//! node; a [`GeometryCache`] holds the shapes of a document, rebuilt only where it changed,
//! with a [`SpatialGrid`] for [`GeometryCache::hit_test`] and culling; [`auto_layout`]
//! arranges a graph in layers, broken into lines. Settings live in [`EditorConfig`]. The
//! module [`space`] places the graph in space as boxes, for a view that can be turned, and
//! finds what lies under a point of it.
//!
//! The whole interaction is plain logic too: [`EditorState`] takes [`EditorCommand`]s
//! (keys) and [`PointerEvent`]s and answers with an [`EditorOutcome`]: an edit for the
//! caller to commit to the [`History`], texts to announce and requests to the drawing
//! layer. [`can_connect`] decides what may be wired; [`describe_node`] and its siblings
//! name everything for screen readers; [`Annotations`] carry the shapes and problems the
//! core found. Every text is a [`Msg`] (a key and its values) with texts in both languages
//! in [`LOCALE_EN`] and [`LOCALE_DE`].
//!
//! # Error codes
//!
//! Every error of this crate has a stable code `EL-GRAPH-<NNN>` through a method `code`:
//! [`EditError`] 001 to 010, [`LayoutError`] 101 to 104, [`ConfigError`] 201 to 204,
//! [`ConnectRefusal`] 301 to 306, [`PasteError`] 401. An
//! error that wraps an error of another crate reports the code of the inner error.

mod annotate;
mod apply;
mod apply_layout;
mod autolayout;
mod cache;
mod cache_groups;
mod cache_wires;
mod catalog;
mod changes;
mod clipboard;
mod config;
mod connect;
mod copy_count;
mod describe;
mod doc;
mod edit;
mod fast_hash;
mod flows;
mod focus;
mod fragment;
mod free_places;
mod geometry;
mod group_plan;
mod groups;
mod history;
mod hit;
mod ids;
mod input;
mod keyboard;
mod layout;
mod layout_lines;
mod layout_rows;
mod node_shape;
mod plan;
mod pointer;
mod search;
mod selection;
mod slab;
pub mod space;
mod spatial;
mod state;
#[cfg(feature = "testing")]
pub mod testing;
mod text;
mod view;
mod wire;

pub use annotate::{Annotations, ProblemPlace, ProblemRef};
pub use autolayout::{
    LayoutSpacing, MeasuredSizes, auto_layout, auto_layout_measured, auto_layout_sized,
};
pub use cache::GeometryCache;
pub use cache_groups::GroupGeometry;
pub use cache_wires::WireGeometry;
pub use catalog::{BlockPorts, InputPort, PortCatalog};
pub use changes::DocChanges;
pub use config::{ConfigError, DetailLevel, EditorConfig, EditorSizing, ZoomRange};
pub use connect::{ConnectCandidate, ConnectPreview, ConnectRefusal, ConnectSession, can_connect};
pub use describe::{
    AccessRole, Description, describe_canvas, describe_node, describe_port, describe_port_in,
    describe_slot, describe_wire, label_of,
};
pub use doc::{DocId, DocStamp, GraphDoc, LayoutReport};
pub use edit::{BlockChoice, Edit, EditError, EditLabel};
pub use flows::{FlowDirection, FlowState, StoredPlaces};
pub use focus::{Focus, along_a_wire, nearest_in_direction, ports_of_node};
pub use fragment::{PasteError, copy_fragment, plan_duplicate, plan_paste};
pub use free_places::free_places;
pub use geometry::{CanvasPoint, CanvasRect, CanvasVec, ScreenPoint, ScreenRect, ScreenVec};
pub use groups::{NodeGroup, check_groups};
pub use history::{Entry, History, HistoryPoint, MergeKey, RecordedEdit};
pub use hit::HitTarget;
pub use ids::{PortAddr, Wire, WireEnd, WireId, fresh_node_id};
pub use input::{Direction, EditorCommand, Modifiers, PointerButton, PointerEvent};
pub use layout::{
    GraphLayout, LAYOUT_SCHEMA_VERSION, LayoutError, OLDEST_LAYOUT_SCHEMA_VERSION, SavedView,
};
pub use node_shape::{
    NodeGeometry, NodeMetrics, OutputGeometry, layout_node, layout_node_with_footer,
    layout_output_node,
};
pub use search::find_nodes;
pub use selection::Selection;
pub use spatial::{DEFAULT_CELL, ItemRef, SpatialGrid};
pub use state::{CanvasRequest, EditorContext, EditorOutcome, EditorState, Gesture};
pub use text::{Arg, LOCALE_DE, LOCALE_EN, Msg};
pub use view::ViewTransform;
pub use wire::{
    Lane, MIN_TANGENT, WIRE_SAMPLES, WireShape, distance_to_path, orthogonal_points, path_touches,
    runs_back, wire_bounds, wire_bounds_in, wire_controls, wire_path, wire_path_in, wire_point,
};
