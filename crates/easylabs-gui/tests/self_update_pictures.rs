//! Comparison pictures of the update with one click: the newer version on offer, how far its
//! load is, the version that lies ready, and why EasyLabs stays the version it is. In English
//! and in German, light and dark, and in the smallest window.
//!
//! Nothing is sent anywhere, and no program is started: the list, the signed text and the
//! package come from memory.

mod common;
mod library_support;
mod self_update_support;
mod update_support;

use common::wait_until_idle;
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_update::{InstallError, Note};
use easylabs_workbench::{AppSettings, ThemeChoice};
use egui_kittest::{Harness, SnapshotResults};
use library_support::{all_labels, calm, click, wait_for, wait_for_text};
use self_update_support::parts::TestSignatures;
use self_update_support::{Began, Home, NEWER, text_about};
use update_support::{Gate, ask_for_updates, show_what_changed, window_open};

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

const CHANGES_DE: &str = "## Was ist neu\n- Das Training startet schneller.\n- Neue Lektion: Verlustkurven lesen.\n\n## Behoben\n- Die Bibliothek zeigt den freien Platz richtig an.\n";

const CHANGES_EN: &str = "## What is new\n- Training starts faster.\n- New lesson: reading loss curves.\n\n## Fixed\n- The library shows the free space correctly.\n";

/// An EasyLabs for which a version of the usual size is published that says `changes` about
/// itself. It is only looked at, not loaded.
fn offered(test: &str, changes: &str) -> Home {
    let mut home = Home::new(test);
    let text = text_about(NEWER, 32_505_856, &"0".repeat(64), changes);
    home.files.signed = Some(TestSignatures::OURS.sign(&text));
    home
}

/// Takes the pointer off the window, so that no control shows as hovered, and draws the
/// picture `name`.
fn picture(harness: &mut Harness<'static, App>, results: &mut SnapshotResults, name: &str) {
    harness.event(egui::Event::PointerGone);
    calm(harness);
    let labels = all_labels(harness).into_iter();
    let missing: Vec<String> = labels
        .filter(|label| label.contains("[missing text"))
        .collect();
    assert!(missing.is_empty(), "labels without their text: {missing:?}");
    common::pictures::compare(results, harness, name);
}

#[test]
fn pictures_of_a_newer_version_on_offer() {
    let mut results = SnapshotResults::new();

    let mut lab = offered("pic-offer-de", CHANGES_DE).open(german);
    lab.ask();
    picture(&mut lab.harness, &mut results, "update_offer_de");

    // What stands behind its one line.
    let mut lab = offered("pic-offer-en", CHANGES_EN).open(dark_english);
    lab.ask();
    show_what_changed(&mut lab.harness);
    picture(&mut lab.harness, &mut results, "update_offer_en_dark");

    let mut home = offered("pic-offer-smallest", CHANGES_DE);
    home.size = egui::vec2(480.0, 360.0);
    let mut lab = home.open(german);
    lab.ask();
    picture(&mut lab.harness, &mut results, "update_smallest_offer_de");

    // An EasyLabs somebody built: the page of the releases is the way to the new version.
    let mut home = offered("pic-by-hand", CHANGES_EN);
    home.began = Began::Alone(Err(InstallError::SelfBuilt), None);
    let mut lab = home.open(english);
    lab.ask();
    picture(&mut lab.harness, &mut results, "update_by_hand_en");

    // What a start brings that found it: one button at the bottom.
    let mut lab = offered("pic-button", CHANGES_DE).open(|settings| {
        german(settings);
        settings.updates.check_at_start = true;
    });
    wait_for_text(&mut lab.harness, "Update auf 0.2.0");
    wait_until_idle(&mut lab.harness);
    assert!(!window_open(&lab.harness));
    picture(&mut lab.harness, &mut results, "update_button_de");
}

#[test]
fn pictures_of_the_way_to_a_newer_version() {
    let mut results = SnapshotResults::new();

    // Half of the package is there.
    let gate = Gate::new();
    let mut home = Home::new("pic-loading");
    home.files.gate = Some(gate.clone());
    let mut lab = home.open(german);
    lab.ask();
    click(&mut lab.harness, "Jetzt aktualisieren");
    wait_for(&mut lab.harness, "half of the package is there", |_| {
        gate.waiting() == 1
    });
    picture(&mut lab.harness, &mut results, "update_loading_de");
    gate.open();
    wait_until_idle(&mut lab.harness);

    // Seen by whoever was asked something before the close and went on working.
    let mut lab = Home::new("pic-ready").open(english);
    lab.ask();
    lab.press("Update now");
    lab.wait_for_close();
    picture(&mut lab.harness, &mut results, "update_ready_en");
}

#[test]
fn pictures_of_a_version_that_is_not_taken_and_of_an_update_that_failed() {
    let mut results = SnapshotResults::new();

    let mut home = offered("pic-refused", CHANGES_DE);
    home.files.signed = None;
    let mut lab = home.open(dark_german);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "EasyLabs nimmt Version 0.2.0 nicht");
    picture(&mut lab.harness, &mut results, "update_refused_de_dark");

    // One that is explained in the same words on every system: there is one picture for all.
    let why = InstallError::Silent {
        program: "easylabs-worker".to_owned(),
        detail: "it did not answer".to_owned(),
    };
    let mut home = Home::new("pic-failed");
    let Began::Alone(_, note) = &mut home.began else {
        unreachable!();
    };
    *note = Some(Note::of(&why));
    let mut lab = home.open(german);
    wait_until_idle(&mut lab.harness);
    picture(&mut lab.harness, &mut results, "update_did_not_happen_de");
}
