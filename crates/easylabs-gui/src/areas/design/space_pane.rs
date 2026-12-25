//! The second view of the pane Graph: the open graph in space ([`SpaceView`]), and the
//! switch between it and the flat canvas.
//!
//! The flat canvas stays the default. The view in space shares the document, the selection
//! and the inspector with the canvas and changes nothing of the graph. Which view is shown
//! and how the view in space is turned are kept with the settings
//! ([`ViewMemory`](easylabs_workbench::ViewMemory)), never in the project; the zoom fits each
//! graph anew.

use super::DesignArea;
use crate::areas::{AreaContext, ShellRequest};
use crate::texts::UiTexts;
use easylabs_egui_kit::{a11y, theme};
use easylabs_graph_model::space::OrbitCamera;
use easylabs_graph_view::{SpaceView, canvas_id, jump_to_node, refit_space, space_id};
use easylabs_theme::Role;
use easylabs_workbench::{DesignView, ViewMemory};
use egui::{Align2, FontId, Sense, Ui, vec2};

/// Which view the pane shows and the camera of the view in space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpaceState {
    /// The view shown.
    pub view: DesignView,
    /// The camera of the view in space.
    pub camera: OrbitCamera,
    /// Whether the view and the camera were taken from the settings yet.
    loaded: bool,
}

impl Default for SpaceState {
    fn default() -> Self {
        Self {
            view: DesignView::Flat,
            camera: OrbitCamera::default(),
            loaded: false,
        }
    }
}

impl SpaceState {
    /// Takes the view and the angles of the camera from `memory`, once.
    pub fn load(&mut self, memory: &ViewMemory) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.view = memory.design_view;
        self.camera = OrbitCamera::new(
            f32::from(memory.space_yaw_degrees),
            f32::from(memory.space_pitch_degrees),
            1.0,
        );
    }

    /// What the settings keep of this state: the view and the angles in whole degrees.
    pub fn memory(&self) -> ViewMemory {
        // The angles are bounded by the camera ([-180, 180) and [-90, 90]); rounded they stay
        // within the range of the settings.
        ViewMemory {
            design_view: self.view,
            space_yaw_degrees: self.camera.yaw_degrees().round() as i16,
            space_pitch_degrees: self.camera.pitch_degrees().round() as i16,
        }
    }
}

/// The switch between the flat view and the view in space: two buttons, the shown one
/// marked by its ground and its accessible state. Returns the view asked for, if another.
pub fn view_switch(ui: &mut Ui, shown: DesignView, texts: &UiTexts) -> Option<DesignView> {
    let mut asked = None;
    let hint = texts.text("design.view.hint");
    for (view, short, name) in [
        (
            DesignView::Flat,
            "design.view.flat",
            "design.view.flat_name",
        ),
        (
            DesignView::Space,
            "design.view.space",
            "design.view.space_name",
        ),
    ] {
        let chosen = shown == view;
        let short = texts.text(short);
        let name = texts.text(name);
        if switch_button(ui, &short, &name, &hint, chosen).clicked() && !chosen {
            asked = Some(view);
        }
    }
    asked
}

