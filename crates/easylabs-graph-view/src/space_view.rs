//! The view of the graph in space: the boxes of [`easylabs_graph_model::space`], turned,
//! tilted and zoomed with pointer and keyboard, drawn with egui's painter.
//!
//! The view reads the document and never changes it: it takes the document by shared
//! reference and hands back no edits. What it changes is the camera (owned by the caller,
//! who keeps it with the settings of the view) and the selection and focus of the editing
//! session, which the flat canvas and the inspector share. Nothing in it moves on its own:
//! every change of the picture follows an input.
//!
//! Keys while the view has the keyboard focus: the arrows turn and tilt, `+` and `-` zoom,
//! `N` (or Page Down) and `P` (or Page Up) choose the next or previous block in the order of
//! the flow, `C` brings the chosen block to the middle, Home resets the camera, Tab leaves.
//! With the pointer: drag to turn and tilt, drag with the secondary or middle button to move,
//! scroll to zoom, click to choose a block (or nothing).

use crate::a11y_tree::set_place;
use crate::space_paint::{self, Painted};
use crate::texts::CanvasTexts;
use crate::{CanvasDecor, ShapeNotation, shape_text};
use easylabs_egui_kit::theme::proportions::GRAPH_MIN_HEIGHT_CONTROLS;
use easylabs_egui_kit::{KitTheme, a11y, focus};
use easylabs_graph_model::space::{
    BOX_LIMIT, OrbitCamera, PITCH_STEP_DEGREES, SpaceFrame, SpaceLayout, SpaceNode, SpaceSize,
    Vec3, WIRE_LIMIT, YAW_STEP_DEGREES, ZOOM_STEP,
};
use easylabs_graph_model::{
    Annotations, Arg, DocId, EditorState, Focus, GraphDoc, Msg, PortCatalog, ScreenPoint,
    ScreenRect, ScreenVec,
};
use easylabs_ir::NodeId;
use easylabs_theme::Role as ColorRole;
use egui::accesskit::Role;
use egui::epaint::Galley;
use egui::{Context, EventFilter, FontId, Id, Key, PointerButton, Rect, Sense, Ui, UiBuilder};
use std::sync::Arc;

/// Degrees of turning and tilting per point the pointer is dragged.
const DRAG_DEGREES: f32 = 0.4;
/// How strongly scrolling zooms: the zoom is multiplied by `exp(points * SCROLL_ZOOM)`.
const SCROLL_ZOOM: f32 = 0.002;

/// The layout kept between frames, made again when the document, its check or the catalog
/// changed.
#[derive(Clone, Default)]
struct Kept {
    layout: Option<SpaceLayout>,
    /// The document the camera was last fitted to.
    fitted: Option<DocId>,
}

/// The id of the view in space of the graph named `graph`.
pub fn space_id(graph: &str) -> Id {
    Id::unique("easylabs_graph_view.space").with(graph)
}

/// Makes the view in space of the graph named `graph` fit the camera to the whole graph again
/// in its next frame, from the angles the camera has: "fit" from outside the view.
pub fn refit_space(ctx: &Context, graph: &str) {
    let key = space_id(graph).with("layout");
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Kept>(key).fitted = None);
    ctx.request_repaint();
}

/// The view of a graph in space. See the module documentation.
pub struct SpaceView<'a> {
    /// The document, as committed. Only read.
    pub doc: &'a GraphDoc,
    /// The ports and titles of the blocks.
    pub catalog: &'a PortCatalog,
    /// The last check: its shapes set the heights while they are current.
    pub annotations: Option<&'a Annotations>,
    /// The editing session: its selection and focus are shared with the flat canvas.
    pub state: &'a mut EditorState,
    /// The camera, owned by the caller.
    pub camera: &'a mut OrbitCamera,
    /// The texts in the language of the interface.
    pub texts: &'a CanvasTexts,
    /// The looks of the blocks: their colour.
    pub decor: &'a CanvasDecor,
}

