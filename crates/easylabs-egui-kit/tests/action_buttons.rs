//! The buttons by their weight, the square one with a picture, and the menu behind three dots:
//! their names, how they answer the pointer and the keyboard, and their room at every size of
//! the text.

mod common;

use common::{SMALL, tab_to};
use easylabs_egui_kit::testing::{
    assert_idle, assert_named, drawn_rows, harness_with_settings, harness_with_theme, test_settings,
};
use easylabs_egui_kit::{
    ActionButton, Density, Icon, TextSize, ThemeSettings, button, icon_button,
    icon_button_with_tip, menu_item, more_menu, primary_button, quiet_button, theme_of,
};
use easylabs_theme::{MIN_INTERACTIVE_PX, Rgba8, Role, Scale, ThemeKind, contrast_ratio};
use egui::accesskit::Role as A11yRole;
use egui::{Color32, Key, Rect, Shape};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// The place of the button `label`.
#[track_caller]
fn place<S>(harness: &Harness<'_, S>, label: &str) -> Rect {
    harness
        .get_by_role_and_label(A11yRole::Button, label)
        .rect()
}

/// The fill of the rectangle that was painted as large as `place`; clear if there is none.
fn fill<S>(harness: &Harness<'_, S>, place: Rect) -> Color32 {
    let near =
        |rect: Rect| rect.min.distance(place.min) < 3.0 && rect.max.distance(place.max) < 3.0;
    harness
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if near(shape.rect) => Some(shape.fill),
            _ => None,
        })
        .unwrap_or(Color32::TRANSPARENT)
}

#[test]
fn a_button_of_every_weight_is_named_by_its_text_and_reports_its_click() {
    let mut harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        SMALL,
        Vec::<&'static str>::new(),
        |ui, clicked| {
            let mut note = |name, response: egui::Response| {
                if response.clicked() {
                    clicked.push(name);
                }
            };
            note("usual", ui.add(ActionButton::new("Usual")));
            note("danger", ui.add(ActionButton::new("Delete").danger()));
            note("main", primary_button(ui, "Main"));
            note("save", button(ui, Icon::Save, "Save"));
            note("later", quiet_button(ui, Icon::Clock, "Later"));
            let off = ActionButton::new("Not now").icon(Icon::Play).primary();
            note("off", ui.add_enabled(false, off));
        },
    );
    for label in ["Usual", "Delete", "Main", "Save", "Later", "Not now"] {
        harness
            .get_by_role_and_label(A11yRole::Button, label)
            .click();
        harness.run();
    }
    assert_eq!(
        *harness.state(),
        ["usual", "danger", "main", "save", "later"]
    );
    let off = harness.get_by_role_and_label(A11yRole::Button, "Not now");
    assert!(off.accesskit_node().is_disabled());

    harness.state_mut().clear();
    tab_to(&mut harness, A11yRole::Button, "Save", 8);
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(*harness.state(), ["save"]);
    assert_named(&harness);
    assert_idle(&mut harness);
}

/// How well the text of a button is read on `ground`.
fn contrast(text: Color32, ground: Color32) -> f32 {
    let opaque = |color: Color32| {
        assert_eq!(color.a(), u8::MAX, "{color:?}");
        Rgba8::rgb(color.r(), color.g(), color.b())
    };
    contrast_ratio(opaque(text), opaque(ground))
}

#[test]
fn a_main_action_answers_the_pointer_and_its_text_stays_as_clear() {
    for kind in ThemeKind::ALL {
        for (name, ground, ink) in [
            ("Start", Role::Accent, Role::TextOnAccent),
            ("Delete it", Role::Danger, Role::PaneBg),
        ] {
            let mut harness = harness_with_theme(kind, Scale::default(), SMALL, (), |ui, ()| {
                primary_button(ui, "Start");
                ui.add(ActionButton::new("Delete it").primary().danger());
            });
            harness.run();
            let theme = theme_of(&harness.ctx);
            let place = place(&harness, name);
            let rest = fill(&harness, place);
            assert_eq!(rest, theme.color(ground), "{kind} {name}");

            harness.hover_at(place.center());
            harness.run();
            let pointed = fill(&harness, place);
            harness.drag_at(place.center());
            harness.run();
            let pressed = fill(&harness, place);
            assert!(
                rest != pointed && pointed != pressed && rest != pressed,
                "{kind} {name}: {rest:?}, {pointed:?}, {pressed:?}"
            );
            let ink = theme.color(ink);
            for answer in [pointed, pressed] {
                assert!(
                    contrast(ink, answer) >= contrast(ink, rest),
                    "{kind} {name}: {ink:?} on {answer:?} is harder to read"
                );
            }
        }
    }
}