/// One button of the switch: a short text (`2D`), a full name for screen readers that
/// holds the short text, the hint on hover.
fn switch_button(ui: &mut Ui, short: &str, name: &str, hint: &str, chosen: bool) -> egui::Response {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let font = FontId::proportional(kit.fonts().button);
    let galley = ui
        .painter()
        .layout_no_wrap(short.to_owned(), font.clone(), kit.color(Role::Text));
    let side = ui.spacing().interact_size.y.max(metrics.min_interactive);
    let width = (galley.size().x + metrics.gap_s * 2.0).max(side);
    let (rect, response) = ui.allocate_exact_size(vec2(width, side), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
    a11y::name(ui.ctx(), response.id, name, Some(hint));
    easylabs_egui_kit::focus::draws_own_focus(ui.ctx(), response.id);
    let painter = ui.painter();
    let corner = kit.corner(metrics.radius_s);
    if chosen {
        painter.rect_filled(rect, corner, kit.color(Role::SelectionBg));
    } else if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, corner, kit.color(Role::HoverBg));
    }
    let ink = if chosen {
        kit.color(Role::Accent)
    } else {
        kit.color(Role::Text)
    };
    painter.text(rect.center(), Align2::CENTER_CENTER, short, font, ink);
    if chosen {
        // Not by colour alone: the shown view is underlined as well.
        let line = egui::Rect::from_min_max(
            egui::pos2(
                rect.min.x + metrics.gap_xs,
                rect.max.y - metrics.strong_stroke,
            ),
            egui::pos2(rect.max.x - metrics.gap_xs, rect.max.y),
        );
        painter.rect_filled(line, 0.0, ink);
    }
    if response.has_focus() {
        easylabs_egui_kit::focus::paint_ring(painter, &kit, rect);
    }
    response.on_hover_text(format!("{name}\n{hint}"))
}

impl DesignArea {
    /// Shows `view` from now on and keeps that with the settings. Leaving the view in space
    /// for the canvas moves the canvas to the block chosen there.
    pub(super) fn switch_view(
        &mut self,
        view: DesignView,
        ui: &egui::Context,
        ctx: &mut AreaContext<'_>,
    ) {
        if self.space.view == view {
            return;
        }
        self.space.view = view;
        if view == DesignView::Flat
            && let Some(session) = self.session()
            && let Some(node) = session.state.focus.node()
        {
            jump_to_node(ui, &session.doc.graph().name, node.clone());
        }
        ctx.request(ShellRequest::RememberViews(self.space.memory()));
        ui.request_repaint();
    }

    /// Fits the view in space to the whole graph in its next frame.
    pub(super) fn refit_space(&self, ui: &egui::Context) {
        if let Some(session) = self.session() {
            refit_space(ui, &session.doc.graph().name);
        }
    }

    /// Gives the keyboard to the open graph, in the view of it that is shown.
    pub(super) fn keyboard_to_graph(&self, ui: &egui::Context) {
        let Some(session) = self.session() else {
            return;
        };
        let name = &session.doc.graph().name;
        let shown = match self.space.view {
            DesignView::Flat => canvas_id(name),
            DesignView::Space => space_id(name),
        };
        ui.memory_mut(|memory| memory.request_focus(shown));
    }

    /// The view in space of the open graph, in the place of the canvas.
    pub(super) fn space_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let language = ctx.texts.language();
        if self.canvas_texts(language).is_none() {
            return;
        }
        let Some(texts) = self.canvas_texts.take() else {
            return;
        };
        let mut camera = self.space.camera;
        let Some(session) = self.session_mut() else {
            self.canvas_texts = Some(texts);
            return;
        };
        let annotations = session.check.as_ref().map(|check| &check.annotations);
        SpaceView {
            doc: &session.doc,
            catalog: &session.catalog,
            annotations,
            state: &mut session.state,
            camera: &mut camera,
            texts: &texts,
            decor: &session.decor,
        }
        .show(ui);
        // The inspector follows the block chosen in space, as it follows the canvas.
        let single = match session.state.selection.len() {
            1 => session.state.selection.iter().next().cloned(),
            _ => None,
        };
        if single != session.followed {
            if let Some(node) = &single {
                session.inspected = Some(node.clone());
            }
            session.followed = single;
        }
        self.canvas_texts = Some(texts);
        self.space.camera = camera;
        // Kept once the pointer is released, so that turning by dragging does not write the
        // settings in every frame.
        let memory = self.space.memory();
        let dragging = ui.input(|input| input.pointer.any_down());
        if memory != *ctx.views && !dragging {
            ctx.request(ShellRequest::RememberViews(memory));
        }
    }
}
