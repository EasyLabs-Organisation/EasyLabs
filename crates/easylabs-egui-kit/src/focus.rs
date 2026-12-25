//! The visible keyboard focus.
//!
//! egui shows a focused button only in its "active" colours. The kit draws a ring in the
//! `focus_ring` colour around whatever has the keyboard focus, at the end of every frame,
//! so that every control, egui's own included, shows its focus the same way. A control
//! that draws its focus itself (a node of the graph editor) says so with
//! [`draws_own_focus`] and draws with [`paint_ring`].

use crate::theme::theme_of;
use crate::{KitTheme, follow};
use easylabs_theme::Role;
use egui::{Context, Id, LayerId, Painter, Rect, Stroke, StrokeKind};

/// The ids that draw their own focus this frame.
#[derive(Debug, Clone, Default)]
struct OwnFocus(Vec<Id>);

/// The key of [`OwnFocus`] in the data of the context.
fn own_focus_key() -> Id {
    Id::unique("easylabs_egui_kit.own_focus")
}

/// The corners of the widgets that are rounder than a button, this frame.
#[derive(Debug, Clone, Default)]
struct Rounded(Vec<(Id, f32)>);

/// The key of [`Rounded`] in the data of the context.
fn rounded_key() -> Id {
    Id::unique("easylabs_egui_kit.rounded")
}

/// Tells the kit that the corners of the widget `id` have this `radius`, so that the ring around
/// it follows them; without this the ring is as round as the one of a button. Call it every
/// frame the widget is shown.
pub fn round_ring(ctx: &Context, id: Id, radius: f32) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Rounded>(rounded_key())
            .0
            .push((id, radius));
    });
}

/// Tells the kit that the widget `id` draws its own focus ring this frame, so that the kit
/// draws none around it. Call it every frame the widget is shown.
pub fn draws_own_focus(ctx: &Context, id: Id) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<OwnFocus>(own_focus_key())
            .0
            .push(id);
    });
}

/// Paints the focus ring of `theme` around `rect`: outside it, at the focus distance.
pub fn paint_ring(painter: &Painter, theme: &KitTheme, rect: Rect) {
    ring(painter, theme, rect, theme.metrics().radius_s);
}

/// The ring around `rect`, a widget with corners of `radius`.
fn ring(painter: &Painter, theme: &KitTheme, rect: Rect, radius: f32) {
    let metrics = theme.metrics();
    painter.rect_stroke(
        rect.expand(metrics.focus_gap),
        theme.corner(radius + metrics.focus_gap),
        Stroke::new(metrics.focus_width, theme.color(Role::FocusRing)),
        StrokeKind::Outside,
    );
}

/// Where the widget `id` stands: its layer and the part of it that is in view, as drawn in this
/// frame or, if it was not drawn yet, in the last one. Use this for the widget that has the
/// keyboard focus, never its response: reading a response counts as looking for clicks, and in
/// a frame with a click elsewhere egui then takes the focus from the widget. That is the frame
/// in which a question opened by the click has just put the focus on its safe answer.
pub fn place_of(ctx: &Context, id: Id) -> Option<(LayerId, Rect)> {
    ctx.viewport(|viewport| {
        let passes = [&viewport.this_pass, &viewport.prev_pass];
        let widget = passes.iter().find_map(|pass| pass.widgets.get(id))?;
        Some((widget.layer_id, widget.interact_rect))
    })
}

/// Whether the keyboard focus has just come to the widget `id`: it is there now, and was not
/// at the end of the last pass. egui's own `gained_focus` does not say so for the arrow keys,
/// which move the focus after the pass has ended.
///
/// The kit brings what the focus comes to into view by itself, in every scroll area that shows
/// a bar. This is for what scrolls without one.
pub fn arrived(ctx: &Context, id: Id) -> bool {
    ctx.memory(|memory| memory.has_focus(id)) && follow::last_focus(ctx) != Some(id)
}

/// Whether the person uses the keyboard, or a screen reader: that was used last, and not the
/// pointer. A widget that draws its own focus ([`draws_own_focus`]) and takes the focus from a
/// click too asks this before it draws a ring: after a click everybody sees what was clicked.
pub fn by_keyboard(ctx: &Context) -> bool {
    !follow::by_pointer(ctx)
}

/// The controls drawn in `layer` in this frame so far that can be pressed and are not off, in the
/// order Tab goes through them.
pub fn controls(ctx: &Context, layer: LayerId) -> Vec<Id> {
    ctx.viewport(|viewport| {
        let widgets = viewport.this_pass.widgets.get_layer(layer);
        widgets
            .filter(|widget| widget.enabled && widget.sense.is_focusable())
            .filter(|widget| widget.sense.senses_click())
            .map(|widget| widget.id)
            .collect()
    })
}

/// Forgets the notes of the last frame.
pub(crate) fn begin_pass(ctx: &Context) {
    ctx.data_mut(|data| {
        data.remove_temp::<OwnFocus>(own_focus_key());
        data.remove_temp::<Rounded>(rounded_key());
    });
}

/// Draws the ring around the widget that has the focus, on its own layer, around the part
/// of it that is visible.
pub(crate) fn end_pass(ctx: &Context) {
    let Some(id) = ctx.memory(|memory| memory.focused()) else {
        return;
    };
    let own = ctx
        .data(|data| data.get_temp::<OwnFocus>(own_focus_key()))
        .is_some_and(|own| own.0.contains(&id));
    if own {
        return;
    }
    let Some((layer, rect)) = place_of(ctx, id) else {
        return;
    };
    if !rect.is_positive() {
        return;
    }
    let theme = theme_of(ctx);
    let radius = ctx
        .data(|data| data.get_temp::<Rounded>(rounded_key()))
        .and_then(|rounded| rounded.0.iter().find(|(of, _)| *of == id).copied())
        .map_or(theme.metrics().radius_s, |(_, radius)| radius);
    ring(&ctx.layer_painter(layer), &theme, rect, radius);
}
