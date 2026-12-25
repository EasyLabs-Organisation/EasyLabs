//! A bar whose end is not known yet is drawn in the accent colour, which stands out from
//! the ground of the bar, not in the quiet accent that barely does.

use easylabs_egui_kit::progress_row;
use easylabs_egui_kit::testing::harness_with_theme;
use easylabs_theme::{DesignTokens, Rgba8, Role, Scale, ThemeKind, contrast_ratio};
use egui::accesskit::Role as A11yRole;
use egui::epaint::RectShape;
use egui::{Color32, Shape};
use egui_kittest::kittest::Queryable as _;

fn colours(shape: &Shape, found: &mut Vec<Color32>) {
    match shape {
        Shape::Rect(rect) => found.push(rect.fill),
        Shape::LineSegment { stroke, .. } => found.push(stroke.color),
        Shape::Path(path) => {
            found.push(path.fill);
            if let egui::epaint::ColorMode::Solid(colour) = path.stroke.color {
                found.push(colour);
            }
        }
        Shape::Mesh(mesh) => found.extend(mesh.vertices.iter().map(|vertex| vertex.color)),
        Shape::Vec(shapes) => {
            for inner in shapes {
                colours(inner, found);
            }
        }
        _ => {}
    }
}

fn to_color(role: Role, kind: ThemeKind) -> Color32 {
    let tokens = DesignTokens::builtin().expect("the shipped design loads");
    let colour = tokens.palette(kind).color(role);
    Color32::from_rgba_unmultiplied(colour.r, colour.g, colour.b, colour.a)
}

#[test]
fn a_bar_without_an_end_is_drawn_in_a_colour_that_stands_out() {
    for kind in ThemeKind::ALL {
        let mut harness =
            harness_with_theme(kind, Scale::default(), (360.0, 80.0), (), |ui, ()| {
                progress_row(ui, "Preparing", None, false);
            });
        harness.run();
        let mut found = Vec::new();
        for clipped in &harness.output().shapes {
            colours(&clipped.shape, &mut found);
        }
        let accent = to_color(Role::Accent, kind);
        let quiet = to_color(Role::AccentMuted, kind);
        assert!(found.contains(&accent), "{kind:?}: no accent in {found:?}");
        assert!(
            !found.contains(&quiet),
            "{kind:?}: the quiet accent is drawn"
        );
        let tokens = DesignTokens::builtin().expect("the shipped design loads");
        let palette = tokens.palette(kind);
        assert!(
            contrast_ratio(palette.accent, palette.inset_bg) >= 3.0,
            "{kind:?}"
        );
        // And from the ground it really has: a quiet fill, in high contrast with an edge.
        let place = harness
            .get_by_role_and_label(A11yRole::ProgressIndicator, "Preparing")
            .rect();
        let track: Vec<RectShape> = harness
            .output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(shape) if (shape.rect.center() - place.center()).length() < 0.1 => {
                    Some(shape.clone())
                }
                _ => None,
            })
            .collect();
        let ground = track.first().expect("the bar has a ground").fill;
        let ground = Rgba8::rgb(ground.r(), ground.g(), ground.b());
        let seen = contrast_ratio(palette.accent, ground);
        assert!(seen >= 3.0, "{kind:?}: {seen:.2} : 1");
        let edge = track.iter().any(|shape| !shape.stroke.is_empty());
        assert_eq!(edge, kind == ThemeKind::HighContrast, "{kind:?}: {track:?}");
    }
}
