//! A question mark beside a word, with the explanation of it.

use crate::display::one_line;
use crate::theme::proportions::HELP_WIDTH_LINES;
use crate::tile::show_cursor;
use crate::{Icon, a11y, theme};
use easylabs_theme::{MIN_INTERACTIVE_PX, Role};
use egui::accesskit::Role as A11yRole;
use egui::{
    Label, PointerButton, Rect, Response, RichText, Sense, TextStyle, Tooltip, Ui, Vec2, WidgetInfo,
};

/// A small question mark that explains something in a sentence or two. `text` shows beside it
/// while it is pointed at, and while it has the keyboard focus, which a click gives it: Escape,
/// Tab, a second click and a click elsewhere put the text away again.
///
/// `name` is what it explains. For assistive technology it is a button of this name, described
/// by `text`.
pub fn help(ui: &mut Ui, name: &str, text: &str) -> Response {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let line = ui.text_style_height(&TextStyle::Body);
    let side = line.max(MIN_INTERACTIVE_PX);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let id = response.id;
    let name = one_line(name);
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(A11yRole::Button, enabled, &name));
    a11y::name(ui.ctx(), id, &name, Some(text));
    show_cursor(ui, &response);

    if response.clicked() {
        let open = ui.memory(|memory| memory.has_focus(id));
        if open && response.clicked_by(PointerButton::Primary) {
            response.surrender_focus();
        } else {
            response.request_focus();
        }
    }
    let open = ui.memory(|memory| memory.has_focus(id));
    if ui.is_rect_visible(rect) {
        let color = if open || response.hovered() {
            let corner = kit.corner(metrics.radius_s);
            ui.painter()
                .rect_filled(rect, corner, kit.color(Role::HoverBg));
            kit.color(Role::Text)
        } else {
            kit.color(Role::TextMuted)
        };
        let picture = Rect::from_center_size(rect.center(), Vec2::splat(line));
        Icon::Question.paint(ui, picture, color);
    }

    if open || Tooltip::should_show_tooltip(&response, true) {
        // In a narrow window the tip keeps room for its frame.
        let room = ui.ctx().content_rect().width() - metrics.gap_xl - metrics.gap_xl;
        let width = room.min(line * HELP_WIDTH_LINES).max(1.0);
        Tooltip::for_widget(&response)
            .gap(metrics.gap_xs)
            .width(width)
            .show(|ui| {
                // The same width in every frame: else the text would wrap anew by the width it
                // had before.
                ui.set_max_width(width);
                ui.add(Label::new(RichText::new(one_line(text))).wrap());
            });
    }
    response
}