/// What one frame of the view did.
#[derive(Debug, Clone, PartialEq)]
pub struct SpaceOutput {
    /// The id of the view.
    pub id: Id,
    /// Where the view is in the window, with its lines of text.
    pub rect: Rect,
    /// Where the boxes are drawn.
    pub scene: Rect,
    /// What was said to the screen reader in this frame.
    pub announcements: Vec<String>,
    /// Whether the camera changed in this frame.
    pub camera_changed: bool,
    /// Whether the selection or focus changed in this frame.
    pub selection_changed: bool,
    /// How many boxes were drawn.
    pub shown: usize,
    /// How many blocks the graph has.
    pub total: usize,
    /// Whether boxes were left out because of the limit, and the view said so.
    pub capped: bool,
    /// Whether the view has the keyboard focus.
    pub focused: bool,
    /// Where each drawn box is, by node.
    pub boxes: Vec<(NodeId, Rect)>,
    /// The texts of the lines above and below the boxes, as shown.
    pub lines: Vec<String>,
}

impl SpaceOutput {
    /// Where the box of `node` is drawn, if it is.
    pub fn box_of(&self, node: &NodeId) -> Option<Rect> {
        self.boxes
            .iter()
            .find(|(found, _)| found == node)
            .map(|(_, rect)| *rect)
    }
}

