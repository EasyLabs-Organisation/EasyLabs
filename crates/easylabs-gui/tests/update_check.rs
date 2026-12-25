//! The button "Check for updates" in the menu "View": nothing is asked without a click (or the
//! setting that asks at start, off by default); a click shows that EasyLabs is asking, with a
//! way to cancel, and then the answer in a small window. The download page is opened only
//! through the opener of the window, after a second click, and its address stands there in
//! plain text.

mod common;
mod library_support;
mod update_support;

use common::{told_with_the_status_bar, wait_until_idle};
use easylabs_gui::{ExternalOpener, GuiError};
use easylabs_i18n::Language;
use easylabs_update::{RELEASES_ASKED, ReleaseSource, UpdateError};
use easylabs_workbench::AppSettings;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{all_labels, calm, click, expect, press_on, shows, wait_for_text};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use update_support::{
    ADDRESS, Gate, PAGE, Releases, Reply, ask_for_updates, click_exact, network,
    network_not_set_up, open, release, show_what_changed,
};

const CURRENT: &str = common::VERSION;

/// The text that says nothing is loaded without a click.
const OFFLINE: &str = "Offline: nothing is downloaded without your click.";

fn english(settings: &mut AppSettings) {
    settings.language = Some(Language::En);
}

fn asking_at_start(settings: &mut AppSettings) {
    settings.updates.check_at_start = true;
}

#[test]
fn a_start_with_the_setting_off_asks_nothing() {
    let releases = Releases::answering(&[release("v99.0.0", "News", "")]);
    let mut lab = open("update-start-off", network(&releases), english);
    for _ in 0..20 {
        lab.harness.step();
    }
    wait_until_idle(&mut lab.harness);
    assert!(releases.requests().is_empty(), "nothing was asked");
    assert!(!lab.harness.state().settings().updates.check_at_start);
    assert_eq!(told_with_the_status_bar(&lab.harness), OFFLINE);
    assert!(!shows(&lab.harness, "Version 99.0.0"));
}

#[test]
fn a_fresh_start_asks_nothing_either() {
    // No settings file at all: the first start of a new installation.
    let scratch = common::scratch_folder("update-fresh");
    let releases = Releases::answering(&[release("v99.0.0", "News", "")]);
    let services = common::services(common::fake_core(std::time::Duration::ZERO), &scratch)
        .with_update_network(network(&releases));
    let mut harness = common::harness(services, common::WIDE);
    for _ in 0..20 {
        harness.step();
    }
    wait_until_idle(&mut harness);
    assert!(releases.requests().is_empty(), "nothing was asked");
    assert!(!harness.state().settings().updates.check_at_start);
}

/// Without looking at the start, nobody hears of a new version by themselves. The first start
/// asks once; nothing is ticked beforehand, and even a yes sends nothing before the next start.
#[test]
fn the_first_start_asks_whether_to_look_for_updates() {
    for wanted in [false, true] {
        let scratch = common::scratch_folder(&format!("update-first-start-{wanted}"));
        let releases = Releases::answering(&[release("v99.0.0", "News", "")]);
        let services = common::services(common::fake_core(std::time::Duration::ZERO), &scratch)
            .with_update_network(network(&releases));
        let mut harness = common::harness(services, common::WIDE);
        let tick = |harness: &egui_kittest::Harness<'static, easylabs_gui::App>| {
            harness
                .get_by_role_and_label(
                    egui::accesskit::Role::CheckBox,
                    "Check for updates when EasyLabs starts",
                )
                .accesskit_node()
                .toggled()
        };
        assert_eq!(tick(&harness), Some(egui::accesskit::Toggled::False));
        if wanted {
            click(&mut harness, "Check for updates when EasyLabs starts");
            assert_eq!(tick(&harness), Some(egui::accesskit::Toggled::True));
        }
        // The sentence above the rows names the button, too.
        click_exact(&mut harness, "Start EasyLabs");
        wait_until_idle(&mut harness);
        assert_eq!(
            harness.state().settings().updates.check_at_start,
            wanted,
            "the answer is in force"
        );
        match AppSettings::load(&common::home(&scratch)) {
            easylabs_workbench::SettingsLoad::Loaded(saved) => {
                assert_eq!(saved.updates.check_at_start, wanted);
            }
            other => panic!("the answer was not saved: {other:?}"),
        }
        assert!(releases.requests().is_empty(), "nothing was asked yet");
    }
}

