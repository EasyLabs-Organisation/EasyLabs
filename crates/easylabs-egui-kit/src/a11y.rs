//! Names, places and announcements for assistive technology.
//!
//! egui 0.37 gives a `Ui` with an accessibility role and label no bounds, and a node without
//! bounds cannot be found by a screen reader. The functions here fill that gap and add what
//! egui has no call for: a description, and an announcement through a polite live status
//! node.

use crate::display::one_line;
use egui::accesskit::{Live, Role};
use egui::{Context, Id, InnerResponse, Label, Rect, Response, Ui, UiBuilder};

/// The key of the last announcement in the data of the context.
fn announcement_key() -> Id {
    Id::unique("easylabs_egui_kit.announcement")
}

/// The id of the status node that carries announcements.
fn status_id() -> Id {
    Id::unique("easylabs_egui_kit.status")
}

/// `rect` as the accessibility tree measures it: logical points of the window.
fn to_accesskit(rect: Rect) -> egui::accesskit::Rect {
    egui::accesskit::Rect {
        x0: rect.min.x.into(),
        y0: rect.min.y.into(),
        x1: rect.max.x.into(),
        y1: rect.max.y.into(),
    }
}

/// Gives the node `id` its place `rect` in window coordinates.
pub fn set_bounds(ctx: &Context, id: Id, rect: Rect) {
    ctx.accesskit_node_builder(id, |node| node.set_bounds(to_accesskit(rect)));
}

/// Gives the node `id` the name `label` and, if there is one, the longer `description` a
/// screen reader reads after the name. Both go in as one line without hidden characters
/// ([`one_line`]): they may hold names from outside.
pub fn name(ctx: &Context, id: Id, label: &str, description: Option<&str>) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_label(one_line(label));
        match description.filter(|text| !text.is_empty()) {
            Some(text) => node.set_description(one_line(text)),
            None => node.clear_description(),
        }
    });
}

/// Lets assistive technology read `text` for the label `id`, which shows only a short form of
/// it. The text of a label is its value, not its name; call this after the label was added.
pub fn whole_text(ctx: &Context, id: Id, text: &str) {
    ctx.accesskit_node_builder(id, |node| node.set_value(one_line(text)));
}

/// Runs `add_contents` in a child `Ui` that is one node of the accessibility tree: with
/// `role`, the name `label`, the `description`, and its place in the window.
pub fn named_scope<R>(
    ui: &mut Ui,
    role: Role,
    label: &str,
    description: Option<&str>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let builder = UiBuilder::new()
        .accessibility_role(role)
        .accessibility_label(one_line(label));
    let scope = ui.scope_builder(builder, add_contents);
    let ctx = ui.ctx();
    name(ctx, scope.response.id, label, description);
    set_bounds(ctx, scope.response.id, scope.response.rect);
    scope
}

/// Shows `label` as a heading: one node of the accessibility tree with the role of a heading,
/// the name `text` and, if there is one, the `description`. A heading in a [`named_scope`] would
/// be read twice, once as the scope and once as the label in it.
pub fn heading(ui: &mut Ui, label: Label, text: &str, description: Option<&str>) -> Response {
    let shown = ui.add(label);
    ui.ctx().accesskit_node_builder(shown.id, |node| {
        node.set_role(Role::Heading);
        // The text of a label is its value; that of a heading is its name.
        node.clear_value();
    });
    name(ui.ctx(), shown.id, text, description);
    shown
}

/// Says `text` to a screen reader without moving the focus: the text becomes the name of a
/// status node with polite live updates, and stays there until the next announcement. It
/// goes in as one line without hidden characters ([`one_line`]).
///
/// The node is written at the end of every frame, so this can be called from anywhere,
/// once per event.
pub fn announce(ctx: &Context, text: impl Into<String>) {
    let text = one_line(&text.into()).into_owned();
    ctx.data_mut(|data| data.insert_temp(announcement_key(), text));
    crate::plugin::install(ctx);
    ctx.request_repaint();
}

/// The text of the last announcement, if there was one.
pub fn announcement(ctx: &Context) -> Option<String> {
    ctx.data(|data| data.get_temp::<String>(announcement_key()))
}

/// Writes the status node with the last announcement. Called at the end of each frame.
pub(crate) fn end_pass(ctx: &Context) {
    let Some(text) = announcement(ctx) else {
        return;
    };
    // The node has no picture; it sits at the bottom left corner of the window, without
    // area, so that it has a place inside the window as every node must.
    let corner = ctx.viewport_rect().left_bottom();
    ctx.accesskit_node_builder(status_id(), |node| {
        node.set_role(Role::Status);
        node.set_label(text);
        node.set_live(Live::Polite);
        node.set_bounds(to_accesskit(Rect::from_min_max(corner, corner)));
    });
}
