//! Dialogs and strips that fit the window, whatever its size and the size of the text.
//!
//! A dialog is never wider than the window leaves, and never taller: its body scrolls,
//! while its footer with the buttons that end it stays in view. So a dialog can always be
//! finished, also at 200 % text in a small window. A strip along the bottom stands there from
//! the first moment on, also when what it holds gets more or less.

use crate::theme;
use egui::{AsIdSalt, Context, Frame, Id, IdSalt, Panel, ScrollArea, Ui};

/// The room a dialog keeps from the edges of the window, on each side, in logical points.
fn edge_room(ctx: &Context) -> f32 {
    // The frame of a modal and a gap to the edge of the window.
    let metrics = *crate::theme_of(ctx).metrics();
    2.0 * metrics.gap_m
}

/// The width a dialog may take: `preferred`, but never wider than the window leaves.
pub fn dialog_width(ctx: &Context, preferred: f32) -> f32 {
    let room = ctx.content_rect().width() - 2.0 * edge_room(ctx);
    preferred.min(room).max(1.0)
}

/// The height a list or another scrolling part inside a dialog may take: `preferred`, but
/// never more than about half of the height of the window.
pub fn list_height(ctx: &Context, preferred: f32) -> f32 {
    let room = (ctx.content_rect().height() - 2.0 * edge_room(ctx)) / 2.0;
    preferred.min(room).max(1.0)
}

/// Has this frame drawn once more before anybody sees it, because a part of it knows its size
/// only now. Where egui allows no further pass, the next frame follows at once. `reason` is
/// for whoever looks into why a frame was drawn twice.
pub fn settle(ctx: &Context, reason: &'static str) {
    ctx.request_discard(reason);
    if !ctx.will_discard() {
        ctx.request_repaint();
    }
}

/// Draws `add` into a strip along the bottom of `ui`, with a line above it, as high as what it
/// holds. What is drawn next in `ui` gets the room above the strip.
///
/// egui places such a strip by the height it had when it was drawn last, and asks for no other
/// frame when that changed: until something else does, the strip would stand too high or reach
/// below the edge, and what is above it would fill a room of the wrong height. Here the frame
/// is drawn once more at once.
pub fn bottom_strip<R>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    frame: Frame,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let salt = IdSalt::new(id_salt);
    let height_id = ui.scope_id().with_salt(salt).with("easylabs.strip_height");
    let edge = ui.available_rect_before_wrap().bottom();
    let shown = Panel::bottom(salt).frame(frame).show(ui, add);
    let strip = shown.response.rect;
    let before: Option<f32> = ui.data_mut(|data| {
        let before = data.get_temp(height_id);
        data.insert_temp(height_id, strip.height());
        before
    });
    // A strip with more in it than the whole room holds never ends at the edge.
    let changed = before.is_none_or(|before| (before - strip.height()).abs() > 0.5);
    if changed && (strip.bottom() - edge).abs() > 0.5 {
        settle(ui.ctx(), "a strip along the bottom changed its height");
    }
    shown.inner
}

/// Keeps the control with the keyboard in view when the scroll area `ui` is the content of gets
/// lower, for example because a strip came below it. Call it after everything else in there.
///
/// What is typed can bring such a strip itself. It must not cover the field that is typed in.
pub fn keep_focus_in_view(ui: &Ui) {
    let room = ui.clip_rect().height();
    let room_id = ui.scope_id().with("easylabs.room");
    let before: Option<f32> = ui.data_mut(|data| {
        let before = data.get_temp(room_id);
        data.insert_temp(room_id, room);
        before
    });
    if before.is_none_or(|before| room >= before) {
        return;
    }
    let focused = ui.memory(egui::Memory::focused);
    let control = focused.and_then(|id| ui.ctx().read_response(id));
    // The keyboard may be in another pane, which does not move for this one.
    if let Some(control) = control.filter(|control| ui.min_rect().contains_rect(control.rect)) {
        control.scroll_to_me(None);
    }
}

/// Draws `body` in a vertical scroll area that never makes the dialog taller than the
/// window, then `footer` below it, always in view. `id` tells dialogs apart.
pub fn fitted<R>(
    ui: &mut Ui,
    id: &str,
    body: impl FnOnce(&mut Ui),
    footer: impl FnOnce(&mut Ui) -> R,
) -> R {
    let ctx = ui.ctx().clone();
    let metrics = *theme(ui).metrics();
    let id = Id::unique(("easylabs.fitted", id));
    let footer_id = id.with("footer");
    let remembered: Option<f32> = ui.data(|data| data.get_temp(footer_id));
    let footer_height = remembered.unwrap_or(2.0 * metrics.min_interactive);
    let spacing = ui.spacing().item_spacing.y;
    let margins = ui.style().spacing.window_margin.sum().y;
    let room = ctx.content_rect().height()
        - 2.0 * edge_room(&ctx)
        - margins
        - footer_height
        - 2.0 * spacing;
    ScrollArea::vertical()
        .id_salt(id.with("body"))
        .max_height(room.max(metrics.min_interactive))
        .auto_shrink([false, true])
        .show(ui, body);
    let shown = ui.scope(footer);
    let height = shown.response.rect.height();
    ui.data_mut(|data| data.insert_temp(footer_id, height));
    if remembered.is_none_or(|before| (before - height).abs() > 0.5) {
        ctx.request_discard("the footer of a dialog changed its height");
    }
    shown.inner
}