#[test]
fn the_button_asks_once_and_says_that_easylabs_is_up_to_date() {
    let releases = Releases::answering(&[release(&format!("v{CURRENT}"), "This one", "")]);
    let mut lab = open("update-up-to-date", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "EasyLabs is up to date");
    expect(
        &lab.harness,
        &format!("You have version {CURRENT}, the newest published version."),
    );
    assert_eq!(
        releases.requests(),
        vec![format!("{ADDRESS}?per_page=50")],
        "one request, to the list of releases"
    );
    assert!(update_support::window_open(&lab.harness));
    update_support::click_exact(&mut lab.harness, "Close");
    assert!(!update_support::window_open(&lab.harness));
}

#[test]
fn asking_shows_its_state_and_can_be_cancelled() {
    let gate = Gate::new();
    let releases = Releases::held(
        vec![Reply::Status(
            200,
            update_support::list(&[release("v99.0.0", "Late", "")]),
        )],
        &gate,
    );
    let mut lab = open("update-cancel", network(&releases), english);
    // While EasyLabs asks, nothing moves: the window comes to rest while it waits.
    ask_for_updates(&mut lab.harness);
    library_support::wait_for(&mut lab.harness, "the request waits at the gate", |_| {
        gate.waiting() == 1
    });
    expect(
        &lab.harness,
        "Asking api.releases.example for the newest version",
    );
    // The status bar does not list it as well: the window says it and can stop it.
    assert!(!shows(&lab.harness, "Checking for updates"));
    assert_eq!(lab.harness.query_all_by_label("Cancel").count(), 1);
    lab.harness.get_by_label("Cancel").click();
    for _ in 0..4 {
        lab.harness.step();
    }
    assert!(!update_support::window_open(&lab.harness));
    assert!(
        egui_kittest::kittest::Queryable::query_all_by_label_contains(
            &lab.harness,
            "The check for updates was cancelled."
        )
        .next()
        .is_some(),
        "the cancel is said in the status bar"
    );
    gate.open();
    wait_until_idle(&mut lab.harness);
    for _ in 0..10 {
        lab.harness.step();
    }
    calm(&mut lab.harness);
    assert!(
        !shows(&lab.harness, "Version 99.0.0 is available"),
        "a cancelled answer is not shown"
    );
}

