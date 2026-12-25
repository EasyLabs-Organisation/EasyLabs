//! Which buttons of a window stand out: those filled in the accent colour, as the main action of
//! a view is.

use easylabs_egui_kit::theme_of;
use easylabs_gui::App;
use easylabs_theme::Role as ColorRole;
use egui::{Color32, Rect, Shape, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// The names of the buttons that are filled in the accent colour, as the main action of a view
/// is.
pub fn filled_buttons(harness: &Harness<'_, App>) -> Vec<String> {
    let accent = theme_of(&harness.ctx).color(ColorRole::Accent);
    let shapes = &harness.output().shapes;
    harness
        .query_all_by_role(Role::Button)
        .filter(|button| {
            let place = button.rect();
            shapes
                .iter()
                .any(|clipped| is_ground(&clipped.shape, place, accent))
        })
        .filter_map(|button| button.accesskit_node().label())
        .collect()
}

/// Whether `shape` is a rectangle of `color` that lies where `place` is.
fn is_ground(shape: &Shape, place: Rect, color: Color32) -> bool {
    match shape {
        Shape::Rect(ground) => {
            ground.fill == color
                && ground.rect.min.distance(place.min) < 2.0
                && ground.rect.max.distance(place.max) < 2.0
        }
        Shape::Vec(shapes) => shapes.iter().any(|shape| is_ground(shape, place, color)),
        _ => false,
    }
}
