//! Icons: each one has a form of its own, also as small as a line of text; none leaves its
//! square; and on a button it stands beside the text, in the colour of the text.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{assert_idle, assert_named, harness_with_theme};
use easylabs_egui_kit::{Icon, icon, theme_of};
use easylabs_theme::{Role, Scale, ThemeKind};
use egui::accesskit::Role as A11yRole;
use egui::epaint::ColorMode;
use egui::{Button, Color32, Pos2, Rect, Shape, Stroke, Vec2, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

/// The side of an icon beside a line of text, and the width of its lines.
const SIDE: f32 = 16.0;
const LINE: f32 = 1.5;

/// How many points of a raster of [`SIDE`] by [`SIDE`] two icons differ in at least.
const APART: usize = 10;

/// The icon in a square with its corner at the origin.
fn drawn(icon: Icon, side: f32) -> (Rect, Vec<Shape>) {
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(side));
    (rect, icon.shapes(rect, Stroke::new(LINE, Color32::WHITE)))
}

/// Whether `shape` covers `point`.
fn covers(shape: &Shape, point: Pos2) -> bool {
    match shape {
        Shape::Circle(circle) => {
            let away = circle.center.distance(point);
            if circle.stroke.is_empty() {
                away <= circle.radius
            } else {
                (away - circle.radius).abs() <= circle.stroke.width / 2.0
            }
        }
        Shape::Path(path) => {
            // A closed line comes from its last point.
            let before = path.points.last().filter(|_| path.closed);
            let way: Vec<Pos2> = before.into_iter().chain(&path.points).copied().collect();
            if path.fill.a() > 0 {
                // Inside of a form without a dent, a point is on the same side of every edge.
                return way.windows(2).all(|side| {
                    let (edge, to) = (side[1] - side[0], point - side[0]);
                    edge.x * to.y - edge.y * to.x >= 0.0
                });
            }
            way.windows(2).any(|side| {
                let edge = side[1] - side[0];
                let along = (point - side[0]).dot(edge) / edge.length_sq();
                let nearest = side[0] + along.clamp(0.0, 1.0) * edge;
                nearest.distance(point) <= path.stroke.width / 2.0
            })
        }
        other => panic!("an icon is made of lines and circles, not of {other:?}"),
    }
}

/// Which points of the raster an icon covers.
fn raster(icon: Icon) -> Vec<bool> {
    let (_, shapes) = drawn(icon, SIDE);
    let side = SIDE as u8;
    (0..side)
        .flat_map(|down| (0..side).map(move |across| (across, down)))
        .map(|(across, down)| pos2(f32::from(across) + 0.5, f32::from(down) + 0.5))
        .map(|point| shapes.iter().any(|shape| covers(shape, point)))
        .collect()
}

#[test]
fn every_icon_has_a_form_of_its_own_beside_a_line_of_text() {
    let rasters: Vec<(Icon, Vec<bool>)> =
        Icon::ALL.iter().map(|&icon| (icon, raster(icon))).collect();
    for (index, (first, one)) in rasters.iter().enumerate() {
        assert!(one.iter().any(|covered| *covered), "{first:?} is empty");
        for (second, other) in &rasters[index + 1..] {
            let apart = one.iter().zip(other).filter(|(a, b)| a != b).count();
            assert!(
                apart >= APART,
                "{first:?} and {second:?} differ in {apart} points only"
            );
        }
    }
}

#[test]
fn an_icon_stays_inside_its_square_at_every_size() {
    for icon in Icon::ALL {
        for side in [13.0, SIDE, 24.0, 48.0] {
            let (rect, shapes) = drawn(*icon, side);
            for shape in shapes {
                let bounds = shape.visual_bounding_rect();
                assert!(
                    rect.contains_rect(bounds),
                    "{icon:?} at {side}: {bounds:?} in {rect:?}"
                );
            }
        }
    }
}

/// Where the last frame drew lines and circles in `color`, all of them together.
fn ink<S>(harness: &Harness<'_, S>, color: Color32) -> Rect {
    harness
        .output()
        .shapes
        .iter()
        .filter(|clipped| match &clipped.shape {
            Shape::Circle(circle) => circle.fill == color || circle.stroke.color == color,
            Shape::Path(path) => path.stroke.color == ColorMode::Solid(color),
            _ => false,
        })
        .map(|clipped| clipped.shape.visual_bounding_rect())
        .fold(Rect::NOTHING, |all, bounds| all | bounds)
}

#[test]
fn on_a_button_an_icon_stands_before_the_text_in_the_colour_of_the_text() {
    let mut harness =
        harness_with_theme(ThemeKind::Light, Scale::default(), SMALL, (), |ui, ()| {
            let _ = ui.button("Plain");
            let _ = ui.add(Button::new((Icon::Play.atom(ui), "Start")));
        });
    harness.run();
    let button = harness
        .get_by_role_and_label(A11yRole::Button, "Start")
        .rect();
    let plain = harness
        .get_by_role_and_label(A11yRole::Button, "Plain")
        .rect();
    assert_eq!(
        button.height(),
        plain.height(),
        "an icon makes no button higher"
    );
    let color = theme_of(&harness.ctx).color(Role::Text);
    let ink = ink(&harness, color);
    assert!(button.contains_rect(ink), "{ink:?} in {button:?}");
    assert!(ink.center().x < button.center().x, "{ink:?} in {button:?}");
    assert!((ink.center().y - button.center().y).abs() < 1.5, "{ink:?}");
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn an_icon_alone_is_a_picture_in_the_colour_of_its_role() {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        ui.horizontal(|ui| {
            icon(ui, Icon::Shield, Role::Success);
            ui.label("Checked");
        });
    });
    harness.run();
    let ink = ink(&harness, theme_of(&harness.ctx).color(Role::Success));
    let text = harness.get_by_label("Checked").rect();
    assert!(ink.is_positive() && ink.right() <= text.left(), "{ink:?}");
    assert!(ink.height() <= text.height() + 1.0, "{ink:?} at {text:?}");
    assert_named(&harness);
    assert_idle(&mut harness);
}
