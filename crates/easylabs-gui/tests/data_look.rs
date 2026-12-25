//! How the area Data looks and speaks: the bounds for experts only in the arrangement
//! Expert and changed by keyboard, the German texts without a gap, a narrow window at twice
//! the size, and a name for every control.

mod common;
mod data_support;

use common::scratch_folder;
use data_support::{
    TestSource, Window, all_labels, data_window, dataset, english, idle, pointer, press_button,
    rest, shown, tab_to, text_file, until,
};
use easylabs_egui_kit::testing::{assert_idle, assert_named, region_rect};
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_workbench::{Arrangement, SplitIntegrity};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn stories() -> Arc<TestSource> {
    let source = TestSource::new(vec![
        dataset(
            "stories",
            &[
                ("train", SplitIntegrity::Verified),
                ("validation", SplitIntegrity::NotChecked),
            ],
        ),
        dataset("recipes", &[("train", SplitIntegrity::Missing)]),
    ]);
    let entries: Vec<String> = (1..=30).map(|n| format!("Entry text {n}")).collect();
    let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
    source.entries("stories", "train", &entries);
    source
}

/// Fails if a text of the window is a marker of a missing text.
#[track_caller]
fn no_missing_text(harness: &egui_kittest::Harness<'_, easylabs_gui::App>) {
    let missing: Vec<String> = all_labels(harness)
        .into_iter()
        .filter(|label| label.contains("[missing"))
        .collect();
    assert!(missing.is_empty(), "texts are missing: {missing:?}");
}

#[test]
fn the_simple_view_hides_the_bounds_and_shortens_checksums() {
    let scratch = scratch_folder("look-simple");
    english(&scratch, |_| {});
    let mut harness = data_window(&scratch, Window::on(stories()));
    pointer(&mut harness, Role::Button, "stories");
    // The bounds are for experts; the files and their checksums stand behind a closed fold.
    assert!(!shown(&harness, "Advanced: limits of this view"));
    assert!(!shown(&harness, "Entries in the preview"));
    assert!(!shown(&harness, "abababababab…"));
    pointer(
        &mut harness,
        Role::DisclosureTriangle,
        "Files and checksums",
    );
    assert!(shown(&harness, "abababababab…"));
    assert!(shown(&harness, "20 of 30 entries"));
    no_missing_text(&harness);
}