#[test]
fn a_quiet_button_shows_its_ground_only_while_it_is_pointed_at_or_focused() {
    let mut harness =
        harness_with_theme(ThemeKind::Light, Scale::default(), SMALL, (), |ui, ()| {
            quiet_button(ui, Icon::Copy, "Copy");
            icon_button(ui, Icon::More, "More");
        });
    harness.run();
    for name in ["Copy", "More"] {
        let place = place(&harness, name);
        assert_eq!(fill(&harness, place).a(), 0, "{name} at rest");
        harness.hover_at(place.center());
        harness.run();
        assert!(fill(&harness, place).a() > 0, "{name} pointed at");
        harness.remove_cursor();
        harness.run();
        assert_eq!(fill(&harness, place).a(), 0, "{name} at rest again");
        tab_to(&mut harness, A11yRole::Button, name, 3);
        assert!(fill(&harness, place).a() > 0, "{name} with the focus");
        assert_eq!(self::place(&harness, name), place, "{name} has moved");
    }
}

#[test]
fn a_square_button_is_as_high_as_the_others_at_every_size_of_the_text() {
    for percent in [85, 100, 150, 200] {
        for density in [Density::COMPACT, Density::STANDARD, Density::COMFORTABLE] {
            let settings = ThemeSettings {
                text_size: TextSize::new(percent).unwrap(),
                density,
                ..test_settings(ThemeKind::Dark, Scale::default())
            };
            let mut harness = harness_with_settings(settings, SMALL, (), |ui, ()| {
                ui.horizontal(|ui| {
                    button(ui, Icon::Save, "Save");
                    icon_button(ui, Icon::Close, "Close it");
                    button(ui, Icon::Copy, "Copy");
                });
            });
            harness.run();
            let at = format!("{percent} % {density:?}");
            let square = place(&harness, "Close it");
            let (before, after) = (place(&harness, "Save"), place(&harness, "Copy"));
            assert!(
                (square.width() - square.height()).abs() < 0.6,
                "{at}: {square:?}"
            );
            assert!(square.height() >= MIN_INTERACTIVE_PX, "{at}: {square:?}");
            assert!(square.height() <= before.height() + 0.6, "{at}: {square:?}");
            assert_eq!(
                before.height(),
                after.height(),
                "{at}: the next one has changed"
            );
            assert_named(&harness);
        }
    }
}

#[test]
fn a_square_button_says_its_name_once_and_shows_it_as_its_tip() {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        icon_button(ui, Icon::Refresh, "Read again");
    });
    harness.run();
    let button = harness.get_by_role_and_label(A11yRole::Button, "Read again");
    assert_eq!(button.accesskit_node().description(), None);
    let shown = |harness: &Harness<'_, ()>| {
        drawn_rows(harness, |_| false)
            .iter()
            .any(|row| row.text == "Read again")
    };
    assert!(!shown(&harness), "a tip nobody asked for");
    button.hover();
    harness.run_steps(8);
    assert!(shown(&harness), "no tip");
}

/// A tip of its own stands where the name would: what the button does, and its key.
#[test]
fn a_square_button_shows_the_tip_it_is_given_in_the_place_of_its_name() {
    const NAME: &str = "Read again";
    const TIP: &str = "Reads the runs again (F5)";
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        icon_button_with_tip(ui, Icon::Refresh, NAME, TIP);
    });
    harness.run();
    let button = harness.get_by_role_and_label(A11yRole::Button, NAME);
    assert_eq!(button.accesskit_node().description().as_deref(), Some(TIP));
    button.hover();
    harness.run_steps(8);
    let shown: Vec<String> = drawn_rows(&harness, |_| false)
        .into_iter()
        .map(|row| row.text)
        .collect();
    assert_eq!(shown, [TIP], "one tip and nothing else in it");
}

