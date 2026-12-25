//! The flow direction as a mapping between the model and the picture.
//!
//! The graph model knows one direction: inputs on the left edge of a node, outputs on the
//! right, wires leaving to the right. The canvas draws "top to bottom" by mirroring the
//! model's window space at the diagonal through the top left corner of the canvas: x and y
//! trade places. The model keeps working in its own space; every point the pointer gives
//! goes through [`Projection::model_of`] before the model sees it, and every point the
//! model gives goes through [`Projection::display_of`] before it is drawn. So what is drawn
//! and what answers the pointer stay the same thing.
//!
//! Nodes keep their reading shape (wide, not tall) in both directions because the geometry
//! cache is built with sizes for the direction ([`metrics_for`]). The layout file keeps one
//! set of places per direction: [`switch_flow`] plans the switch to the places of another
//! direction, [`arrange`] the move to an automatic arrangement for a direction.

use crate::FlowDirection;
use easylabs_graph_model::{
    CanvasPoint, CanvasRect, Direction, EditError, EditLabel, EditorConfig, Entry, GeometryCache,
    GraphDoc, LayoutSpacing, MeasuredSizes, NodeMetrics, PortCatalog, RecordedEdit, ScreenPoint,
    ScreenRect, ScreenVec, ViewTransform, auto_layout_sized,
};
use egui::{Pos2, Rect, Vec2};

/// How canvas points of the model appear in the window, for one frame and one view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    /// The flow direction.
    pub flow: FlowDirection,
    /// The top left corner of the canvas: the pivot of the mirroring.
    pub origin: Pos2,
    /// The view of the model.
    pub view: ViewTransform,
}

impl Projection {
    /// The projection of `view` onto the canvas `rect` in `flow`.
    pub fn new(flow: FlowDirection, rect: Rect, view: ViewTransform) -> Self {
        Self {
            flow,
            origin: rect.min,
            view,
        }
    }

    /// Where a point of the model's window space is drawn.
    pub fn display_of(&self, point: ScreenPoint) -> Pos2 {
        match self.flow {
            FlowDirection::LeftToRight => Pos2::new(point.x, point.y),
            FlowDirection::TopToBottom => Pos2::new(
                self.origin.x + point.y - self.origin.y,
                self.origin.y + point.x - self.origin.x,
            ),
        }
    }

    /// The point of the model's window space that is drawn at `point`.
    pub fn model_of(&self, point: Pos2) -> ScreenPoint {
        // Mirroring at the diagonal is its own inverse.
        let mirrored = self.display_of(ScreenPoint::new(point.x, point.y));
        ScreenPoint::new(mirrored.x, mirrored.y)
    }

    /// A distance on the screen in the model's window space.
    pub fn vec_to_model(&self, offset: Vec2) -> ScreenVec {
        match self.flow {
            FlowDirection::LeftToRight => ScreenVec::new(offset.x, offset.y),
            FlowDirection::TopToBottom => ScreenVec::new(offset.y, offset.x),
        }
    }

    /// Where a canvas point is drawn.
    pub fn to_display(&self, point: CanvasPoint) -> Pos2 {
        self.display_of(self.view.to_screen(point))
    }

    /// The canvas point drawn at `point`.
    pub fn to_canvas(&self, point: Pos2) -> CanvasPoint {
        self.view.to_canvas(self.model_of(point))
    }

    /// The rectangle a canvas rectangle is drawn in.
    pub fn rect_to_display(&self, rect: CanvasRect) -> Rect {
        Rect::from_two_pos(self.to_display(rect.min), self.to_display(rect.max))
    }

    /// The canvas rectangle drawn in `rect`.
    pub fn rect_to_canvas(&self, rect: Rect) -> CanvasRect {
        CanvasRect::from_corners(self.to_canvas(rect.min), self.to_canvas(rect.max))
    }

    /// The canvas `rect` of the window as the model sees it.
    pub fn viewport_for_model(&self, rect: Rect) -> ScreenRect {
        ScreenRect::from_corners(self.model_of(rect.min), self.model_of(rect.max))
    }

    /// A direction on the screen as the model's direction, or back: mirroring swaps left
    /// with up and right with down.
    pub fn direction(&self, direction: Direction) -> Direction {
        match (self.flow, direction) {
            (FlowDirection::LeftToRight, same) => same,
            (FlowDirection::TopToBottom, Direction::Left) => Direction::Up,
            (FlowDirection::TopToBottom, Direction::Up) => Direction::Left,
            (FlowDirection::TopToBottom, Direction::Right) => Direction::Down,
            (FlowDirection::TopToBottom, Direction::Down) => Direction::Right,
        }
    }