#[test]
fn experts_change_the_bounds_with_the_keyboard() {
    let scratch = scratch_folder("look-expert");
    english(&scratch, |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    let source = stories();
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    press_button(&mut harness, "stories");
    assert!(shown(&harness, "Advanced: limits of this view"));
    assert!(shown(&harness, "Entries in the preview"));
    assert!(shown(&harness, &"ab".repeat(32)), "the whole checksum");
    // Tab puts the field into editing with its number selected; the number typed replaces it.
    tab_to(&mut harness, Role::SpinButton, "Entries in the preview");
    harness
        .get_by_role_and_label(Role::SpinButton, "Entries in the preview")
        .type_text("5");
    rest(&mut harness);
    harness.key_press(Key::Enter);
    rest(&mut harness);
    idle(&mut harness);
    let calls = source.calls();
    assert!(
        calls.contains(&"preview stories/train 5".to_owned()),
        "{calls:?}"
    );
    assert!(
        shown(&harness, "5 of 30 entries"),
        "{:?}",
        all_labels(&harness)
    );
    no_missing_text(&harness);
}

#[test]
fn the_area_speaks_german_without_a_gap() {
    let scratch = scratch_folder("look-german");
    english(&scratch, |settings| {
        settings.language = Some(Language::De);
    });
    let mut harness = data_window(&scratch, Window::on(stories()));
    assert!(shown(&harness, "Textdatei hinzufügen …"));
    assert!(shown(&harness, "Wähle einen Datensatz"));
    pointer(&mut harness, Role::Button, "stories");
    for text in ["Das steht darin", "20 von 30 Einträgen"] {
        assert!(shown(&harness, text), "{text}: {:?}", all_labels(&harness));
    }
    pointer(
        &mut harness,
        Role::DisclosureTriangle,
        "Dateien und Prüfsummen",
    );
    for text in ["Geprüft", "Noch nicht geprüft"] {
        assert!(shown(&harness, text), "{text}: {:?}", all_labels(&harness));
    }
    no_missing_text(&harness);
    pointer(&mut harness, Role::Button, "recipes");
    assert!(shown(
        &harness,
        "Ein Teil dieses Datensatzes ist nicht mehr wie zuvor"
    ));
    no_missing_text(&harness);
}

#[test]
fn a_narrow_window_at_twice_the_size_shows_both_panes_as_tabs() {
    let scratch = scratch_folder("look-narrow");
    english(&scratch, |settings| {
        settings.appearance.scale_percent = 200;
    });
    let window = Window {
        size: vec2(700.0, 600.0),
        ..Window::on(stories())
    };
    let mut harness = data_window(&scratch, window);
    pointer(&mut harness, Role::Button, "Datasets");
    pointer(&mut harness, Role::Button, "stories");
    pointer(&mut harness, Role::Button, "Dataset");
    assert!(
        shown(&harness, "Entry text 1"),
        "{:?}",
        all_labels(&harness)
    );
    no_missing_text(&harness);
    assert_idle(&mut harness);
}

/// What a narrow window calls the two panes, which are tabs there.
const LIST: &str = "Datasets";
const DETAILS: &str = "Dataset";

/// A window so narrow that it shows one pane at a time.
const NARROW: Vec2 = vec2(640.0, 700.0);

/// Of the list and the details, those that are on screen.
fn panes(harness: &Harness<'_, App>) -> Vec<&'static str> {
    let shown = |pane: &&str| region_rect(harness, pane).is_some();
    [LIST, DETAILS].into_iter().filter(shown).collect()
}

#[test]
fn a_dataset_chosen_in_a_narrow_window_is_seen_at_once() {
    let scratch = scratch_folder("look-narrow-chosen");
    english(&scratch, |_| {});
    let window = Window {
        size: NARROW,
        ..Window::on(stories())
    };
    let mut harness = data_window(&scratch, window);
    assert_eq!(panes(&harness), [LIST]);
    press_button(&mut harness, "stories");
    assert_eq!(panes(&harness), [DETAILS]);
    assert!(shown(&harness, "Entry text 1"));
    let title = harness.get_by_role_and_label(Role::Heading, "stories");
    assert!(title.is_focused(), "the keyboard goes on at the details");
    assert_idle(&mut harness);
}

/// The person looks at a dataset while a file is taken in. That it failed is said in the list.
#[test]
fn why_a_file_was_not_added_is_seen_over_the_details() {
    let scratch = scratch_folder("look-narrow-failed");
    english(&scratch, |_| {});
    let source = stories();
    source.hold_import.store(true, Ordering::SeqCst);
    source.fail_import.store(true, Ordering::SeqCst);
    let window = Window {
        file: Some(text_file(&scratch, "notes.txt", &["a line"])),
        size: NARROW,
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    let click = |harness: &mut Harness<'_, App>, label: &str| {
        harness.get_by_role_and_label(Role::Button, label).click();
        rest(harness);
    };
    click(&mut harness, "Add a text file…");
    until(&mut harness, "the file is being added", |harness| {
        shown(harness, "Adding the file…")
    });
    click(&mut harness, DETAILS);
    assert_eq!(panes(&harness), [DETAILS]);
    source.hold_import.store(false, Ordering::SeqCst);
    idle(&mut harness);
    assert_eq!(panes(&harness), [LIST]);
    assert!(shown(&harness, "The file could not be added"));
}

/// Another dataset begins with its name, however far down the one before was read.
#[test]
fn the_details_of_another_dataset_start_at_their_top() {
    let scratch = scratch_folder("look-top");
    english(&scratch, |_| {});
    let mut harness = data_window(&scratch, Window::on(stories()));
    pointer(&mut harness, Role::Button, "stories");
    let details = region_rect(&harness, DETAILS).expect("the details are shown");
    harness.hover_at(details.center());
    for _ in 0..4 {
        harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, -200.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        harness.step();
    }
    rest(&mut harness);
    let top = |harness: &Harness<'_, App>, title: &str| {
        let title = harness.get_by_role_and_label(Role::Heading, title);
        title.rect().top()
    };
    let read_on = top(&harness, "stories") < details.top();
    assert!(read_on, "the name of the first one is scrolled away");
    pointer(&mut harness, Role::Button, "recipes");
    assert!(top(&harness, "recipes") >= details.top());
}

#[test]
fn every_control_of_the_area_has_a_name() {
    let scratch = scratch_folder("look-named");
    english(&scratch, |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    let mut harness = data_window(&scratch, Window::on(stories()));
    pointer(&mut harness, Role::Button, "stories");
    assert_named(&harness);
}