#[test]
fn a_newer_version_shows_its_notes_as_plain_text_and_its_page() {
    let notes =
        "## Changes\n- Faster training\u{202E}\n- [Click](https://elsewhere.example) <b>me</b>";
    let releases = Releases::answering(&[
        release("v99.1.0", "Spring release", notes),
        release("v99.0.0", "Older", "Old"),
    ]);
    let mut lab = open("update-newer", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Version 99.1.0 is available");
    expect(&lab.harness, &format!("You have version {CURRENT}."));
    // The rest stands behind one line: nobody needs it to go on.
    assert!(!shows(&lab.harness, "Faster training"));
    assert!(!shows(&lab.harness, PAGE));
    show_what_changed(&mut lab.harness);
    expect(&lab.harness, "Published on 2026-12-01");
    // Whoever hears the window goes from part to part by its headings. The heading of a part of
    // the notes is one too. Everything else stands as words, without the hidden mark and without
    // the marks of Markdown and HTML; a link is its words alone.
    for title in [
        "Version 99.1.0 is available",
        "Spring release",
        "Changes",
        "Download page",
    ] {
        lab.harness.get_by_role_and_label(Role::Heading, title);
    }
    assert!(!shows(&lab.harness, "#"), "no mark of a heading");
    expect(&lab.harness, "• Faster training\n• Click me");
    assert!(!shows(&lab.harness, "elsewhere.example"));
    // The page of the releases, fixed by the address of the program: nothing of the answer
    // is part of it, not even the name of the release.
    expect(&lab.harness, PAGE);
    assert!(!shows(&lab.harness, "releases/tag"));
    assert!(!shows(&lab.harness, "evil.example"));
    assert!(
        lab.opener.opened.lock().unwrap().is_empty(),
        "nothing opened yet"
    );
    click(&mut lab.harness, "Open download page");
    wait_until_idle(&mut lab.harness);
    assert_eq!(
        *lab.opener.opened.lock().unwrap(),
        vec![PathBuf::from(PAGE)],
        "exactly the page, through the opener of the window"
    );
    assert_eq!(
        releases.requests().len(),
        1,
        "opening the page asks nothing"
    );
}

/// An opener that opens no web page.
struct NoBrowser;

impl ExternalOpener for NoBrowser {
    fn open_in_editor(&self, _project: &Path, _path: &Path) -> Result<(), GuiError> {
        unreachable!("nothing is edited here");
    }

    fn open_web_page(&self, address: &str) -> Result<(), GuiError> {
        Err(GuiError::PageNotOpened {
            address: address.to_owned(),
            reason: "there is no browser".to_owned(),
        })
    }
}

/// The address stands behind a line until the page did not open. Then the person needs it, and it
/// comes into view once.
#[test]
fn a_page_that_does_not_open_shows_its_address_to_copy() {
    let releases = Releases::answering(&[release("v99.0.0", "News", "Notes")]);
    let scratch = common::scratch_folder("update-no-browser");
    common::save_settings(&scratch, english);
    let services = common::services(common::fake_core(std::time::Duration::ZERO), &scratch)
        .with_opener(Arc::new(NoBrowser))
        .with_update_network(network(&releases));
    let mut harness = common::harness(services, common::WIDE);
    ask_for_updates(&mut harness);
    wait_for_text(&mut harness, "Version 99.0.0 is available");
    assert!(!shows(&harness, PAGE));
    update_support::click_exact(&mut harness, "Open download page");
    wait_for_text(&mut harness, "The page could not be opened (");
    expect(&harness, PAGE);
    show_what_changed(&mut harness);
    expect(&harness, "Notes");
    let labels = all_labels(&harness);
    let addresses = labels.iter().filter(|label| label.contains(PAGE)).count();
    assert_eq!(addresses, 1, "{labels:?}");
}

#[test]
fn a_version_newer_than_every_release_says_so() {
    let releases = Releases::answering(&[release("v0.0.1", "", "")]);
    let mut lab = open("update-ahead", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(
        &mut lab.harness,
        "This version is newer than the newest published one",
    );
    expect(
        &lab.harness,
        &format!("You have version {CURRENT}; the newest published version is 0.0.1."),
    );
}

#[test]
fn an_empty_list_says_nothing_is_published_yet() {
    let releases = Releases::answering(&[]);
    let mut lab = open("update-nothing", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "No version is published yet");
}

#[test]
fn a_failure_is_a_calm_message_that_can_be_tried_again() {
    let releases = Releases::new(vec![
        Reply::Status(503, b"busy".to_vec()),
        Reply::Status(
            200,
            update_support::list(&[release(&format!("v{CURRENT}"), "", "")]),
        ),
    ]);
    let mut lab = open("update-failure", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "No answer about updates");
    expect(
        &lab.harness,
        "The server with the releases has a problem of its own (status 503).",
    );
    let details = library_support::technical_details(&mut lab.harness);
    assert!(details.contains("EL-UPDATE-032"), "{details}");
    // The button, not the advice "Try again later" of the card.
    update_support::click_exact(&mut lab.harness, "Try again");
    wait_for_text(&mut lab.harness, "EasyLabs is up to date");
    assert_eq!(releases.requests().len(), 2);
}

#[test]
fn no_network_is_a_calm_message() {
    let releases = Releases::new(vec![Reply::Fails("the host was not found".to_owned())]);
    let mut lab = open("update-offline", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(
        &mut lab.harness,
        "EasyLabs could not reach the server with the releases.",
    );
}

/// A fault of the check itself cannot be mended in a program that is out: whatever goes wrong,
/// the person gets to the page of the releases, by a click or by copying its address.
#[test]
fn every_failure_still_leads_to_the_download_page() {
    for (test, reply) in [
        ("offline", Reply::Fails("the host was not found".to_owned())),
        ("gone", Reply::Status(404, Vec::new())),
        ("unreadable", Reply::Status(200, b"<html>".to_vec())),
        (
            "elsewhere",
            Reply::Redirect("https://evil.example/releases".to_owned()),
        ),
    ] {
        let releases = Releases::new(vec![reply]);
        let name = format!("update-page-after-{test}");
        let mut lab = open(&name, network(&releases), english);
        ask_for_updates(&mut lab.harness);
        wait_for_text(&mut lab.harness, "No answer about updates");
        expect(&lab.harness, PAGE);
        assert!(
            lab.opener.opened.lock().unwrap().is_empty(),
            "{test}: nothing opened without a click"
        );
        update_support::click_exact(&mut lab.harness, "Open download page");
        wait_until_idle(&mut lab.harness);
        assert_eq!(
            *lab.opener.opened.lock().unwrap(),
            vec![PathBuf::from(PAGE)],
            "{test}: exactly the page of the program"
        );
        assert_eq!(
            releases.requests().len(),
            1,
            "{test}: nothing more is asked"
        );
    }
}

#[test]
fn an_address_that_is_not_set_up_says_so_and_asks_nothing() {
    let releases = Releases::answering(&[release("v99.0.0", "", "")]);
    let network = network_not_set_up(&releases);
    assert_eq!(network.source, Err(UpdateError::NotSetUp));
    let mut lab = open("update-not-set-up", network, |settings| {
        english(settings);
        asking_at_start(settings);
    });
    // Not even the start asks, and it does not open a window to say so.
    assert!(
        !update_support::window_open(&lab.harness),
        "the start stays quiet"
    );
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Not set up yet");
    expect(
        &lab.harness,
        "The check for updates is not set up yet, so EasyLabs asked nobody.",
    );
    assert!(
        lab.harness.query_all_by_label("Try again").next().is_none(),
        "trying again cannot help"
    );
    assert!(
        !shows(&lab.harness, "Open download page") && !shows(&lab.harness, "some/project"),
        "there is no page to open yet"
    );
    assert!(releases.requests().is_empty(), "nothing was asked");
}

#[test]
fn the_window_asks_the_address_the_program_ships_with() {
    let scratch = common::scratch_folder("update-shipped");
    common::save_settings(&scratch, english);
    let services = common::services(common::fake_core(std::time::Duration::ZERO), &scratch);
    let shipped = ReleaseSource::project();
    assert_eq!(services.updates.source, shipped);
    let mut harness = common::harness(services, common::WIDE);
    calm(&mut harness);
    ask_for_updates(&mut harness);
    // A source tree without a public project ships an address that is not set up. A published
    // one ships its own; the services of this test have no network to reach it with.
    let answer = match shipped {
        Err(UpdateError::NotSetUp) => "Not set up yet",
        Ok(_) => "EasyLabs could not reach the server with the releases.",
        Err(error) => panic!("the shipped address cannot be used: {error}"),
    };
    wait_for_text(&mut harness, answer);
}

#[test]
fn the_setting_asks_once_at_start_and_shows_only_news() {
    let releases = Releases::answering(&[release("v99.0.0", "News", "")]);
    let mut lab = open("update-start-news", network(&releases), |settings| {
        english(settings);
        asking_at_start(settings);
    });
    wait_for_text(&mut lab.harness, "Version 99.0.0 is available");
    assert_eq!(releases.requests().len(), 1);
    assert_eq!(
        told_with_the_status_bar(&lab.harness),
        "Asks for updates at start. Otherwise nothing is downloaded without your click."
    );
    // The button says it, and no window opens that nobody asked for.
    assert!(!update_support::window_open(&lab.harness));
    // A click shows what was found, without asking a second time.
    update_support::click_exact(&mut lab.harness, "Update to 99.0.0");
    assert!(update_support::window_open(&lab.harness));
    expect(&lab.harness, "Open download page");
    show_what_changed(&mut lab.harness);
    expect(&lab.harness, "News");
    assert_eq!(releases.requests().len(), 1);

    // Nothing new: the start stays quiet.
    let releases = Releases::answering(&[release(&format!("v{CURRENT}"), "", "")]);
    let mut lab = open("update-start-quiet", network(&releases), |settings| {
        english(settings);
        asking_at_start(settings);
    });
    wait_until_idle(&mut lab.harness);
    calm(&mut lab.harness);
    assert_eq!(releases.requests().len(), 1);
    assert!(
        !update_support::window_open(&lab.harness),
        "the start stays quiet"
    );

    // A failure at start stays quiet as well.
    let releases = Releases::new(vec![Reply::Status(429, Vec::new())]);
    let mut lab = open("update-start-failure", network(&releases), |settings| {
        english(settings);
        asking_at_start(settings);
    });
    wait_until_idle(&mut lab.harness);
    calm(&mut lab.harness);
    assert_eq!(releases.requests().len(), 1);
    assert!(
        !update_support::window_open(&lab.harness),
        "the start stays quiet"
    );
}

/// Once a newer version is known the button leads to it, also where a low window has no room
/// for a button that asks. What that version is can be read again after its window was closed.
#[test]
fn the_button_leads_to_the_version_that_was_found() {
    for (language, large_text, button, title) in [
        (
            Language::En,
            false,
            "Update to 99.0.0",
            "Version 99.0.0 is available",
        ),
        (
            Language::De,
            true,
            "Update auf 99.0.0",
            "Version 99.0.0 ist erschienen",
        ),
    ] {
        let releases = Releases::answering(&[release("v99.0.0", "", "")]);
        let mut lab = update_support::open_window(
            &format!("update-button-{language:?}"),
            egui::vec2(480.0, 360.0),
            network(&releases),
            |settings| {
                settings.language = Some(language);
                asking_at_start(settings);
                if large_text {
                    settings.appearance.text_size_percent = 200;
                }
            },
        );
        for asked in 1..=2 {
            wait_for_text(&mut lab.harness, button);
            assert!(!update_support::window_open(&lab.harness));
            update_support::click_exact(&mut lab.harness, button);
            wait_until_idle(&mut lab.harness);
            calm(&mut lab.harness);
            assert!(update_support::window_open(&lab.harness));
            expect(&lab.harness, title);
            // What the start found is shown at once. Later a click asks anew.
            assert_eq!(releases.requests().len(), asked);
            lab.harness.key_press(Key::Escape);
            calm(&mut lab.harness);
        }
    }
}

#[test]
fn the_setting_is_in_the_settings_window_off_and_saved_when_switched_on() {
    let releases = Releases::answering(&[]);
    let mut lab = open("update-setting", network(&releases), english);
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Comma);
    calm(&mut lab.harness);
    let checkbox = lab
        .harness
        .query_by_label_contains("Check for updates when EasyLabs starts")
        .unwrap_or_else(|| panic!("no setting: {:?}", all_labels(&lab.harness)));
    assert_eq!(
        checkbox.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
    expect(&lab.harness, "No program is downloaded.");
    click(&mut lab.harness, "Check for updates when EasyLabs starts");
    wait_until_idle(&mut lab.harness);
    assert!(lab.harness.state().settings().updates.check_at_start);
    assert!(
        releases.requests().is_empty(),
        "switching it on asks nothing yet"
    );
    // The settings window has its own button that asks now.
    click(&mut lab.harness, "Check for updates now");
    wait_for_text(&mut lab.harness, "No version is published yet");
    assert_eq!(releases.requests().len(), 1);
}

#[test]
fn the_window_is_in_german_with_du() {
    let releases = Releases::answering(&[release("v99.0.0", "Frühling", "Neu")]);
    let mut lab = open("update-german", network(&releases), |settings| {
        settings.language = Some(Language::De);
    });
    assert_eq!(
        told_with_the_status_bar(&lab.harness),
        "Offline: Ohne deinen Klick wird nichts heruntergeladen."
    );
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Version 99.0.0 ist erschienen");
    expect(&lab.harness, &format!("Du hast Version {CURRENT}."));
    expect(&lab.harness, "Download-Seite öffnen");
    show_what_changed(&mut lab.harness);
    expect(&lab.harness, "Veröffentlicht am 01.12.2026");
    let missing: Vec<String> = all_labels(&lab.harness)
        .into_iter()
        .filter(|label| label.contains("[missing"))
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn the_keyboard_reaches_everything_and_escape_closes() {
    let releases = Releases::answering(&[release("v99.0.0", "News", "")]);
    let mut lab = open("update-keys", network(&releases), english);
    press_on(&mut lab.harness, "View", Key::Enter);
    press_on(&mut lab.harness, "Check for updates", Key::Enter);
    wait_for_text(&mut lab.harness, "Version 99.0.0 is available");
    // The main button of the answer has the focus, so Enter opens the page.
    let focused: Vec<String> = lab
        .harness
        .root()
        .children_recursive()
        .filter(|node| node.accesskit_node().is_focused())
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    assert_eq!(focused, vec!["Open download page".to_owned()]);
    lab.harness.key_press(Key::Escape);
    calm(&mut lab.harness);
    assert!(!update_support::window_open(&lab.harness));
    assert!(lab.opener.opened.lock().unwrap().is_empty());
}

#[test]
fn every_control_of_the_window_has_a_name() {
    let releases = Releases::answering(&[release("v99.0.0", "News", "Notes")]);
    let mut lab = open("update-names", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Version 99.0.0 is available");
    show_what_changed(&mut lab.harness);
    let unnamed: Vec<String> = lab
        .harness
        .root()
        .children_recursive()
        .filter(|node| {
            matches!(
                node.accesskit_node().role(),
                egui::accesskit::Role::Button | egui::accesskit::Role::CheckBox
            )
        })
        .filter(|node| {
            node.accesskit_node()
                .label()
                .is_none_or(|label| label.trim().is_empty())
        })
        .map(|node| format!("{:?}", node.accesskit_node().role()))
        .collect();
    assert!(unnamed.is_empty(), "controls without a name: {unnamed:?}");
    // The answer is a named region, which a screen reader announces.
    assert!(
        lab.harness
            .query_all_by_label("Updates")
            .any(|node| node.accesskit_node().role() != egui::accesskit::Role::Button),
        "the window is named: {:?}",
        all_labels(&lab.harness)
    );
}

#[test]
fn a_click_while_the_start_asks_shows_the_asking_window() {
    let gate = Gate::new();
    let releases = Releases::held(
        vec![Reply::Status(
            200,
            update_support::list(&[release(&format!("v{CURRENT}"), "", "")]),
        )],
        &gate,
    );
    let mut lab = update_support::open_while_starting(
        "update-click-at-start",
        network(&releases),
        |settings| {
            english(settings);
            asking_at_start(settings);
        },
    );
    library_support::wait_for(&mut lab.harness, "the start asks", |_| gate.waiting() == 1);
    assert!(
        !update_support::window_open(&lab.harness),
        "the start asks without a window"
    );
    ask_for_updates(&mut lab.harness);
    assert!(
        update_support::window_open(&lab.harness),
        "a click shows that EasyLabs asks: {:?}",
        all_labels(&lab.harness)
    );
    expect(
        &lab.harness,
        "Asking api.releases.example for the newest version",
    );
    gate.open();
    wait_for_text(&mut lab.harness, "EasyLabs is up to date");
    assert_eq!(releases.requests().len(), 1, "the click asked nothing more");
}

#[test]
fn a_list_with_entries_but_no_version_that_counts_is_not_called_empty() {
    let mut draft = release("v99.0.0", "Draft", "");
    draft["draft"] = serde_json::Value::Bool(true);
    let releases = Releases::answering(&[draft, release("nightly", "Nightly", "")]);
    let mut lab = open("update-none-counts", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "No published version fits");
    expect(
        &lab.harness,
        &format!(
            "The list of releases has entries, but none of them is a version for you. You have version {CURRENT}."
        ),
    );
    // A pre-release of EasyLabs counts pre-releases; a finished version does not.
    let left_out = if CURRENT.contains('-') {
        "Left out are drafts and names that are not versions."
    } else {
        "Left out are drafts, pre-releases and names that are not versions."
    };
    expect(&lab.harness, left_out);
    assert!(!shows(&lab.harness, "No version is published yet"));
    assert!(!shows(&lab.harness, "still empty"));
}

#[test]
fn the_new_answers_are_in_german_with_du() {
    let german = |settings: &mut AppSettings| settings.language = Some(Language::De);
    let mut draft = release("v99.0.0", "Entwurf", "");
    draft["draft"] = serde_json::Value::Bool(true);
    let releases = Releases::answering(&[draft, release("nightly", "Nightly", "")]);
    let mut lab = open("update-none-counts-de", network(&releases), german);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Keine passende Version veröffentlicht");
    expect(
        &lab.harness,
        &format!(
            "Die Liste der Veröffentlichungen hat Einträge, aber keiner davon ist eine Version für dich. Du hast Version {CURRENT}."
        ),
    );

    let mut entries = vec![release(&format!("v{CURRENT}"), "Diese", "")];
    entries.extend((1..RELEASES_ASKED).map(|patch| release(&format!("v0.0.{patch}"), "", "")));
    let releases = Releases::answering(&entries);
    let mut lab = open("update-full-answer-de", network(&releases), german);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Keine neuere Version gefunden");
    expect(
        &lab.harness,
        "EasyLabs hat die 50 neuesten Einträge der Liste der Veröffentlichungen angesehen; ältere Einträge waren nicht Teil der Antwort.",
    );
    let missing: Vec<String> = all_labels(&lab.harness)
        .into_iter()
        .filter(|label| label.contains("[missing"))
        .collect();
    assert!(missing.is_empty(), "{missing:?}");

    let gate = Gate::new();
    let releases = Releases::held(vec![Reply::Status(200, update_support::list(&[]))], &gate);
    let mut lab = open("update-cancel-de", network(&releases), german);
    ask_for_updates(&mut lab.harness);
    library_support::wait_for(&mut lab.harness, "the request waits at the gate", |_| {
        gate.waiting() == 1
    });
    lab.harness.key_press(Key::Escape);
    calm(&mut lab.harness);
    expect(
        &lab.harness,
        "Eine Anfrage, die schon unterwegs ist, endet von selbst, und ihre Antwort wird nicht gezeigt.",
    );
    gate.open();
    wait_until_idle(&mut lab.harness);
}

#[test]
fn a_full_answer_without_news_says_how_far_it_looked() {
    let mut entries = vec![release(&format!("v{CURRENT}"), "This one", "")];
    entries.extend((1..RELEASES_ASKED).map(|patch| release(&format!("v0.0.{patch}"), "", "")));
    let releases = Releases::answering(&entries);
    let mut lab = open("update-full-answer", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "No newer version found");
    expect(
        &lab.harness,
        "EasyLabs looked at the 50 most recent entries of the list of releases; older entries were not part of the answer.",
    );
    assert!(
        !shows(&lab.harness, "EasyLabs is up to date"),
        "a part of the list does not prove that this is the newest version"
    );
    assert!(!shows(&lab.harness, "the newest published version"));

    // One entry less: the whole list was in the answer, so the answer is certain.
    let releases = Releases::answering(&entries[..RELEASES_ASKED - 1]);
    let mut lab = open("update-short-answer", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "EasyLabs is up to date");
    assert!(!shows(&lab.harness, "most recent entries"));
}

#[test]
fn a_newer_version_late_in_the_answer_is_found() {
    // An answer longer than asked for, with the newest version near its end.
    let mut entries: Vec<serde_json::Value> = (1..=60)
        .map(|patch| release(&format!("v0.0.{patch}"), "", ""))
        .collect();
    entries.insert(55, release("v99.0.0", "Late", ""));
    let releases = Releases::answering(&entries);
    let mut lab = open("update-late-news", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Version 99.0.0 is available");
    assert!(!shows(&lab.harness, "EasyLabs is up to date"));
}

#[test]
fn a_cancelled_check_asks_nothing_more_once_its_wait_ends() {
    // The list moved: the first answer is a redirect, which the check would follow.
    let gate = Gate::new();
    let releases = Releases::held(
        vec![
            Reply::Redirect(format!("{ADDRESS}?moved=1")),
            Reply::Status(200, update_support::list(&[release("v99.0.0", "", "")])),
        ],
        &gate,
    );
    let mut lab = open("update-cancel-ends", network(&releases), english);
    ask_for_updates(&mut lab.harness);
    library_support::wait_for(&mut lab.harness, "the request waits at the gate", |_| {
        gate.waiting() == 1
    });
    let cancel = lab
        .harness
        .query_all_by_label("Cancel")
        .last()
        .expect("a button to cancel");
    cancel.click();
    calm(&mut lab.harness);
    assert!(!update_support::window_open(&lab.harness));
    let said = shows(
        &lab.harness,
        "A request already under way ends by itself and its answer is not shown.",
    );
    // The wait of the transport ends; the check that was cancelled ends there.
    gate.open();
    wait_until_idle(&mut lab.harness);
    assert_eq!(
        releases.requests(),
        vec![format!("{ADDRESS}?per_page=50")],
        "after the cancel, the redirect is not followed"
    );
    assert!(!shows(&lab.harness, "Version 99.0.0 is available"));
    assert!(
        said,
        "the cancel says that the wait ended, not every request: {:?}",
        all_labels(&lab.harness)
    );
}

#[test]
fn the_button_stays_in_reach_in_the_narrowest_window() {
    for (language, view, label) in [
        (Language::En, "View", "Check for updates"),
        (Language::De, "Ansicht", "Nach Updates suchen"),
    ] {
        let releases = Releases::answering(&[]);
        let size = egui::vec2(480.0, 600.0);
        let mut lab = update_support::open_window(
            &format!("update-narrow-{language:?}"),
            size,
            network(&releases),
            |settings| {
                settings.language = Some(language);
                settings.updates.check_at_start = true;
            },
        );
        calm(&mut lab.harness);
        let view = lab.harness.get_by_role_and_label(Role::Button, view);
        view.click();
        calm(&mut lab.harness);
        // Without scrolling the menu.
        let button = lab
            .harness
            .query_all_by_label(label)
            .next()
            .unwrap_or_else(|| panic!("no button: {:?}", all_labels(&lab.harness)));
        let rect = button.rect();
        assert!(
            rect.min.x >= 0.0 && rect.max.x <= size.x && rect.max.y <= size.y,
            "{label} lies outside the window: {rect:?}"
        );
        button.click();
        calm(&mut lab.harness);
        assert!(update_support::window_open(&lab.harness));
    }
}