#[test]
fn a_long_text_takes_several_lines_and_stays_on_its_button() {
    const LONG: &str = "Check whether the data fits the model, and start the training afterwards";
    let room = 180.0;
    for percent in [100, 200] {
        let settings = ThemeSettings {
            text_size: TextSize::new(percent).unwrap(),
            ..test_settings(ThemeKind::Light, Scale::default())
        };
        let mut harness = harness_with_settings(settings, SMALL, (), move |ui, ()| {
            ui.set_max_width(room);
            ui.add(ActionButton::new(LONG).icon(Icon::Play).primary());
        });
        harness.run();
        let button = place(&harness, LONG);
        assert!(button.width() <= room + 0.6, "{percent} %: {button:?}");
        let rows = drawn_rows(&harness, |_| false);
        assert!(rows.len() > 2, "{percent} %: {rows:?}");
        for row in rows {
            assert!(button.contains_rect(row.ink), "{percent} %: {row:?}");
        }
    }
}

/// What was chosen from the menu, and whether it was open in the last frame.
#[derive(Default)]
struct Menu {
    chosen: Vec<&'static str>,
    open: bool,
}

fn menu() -> Harness<'static, Menu> {
    harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        SMALL,
        Menu::default(),
        |ui, menu| {
            let _ = ui.button("Before");
            let shown = more_menu(ui, "More for this run", |ui| {
                if menu_item(ui, Icon::Rename, "Rename").clicked() {
                    menu.chosen.push("rename");
                }
                if menu_item(ui, Icon::Delete, "Delete").clicked() {
                    menu.chosen.push("delete");
                }
            });
            menu.open = shown.is_some();
            let _ = ui.button("After");
        },
    )
}

/// The label of the button that has the keyboard focus.
fn focused<S>(harness: &Harness<'_, S>) -> Option<String> {
    harness
        .query_all_by_role(A11yRole::Button)
        .find(|button| button.is_focused())
        .and_then(|button| button.accesskit_node().label())
}

#[test]
fn the_menu_opens_with_a_click_and_closes_with_the_choice() {
    let mut harness = menu();
    assert!(harness.query_by_label("Rename").is_none(), "open by itself");
    let dots = harness.get_by_role_and_label(A11yRole::Button, "More for this run");
    dots.click();
    harness.run();
    assert!(harness.state().open);
    let window = Rect::from_min_size(egui::Pos2::ZERO, SMALL.into());
    for entry in ["Rename", "Delete"] {
        let place = place(&harness, entry);
        assert!(window.contains_rect(place), "{entry}: {place:?}");
        assert!(place.height() >= MIN_INTERACTIVE_PX, "{entry}: {place:?}");
    }
    assert_named(&harness);
    assert_idle(&mut harness);

    harness
        .get_by_role_and_label(A11yRole::Button, "Delete")
        .click();
    harness.run();
    assert_eq!(harness.state().chosen, ["delete"]);
    assert!(
        !harness.state().open,
        "the menu stays open after the choice"
    );
    assert!(harness.query_by_label("Rename").is_none());
}

#[test]
fn the_menu_is_used_with_the_keyboard_alone_which_goes_back_to_its_button() {
    let mut harness = menu();
    tab_to(&mut harness, A11yRole::Button, "More for this run", 4);
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.state().open);
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert_eq!(focused(&harness).as_deref(), Some("Rename"));
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert_eq!(focused(&harness).as_deref(), Some("Delete"));
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(harness.state().chosen, ["delete"]);
    assert!(
        !harness.state().open,
        "the menu stays open after the choice"
    );
    assert_eq!(focused(&harness).as_deref(), Some("More for this run"));

    // Escape closes it without a choice; the next Tab goes on from its button.
    harness.key_press(Key::Space);
    harness.run();
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert!(harness.state().open);
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().open);
    assert_eq!(harness.state().chosen, ["delete"]);
    assert_eq!(focused(&harness).as_deref(), Some("More for this run"));
    harness.key_press(Key::Tab);
    harness.run();
    assert_eq!(focused(&harness).as_deref(), Some("After"));
    assert_idle(&mut harness);
}

/// A key that is held down is sent again and again; it must not open the menu it has closed.
#[test]
fn a_key_that_is_held_down_does_not_open_the_menu_again() {
    let mut harness = menu();
    tab_to(&mut harness, A11yRole::Button, "More for this run", 4);
    harness.key_press(Key::Enter);
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert_eq!(focused(&harness).as_deref(), Some("Rename"));
    for _ in 0..4 {
        harness.key_down(Key::Enter);
    }
    harness.run();
    assert_eq!(harness.state().chosen, ["rename"], "chosen once");
    assert!(!harness.state().open);
    harness.key_up(Key::Enter);
    harness.run();
    assert!(!harness.state().open);
    assert_eq!(focused(&harness).as_deref(), Some("More for this run"));
}
