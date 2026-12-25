//! A slider whose rail and handle can be seen in every theme.
//!
//! egui draws the rail of a slider in the fill of a resting control, which the themes keep
//! close to the surface beneath it. Here the rail takes the strong border colour, which
//! holds 3 : 1 against every surface (4.5 : 1 in high contrast), its part up to the handle and
//! the handle take the accent, and the number stands beside it as ordinary text instead of in a
//! field of that colour.

use crate::display::one_line;
use crate::theme;
use egui::{Label, Response, RichText, Slider, Ui};

/// Adds `slider` with a visible rail, then `value` as text beside it, as one safe line. The slider keeps its
/// own name for assistive technology (give it one with [`Slider::text`]) and its value;
/// the arrow keys move it by its step.
pub fn slider(ui: &mut Ui, slider: Slider<'_>, value: &str) -> Response {
    let kit = theme(ui);
    ui.horizontal_wrapped(|ui| {
        let response = ui
            .scope(|ui| {
                theme::style_slider(ui.style_mut(), &kit);
                ui.add(slider.show_value(false))
            })
            .inner;
        ui.add(Label::new(RichText::new(one_line(value)).monospace()).selectable(false));
        response
    })
    .inner
}
