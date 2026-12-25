//! "Models & data" for everyone: German texts in the form "du" with numbers in the form
//! of the language, every control named, a small window at the largest size that cuts no
//! text off at the side, a card whose state and button never lie on each other, and comparison
//! pictures of the list and of the consent in light and dark.

mod common;
mod library_support;
mod models_support;

use common::{WIDE, fake_core, harness_with, save_settings, scratch_folder, services};
use easylabs_egui_kit::testing::assert_named;
use easylabs_gui::areas::LibraryArea;
use easylabs_gui::{App, Areas, LibraryNetwork, Services};
use easylabs_workbench::{AppSettings, ThemeChoice};
use egui::{Key, Modifiers, TextStyle, Vec2, accesskit::Role, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use egui_kittest::{Harness, SnapshotResults};
use library_support::{FixedDetector, all_labels, calm, click, expect, wait_for, wait_for_text};
use models_support::{
    Gate, ModelServer, Reply, TestEntry, catalog, content, file_url, plenty, with_models,
};
use std::{path::Path, sync::Arc, time::Duration};

fn services_with(scratch: &Path, server: &Arc<ModelServer>) -> Services {
    let transport: Arc<ModelServer> = Arc::clone(server);
    services(fake_core(Duration::ZERO), scratch).with_library_network(LibraryNetwork {
        transport,
        space: plenty(),
    })
}

/// A window of `size` with the settings `change` and `area`, the library read.
fn open(
    scratch: &Path,
    area: LibraryArea,
    size: Vec2,
    change: impl FnOnce(&mut AppSettings),
    wait_for: &str,
) -> Harness<'static, App> {
    open_with(scratch, &ModelServer::new(), area, size, change, wait_for)
}

/// [`open`] with `server` as the network.
fn open_with(
    scratch: &Path,
    server: &Arc<ModelServer>,
    area: LibraryArea,
    size: Vec2,
    change: impl FnOnce(&mut AppSettings),
    wait_for: &str,
) -> Harness<'static, App> {
    save_settings(scratch, change);
    let areas = Areas::standard().with(Box::new(area));
    let mut harness = harness_with(services_with(scratch, server), areas, size);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
    calm(&mut harness);
    wait_for_text(&mut harness, wait_for);
    assert!(server.requests().is_empty());
    harness
}

fn test_catalog_area() -> LibraryArea {
    let small = content(2_000, 1);
    let large = content(3_000_000, 2);
    let entries = [
        TestEntry::dataset("data.stories", "Short stories", &[("train.txt", &small)]),
        TestEntry::dataset("data.letters", "Old letters", &[("letters.txt", &large)]).held(),
    ];
    LibraryArea::new(FixedDetector::new()).with_library_catalog(catalog(3, &entries))
}

/// Fails if a label shows a key in place of its text.
#[track_caller]
fn no_missing_text(harness: &Harness<'static, App>) {
    let missing: Vec<String> = all_labels(harness)
        .into_iter()
        .filter(|label| label.contains("[missing text"))
        .collect();
    assert!(missing.is_empty(), "labels without their text: {missing:?}");
}

#[test]
fn the_section_speaks_german_with_numbers_in_its_form() {
    let scratch = scratch_folder("models-german");
    let mut harness = open(
        &scratch,
        test_catalog_area(),
        WIDE,
        |settings| settings.language = Some(easylabs_i18n::Language::De),
        "Es wird nichts heruntergeladen, bevor du zustimmst",
    );
    for german in [
        "Modelle & Daten",
        "Zum Trainieren · 2",
        "Noch nicht verfügbar",
    ] {
        expect(&harness, german);
    }
    click(&mut harness, "Mehr: Platz und neuere Versionen");
    for german in [
        "Quellen nach neueren Versionen fragen",
        "In der Bibliothek geht EasyLabs nur nach deinem Klick ins Internet",
    ] {
        expect(&harness, german);
    }
    click(&mut harness, "Herunterladen …: Short stories");
    expect(&harness, "Short stories von huggingface.co herunterladen?");
    expect(&harness, "Mit dem Klick stimmst du der Lizenz");
    expect(&harness, "Zustimmen und herunterladen (");
    no_missing_text(&harness);
}

