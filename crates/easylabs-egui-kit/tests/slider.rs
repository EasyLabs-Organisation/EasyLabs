//! The slider: a rail to be seen on every surface, filled up to a handle in the accent colour.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{assert_idle, assert_named, harness_with_theme};
use easylabs_egui_kit::{slider, theme_of};
use easylabs_theme::{Rgba8, Role, Scale, ThemeKind, contrast_ratio};
use egui::accesskit::Role as A11yRole;
use egui::epaint::RectShape;
use egui::{Color32, Rect, Shape, Slider};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

/// A slider named "Share" from 0 to 100 that stands at `value`.
fn share(kind: ThemeKind, value: f32) -> Harness<'static, f32> {
    harness_with_theme(kind, Scale::default(), SMALL, value, |ui, value| {
        let shown = format!("{value} %");
        let control = Slider::new(value, 0.0..=100.0).step_by(5.0).text("Share");
        slider(ui, control, &shown);
    })
}

/// Where the slider of [`share`] stands.
fn place(harness: &Harness<'_, f32>) -> Rect {
    harness
        .get_by_role_and_label(A11yRole::Slider, "Share")
        .rect()
}

/// The rail, the filled part of it and the handle, as they were painted.
fn parts(harness: &Harness<'_, f32>) -> (RectShape, Option<RectShape>, RectShape) {
    let around = place(harness).expand(4.0);
    let kit = theme_of(&harness.ctx);
    let rail = kit.color(Role::BorderStrong);
    let accent = kit.color(Role::Accent);
    let find = |wanted: &dyn Fn(&RectShape) -> bool| -> Option<RectShape> {
        let shapes = &harness.output().shapes;
        shapes.iter().find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if around.contains_rect(shape.rect) && wanted(shape) => {
                Some(shape.clone())
            }
            _ => None,
        })
    };
    (
        find(&|shape| shape.fill == rail && shape.stroke.is_empty()).expect("a rail is drawn"),
        find(&|shape| shape.fill == accent && shape.stroke.is_empty()),
        find(&|shape| shape.stroke.color == accent).expect("a handle is drawn"),
    )
}

/// The contrast between two colours that let nothing through.
fn contrast(one: Color32, other: Color32) -> f32 {
    let opaque = |color: Color32| Rgba8::rgb(color.r(), color.g(), color.b());
    contrast_ratio(opaque(one), opaque(other))
}

#[test]
fn the_rail_and_the_handle_are_seen_on_every_surface() {
    for kind in ThemeKind::ALL {
        let mut harness = share(kind, 25.0);
        let kit = theme_of(&harness.ctx);
        let (rail, _, handle) = parts(&harness);
        // The edge of the handle is all of it: epaint fills a box with an edge this wide.
        assert!(
            2.0 * handle.stroke.width >= handle.rect.size().min_elem(),
            "{kind:?}: {handle:?}"
        );
        for ground in [Role::PaneBg, Role::RaisedBg, Role::InsetBg] {
            for part in [rail.fill, handle.stroke.color] {
                let seen = contrast(part, kit.color(ground));
                assert!(seen >= 3.0, "{kind:?}: {part:?} on {ground}: {seen:.2} : 1");
            }
        }
        assert_named(&harness);
        assert_idle(&mut harness);
    }
}

#[test]
fn the_rail_is_filled_up_to_the_handle_and_no_further() {
    for kind in ThemeKind::ALL {
        for value in [0.0, 25.0, 100.0] {
            let harness = share(kind, value);
            let (rail, filled, handle) = parts(&harness);
            let Some(filled) = filled else {
                assert_eq!(kind, ThemeKind::HighContrast, "{value}: nothing is filled");
                continue;
            };
            assert_ne!(kind, ThemeKind::HighContrast, "{value}: {filled:?}");
            assert_eq!(filled.rect.left(), rail.rect.left(), "{kind:?}, {value}");
            assert_eq!(filled.rect.height(), rail.rect.height());
            let end = filled.rect.right();
            assert!(
                handle.rect.left() <= end && end <= handle.rect.right(),
                "{kind:?}, {value}: filled up to {end}, the handle is {:?}",
                handle.rect
            );
        }
    }
}

#[test]
fn the_handle_stays_inside_the_slider_and_grows_under_the_pointer() {
    for value in [0.0, 100.0] {
        let mut harness = share(ThemeKind::Light, value);
        let slider = place(&harness);
        let (rail, _, at_rest) = parts(&harness);
        let inside = slider.expand(0.1);
        assert!(inside.contains_rect(at_rest.rect), "{value}: {at_rest:?}");
        assert!(rail.rect.height() < at_rest.rect.height());

        harness.hover_at(slider.center());
        harness.run();
        let (_, _, hovered) = parts(&harness);
        assert!(hovered.rect.height() > at_rest.rect.height(), "{value}");
        assert_eq!(place(&harness), slider, "{value}: the slider moved");
        assert_idle(&mut harness);
    }
}

#[test]
fn the_arrow_keys_move_the_handle_by_the_step() {
    let mut harness = share(ThemeKind::Dark, 25.0);
    let before = parts(&harness).2.rect.center();
    harness
        .get_by_role_and_label(A11yRole::Slider, "Share")
        .focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert_eq!(*harness.state(), 30.0);
    assert!(parts(&harness).2.rect.center().x > before.x);
    harness.get_by_label("30 %");
}
