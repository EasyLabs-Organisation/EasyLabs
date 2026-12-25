//! What an empty place shows: a picture, what is missing, one sentence, and the way on.

use crate::display::one_line;
use crate::theme::proportions::{EMPTY_ICON_LINES, EMPTY_WIDTH_LINES};
use crate::{Icon, a11y, page, theme};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::{InnerResponse, Rect, TextStyle, Ui, Vec2};

/// What an empty place shows: a large `icon`, a `title` that says what is missing, one sentence
/// of `text`, and below them what `add` draws, the one main action that leads on. Gives what
/// `add` gives.
///
/// All of it stands in the middle, one below the other, in a column no wider than a line that
/// reads well. For assistive technology it is one group named by the title and described by
/// the text, with the title as its heading; the icon is only a picture.
pub fn empty_state<R>(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    text: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    empty_place(ui, Some(icon), title, text, add).inner
}

/// An [`empty_state`] with or without a picture, with the response of its group.
pub(crate) fn empty_place<R>(
    ui: &mut Ui,
    icon: Option<Icon>,
    title: &str,
    text: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let description = (!text.is_empty()).then_some(text);
    a11y::named_scope(ui, A11yRole::Group, title, description, |ui| {
        let column = ui.vertical_centered(|ui| {
            let line = ui.text_style_height(&TextStyle::Body);
            // Before anything is in it: later the column could not get narrower.
            ui.set_max_width(ui.available_width().min(line * EMPTY_WIDTH_LINES));
            let between = ui.spacing().item_spacing.y;
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(metrics.gap_xl);
            if let Some(icon) = icon {
                let picture = Vec2::splat(line * EMPTY_ICON_LINES);
                let (_, ground) =
                    ui.allocate_space(picture + Vec2::splat(metrics.gap_m + metrics.gap_m));
                if ui.is_rect_visible(ground) {
                    let corner = kit.corner(metrics.radius_l);
                    ui.painter()
                        .rect_filled(ground, corner, kit.color(Role::AccentMuted));
                    let picture = Rect::from_center_size(ground.center(), picture);
                    icon.paint(ui, picture, kit.color(Role::Accent));
                }
                ui.add_space(metrics.gap_m);
            }
            page::heading(ui, &one_line(title));
            if !text.is_empty() {
                ui.add_space(metrics.gap_xs);
                page::hint(ui, &one_line(text));
            }
            ui.add_space(metrics.gap_l);
            ui.spacing_mut().item_spacing.y = between;
            add(ui)
        });
        column.inner
    })
}