#[test]
fn every_control_of_the_section_has_a_name() {
    let scratch = scratch_folder("models-named");
    let mut harness = open(
        &scratch,
        test_catalog_area(),
        WIDE,
        |_| {},
        "Nothing is downloaded before you agree",
    );
    click(&mut harness, "Download…: Short stories");
    assert_named(&harness);
    click(&mut harness, "Why not yet?: Old letters");
    assert_named(&harness);
    no_missing_text(&harness);
}

/// Fails if anything in the pane `name` reaches past the right edge of the window, or if the pane
/// holds hardly anything. Measured against the window: a pane grows with what it holds, so its
/// own edge proves nothing.
#[track_caller]
fn assert_nothing_cut_off_at_the_side(harness: &Harness<'static, App>, name: &str) {
    let window = harness.ctx.content_rect();
    let region = harness.get_by_role_and_label(Role::Region, name);
    let mut checked = 0;
    for node in std::iter::once(region).chain(region.children_recursive()) {
        if node.accesskit_node().role() == Role::ScrollBar
            || node.accesskit_node().bounding_box().is_none()
        {
            continue;
        }
        let rect = node.rect();
        let label = node.accesskit_node().label().unwrap_or_default();
        assert!(
            rect.max.x <= window.max.x + 1.0,
            "“{label}” ends at {} beyond the window, which ends at {}",
            rect.max.x,
            window.max.x
        );
        checked += 1;
    }
    assert!(checked > 10, "“{name}” holds its content ({checked} nodes)");
}

#[test]
fn a_small_window_at_the_largest_size_cuts_no_text_off_at_the_side() {
    let scratch = scratch_folder("models-small");
    let mut harness = open(
        &scratch,
        test_catalog_area(),
        vec2(560.0, 600.0),
        |settings| {
            settings.appearance.scale_percent = 200;
            settings.appearance.text_size_percent = 200;
        },
        "Download…: Short stories",
    );
    // A narrow window shows one pane at a time, as tabs: first the cards, then the details of
    // the one that was clicked.
    assert_nothing_cut_off_at_the_side(&harness, "Library");
    click(&mut harness, "Download…: Short stories");
    assert_nothing_cut_off_at_the_side(&harness, "Details");
    expect(&harness, "Download Short stories from huggingface.co?");
    click(&mut harness, "Back to all entries");
    expect(&harness, "Download…: Short stories");
}

/// The names of the sections are short enough to stand beside each other, also beside the scroll
/// bar of a long list.
#[test]
fn the_sections_stand_in_one_line_in_both_languages() {
    for (language, names, intro) in [
        (
            easylabs_i18n::Language::En,
            ["Models & data", "Blocks", "Computer"],
            "Nothing is downloaded before you agree",
        ),
        (
            easylabs_i18n::Language::De,
            ["Modelle & Daten", "Bausteine", "Rechner"],
            "Es wird nichts heruntergeladen, bevor du zustimmst",
        ),
    ] {
        let scratch = scratch_folder("models-one-line");
        let long = LibraryArea::new(FixedDetector::new()).with_library_catalog(with_models());
        let change = |settings: &mut AppSettings| settings.language = Some(language);
        let harness = open(&scratch, long, WIDE, change, intro);
        let places = names.map(|name| harness.get_by_role_and_label(Role::Button, name).rect());
        for place in places {
            let beside = (place.top() - places[0].top()).abs();
            assert!(beside <= 0.5, "{language:?}: {places:?}");
        }
    }
}