impl SpaceView<'_> {
    /// Shows the view in all the room `ui` has left and handles the input of this frame.
    /// Where next to nothing is left, the boxes take a least height all the same, and what
    /// holds the view has to scroll.
    pub fn show(self, ui: &mut Ui) -> SpaceOutput {
        let SpaceView {
            doc,
            catalog,
            annotations,
            state,
            camera,
            texts,
            decor,
        } = self;
        let ctx = ui.ctx().clone();
        let theme = easylabs_egui_kit::theme(ui);
        let id = space_id(&doc.graph().name);

        let key = id.with("layout");
        let kept: Kept = ctx
            .data_mut(|data| data.remove_temp(key))
            .unwrap_or_default();
        let fitted = kept.fitted;
        let layout = match kept.layout {
            Some(layout) if layout.is_current(doc, catalog, annotations) => layout,
            _ => SpaceLayout::build(doc, catalog, annotations),
        };

        // The lines of text take the room they need; the boxes get the rest.
        let before = current_index(&layout, state);
        let left = ui.available_rect_before_wrap();
        let room = Lines::measure(ui, &theme, texts, &layout, before, left);
        let scene = room.scene;
        let rect = Rect::from_min_max(left.min, room.bottom.max);
        ui.advance_cursor_after_rect(rect);
        let response = ui.interact(scene, id, Sense::click_and_drag());

        let before_camera = *camera;
        let before_focus = state.focus.clone();
        let before_selection = state.selection.clone();
        let viewport = to_screen_rect(scene);
        let focused = keep_focus(&ctx, id);
        let mut current = before;
        // A document seen for the first time is shown whole, from the angles of the camera.
        if fitted != Some(doc.id()) {
            camera.fit(&layout, viewport);
        }

        // Pointer.
        if response.clicked() || response.secondary_clicked() {
            response.request_focus();
        }
        if response.dragged_by(PointerButton::Primary) {
            let delta = response.drag_delta();
            camera.turn(delta.x * DRAG_DEGREES);
            camera.tilt(delta.y * DRAG_DEGREES);
        } else if response.dragged_by(PointerButton::Secondary)
            || response.dragged_by(PointerButton::Middle)
        {
            let delta = response.drag_delta();
            let projection = frame_of(&layout, camera, viewport, state, None).projection;
            camera.pan(ScreenVec::new(delta.x, delta.y), &projection);
        }
        if response.hovered() {
            // Taken away, so that nothing around the view scrolls with it.
            let scroll = ctx.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta));
            if scroll.y != 0.0 {
                camera.zoom_by((scroll.y * SCROLL_ZOOM).exp());
            }
        }
        let mut chosen: Option<Option<usize>> = None;
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            let frame = frame_of(&layout, camera, viewport, state, current);
            chosen = Some(frame.hit_test(ScreenPoint::new(at.x, at.y)));
        }

        // Keys.
        if focused {
            let pressed =
                |key: Key| ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key));
            let pressed_any = |key: Key| {
                ctx.input_mut(|input| {
                    input.consume_key(egui::Modifiers::NONE, key)
                        || input.consume_key(egui::Modifiers::SHIFT, key)
                })
            };
            if pressed(Key::ArrowLeft) {
                camera.turn(-YAW_STEP_DEGREES);
            }
            if pressed(Key::ArrowRight) {
                camera.turn(YAW_STEP_DEGREES);
            }
            if pressed(Key::ArrowUp) {
                camera.tilt(PITCH_STEP_DEGREES);
            }
            if pressed(Key::ArrowDown) {
                camera.tilt(-PITCH_STEP_DEGREES);
            }
            if pressed_any(Key::Plus) || pressed_any(Key::Equals) {
                camera.zoom_by(ZOOM_STEP);
            }
            if pressed_any(Key::Minus) {
                camera.zoom_by(1.0 / ZOOM_STEP);
            }
            if pressed(Key::Home) {
                camera.reset();
                camera.fit(&layout, viewport);
            }
            if pressed(Key::N) || pressed(Key::PageDown) {
                chosen = Some(layout.step(current, true));
            }
            if pressed(Key::P) || pressed(Key::PageUp) {
                chosen = Some(layout.step(current, false));
            }
            if pressed(Key::C)
                && let Some(node) = current.map(|index| &layout.nodes[index])
            {
                let middle = node.center();
                camera.look_at(Vec3::new(
                    middle.x - layout.center.x,
                    middle.y - layout.center.y,
                    middle.z - layout.center.z,
                ));
            }
        }

        let mut announcements = Vec::new();
        if let Some(choice) = chosen {
            match choice {
                Some(index) => {
                    let node = layout.nodes[index].id.clone();
                    state.selection.set([node.clone()]);
                    state.focus = Focus::Node(node);
                    state.connect = None;
                    current = Some(index);
                    announcements.push(chosen_text(texts, &layout, index));
                }
                None => {
                    state.selection.clear();
                    state.focus = Focus::None;
                    state.connect = None;
                    current = None;
                }
            }
        }

        let frame = frame_of(&layout, camera, viewport, state, current);
        let painted = space_paint::paint(
            &ui.painter_at(scene),
            &theme,
            &layout,
            &frame,
            texts,
            decor,
            scene,
            focused && focus::by_keyboard(&ctx),
        );
        let lines = room.paint(ui, &theme, texts, &layout, &frame, current);
        if current != before {
            // The line of the chosen block may need another height.
            ctx.request_repaint();
        }
        write_tree(
            ui, id, doc, camera, texts, &layout, &frame, current, &painted,
        );
        focus::draws_own_focus(&ctx, id);
        for said in &announcements {
            a11y::announce(&ctx, said.clone());
        }
        let boxes = frame
            .boxes()
            .filter_map(|drawn| {
                let bounds = drawn.bounds()?;
                Some((layout.nodes[drawn.node].id.clone(), to_rect(bounds)))
            })
            .collect();
        let output = SpaceOutput {
            id,
            rect,
            scene,
            announcements,
            camera_changed: *camera != before_camera,
            selection_changed: state.focus != before_focus || state.selection != before_selection,
            shown: frame.shown,
            total: frame.total,
            capped: frame.capped,
            focused,
            boxes,
            lines,
        };
        let kept = Kept {
            layout: Some(layout),
            fitted: Some(doc.id()),
        };
        ctx.data_mut(|data| data.insert_temp(key, kept));
        output
    }
}

