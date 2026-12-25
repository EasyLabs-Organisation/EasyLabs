//! The settings, "Updates" and "About EasyLabs" open like a question: in the middle of the
//! window, with everything else dimmed and out of reach. A click beside them closes them, as
//! Escape does, and does nothing else. "Try it" stands beside the work, which goes on.

mod common;
mod library_support;
mod update_support;

use common::{
    WIDE, click_at, create_project, fake_core, harness, open_project, press, save_settings,
    scratch_folder, services, wait_until_idle,
};
use easylabs_egui_kit::focus::place_of;
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_workbench::{Area, Navigation};
use egui::accesskit::Role;
use egui::{Id, Key, Modifiers, Order, Pos2, Rect, Shape, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use library_support::{calm, wait_for, wait_for_text};
use std::time::Duration;
use update_support::{Gate, Releases, Reply, ask_for_updates, list, network, release};

const SETTINGS: &str = "Settings";
const ABOUT: &str = "About EasyLabs";
const UPDATES: &str = "Updates";
const TRY_IT: &str = "Try it";

/// A window of `size` with a project open and the areas in the rail, its text at `percent`.
fn window(test: &str, size: Vec2, percent: u16) -> Harness<'static, App> {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::Rail;
        settings.appearance.text_size_percent = percent;
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), size);
    open_project(&mut harness);
    harness
}

/// Opens the window `title` with the keyboard.
#[track_caller]
fn open(harness: &mut Harness<'static, App>, title: &str) {
    match title {
        SETTINGS => press(harness, Modifiers::CTRL, Key::Comma),
        TRY_IT => press(harness, Modifiers::CTRL, Key::T),
        ABOUT => {
            press(harness, Modifiers::CTRL, Key::K);
            harness
                .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
                .type_text("about easylabs");
            harness.run();
            press(harness, Modifiers::NONE, Key::Enter);
        }
        other => panic!("no key opens “{other}”"),
    }
    assert!(is_open(harness, title), "{title} opens");
}

fn is_open(harness: &Harness<'_, App>, title: &str) -> bool {
    harness
        .query_by_role_and_label(Role::Window, title)
        .is_some()
}

#[track_caller]
fn place(harness: &Harness<'_, App>, title: &str) -> Rect {
    harness.get_by_role_and_label(Role::Window, title).rect()
}

/// Whether something as dark as behind a question lies over the whole window.
fn is_dimmed(harness: &Harness<'_, App>) -> bool {
    let dark = egui::Modal::new(Id::unique("as_dark_as_this")).backdrop_color;
    let whole = harness.ctx.content_rect();
    harness.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(shape)
            if shape.fill == dark && shape.rect.contains_rect(whole))
    })
}

/// The middle of the button of the rail that shows the library.
#[track_caller]
fn way_to_the_library(harness: &Harness<'_, App>) -> Pos2 {
    harness
        .get_by_role_and_label(Role::Button, "Library")
        .rect()
        .center()
}

fn area(harness: &Harness<'_, App>) -> Area {
    harness.state().state().area
}

#[test]
fn they_open_in_the_middle_with_everything_else_dimmed() {
    for (size, percent) in [
        (WIDE, 100),
        (WIDE, 150),
        (vec2(800.0, 600.0), 100),
        (vec2(480.0, 360.0), 200),
    ] {
        let mut harness = window("middle-place", size, percent);
        let whole = harness.ctx.content_rect();
        for title in [SETTINGS, ABOUT] {
            assert!(!is_dimmed(&harness));
            open(&mut harness, title);
            let case = format!("{title}, {size:?} at {percent} %");
            let place = place(&harness, title);
            assert!(whole.contains_rect(place), "{case}: {place:?}");
            let beside = (place.center() - whole.center()).abs();
            assert!(beside.max_elem() <= 1.0, "{case}: {place:?}");
            assert!(is_dimmed(&harness), "{case}");
            press(&mut harness, Modifiers::NONE, Key::Escape);
            assert!(!is_open(&harness, title), "{case}: Escape closes it");
        }
    }
}

