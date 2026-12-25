//! A choice box with its name: beside it, or above it where the two do not fit side by side.

use crate::shell::text_width;
use egui::{AsIdSalt, ComboBox, Label, Response, TextStyle, Ui};

/// Draws a choice box named `label` that shows `selected` and, while it is open, what `add`
/// draws. Its name stands beside it. Where not even the longest word of the name fits there, the
/// name stands above the box and the box takes the width there is: else the name would run down
/// in single letters, or past the edge. Pointed at, the box shows `tip`, if there is one. Returns
/// the box.
pub(super) fn choice_box(
    ui: &mut Ui,
    salt: impl AsIdSalt,
    label: &str,
    selected: &str,
    tip: Option<&str>,
    add: impl FnOnce(&mut Ui),
) -> Response {
    let spacing = ui.spacing();
    // What egui makes of the box: its text and the arrow within the padding.
    let boxed = (text_width(ui, selected, TextStyle::Button)
        + spacing.icon_spacing
        + spacing.icon_width
        + 2.0 * spacing.button_padding.x)
        .max(spacing.combo_width);
    let gap = spacing.item_spacing.x;
    let word = label
        .split_whitespace()
        .map(|word| text_width(ui, word, TextStyle::Body))
        .fold(0.0, f32::max);
    let shown = if boxed + gap + word <= ui.available_width() {
        let shown = ComboBox::new(salt, label)
            .selected_text(selected)
            .show_ui(ui, add);
        shown.response
    } else {
        let name = ui.add(Label::new(label).wrap());
        let width = ui.available_width();
        let shown = ComboBox::from_id_salt(salt)
            .selected_text(selected)
            .width(width)
            .show_ui(ui, add);
        shown.response.labelled_by(name.id)
    };
    match tip {
        Some(tip) => shown.on_hover_text(tip),
        None => shown,
    }
}
