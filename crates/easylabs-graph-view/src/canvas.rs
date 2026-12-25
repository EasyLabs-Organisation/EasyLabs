//! The canvas widget: one stop in the Tab order that shows a graph and hands what the
//! person does to the editor of the graph model.
//!
//! The canvas never changes the document. It hands every edit back in its
//! [`CanvasOutput`]; the caller commits it to its history, and the next frame shows it.

use crate::dispatch::{CanvasMemory, Dispatch};
use crate::scene::Scene;
use crate::text_cache::TextCache;
use crate::{
    CanvasDecor, CanvasTexts, Projection, ViewSettings, a11y_tree, groups, paint_nodes,
    paint_overlay, paint_wires,
};
use easylabs_egui_kit::theme::proportions::GRAPH_MIN_HEIGHT_CONTROLS;
use easylabs_egui_kit::{a11y, focus};
use easylabs_graph_model::{
    Annotations, CanvasRequest, EditorConfig, EditorState, GeometryCache, Gesture, GraphDoc,
    MIN_TANGENT, Msg, PortCatalog, RecordedEdit,
};
use easylabs_ir::{GraphLimits, NodeId};
use egui::{Context, EventFilter, Id, Rect, Sense, Ui};
use std::sync::Arc;

/// What the canvas asks of the area around it beyond the requests of the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewRequest {
    /// (Ctrl+Z) Undo the last step of the history the caller keeps.
    Undo,
    /// (Ctrl+Y, Ctrl+Shift+Z) Redo the step undone last.
    Redo,
    /// (Ctrl+F) Open the search for nodes. The area finds them with
    /// [`find_nodes`](easylabs_graph_model::find_nodes) and goes there with
    /// [`jump_to_node`](crate::jump_to_node).
    Find,
}

/// What one frame of the canvas cost, counted: for tests and measurements of large graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CanvasStats {
    /// The nodes drawn.
    pub nodes_drawn: usize,
    /// The wires drawn.
    pub wires_drawn: usize,
    /// The elements written into the accessibility tree below the canvas.
    pub a11y_elements: usize,
    /// The nodes whose texts were measured in this frame.
    pub measured_nodes: usize,
    /// The elements of the accessibility tree whose name and description were made anew
    /// in this frame; the others were kept from an earlier frame.
    pub a11y_described: usize,
}

/// The id of the canvas of the graph `name`: `easylabs_graph_canvas` with the name.
pub fn canvas_id(name: &str) -> Id {
    Id::unique("easylabs_graph_canvas").with(name)
}

/// The canvas of one graph for one frame. Everything is borrowed: the caller keeps the
/// document with its history, the geometry and the editing session.
pub struct GraphCanvas<'a> {
    /// The document as committed so far.
    pub doc: &'a GraphDoc,
    /// The geometry of the document; the canvas syncs it and reports the measured widths.
    pub cache: &'a mut GeometryCache,
    /// The editing session: selection, focus, gesture, view.
    pub state: &'a mut EditorState,
    /// The ports of the blocks.
    pub catalog: &'a PortCatalog,
    /// The last answer of the core: shapes and problems.
    pub annotations: Option<&'a Annotations>,
    /// The texts in the language of the interface.
    pub catalog_texts: &'a CanvasTexts,
    /// The settings of the editor.
    pub config: &'a EditorConfig,
    /// The limits of the safety profile.
    pub limits: &'a GraphLimits,
    /// The settings of the view.
    pub settings: &'a ViewSettings,
    /// What the canvas shows beyond the graph.
    pub decor: &'a CanvasDecor,
}

/// What the canvas hands back after a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasOutput {
    /// Edits for the caller to commit to the history, in this order.
    pub edits: Vec<RecordedEdit>,
    /// What was said to the screen reader, as texts of the model.
    pub announcements: Vec<Msg>,
    /// What the model asks of the area: inspector, block search, menus, clipboard.
    pub requests: Vec<CanvasRequest>,
    /// What the canvas itself asks of the area.
    pub view_requests: Vec<ViewRequest>,
    /// The id of the canvas widget, for example to give it the keyboard focus.
    pub id: Id,
    /// The canvas in the window.
    pub rect: Rect,
    /// How canvas points appear in the window in this frame.
    pub projection: Projection,
    /// The overview map in the window, if it is shown.
    pub minimap: Option<Rect>,
    /// What the frame cost.
    pub stats: CanvasStats,
    groups: Vec<(String, Rect)>,
}

