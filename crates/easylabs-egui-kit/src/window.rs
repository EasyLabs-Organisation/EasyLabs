//! The head of a window that shows no title bar of egui, and the frame of a question.

use crate::{Icon, icon_button, page, theme, theme_of};
use egui::{Align, Context, Frame, Layout, Response, Ui, vec2};

/// The head of a window without egui's title bar: `title` as a heading at the left and, at the
/// right, a button with a cross named `close_name`, whose response is returned. The cross is
/// drawn first, so the keyboard reaches it before anything else in the window.
///
/// Draw it above the part of the window that scrolls, so that it stays in view. A window
/// without a title bar is moved by any of its free places.
pub fn window_head(ui: &mut Ui, title: &str, close_name: &str) -> Response {
    window_head_with(ui, title, close_name, 0, |_| {})
}

/// [`window_head`] with `count` square buttons ([`icon_button`]) between the title and the
/// cross, drawn by `beside` from left to right, such as "Undo" and "Redo". The keyboard
/// reaches them after the cross.
pub fn window_head_with(
    ui: &mut Ui,
    title: &str,
    close_name: &str,
    count: u8,
    beside: impl FnOnce(&mut Ui),
) -> Response {
    let side = theme(ui).metrics().min_interactive;
    let width = ui.available_width();
    let from_right = Layout::right_to_left(Align::Center);
    ui.allocate_ui_with_layout(vec2(width, side), from_right, |ui| {
        let cross = icon_button(ui, Icon::Close, close_name);
        if count > 0 {
            let gaps = f32::from(count - 1) * ui.spacing().item_spacing.x;
            let room = vec2(f32::from(count) * side + gaps, side);
            ui.allocate_ui_with_layout(room, Layout::left_to_right(Align::Center), beside);
        }
        // The title takes what is left, on as many lines as it needs.
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            page::heading(ui, title);
        });
        cross
    })
    .inner
}

/// The frame of a question over the window: egui's popup with more room around its words and
/// the corners of a window.
pub fn dialog_frame(ctx: &Context) -> Frame {
    let theme = theme_of(ctx);
    let style = ctx.global_style();
    Frame::popup(&style)
        .inner_margin(theme.margin(theme.metrics().gap_l))
        .corner_radius(style.visuals.window_corner_radius)
}