#[test]
fn a_click_beside_closes_the_window_and_does_nothing_else() {
    let mut harness = window("middle-beside", WIDE, 100);
    let before = area(&harness);
    assert_ne!(before, Area::Library);
    for title in [SETTINGS, ABOUT] {
        open(&mut harness, title);
        // On the window itself, where nothing can be pressed.
        let inside = place(&harness, title).left_center() + vec2(4.0, 0.0);
        click_at(&mut harness, inside);
        assert!(is_open(&harness, title), "a click on {title} leaves it");

        let library = way_to_the_library(&harness);
        click_at(&mut harness, library);
        assert!(!is_open(&harness, title), "a click beside closes {title}");
        assert_eq!(area(&harness), before, "the button behind {title} rests");
    }
    let library = way_to_the_library(&harness);
    click_at(&mut harness, library);
    assert_eq!(area(&harness), Area::Library, "nothing is in the way now");
}

/// Of two windows the one in front takes the click, and the other one is as usable as before.
#[test]
fn a_click_beside_two_windows_closes_the_one_in_front() {
    let mut harness = window("middle-two", WIDE, 100);
    open(&mut harness, ABOUT);
    open(&mut harness, SETTINGS);
    let library = way_to_the_library(&harness);
    click_at(&mut harness, library);
    assert!(!is_open(&harness, SETTINGS) && is_open(&harness, ABOUT));
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!is_open(&harness, ABOUT));
}

/// Escape closes the window in front, too: the settings can be opened over "Updates" with their
/// key, and then what waits behind them stays.
#[test]
fn escape_closes_the_settings_over_the_updates_first() {
    let newer = list(&[release("v99.0.0", "A release", "- one")]);
    let releases = Releases::new(vec![Reply::Status(200, newer)]);
    let mut lab = update_support::open("middle-over-updates", network(&releases), |settings| {
        settings.language = Some(Language::En);
    });
    let harness = &mut lab.harness;
    ask_for_updates(harness);
    wait_for_text(harness, "Version 99.0.0 is available");
    open(harness, SETTINGS);
    press(harness, Modifiers::NONE, Key::Escape);
    assert!(!is_open(harness, SETTINGS), "the window in front");
    assert!(is_open(harness, UPDATES), "the one behind it");
    press(harness, Modifiers::NONE, Key::Escape);
    assert!(!is_open(harness, UPDATES));
}

/// What cannot be clicked cannot be reached with Tab either.
#[test]
fn tab_stays_in_the_settings() {
    let mut harness = window("middle-tab", WIDE, 100);
    harness
        .get_by_role_and_label(Role::Button, "Library")
        .focus();
    harness.run();
    open(&mut harness, SETTINGS);
    for step in 0..30 {
        press(&mut harness, Modifiers::NONE, Key::Tab);
        let focused = harness.ctx.memory(|memory| memory.focused());
        let place = focused.and_then(|id| place_of(&harness.ctx, id));
        let layer = place.map(|(layer, _)| layer.order);
        assert_eq!(layer, Some(Order::Middle), "after {} steps", step + 1);
    }
}

#[test]
fn a_click_beside_the_updates_stops_nothing_that_goes_on() {
    let gate = Gate::new();
    let newer = list(&[release("v99.0.0", "A release", "- one")]);
    let releases = Releases::held(vec![Reply::Status(200, newer)], &gate);
    let mut lab = update_support::open("middle-updates", network(&releases), |settings| {
        settings.language = Some(Language::En);
        settings.workspace.navigation = Navigation::Rail;
    });
    let harness = &mut lab.harness;
    ask_for_updates(harness);
    wait_for(harness, "the request waits at the gate", |_| {
        gate.waiting() == 1
    });
    assert!(is_dimmed(harness));
    let library = way_to_the_library(harness);
    let click = |harness: &mut Harness<'static, App>| {
        harness.hover_at(library);
        harness.drag_at(library);
        harness.drop_at(library);
        calm(harness);
    };
    click(harness);
    assert!(is_open(harness, UPDATES), "EasyLabs still asks");

    gate.open();
    wait_for_text(harness, "Version 99.0.0 is available");
    let middle = place(harness, UPDATES).center() - harness.ctx.content_rect().center();
    assert!(middle.abs().max_elem() <= 1.0, "{middle:?}");
    click(harness);
    wait_until_idle(harness);
    assert!(!is_open(harness, UPDATES));
    assert_eq!(area(harness), Area::Start);
}

#[test]
fn try_it_stands_beside_the_work() {
    let mut harness = window("middle-try-it", WIDE, 100);
    open(&mut harness, TRY_IT);
    assert!(!is_dimmed(&harness));
    let library = way_to_the_library(&harness);
    click_at(&mut harness, library);
    assert_eq!(area(&harness), Area::Library);
    assert!(is_open(&harness, TRY_IT));
}
