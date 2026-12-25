//! How egui's own controls look under the theme: soft buttons without an edge, an edge around
//! what takes a value, a shadow below windows and menus, and scroll bars that are seen at rest
//! and cover nothing. In high contrast lines do the work of the soft fills and shadows.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{assert_idle, drawn_rows, harness_with_theme, test_settings};
use easylabs_egui_kit::{
    a11y, apply_theme, apply_theme_settings, primary_button, small_button, theme, theme_of,
};
use easylabs_theme::{DesignTokens, Rgba8, Role, Scale, ThemeKind, contrast_ratio};
use egui::accesskit::Role as A11yRole;
use egui::epaint::RectShape;
use egui::{
    Button, Color32, Context, DragValue, Rect, ScrollArea, Shadow, Shape, Stroke, TextEdit, Ui,
    vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

fn builtin() -> DesignTokens {
    DesignTokens::builtin().unwrap_or_else(|error| panic!("built-in tokens: {error}"))
}

/// What the controls of a test hold.
#[derive(Debug, Default)]
struct Values {
    name: String,
    count: u32,
    chosen: bool,
}

/// One of each control of egui the window is built from.
fn controls(ui: &mut Ui, values: &mut Values) {
    let _ = ui.button("Button");
    let _ = ui.selectable_label(true, "Chosen");
    let _ = ui.selectable_label(false, "Not chosen");
    let name = ui.add(TextEdit::singleline(&mut values.name));
    a11y::name(ui.ctx(), name.id, "Name", None);
    let count = ui.add(DragValue::new(&mut values.count));
    a11y::name(ui.ctx(), count.id, "Count", None);
    ui.checkbox(&mut values.chosen, "Box");
    let _ = ui.radio(true, "Circle");
}

/// Every shape of the last frame, those that are parts of another one included.
fn painted<S>(harness: &Harness<'_, S>) -> Vec<Shape> {
    fn add(shape: &Shape, found: &mut Vec<Shape>) {
        if let Shape::Vec(parts) = shape {
            for part in parts {
                add(part, found);
            }
        } else {
            found.push(shape.clone());
        }
    }
    let mut found = Vec::new();
    for clipped in &harness.output().shapes {
        add(&clipped.shape, &mut found);
    }
    found
}

/// The frame of the control that stands at `place`. It is the last one painted there: a control
/// alone in the window has a ground of its own size below it.
fn frame_at<S>(harness: &Harness<'_, S>, place: Rect) -> RectShape {
    let same =
        |rect: Rect| (rect.min - place.min).length() < 0.1 && (rect.max - place.max).length() < 0.1;
    painted(harness)
        .into_iter()
        .rev()
        .find_map(|shape| match shape {
            Shape::Rect(shape) if same(shape.rect) => Some(shape),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no frame is painted at {place:?}"))
}

/// The edges that are to be seen within `place`: of a frame, a box or a circle.
fn edges_in<S>(harness: &Harness<'_, S>, place: Rect) -> Vec<Stroke> {
    let place = place.expand(1.0);
    painted(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if place.contains_rect(shape.rect) => Some(shape.stroke),
            Shape::Circle(shape) if place.contains(shape.center) => Some(shape.stroke),
            _ => None,
        })
        .filter(|edge| !edge.is_empty())
        .collect()
}

/// The contrast of what is painted in `colour` on `ground`, which lets nothing through.
fn contrast(colour: Color32, ground: Color32) -> f32 {
    let seen = |colour: Color32| Rgba8::rgb(colour.r(), colour.g(), colour.b());
    contrast_ratio(seen(ground.blend(colour)), seen(ground))
}

/// Where the button `label` stands, and where its letters do.
fn button_and_letters<S>(harness: &Harness<'_, S>, label: &str) -> (Rect, Rect) {
    let button = harness
        .get_by_role_and_label(A11yRole::Button, label)
        .rect();
    let letters = drawn_rows(harness, |_| false)
        .into_iter()
        .find(|row| row.text == label)
        .unwrap_or_else(|| panic!("“{label}” is not drawn"))
        .ink;
    (button, letters)
}

#[test]
fn a_button_is_a_quiet_fill_and_what_takes_a_value_has_an_edge() {
    for kind in ThemeKind::ALL {
        let outlines = kind == ThemeKind::HighContrast;
        let mut harness =
            harness_with_theme(kind, Scale::default(), SMALL, Values::default(), controls);
        harness.run();
        let kit = theme_of(&harness.ctx);
        assert_eq!(kit.outlines(), outlines, "{kind:?}");
        let place = |role, label: &str| harness.get_by_role_and_label(role, label).rect();

        let button = frame_at(&harness, place(A11yRole::Button, "Button"));
        assert_ne!(button.fill, Color32::TRANSPARENT, "{kind:?}");
        assert_eq!(button.stroke.is_empty(), !outlines, "{kind:?}: {button:?}");
        let chosen = frame_at(&harness, place(A11yRole::Button, "Chosen"));
        assert_eq!(chosen.fill, kit.color(Role::SelectionBg), "{kind:?}");
        assert_eq!(chosen.stroke.is_empty(), !outlines, "{kind:?}: {chosen:?}");
        // What can be chosen and is not is text alone until the pointer reaches it.
        let other = frame_at(&harness, place(A11yRole::Button, "Not chosen"));
        assert_eq!(other.fill, Color32::TRANSPARENT, "{kind:?}");
        assert!(other.stroke.is_empty(), "{kind:?}: {other:?}");

        for (role, label) in [
            (A11yRole::TextInput, "Name"),
            (A11yRole::SpinButton, "Count"),
            (A11yRole::CheckBox, "Box"),
            (A11yRole::RadioButton, "Circle"),
        ] {
            let edges = edges_in(&harness, place(role, label));
            assert!(!edges.is_empty(), "{kind:?}: {label} has no edge");
            for edge in edges {
                for ground in [Role::PaneBg, Role::RaisedBg, Role::InsetBg] {
                    let seen = contrast(edge.color, kit.color(ground));
                    assert!(
                        seen >= 3.0,
                        "{kind:?}: the edge of {label} on {ground} has {seen:.2} : 1"
                    );
                }
            }
        }
        if !outlines {
            // A number to drag looks like the field it becomes for typing.
            let count = frame_at(&harness, place(A11yRole::SpinButton, "Count"));
            assert_eq!(count.fill, kit.color(Role::InsetBg), "{kind:?}");
        }
        assert_idle(&mut harness);
    }
}

#[test]
fn a_button_becomes_stronger_under_the_pointer_and_takes_the_accent_when_pressed() {
    for kind in ThemeKind::ALL {
        let mut harness = harness_with_theme(kind, Scale::default(), SMALL, (), |ui, ()| {
            let _ = ui.button("Button");
        });
        harness.run();
        let kit = theme_of(&harness.ctx);
        let place = harness
            .get_by_role_and_label(A11yRole::Button, "Button")
            .rect();
        let ground = kit.color(Role::PaneBg);
        let at_rest = frame_at(&harness, place).fill;

        harness.hover_at(place.center());
        harness.run();
        let hovered = frame_at(&harness, place).fill;
        assert_eq!(hovered, kit.color(Role::HoverBg), "{kind:?}");
        assert!(
            contrast(hovered, ground) > contrast(at_rest, ground),
            "{kind:?}: {hovered:?} is not stronger than {at_rest:?}"
        );

        harness.drag_at(place.center());
        harness.run();
        let pressed = frame_at(&harness, place).fill;
        assert_eq!(pressed, kit.color(Role::AccentMuted), "{kind:?}");
        harness.drop_at(place.center());
        harness.run();
    }
}

#[test]
fn a_button_keeps_its_size_and_its_letters_their_place_in_every_state() {
    const LABELS: [&str; 6] = ["Usual", "Main", "Small", "Own edge", "Chosen", "Not chosen"];
    for kind in ThemeKind::ALL {
        let mut harness = harness_with_theme(kind, Scale::default(), SMALL, (), |ui, ()| {
            let danger = theme(ui).color(Role::Danger);
            let _ = ui.button("Usual");
            primary_button(ui, "Main");
            small_button(ui, "Small");
            let _ = ui.add(Button::new("Own edge").stroke(Stroke::new(1.0, danger)));
            let _ = ui.selectable_label(true, "Chosen");
            let _ = ui.selectable_label(false, "Not chosen");
        });
        harness.run();
        for label in LABELS {
            let at_rest = button_and_letters(&harness, label);
            let middle = at_rest.0.center();
            harness.hover_at(middle);
            harness.run();
            assert_eq!(
                button_and_letters(&harness, label),
                at_rest,
                "{kind:?}: {label} under the pointer"
            );
            harness.drag_at(middle);
            harness.run();
            assert_eq!(
                button_and_letters(&harness, label),
                at_rest,
                "{kind:?}: {label} pressed"
            );
            harness.drop_at(middle);
            harness.run();
            harness
                .get_by_role_and_label(A11yRole::Button, label)
                .focus();
            harness.run();
            assert_eq!(
                button_and_letters(&harness, label),
                at_rest,
                "{kind:?}: {label} with the keyboard focus"
            );
        }
        assert_idle(&mut harness);
    }
}

#[test]
fn a_button_keeps_the_fill_and_the_edge_it_brings_itself() {
    for kind in ThemeKind::ALL {
        let mut harness = harness_with_theme(kind, Scale::default(), SMALL, (), |ui, ()| {
            let kit = theme(ui);
            let _ = ui.add(
                Button::new("Own")
                    .fill(kit.color(Role::InsetBg))
                    .stroke(Stroke::new(1.0, kit.color(Role::Danger))),
            );
            let _ = ui.add(Button::new("Text alone").frame(false));
        });
        harness.run();
        let kit = theme_of(&harness.ctx);
        let place = |label: &str| {
            let button = harness.get_by_role_and_label(A11yRole::Button, label);
            button.rect()
        };
        let own = frame_at(&harness, place("Own"));
        assert_eq!(own.fill, kit.color(Role::InsetBg), "{kind:?}");
        assert_eq!(own.stroke, Stroke::new(1.0, kit.color(Role::Danger)));
        let bare = frame_at(&harness, place("Text alone"));
        assert_eq!(bare.fill, Color32::TRANSPARENT, "{kind:?}");
        assert!(bare.stroke.is_empty(), "{kind:?}: {bare:?}");
    }
}

#[test]
fn the_edges_of_the_buttons_follow_the_theme_while_the_window_is_open() {
    let mut harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        SMALL,
        Values::default(),
        controls,
    );
    harness.run();
    let has_edge = |harness: &Harness<'_, Values>| {
        let button = harness.get_by_role_and_label(A11yRole::Button, "Button");
        !frame_at(harness, button.rect()).stroke.is_empty()
    };
    assert!(!has_edge(&harness), "light");
    for (kind, edge) in [
        (ThemeKind::HighContrast, true),
        (ThemeKind::Dark, false),
        (ThemeKind::HighContrast, true),
        (ThemeKind::Light, false),
    ] {
        let settings = test_settings(kind, Scale::default());
        assert!(apply_theme_settings(&harness.ctx, &builtin(), &settings));
        harness.run();
        assert_eq!(has_edge(&harness), edge, "{kind:?}");
        assert_idle(&mut harness);
    }
}