/// The frame of `layout` for `camera`, with the selection of `state`.
fn frame_of(
    layout: &SpaceLayout,
    camera: &OrbitCamera,
    viewport: ScreenRect,
    state: &EditorState,
    current: Option<usize>,
) -> SpaceFrame {
    let selected: Vec<usize> = state
        .selection
        .iter()
        .filter_map(|node| layout.position_of(node))
        .collect();
    SpaceFrame::build(
        layout, camera, viewport, &selected, current, BOX_LIMIT, WIRE_LIMIT,
    )
}

/// The lines of text above the boxes (what they mean; how many were left out) and below
/// them (the chosen block; the keys), measured before the frame so that each gets the room
/// it needs.
struct Lines {
    scene: Rect,
    top: Rect,
    bottom: Rect,
    wrap: f32,
    capped_row: f32,
    status_rows: f32,
}

impl Lines {
    fn font(theme: &KitTheme) -> FontId {
        FontId::proportional(theme.fonts().small)
    }

    fn measure(
        ui: &Ui,
        theme: &KitTheme,
        texts: &CanvasTexts,
        layout: &SpaceLayout,
        current: Option<usize>,
        rect: Rect,
    ) -> Self {
        let metrics = theme.metrics();
        let painter = ui.painter();
        let wrap = (rect.width() - 2.0 * metrics.gap_s).max(1.0);
        let height = |text: String| {
            painter
                .layout(text, Self::font(theme), egui::Color32::WHITE, wrap)
                .size()
                .y
        };
        let row = height("Ag".to_owned());
        let legend = height(legend_text(texts, layout));
        // A row for the note about left-out boxes whenever the graph is large enough to
        // need one, so that the boxes do not jump when it comes and goes.
        let capped_row = if layout.nodes.len() > BOX_LIMIT {
            height(capped_text(texts, layout.nodes.len(), layout.nodes.len()))
        } else {
            0.0
        };
        let status = height(status_text(texts, layout, current)).max(row);
        let hint = height(texts.text("graph_view.space.hint"));
        let top_height = metrics.gap_xs * 2.0 + legend + capped_row;
        let bottom_height = metrics.gap_xs * 3.0 + status + hint;
        let rest = rect.height() - top_height - bottom_height;
        let least = GRAPH_MIN_HEIGHT_CONTROLS * metrics.min_interactive;
        let top = Rect::from_min_size(rect.min, egui::vec2(rect.width(), top_height));
        let scene = Rect::from_min_size(
            egui::pos2(rect.min.x, top.max.y),
            egui::vec2(rect.width(), rest.max(least)),
        );
        let end = if rest < least {
            scene.max.y + bottom_height
        } else {
            rect.max.y
        };
        let bottom = Rect::from_min_max(
            egui::pos2(rect.min.x, scene.max.y),
            egui::pos2(rect.max.x, end),
        );
        Self {
            scene,
            top,
            bottom,
            wrap,
            capped_row,
            status_rows: status,
        }
    }

    /// Paints the lines; returns their texts.
    fn paint(
        &self,
        ui: &Ui,
        theme: &KitTheme,
        texts: &CanvasTexts,
        layout: &SpaceLayout,
        frame: &SpaceFrame,
        current: Option<usize>,
    ) -> Vec<String> {
        let metrics = theme.metrics();
        let painter = ui.painter();
        let left = self.top.min.x + metrics.gap_s;
        let mut shown = Vec::new();
        let mut put = |text: String, role: ColorRole, area: Rect, y: f32| -> f32 {
            let galley: Arc<Galley> = painter.layout(
                text.clone(),
                Self::font(theme),
                theme.color(role),
                self.wrap,
            );
            let size = galley.size();
            painter
                .with_clip_rect(area)
                .galley(egui::pos2(left, y), galley, theme.color(role));
            if !text.is_empty() {
                shown.push(text);
            }
            size.y
        };
        let mut y = self.top.min.y + metrics.gap_xs;
        y += put(
            legend_text(texts, layout),
            ColorRole::TextMuted,
            self.top,
            y,
        );
        if frame.capped && self.capped_row > 0.0 {
            put(
                capped_text(texts, frame.shown, frame.total),
                ColorRole::Warning,
                self.top,
                y,
            );
        }
        let mut y = self.bottom.min.y + metrics.gap_xs;
        let status_role = if current.is_some() {
            ColorRole::Text
        } else {
            ColorRole::TextMuted
        };
        let status = put(
            status_text(texts, layout, current),
            status_role,
            self.bottom,
            y,
        );
        y += status.max(self.status_rows) + metrics.gap_xs;
        put(
            texts.text("graph_view.space.hint"),
            ColorRole::TextMuted,
            self.bottom,
            y,
        );
        shown
    }
}