impl CanvasOutput {
    /// The box of the collapsed group `id`, or the frame of the open group `id`, in the
    /// window, if it is drawn.
    pub fn group_rect(&self, id: &str) -> Option<Rect> {
        self.groups
            .iter()
            .find(|(found, _)| found == id)
            .map(|(_, rect)| *rect)
    }
}

/// The part of the window a canvas shown next in `ui` takes: all the room left. Where next to
/// nothing is left, it takes a least height all the same, and what holds it has to scroll.
pub fn canvas_rect(ui: &Ui) -> Rect {
    let mut rect = ui.available_rect_before_wrap();
    let theme = easylabs_egui_kit::theme(ui);
    let least = GRAPH_MIN_HEIGHT_CONTROLS * theme.metrics().min_interactive;
    rect.max.y = rect.max.y.max(rect.min.y + least);
    rect
}

/// The keys of the canvas in egui's memory of the context.
fn memory_keys(id: Id) -> (Id, Id) {
    (id.with("memory"), id.with("text_cache"))
}

impl GraphCanvas<'_> {
    /// Shows the canvas in all the room `ui` has left ([`canvas_rect`]) and handles the input of
    /// this frame.
    pub fn show(mut self, ui: &mut Ui) -> CanvasOutput {
        let ctx = ui.ctx().clone();
        let theme = easylabs_egui_kit::theme(ui);
        let id = canvas_id(&self.doc.graph().name);
        let rect = canvas_rect(ui);
        ui.advance_cursor_after_rect(rect);
        ui.interact(rect, id, Sense::click_and_drag());
        let (memory_key, text_key) = memory_keys(id);
        let mut memory: CanvasMemory = ctx
            .data_mut(|data| data.remove_temp(memory_key))
            .unwrap_or_default();
        memory.keep_for(self.doc);
        let mut text: TextCache = ctx
            .data_mut(|data| data.remove_temp(text_key))
            .unwrap_or_default();
        memory.shared_titles.follow(self.doc, self.catalog);
        let measured_nodes = self.prepare(
            &ctx,
            &theme,
            &mut text,
            &memory.shared_titles,
            &mut memory.measured,
        );
        let GraphCanvas {
            doc, cache, state, ..
        } = self;
        let cache: &GeometryCache = cache;
        let dispatch = Dispatch {
            doc,
            catalog: self.catalog,
            cache,
            config: self.config,
            limits: self.limits,
            annotations: self.annotations,
            settings: self.settings,
            texts: self.catalog_texts,
            theme: &theme,
            rect,
            shown: rect.intersect(ui.clip_rect()),
        };

        let (answers, gathered) = dispatch.frame(&ctx, id, ui.layer_id(), state, &mut memory);
        if !answers.edits.is_empty() || !memory.stash.is_empty() {
            ctx.request_repaint();
        }
        let focused = keep_focus(&ctx, id);
        memory.had_focus = focused;

        let projection = dispatch.projection(state);
        let groups = dispatch.groups(&projection);
        // A map that is dragged on stays, also when the drag brings the whole graph in sight.
        let minimap = dispatch.minimap(&projection).or(memory.minimap_drag);
        let hover = gathered
            .pointer
            .filter(|_| gathered.hovered && state.gesture == Gesture::Idle)
            .and_then(|at| dispatch.target_at(state, &projection, &groups, at));
        let verdict = state.drop_target(&dispatch.context(&projection));
        let margin = MIN_TANGENT.max(
            projection
                .view
                .length_to_canvas(theme.metrics().gap_xl * 4.0),
        );
        let group_rects = doc
            .groups()
            .iter()
            .enumerate()
            .filter_map(|(index, group)| Some((group.id.clone(), groups.rect_of(index)?)))
            .collect();
        let scene = Scene {
            ctx: ctx.clone(),
            painter: ui.painter_at(rect),
            theme: Arc::clone(&theme),
            rect,
            projection,
            doc,
            cache,
            catalog: self.catalog,
            annotations: self.annotations,
            texts: self.catalog_texts,
            config: self.config,
            settings: self.settings,
            decor: self.decor,
            state,
            shared_titles: &memory.shared_titles,
            ring: focused && focus::by_keyboard(&ctx),
            detail: self.config.detail(projection.zoom()),
            visible: projection.rect_to_canvas(rect).expand(margin),
            nodes_visible: projection.rect_to_canvas(rect).expand(node_margin(
                cache,
                &theme,
                self.settings,
                &projection,
            )),
            hover,
            groups,
        };
        let (nodes_drawn, wires_drawn) = paint(&scene, &mut text, verdict.as_ref());
        if let Some(map) = &minimap {
            map.paint(&scene);
        }
        let written = a11y_tree::write(
            ui,
            &scene,
            id,
            minimap.map(|map| map.rect),
            &mut memory.descriptions,
        );
        if !answers.announcements.is_empty() {
            let texts = self.catalog_texts;
            let said = texts.join(answers.announcements.iter().map(|said| texts.render(said)));
            a11y::announce(&ctx, said);
        }
        ctx.data_mut(|data| {
            data.insert_temp(memory_key, memory);
            data.insert_temp(text_key, text);
        });
        CanvasOutput {
            edits: answers.edits,
            announcements: answers.announcements,
            requests: answers.requests,
            view_requests: answers.view_requests,
            id,
            rect,
            projection,
            minimap: minimap.map(|map| map.rect),
            stats: CanvasStats {
                nodes_drawn,
                wires_drawn,
                a11y_elements: written.elements,
                measured_nodes,
                a11y_described: written.described,
            },
            groups: group_rects,
        }
    }
}