    /// Logical pixels per canvas unit.
    pub fn zoom(&self) -> f32 {
        self.view.zoom
    }
}

/// The sizes of a node for the geometry cache in `flow`, from the sizes of the design.
///
/// From top to bottom the model's height of a node is drawn as its width: the title bar
/// becomes a thin strip at the left, every row of ports is as wide as the smallest node, and
/// the model's width (the height on screen) holds three bands: the names of the inputs,
/// the title, the names of the outputs.
pub fn metrics_for(flow: FlowDirection, base: &NodeMetrics) -> NodeMetrics {
    match flow {
        FlowDirection::LeftToRight => *base,
        FlowDirection::TopToBottom => NodeMetrics {
            header_height: base.port_radius,
            row_height: (base.min_width - base.port_radius).max(base.port_radius),
            min_width: 2.0 * base.header_height + base.row_height,
            port_radius: base.port_radius,
            port_hit_radius: base.port_hit_radius,
        },
    }
}

/// Gives `cache` the sizes of a node in `flow` ([`metrics_for`] of `base`). From top to
/// bottom every node is as wide as the smallest, so the measured widths go. Returns whether
/// they went: what was measured must be measured again when the flow turns back.
pub(crate) fn fit_metrics(
    cache: &mut GeometryCache,
    base: &NodeMetrics,
    flow: FlowDirection,
) -> bool {
    let metrics = metrics_for(flow, base);
    if *cache.metrics() == metrics {
        return false;
    }
    cache.set_metrics(metrics);
    if flow == FlowDirection::LeftToRight {
        return false;
    }
    cache.clear_widths();
    cache.clear_label_widths();
    true
}

/// What the canvas measured, as far as it holds for `flow`: from left to right the widths,
/// problem rows and texts at the wires of `cache`; from top to bottom every node is as wide
/// as the smallest and nothing is measured.
fn sizes_for(flow: FlowDirection, cache: &GeometryCache) -> MeasuredSizes {
    match flow {
        FlowDirection::LeftToRight => cache.measured_sizes(),
        FlowDirection::TopToBottom => MeasuredSizes::default(),
    }
}

/// The move of every node to an automatic arrangement for `flow`, as one step of the
/// history; `None` if every node is there already. The sizes are those the canvas measured
/// into `cache` (widths, rows of problem texts, the texts at the wires that need room
/// between the layers); see [`auto_layout_sized`].
pub fn arrange(
    doc: &GraphDoc,
    catalog: &PortCatalog,
    config: &EditorConfig,
    cache: &GeometryCache,
    flow: FlowDirection,
) -> Result<Option<RecordedEdit>, EditError> {
    let metrics = metrics_for(flow, &config.metrics);
    let sizes = sizes_for(flow, cache);
    let places = auto_layout_sized(
        doc.graph(),
        catalog,
        &metrics,
        &LayoutSpacing::default(),
        &sizes,
    );
    let moves: Vec<_> = places
        .into_iter()
        .filter(|(node, at)| doc.position(node) != Some(*at))
        .collect();
    if moves.is_empty() {
        return Ok(None);
    }
    let edit = doc.plan_move(&moves)?;
    Ok(Some(Entry {
        edit,
        label: EditLabel::MoveNodes { count: moves.len() },
        merge: None,
    }))
}

/// The switch of the document to `flow` with the places of that direction, as one step of
/// the history; `None` if the document is in `flow` already. Call it when the setting
/// [`ViewSettings::flow`](crate::ViewSettings::flow) changes, so that each direction keeps
/// its own arrangement; see [`GraphDoc::plan_switch_flow`]. `cache` holds the sizes the
/// canvas measured.
pub fn switch_flow(
    doc: &GraphDoc,
    catalog: &PortCatalog,
    config: &EditorConfig,
    cache: &GeometryCache,
    flow: FlowDirection,
) -> Option<RecordedEdit> {
    let metrics = metrics_for(flow, &config.metrics);
    let sizes = sizes_for(flow, cache);
    let edit = doc.plan_switch_flow(flow, catalog, &metrics, &LayoutSpacing::default(), &sizes)?;
    Some(Entry {
        edit,
        label: EditLabel::SwitchFlow,
        merge: None,
    })
}