fn legend_text(texts: &CanvasTexts, layout: &SpaceLayout) -> String {
    if layout.nodes.is_empty() {
        texts.text("graph_view.space.empty")
    } else {
        texts.text("graph_view.space.legend")
    }
}

fn capped_text(texts: &CanvasTexts, shown: usize, total: usize) -> String {
    texts.render(
        &Msg::new("graph_view.space.capped")
            .with("shown", Arg::Int(i64::try_from(shown).unwrap_or(i64::MAX)))
            .with("total", Arg::Int(i64::try_from(total).unwrap_or(i64::MAX))),
    )
}

fn status_text(texts: &CanvasTexts, layout: &SpaceLayout, current: Option<usize>) -> String {
    match current {
        Some(index) => chosen_text(texts, layout, index),
        None if layout.nodes.is_empty() => String::new(),
        None => texts.text("graph_view.space.nothing_chosen"),
    }
}

/// The view, the chosen block and the hulls of groups in the accessibility tree.
#[allow(clippy::too_many_arguments)]
fn write_tree(
    ui: &mut Ui,
    id: Id,
    doc: &GraphDoc,
    camera: &OrbitCamera,
    texts: &CanvasTexts,
    layout: &SpaceLayout,
    frame: &SpaceFrame,
    current: Option<usize>,
    painted: &Painted,
) {
    let ctx = ui.ctx().clone();
    let name = texts.render(
        &Msg::new("graph_view.space.name").with("graph", Arg::Text(doc.graph().name.clone())),
    );
    let summary = texts.render(
        &Msg::new("graph_view.space.summary")
            .with("count", Arg::Count(layout.nodes.len() as u64))
            .with("layers", Arg::Int(layout.layers as i64))
            .with("yaw", Arg::Int(camera.yaw_degrees().round() as i64))
            .with("pitch", Arg::Int(camera.pitch_degrees().round() as i64))
            .with("zoom", Arg::Int((camera.zoom() * 100.0).round() as i64)),
    );
    let mut parts = vec![summary];
    if frame.capped {
        parts.push(capped_text(texts, frame.shown, frame.total));
    }
    parts.push(legend_text(texts, layout));
    parts.push(texts.text("graph_view.space.hint"));
    let description = texts.join(parts);
    // One child `Ui` in every frame, so that the widgets after the view keep their ids.
    let builder = UiBuilder::new()
        .max_rect(painted.scene)
        .accessibility_parent(id);
    let mut root = ui.new_child(builder);
    let seen = painted.scene.intersect(ui.clip_rect());
    let item = id.with("chosen");
    let chosen = current.and_then(|index| {
        let bounds = frame.drawn(index)?.bounds()?;
        Some((chosen_text(texts, layout, index), to_rect(bounds)))
    });
    if let Some((label, bounds)) = &chosen {
        element(&mut root, item, Role::ListItem, label, (*bounds, seen));
        ctx.accesskit_node_builder(item, |node| node.set_selected(true));
    }
    for (group, at) in &painted.hull_titles {
        let hull = &layout.groups[*group];
        let label = texts.render(
            &Msg::new("graph_view.space.group")
                .with("title", Arg::Text(hull.title.clone()))
                .with("count", Arg::Count(hull.members as u64)),
        );
        element(
            &mut root,
            id.with(("group", &hull.id)),
            Role::Group,
            &label,
            (*at, seen),
        );
    }
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(Role::Group);
        node.set_label(easylabs_egui_kit::display::one_line(&name));
        node.set_description(easylabs_egui_kit::display::one_line(&description));
        match &chosen {
            Some(_) => node.set_active_descendant(item.accesskit_id()),
            None => node.clear_active_descendant(),
        }
    });
}