#[test]
fn the_text_of_a_field_stays_in_its_place_when_the_field_is_typed_in() {
    const TEXT: &str = "Loss";
    for kind in ThemeKind::ALL {
        let values = Values {
            name: TEXT.to_owned(),
            ..Values::default()
        };
        let mut harness = harness_with_theme(kind, Scale::default(), SMALL, values, controls);
        harness.run();
        let field_and_letters = |harness: &Harness<'_, Values>| {
            let field = harness.get_by_role_and_label(A11yRole::TextInput, "Name");
            let letters = drawn_rows(harness, |_| false)
                .into_iter()
                .find(|row| row.text == TEXT)
                .unwrap_or_else(|| panic!("the text of the field is not drawn"));
            (field.rect(), letters.ink)
        };
        let at_rest = field_and_letters(&harness);
        harness
            .get_by_role_and_label(A11yRole::TextInput, "Name")
            .focus();
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(A11yRole::TextInput, "Name")
                .is_focused()
        );
        assert_eq!(field_and_letters(&harness), at_rest, "{kind:?}");
    }
}

#[test]
fn windows_and_menus_stand_out_by_a_soft_shadow_and_in_high_contrast_by_a_strong_line() {
    let tokens = builtin();
    for kind in ThemeKind::ALL {
        let ctx = Context::default();
        apply_theme(&ctx, &tokens, kind, Scale::default());
        let kit = theme_of(&ctx);
        let style = ctx.global_style();
        let visuals = &style.visuals;
        let line = if kit.outlines() {
            Role::BorderStrong
        } else {
            Role::Border
        };
        assert_eq!(visuals.window_stroke.color, kit.color(line), "{kind:?}");
        for shadow in [visuals.window_shadow, visuals.popup_shadow] {
            if kit.outlines() {
                assert_eq!(shadow, Shadow::NONE, "{kind:?}");
            } else {
                assert!(shadow.blur > 0, "{kind:?}: {shadow:?}");
                // What lies below stays readable through it.
                assert!((1..128).contains(&shadow.color.a()), "{kind:?}: {shadow:?}");
            }
        }
    }
}