/// Whether the canvas id holds the keyboard focus. While it does, the arrows and Esc stay
/// with it and Tab leaves it, and it draws its focus ring itself.
fn keep_focus(ctx: &Context, id: Id) -> bool {
    let focused = ctx.memory(|memory| memory.has_focus(id));
    if focused {
        let filter = EventFilter {
            tab: false,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: true,
        };
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    }
    focus::draws_own_focus(ctx, id);
    focused
}

/// Draws one frame of the canvas, from the back to the front; returns how many nodes and
/// wires were drawn.
fn paint(
    scene: &Scene<'_>,
    text: &mut TextCache,
    verdict: Option<&paint_overlay::DropVerdict>,
) -> (usize, usize) {
    paint_overlay::paint_background(scene);
    groups::paint_frames(scene, text);
    let (labels, wires) = paint_wires::paint_wires(scene);
    let nodes = paint_nodes::paint_nodes(scene, text);
    groups::paint_boxes(scene, text);
    paint_wires::paint_labels(scene, text, labels);
    paint_overlay::paint_box_select(scene);
    paint_overlay::paint_connect_preview(scene);
    paint_overlay::paint_dragged_wire(scene, text, verdict);
    paint_overlay::paint_focus(scene, text);
    if scene.settings.stale_note {
        paint_overlay::paint_stale_note(scene, text);
    }
    (nodes, wires)
}

/// Moves the focus of the canvas of the graph `graph` to `node` in its next frame, moves
/// the view there and gives the canvas the keyboard focus: "go to node" after a search
/// ([`find_nodes`](easylabs_graph_model::find_nodes)). The node need not be in sight.
pub fn jump_to_node(ctx: &Context, graph: &str, node: NodeId) {
    let key = canvas_id(graph).with("jump");
    ctx.data_mut(|data| data.insert_temp(key, Some(node)));
}

/// How far, in canvas units, what belongs to a node can stick out of its box: the ports and
/// their hit circles, the sign of its problems, the focus ring; from top to bottom also the
/// line of its first problem below the box. Nodes that far out of sight are not drawn.
fn node_margin(
    cache: &GeometryCache,
    theme: &easylabs_egui_kit::KitTheme,
    settings: &ViewSettings,
    projection: &Projection,
) -> f32 {
    let ports = cache.metrics().port_hit_radius;
    let below = match settings.flow {
        crate::FlowDirection::LeftToRight => 0.0,
        crate::FlowDirection::TopToBottom => {
            let line = theme.fonts().small * 2.0 + theme.metrics().gap_xs;
            projection.view.length_to_canvas(line)
        }
    };
    ports + below
}
