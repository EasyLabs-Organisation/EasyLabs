//! Comparison pictures of the window "About EasyLabs": the first page, the list, an entry
//! with its licence text, a refused file, and the smallest window with large text. In
//! English and in German, light and dark.
//!
//! The lists come from a made-up licence file, so that the pictures do not change with the
//! packages of the workspace.

mod about_support;
mod common;
mod library_support;

use about_support::{Store, click_button, licence_file, open_about, packages, start};
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, ThemeChoice};
use egui::{Key, vec2};
use egui_kittest::{Harness, SnapshotResults};
use library_support::{all_labels, calm, wait_for};

fn german(settings: &mut AppSettings) {
    settings.language = Some(Language::De);
    settings.appearance.theme = ThemeChoice::Light;
}

fn english(settings: &mut AppSettings) {
    settings.language = Some(Language::En);
    settings.appearance.theme = ThemeChoice::Light;
}

fn dark_german(settings: &mut AppSettings) {
    german(settings);
    settings.appearance.theme = ThemeChoice::Dark;
}

fn dark_english(settings: &mut AppSettings) {
    english(settings);
    settings.appearance.theme = ThemeChoice::Dark;
}

/// Takes the pointer off the window, so that no control shows as hovered, and draws the
/// picture `name`.
fn picture(harness: &mut Harness<'static, App>, results: &mut SnapshotResults, name: &str) {
    harness.event(egui::Event::PointerGone);
    calm(harness);
    let missing: Vec<String> = all_labels(harness)
        .into_iter()
        .filter(|label| label.contains("[missing"))
        .collect();
    assert!(missing.is_empty(), "labels without their text: {missing:?}");
    common::pictures::compare(results, harness, name);
}

fn to_list(harness: &mut Harness<'static, App>, tab: &str) {
    click_button(harness, tab);
    wait_for(harness, "the file is read", |harness| {
        !harness.state().is_busy()
    });
}

#[test]
fn pictures_of_the_pages() {
    let mut results = SnapshotResults::new();
    let size = vec2(1280.0, 800.0);
    let store = || Store::file(&licence_file(&packages()));

    let mut lab = start("pic-about-overview-de", size, store(), german);
    open_about(&mut lab.harness, "über easylabs");
    picture(&mut lab.harness, &mut results, "about_overview_de");

    let mut lab = start("pic-about-overview-en", size, store(), dark_english);
    open_about(&mut lab.harness, "about easylabs");
    picture(&mut lab.harness, &mut results, "about_overview_en_dark");

    let mut lab = start("pic-about-list-en", size, store(), english);
    open_about(&mut lab.harness, "about easylabs");
    to_list(&mut lab.harness, "Third-party licenses");
    lab.harness.key_press(Key::ArrowDown);
    calm(&mut lab.harness);
    lab.harness.key_press(Key::ArrowDown);
    picture(&mut lab.harness, &mut results, "about_list_en");

    let mut lab = start("pic-about-entry-de", size, store(), dark_german);
    open_about(&mut lab.harness, "über easylabs");
    to_list(&mut lab.harness, "Fremde Lizenzen");
    click_button(&mut lab.harness, "colored 3.1.1, Lizenz: MPL-2.0");
    picture(&mut lab.harness, &mut results, "about_entry_de_dark");

    let mut lab = start(
        "pic-about-refused-de",
        size,
        Store::file("Eine andere Datei\n"),
        german,
    );
    open_about(&mut lab.harness, "über easylabs");
    to_list(&mut lab.harness, "Fremde Lizenzen");
    picture(&mut lab.harness, &mut results, "about_refused_de");
}

#[test]
fn pictures_of_the_smallest_window_with_large_text() {
    let mut results = SnapshotResults::new();
    let smallest = vec2(480.0, 360.0);

    // Without the file, the message fills the smallest window; the list below it, which
    // changes with the packages of the workspace, is out of view.
    let mut lab = start(
        "pic-about-small-missing",
        smallest,
        Store::missing(),
        |settings| {
            german(settings);
            settings.appearance.text_size_percent = 200;
        },
    );
    open_about(&mut lab.harness, "über easylabs");
    to_list(&mut lab.harness, "Fremde Lizenzen");
    picture(
        &mut lab.harness,
        &mut results,
        "about_smallest_missing_de_200",
    );

    let mut lab = start(
        "pic-about-small-list",
        smallest,
        Store::file(&licence_file(&packages())),
        |settings| {
            dark_english(settings);
            settings.appearance.text_size_percent = 200;
        },
    );
    open_about(&mut lab.harness, "about easylabs");
    picture(
        &mut lab.harness,
        &mut results,
        "about_smallest_overview_en_200",
    );
    to_list(&mut lab.harness, "Third-party licenses");
    picture(&mut lab.harness, &mut results, "about_smallest_list_en_200");
    lab.harness.key_press(Key::ArrowDown);
    calm(&mut lab.harness);
    lab.harness.key_press(Key::Enter);
    picture(
        &mut lab.harness,
        &mut results,
        "about_smallest_entry_en_200",
    );
}