#[test]
fn a_scroll_bar_is_seen_at_rest_and_covers_nothing() {
    for kind in ThemeKind::ALL {
        let mut harness = harness_with_theme(kind, Scale::default(), SMALL, 40_u32, |ui, rows| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for number in 1..=*rows {
                        let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
                        let _ = ui.add_sized(size, Button::new(format!("Row {number}")));
                    }
                });
        });
        harness.run();
        let ground = theme_of(&harness.ctx).color(Role::PaneBg);
        let row = |harness: &Harness<'_, u32>| {
            let row = harness.get_by_role_and_label(A11yRole::Button, "Row 1");
            row.rect()
        };
        // The room of the widest bar, and the part of it to be moved.
        let bar = harness.get_by_role(A11yRole::ScrollBar).rect();
        let handle = |harness: &Harness<'_, u32>| {
            painted(harness)
                .into_iter()
                .rev()
                .find_map(|shape| match shape {
                    Shape::Rect(shape)
                        if bar.expand(0.1).contains_rect(shape.rect) && shape.fill.a() > 0 =>
                    {
                        Some(shape)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{kind:?}: no handle in {bar:?}"))
        };

        let place = row(&harness);
        assert!(place.right() <= bar.left(), "{kind:?}: {place:?}, {bar:?}");
        let at_rest = handle(&harness);
        assert!(at_rest.rect.width() >= 4.0, "{kind:?}: {at_rest:?}");
        assert!(at_rest.rect.height() < bar.height(), "{kind:?}");
        let seen = contrast(at_rest.fill, ground);
        assert!(seen >= 3.0, "{kind:?}: {seen:.2} : 1");

        harness.hover_at(bar.center());
        harness.run();
        let under_pointer = handle(&harness);
        assert!(
            under_pointer.rect.width() > at_rest.rect.width(),
            "{kind:?}: {under_pointer:?} is not wider than {at_rest:?}"
        );
        assert_eq!(row(&harness), place, "{kind:?}: the content moved");
        assert_idle(&mut harness);

        // Without anything to scroll there is no bar, and the content has the whole width.
        *harness.state_mut() = 3;
        harness.remove_cursor();
        harness.run();
        assert!(harness.query_by_role(A11yRole::ScrollBar).is_none());
        assert!(row(&harness).right() > bar.right(), "{kind:?}");
        assert_idle(&mut harness);
    }
}
