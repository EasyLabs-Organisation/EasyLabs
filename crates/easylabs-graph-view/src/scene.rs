//! What every part of the picture needs for one frame: the document and the session as
//! they are after the input of the frame, the projection, the theme in force, and helpers
//! for sizes, fonts and colours.

use crate::groups::GroupLayout;
use crate::shared_titles::SharedTitles;
use crate::{CanvasDecor, CanvasTexts, Projection, ViewSettings};
use easylabs_egui_kit::KitTheme;
use easylabs_graph_model::{
    Annotations, CanvasRect, DetailLevel, EditorConfig, EditorState, Focus, GeometryCache, Gesture,
    GraphDoc, HitTarget, PortCatalog,
};
use easylabs_ir::NodeId;
use easylabs_theme::Role;
use egui::{Color32, Context, FontFamily, FontId, Painter, Rect};
use std::sync::Arc;

/// One frame of the canvas, ready to be drawn.
pub(crate) struct Scene<'a> {
    /// The context, for laying out texts.
    pub(crate) ctx: Context,
    /// The painter, clipped to the canvas.
    pub(crate) painter: Painter,
    /// The look in force.
    pub(crate) theme: Arc<KitTheme>,
    /// The canvas in the window.
    pub(crate) rect: Rect,
    /// From the canvas to the window.
    pub(crate) projection: Projection,
    pub(crate) doc: &'a GraphDoc,
    pub(crate) cache: &'a GeometryCache,
    pub(crate) catalog: &'a PortCatalog,
    pub(crate) annotations: Option<&'a Annotations>,
    pub(crate) texts: &'a CanvasTexts,
    pub(crate) config: &'a EditorConfig,
    pub(crate) settings: &'a ViewSettings,
    pub(crate) decor: &'a CanvasDecor,
    pub(crate) state: &'a EditorState,
    /// The titles several nodes have.
    pub(crate) shared_titles: &'a SharedTitles,
    /// Whether the focus gets its ring: the canvas holds the keyboard focus, and the person uses
    /// the keyboard.
    pub(crate) ring: bool,
    /// How much to draw at the zoom of the view.
    pub(crate) detail: DetailLevel,
    /// The visible part of the canvas, with a margin for the curves and texts of wires.
    pub(crate) visible: CanvasRect,
    /// The visible part of the canvas, with a margin for what sticks out of nodes.
    pub(crate) nodes_visible: CanvasRect,
    /// What the pointer is over, as drawn.
    pub(crate) hover: Option<HitTarget>,
    /// Where the groups are.
    pub(crate) groups: GroupLayout,
}

impl Scene<'_> {
    /// Logical pixels per canvas unit.
    pub(crate) fn zoom(&self) -> f32 {
        self.projection.zoom()
    }

    /// A length of the design at the zoom of the view.
    pub(crate) fn scaled(&self, length: f32) -> f32 {
        length * self.zoom()
    }

    /// The colour of a role.
    pub(crate) fn color(&self, role: Role) -> Color32 {
        self.theme.color(role)
    }

    /// A font of `size` (logical pixels at zoom 1) at the zoom of the view, never smaller
    /// than `floor`.
    pub(crate) fn font(&self, size: f32, monospace: bool, floor: f32) -> FontId {
        let family = if monospace {
            FontFamily::Monospace
        } else {
            FontFamily::Proportional
        };
        FontId::new(self.scaled(size).max(floor), family)
    }

    /// The width of a line of the design at the zoom of the view, never below a hairline.
    pub(crate) fn line(&self, width: f32) -> f32 {
        self.scaled(width).max(self.theme.metrics().hairline)
    }

    /// Whether a node is hidden in a collapsed group.
    pub(crate) fn is_hidden(&self, node: &NodeId) -> bool {
        self.cache.is_hidden(node)
    }

    /// Whether a node is selected or holds the focus: its wires are highlighted.
    pub(crate) fn is_marked(&self, node: &NodeId) -> bool {
        self.state.selection.contains(node) || self.state.focus.node() == Some(node)
    }

    /// Whether the pointer is over a node or over one of its ports.
    pub(crate) fn points_at(&self, node: &NodeId) -> bool {
        match &self.hover {
            Some(HitTarget::NodeHeader(over) | HitTarget::NodeBody(over)) => over == node,
            Some(HitTarget::InputPort(over) | HitTarget::OutputPort(over)) => over.node() == node,
            _ => false,
        }
    }

    /// Whether a wire is being drawn, with the pointer or with the keys.
    pub(crate) fn is_connecting(&self) -> bool {
        self.state.connect.is_some() || matches!(self.state.gesture, Gesture::WireDrag { .. })
    }

    /// Whether the focus of the editor is at `focus` and gets its ring.
    pub(crate) fn shows_focus(&self, focus: &Focus) -> bool {
        self.ring && self.state.focus == *focus
    }

    /// Whether a canvas rectangle is in sight.
    pub(crate) fn in_sight(&self, rect: &CanvasRect) -> bool {
        rect.intersects(&self.visible)
    }
}