/// One element of the tree below `parent`: `role`, the name `label`, drawn at `rect`, of
/// which only what lies in `seen` is in sight.
fn element(parent: &mut Ui, item: Id, role: Role, label: &str, (rect, seen): (Rect, Rect)) {
    let builder = UiBuilder::new()
        .scope_id(item)
        .max_rect(rect)
        .accessibility_role(role)
        .accessibility_label(easylabs_egui_kit::display::one_line(label));
    drop(parent.new_child(builder));
    let ctx = parent.ctx();
    a11y::name(ctx, item, label, None);
    set_place(ctx, item, rect, seen);
}

/// The node of the session the view treats as chosen: the one with the focus, else the
/// only selected one.
fn current_index(layout: &SpaceLayout, state: &EditorState) -> Option<usize> {
    if let Some(node) = state.focus.node() {
        return layout.position_of(node);
    }
    match state.selection.len() {
        1 => state
            .selection
            .iter()
            .next()
            .and_then(|node| layout.position_of(node)),
        _ => None,
    }
}

/// The text of the chosen block: title, id, layer, place and what its height says.
pub(crate) fn chosen_text(texts: &CanvasTexts, layout: &SpaceLayout, index: usize) -> String {
    let node: &SpaceNode = &layout.nodes[index];
    let mut parts = vec![
        texts.render(
            &Msg::new("graph_view.space.chosen")
                .with("title", Arg::Text(node.title.clone()))
                .with("id", Arg::Text(node.id.to_string()))
                .with("layer", Arg::Int(node.layer as i64 + 1))
                .with("layers", Arg::Int(layout.layers as i64))
                .with("lane", Arg::Int(node.lane as i64 + 1))
                .with("lanes", Arg::Int(node.lanes as i64)),
        ),
    ];
    if node.on_cycle {
        parts.push(texts.text("graph_view.space.on_cycle"));
    }
    match &node.size {
        SpaceSize::Known {
            output,
            shape,
            open_axes,
            ..
        } => {
            let written = shape_text(shape, ShapeNotation::ShapeOnly);
            parts.push(
                texts.render(
                    &Msg::new("graph_view.space.size_known")
                        .with("output", Arg::Text(output.clone()))
                        .with("shape", Arg::Code(written)),
                ),
            );
            if *open_axes > 0 {
                parts.push(texts.text("graph_view.space.size_open"));
            }
        }
        SpaceSize::Unchecked => parts.push(texts.text("graph_view.space.size_unknown")),
        SpaceSize::NoShape => parts.push(texts.text("graph_view.space.size_none")),
    }
    easylabs_egui_kit::display::one_line(&texts.join(parts)).into_owned()
}

/// Whether the view holds the keyboard focus. While it does, the arrows stay with it and
/// Tab leaves it.
fn keep_focus(ctx: &Context, id: Id) -> bool {
    let focused = ctx.memory(|memory| memory.has_focus(id));
    if focused {
        let filter = EventFilter {
            tab: false,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: false,
        };
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    }
    focused
}

fn to_screen_rect(rect: Rect) -> ScreenRect {
    ScreenRect::from_corners(
        ScreenPoint::new(rect.min.x, rect.min.y),
        ScreenPoint::new(rect.max.x, rect.max.y),
    )
}

fn to_rect(rect: ScreenRect) -> Rect {
    Rect::from_min_max(
        egui::pos2(rect.min.x, rect.min.y),
        egui::pos2(rect.max.x, rect.max.y),
    )
}