/// The longest state and the longest button of a card stand beside each other where both have
/// room, else one below the other: never on each other, and never outside of the card.
#[test]
fn the_state_and_the_button_of_a_card_never_lie_on_each_other() {
    let small = vec2(480.0, 600.0);
    let medium = vec2(800.0, 600.0);
    for (size, percent) in [
        (WIDE, 100),
        (WIDE, 150),
        (WIDE, 200),
        (medium, 100),
        (medium, 200),
        (small, 200),
    ] {
        let scratch = scratch_folder("models-state-and-button");
        let harness = open(
            &scratch,
            test_catalog_area(),
            size,
            |settings| {
                settings.language = Some(easylabs_i18n::Language::De);
                settings.appearance.text_size_percent = percent;
            },
            "Warum noch nicht?: Old letters",
        );
        let place = |role: Role, label: &str| harness.get_by_role_and_label(role, label).rect();
        let card = place(Role::ListItem, "Old letters, Noch nicht verfügbar");
        let state = place(Role::Group, "Noch nicht verfügbar");
        let button = place(Role::Button, "Warum noch nicht?: Old letters");
        let case = format!("{size:?} at {percent} %");
        for part in [state, button] {
            assert!(
                card.expand(0.5).contains_rect(part),
                "{case}: {part:?} leaves the card {card:?}"
            );
        }
        assert!(
            !state.shrink(0.5).intersects(button),
            "{case}: the button {button:?} lies on the state {state:?}"
        );
    }
}

#[test]
fn comparison_pictures_of_the_list_and_the_consent_in_light_and_dark() {
    let mut results = SnapshotResults::new();
    for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let scratch = scratch_folder(&format!("models-pictures-{name}"));
        let held = LibraryArea::new(FixedDetector::new()).with_library_catalog(with_models());
        let mut harness = open(
            &scratch,
            held,
            WIDE,
            |settings| settings.appearance.theme = theme,
            "Nothing is downloaded before you agree",
        );
        click(&mut harness, "Why not yet?: SmolLM2-135M");
        no_missing_text(&harness);
        common::pictures::compare(&mut results, &mut harness, &format!("models_held_{name}"));

        let scratch = scratch_folder(&format!("models-pictures-consent-{name}"));
        let mut harness = open(
            &scratch,
            test_catalog_area(),
            WIDE,
            |settings| settings.appearance.theme = theme,
            "Nothing is downloaded before you agree",
        );
        click(&mut harness, "Download…: Short stories");
        no_missing_text(&harness);
        common::pictures::compare(
            &mut results,
            &mut harness,
            &format!("models_consent_{name}"),
        );
    }
}

/// The marks of the states in the list are equally high, with their sign or without one, and
/// the sign does not touch the edge of its ground.
#[test]
fn the_marks_of_the_states_are_equally_high_and_leave_their_sign_room() {
    let scratch = scratch_folder("models-marks");
    let bytes = content(300_000, 7);
    let entries = [
        TestEntry::dataset("data.stories", "Short stories", &[("train.txt", &bytes)]),
        TestEntry::dataset("data.letters", "Old letters", &[("letters.txt", &bytes)]).held(),
    ];
    let gate = Gate::new();
    let server = ModelServer::new();
    server.on(
        &file_url(&entries[0].repository, "train.txt"),
        vec![Reply::Held(bytes, 100_000, Arc::clone(&gate))],
    );
    let area = LibraryArea::new(FixedDetector::new()).with_library_catalog(catalog(3, &entries));
    let intro = "Nothing is downloaded before you agree";
    let mut harness = open_with(&scratch, &server, area, WIDE, |_| {}, intro);
    // What was stopped halfway has a mark without a sign.
    click(&mut harness, "Download…: Short stories");
    click(&mut harness, "Agree and download (");
    wait_for(&mut harness, "the load reaches the gate", |_| {
        gate.reached()
    });
    click(&mut harness, "Cancel");
    gate.open();
    wait_for_text(&mut harness, "Partly downloaded");
    let height = |state: &str| {
        harness
            .query_all_by_role(Role::Group)
            .find(|node| {
                let label = node.accesskit_node().label();
                label.is_some_and(|label| label.starts_with(state))
            })
            .unwrap_or_else(|| panic!("no mark “{state}”: {:?}", all_labels(&harness)))
            .rect()
            .height()
    };
    let (plain, signed) = (height("Partly downloaded"), height("Not available yet"));
    assert!((plain - signed).abs() <= 0.5, "{plain} and {signed}");
    let body = TextStyle::Body.resolve(&harness.ctx.global_style());
    let line = harness.ctx.fonts_mut(|fonts| fonts.row_height(&body));
    // The sign is one line high; the ground reaches a little above and below it.
    assert!(signed >= line + 3.0, "{signed} around a sign of {line}");
}
