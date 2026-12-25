//! Comparison pictures of the window "Updates" in every state a person meets: asking, up to
//! date, a newer version with its notes, no network, not set up yet; and the setting in the
//! settings window. In English and in German, light and dark.
//!
//! Nothing is sent anywhere: the transport answers from memory.

mod common;
mod library_support;
mod update_support;

use common::wait_until_idle;
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_update::RELEASES_ASKED;
use easylabs_workbench::{AppSettings, ThemeChoice};
use egui::{Key, Modifiers};
use egui_kittest::{Harness, SnapshotResults};
use library_support::{all_labels, calm, click, wait_for, wait_for_text};
use update_support::{
    Gate, Releases, Reply, ask_for_updates, list, network, network_not_set_up, open, release,
    show_what_changed,
};

const CURRENT: &str = common::VERSION;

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
        .filter(|label| label.contains("[missing text"))
        .collect();
    assert!(missing.is_empty(), "labels without their text: {missing:?}");
    common::pictures::compare(results, harness, name);
}

const NOTES_DE: &str = "## Was ist neu\n- Das Training startet schneller.\n- Neue Lektion: Verlustkurven lesen.\n\n## Behoben\n- Die Bibliothek zeigt den freien Platz richtig an.\n- Mehr dazu: [Änderungen](https://releases.example/changes) <b>fett</b>";

const NOTES_EN: &str = "## What is new\n- Training starts faster.\n- New lesson: reading loss curves.\n\n## Fixed\n- The library shows the free space correctly.\n- More: [changes](https://releases.example/changes) <b>bold</b>";

#[test]
fn pictures_of_asking_and_of_each_answer() {
    let mut results = SnapshotResults::new();

    // Asking, held at a gate so that the picture shows the waiting window.
    let gate = Gate::new();
    let releases = Releases::held(vec![Reply::Status(200, list(&[]))], &gate);
    let mut lab = open("pic-update-asking", network(&releases), german);
    ask_for_updates(&mut lab.harness);
    wait_for(&mut lab.harness, "the request waits", |_| {
        gate.waiting() == 1
    });
    picture(&mut lab.harness, &mut results, "update_asking_de");
    gate.open();
    wait_until_idle(&mut lab.harness);

    let releases = Releases::answering(&[release(&format!("v{CURRENT}"), "", "")]);
    let mut lab = open("pic-update-current", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "EasyLabs is up to date");
    picture(&mut lab.harness, &mut results, "update_current_en");

    let releases = Releases::answering(&[release("v0.2.0", "Frühjahr 2027", NOTES_DE)]);
    let mut lab = open("pic-update-newer-de", network(&releases), dark_german);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Version 0.2.0 ist erschienen");
    picture(&mut lab.harness, &mut results, "update_newer_de_dark");

    let releases = Releases::answering(&[release("v0.2.0", "Spring 2027", NOTES_EN)]);
    let mut lab = open("pic-update-newer-en", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Version 0.2.0 is available");
    show_what_changed(&mut lab.harness);
    picture(&mut lab.harness, &mut results, "update_newer_en");

    let releases = Releases::new(vec![Reply::Fails("the host was not found".to_owned())]);
    let mut lab = open("pic-update-offline", network(&releases), dark_english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "No answer about updates");
    picture(&mut lab.harness, &mut results, "update_offline_en_dark");

    let releases = Releases::answering(&[]);
    let mut lab = open(
        "pic-update-not-set-up",
        network_not_set_up(&releases),
        german,
    );
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Noch nicht eingerichtet");
    picture(&mut lab.harness, &mut results, "update_not_set_up_de");
    assert!(releases.requests().is_empty(), "nothing was asked");
}

#[test]
fn pictures_of_the_smallest_window() {
    let mut results = SnapshotResults::new();
    let smallest = egui::vec2(480.0, 360.0);

    let releases = Releases::answering(&[release("v0.2.0", "Frühjahr 2027", NOTES_DE)]);
    let mut lab = update_support::open_window(
        "pic-update-smallest-newer",
        smallest,
        network(&releases),
        german,
    );
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Version 0.2.0 ist erschienen");
    picture(&mut lab.harness, &mut results, "update_smallest_newer_de");

    let releases = Releases::new(vec![Reply::Status(503, b"busy".to_vec())]);
    let mut lab = update_support::open_window(
        "pic-update-smallest-failure",
        smallest,
        network(&releases),
        english,
    );
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "No answer about updates");
    picture(&mut lab.harness, &mut results, "update_smallest_failure_en");
}

#[test]
fn pictures_of_a_part_of_the_list_and_of_no_version_that_counts() {
    let mut results = SnapshotResults::new();

    let mut entries = vec![release(&format!("v{CURRENT}"), "", "")];
    entries.extend((1..RELEASES_ASKED).map(|patch| release(&format!("v0.0.{patch}"), "", "")));
    let releases = Releases::answering(&entries);
    let mut lab = open("pic-update-part", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "No newer version found");
    picture(&mut lab.harness, &mut results, "update_part_of_list_en");

    let mut draft = release("v0.2.0", "Entwurf", "");
    draft["draft"] = serde_json::Value::Bool(true);
    let releases = Releases::answering(&[draft, release("nightly", "Nightly", "")]);
    let mut lab = open("pic-update-none-counts", network(&releases), german);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Keine passende Version veröffentlicht");
    picture(&mut lab.harness, &mut results, "update_none_counts_de");
}

#[test]
fn picture_of_the_setting() {
    let mut results = SnapshotResults::new();
    let releases = Releases::answering(&[]);
    let mut lab = open("pic-update-setting", network(&releases), german);
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Comma);
    calm(&mut lab.harness);
    // The section stands at the end of the settings; it is scrolled into view.
    click(&mut lab.harness, "Beim Start nach Updates suchen");
    click(&mut lab.harness, "Beim Start nach Updates suchen");
    wait_until_idle(&mut lab.harness);
    assert!(!lab.harness.state().settings().updates.check_at_start);
    picture(&mut lab.harness, &mut results, "update_setting_de");
    assert!(releases.requests().is_empty());
}
