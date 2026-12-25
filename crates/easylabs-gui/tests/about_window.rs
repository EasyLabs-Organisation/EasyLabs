//! The window "About EasyLabs": how it is opened, what it shows while the licence file
//! loads, without the file, with a damaged one and with a good one, the search, and the way
//! through it with the keyboard. Nothing in it opens an address.

mod about_support;
mod common;
mod library_support;

use about_support::{
    Package, Store, click_button, copied_by, focused, is_open, key, licence_file, open_about,
    open_list, packages, rows, start, start_at,
};
use common::{VERSION, WIDE};
use easylabs_gui::{App, LicenceError, LicenceFile};
use easylabs_i18n::Language;
use easylabs_workbench::AppSettings;
use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{
    all_labels, calm, expect, shows, technical_details, wait_for, wait_for_text,
};
use std::sync::Arc;

fn english(settings: &mut AppSettings) {
    settings.language = Some(Language::En);
}

fn german(settings: &mut AppSettings) {
    settings.language = Some(Language::De);
}

#[test]
fn the_palette_opens_the_window_with_name_version_and_licence() {
    let store = Store::missing();
    let mut lab = start("about-palette", WIDE, store, english);
    assert!(!is_open(&lab.harness));
    open_about(&mut lab.harness, "about easylabs");
    assert!(is_open(&lab.harness), "{:?}", all_labels(&lab.harness));
    expect(&lab.harness, &format!("Version {VERSION}"));
    expect(
        &lab.harness,
        "It brings no models with it, and of data only the small examples of its templates.",
    );
    // The list of releases is not set up here: no page of the project is named.
    assert!(!shows(&lab.harness, "Source and help"));
    unfold_licence(&mut lab.harness);
    expect(&lab.harness, "Permission is hereby granted, free of charge");
    expect(&lab.harness, "THE SOFTWARE IS PROVIDED \"AS IS\"");
    let licence = copied_by(&mut lab.harness, "Copy license text");
    assert_eq!(licence, include_str!("../../../LICENSE"));
    click_button(&mut lab.harness, "Close");
    assert!(!is_open(&lab.harness));
    assert!(lab.opener.opened.lock().unwrap().is_empty());
}

/// Unfolds the licence of EasyLabs on the first page.
#[track_caller]
fn unfold_licence(harness: &mut Harness<'static, App>) {
    harness
        .get_by_role_and_label(
            Role::DisclosureTriangle,
            "EasyLabs is under the MIT License.",
        )
        .click_accesskit();
    calm(harness);
}

#[test]
fn the_licence_of_easylabs_starts_folded() {
    let mut lab = start("about-folded", WIDE, Store::missing(), english);
    open_about(&mut lab.harness, "about easylabs");
    let title = "EasyLabs is under the MIT License.";
    let fold = lab
        .harness
        .get_by_role_and_label(Role::DisclosureTriangle, title);
    assert_eq!(fold.accesskit_node().data().is_expanded(), Some(false));
    assert!(!shows(&lab.harness, "Copy license text"));
    assert!(!shows(&lab.harness, "Permission is hereby granted"));
}

#[test]
fn the_details_for_a_report_name_the_version_and_the_system_and_no_path() {
    let mut lab = start("about-report", WIDE, Store::missing(), english);
    open_about(&mut lab.harness, "about easylabs");
    let report = copied_by(&mut lab.harness, "Copy details for a bug report");
    let system = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    assert_eq!(report, format!("EasyLabs {VERSION} · {system}"));
    assert!(!report.contains(['/', '\\']), "{report}");
    expect(&lab.harness, "Copied to the clipboard.");
}

#[test]
fn the_page_of_the_project_is_an_address_to_copy_and_nothing_is_opened() {
    let releases = "https://api.releases.example/repos/easylabs-team/easylabs/releases";
    let mut lab = start_at("about-page", WIDE, Store::missing(), releases, english);
    open_about(&mut lab.harness, "about easylabs");
    let page = "https://releases.example/easylabs-team/easylabs";
    expect(&lab.harness, "Source and help");
    expect(&lab.harness, page);
    assert_eq!(copied_by(&mut lab.harness, "Copy address"), page);
    assert!(lab.opener.opened.lock().unwrap().is_empty());
}

/// How many entries the list has is said where the list is, not on the first page.
#[test]
fn the_first_page_says_nothing_of_the_list() {
    let store = Store::file(&licence_file(&packages()));
    let mut lab = start("about-first-page", WIDE, store.clone(), english);
    open_about(&mut lab.harness, "about easylabs");
    wait_for(&mut lab.harness, "the file is read", |harness| {
        store.reads() == 1 && !harness.state().is_busy()
    });
    assert!(!shows(&lab.harness, "4 entries"));
    click_button(&mut lab.harness, "Third-party licenses");
    expect(&lab.harness, "4 entries");
}

#[test]
fn the_view_menu_opens_the_window_in_german() {
    let store = Store::missing();
    let mut lab = start("about-view", WIDE, store, german);
    click_button(&mut lab.harness, "Ansicht");
    // The last button of the popup, which scrolls where the window is too low for it.
    click_button(&mut lab.harness, "Über EasyLabs");
    expect(
        &lab.harness,
        "Modelle liefert es nicht mit, an Daten nur die kleinen Beispiele seiner Vorlagen.",
    );
    expect(&lab.harness, "EasyLabs steht unter der MIT-Lizenz.");
    expect(&lab.harness, "Fremde Lizenzen");
}

#[test]
fn the_file_is_read_once_and_only_when_the_window_is_opened() {
    let store = Store::file(&licence_file(&packages()));
    let mut lab = start("about-once", WIDE, store.clone(), english);
    assert_eq!(store.reads(), 0, "a start reads nothing");
    open_list(&mut lab.harness);
    assert_eq!(store.reads(), 1);
    click_button(&mut lab.harness, "Close");
    open_list(&mut lab.harness);
    assert_eq!(store.reads(), 1, "the file is kept");
    expect(&lab.harness, "4 entries");
}

#[test]
fn while_the_file_is_read_the_window_says_so_and_stays_usable() {
    let store = Store::held(&licence_file(&packages()));
    let mut lab = start("about-loading", WIDE, store.clone(), english);
    open_about(&mut lab.harness, "about easylabs");
    wait_for(&mut lab.harness, "the read waits", |_| store.reads() == 1);
    // The first page needs no file.
    expect(&lab.harness, &format!("Version {VERSION}"));
    click_button(&mut lab.harness, "Third-party licenses");
    expect(&lab.harness, "Reading the license file");
    assert!(rows(&lab.harness).is_empty());
    store.release();
    wait_for_text(&mut lab.harness, "4 entries");
    assert!(!shows(&lab.harness, "Reading the license file"));
}

#[test]
fn with_the_file_the_list_names_fonts_and_packages_and_an_entry_shows_its_text() {
    let store = Store::file(&licence_file(&packages()));
    let mut lab = start("about-file", WIDE, store, english);
    open_list(&mut lab.harness);
    expect(&lab.harness, "4 entries");
    assert_eq!(
        rows(&lab.harness),
        vec![
            "Font Inter v4.1, License: OFL-1.1",
            "amber-parser 1.4.0, License: MIT OR Apache-2.0",
            "basalt 0.9.2, License: MIT",
            "colored 3.1.1, License: MPL-2.0",
        ]
    );
    assert!(!shows(&lab.harness, "not beside the program"));
    click_button(
        &mut lab.harness,
        "amber-parser 1.4.0, License: MIT OR Apache-2.0",
    );
    expect(&lab.harness, "License: MIT OR Apache-2.0");
    expect(&lab.harness, "Authors: The amber-parser authors");
    expect(&lab.harness, "From the file LICENSE");
    expect(&lab.harness, "The amber text.");
    assert!(!shows(&lab.harness, "The basalt text."));
    expect(&lab.harness, "EasyLabs does not open these addresses.");
    assert_eq!(
        copied_by(&mut lab.harness, "Copy source address"),
        "https://crates.io/crates/amber-parser/1.4.0"
    );
    assert_eq!(
        copied_by(&mut lab.harness, "Copy repository address"),
        "https://example.org/amber-parser"
    );
    let text = copied_by(&mut lab.harness, "Copy license text");
    assert!(text.contains("From the file LICENSE"), "{text}");
    assert!(text.contains("The amber text."), "{text}");
    expect(&lab.harness, "Copied to the clipboard.");
    click_button(&mut lab.harness, "Back to the list");
    assert_eq!(rows(&lab.harness).len(), 4);
    assert!(
        lab.opener.opened.lock().unwrap().is_empty(),
        "nothing is opened"
    );
}

/// Whoever hears the window goes from part to part by its headings.
#[test]
fn every_page_has_headings_for_a_screen_reader() {
    let store = Store::file(&licence_file(&packages()));
    let mut lab = start("about-headings", WIDE, store, english);
    open_about(&mut lab.harness, "about easylabs");
    lab.harness.get_by_role_and_label(Role::Heading, "EasyLabs");
    click_button(&mut lab.harness, "Third-party licenses");
    wait_for_text(&mut lab.harness, "4 entries");
    click_button(&mut lab.harness, "basalt 0.9.2, License: MIT");
    for title in ["basalt 0.9.2", "Source code", "Repository"] {
        lab.harness.get_by_role_and_label(Role::Heading, title);
    }
}

#[test]
fn without_the_file_the_window_says_so_and_shows_the_short_list_and_the_command() {
    let store = Store::missing();
    let mut lab = start("about-missing", WIDE, store.clone(), english);
    open_list(&mut lab.harness);
    lab.harness
        .get_by_role_and_label(Role::Heading, "The license file is not beside the program");
    expect(&lab.harness, "without the license texts");
    // Each system has a list of its own, and a path as its shells read it.
    let command = if cfg!(target_os = "linux") {
        "bundle --for linux --out target/licence-bundle/THIRD-PARTY-LICENSES.txt"
    } else if cfg!(target_os = "macos") {
        "bundle --for macos --out target/licence-bundle/THIRD-PARTY-LICENSES.txt"
    } else {
        r"bundle --out target\licence-bundle\THIRD-PARTY-LICENSES.txt"
    };
    assert_eq!(
        copied_by(&mut lab.harness, "Copy command"),
        format!("cargo run --locked --offline -p easylabs-publish-check -- {command}")
    );
    let first = rows(&lab.harness);
    assert!(
        first.iter().any(|row| row.starts_with("Font Inter v4.1")),
        "{first:?}"
    );
    // An entry of the short list has no text and says where it is.
    click_button(&mut lab.harness, &first[0]);
    expect(&lab.harness, "THIRD-PARTY-LICENSES.txt");
    assert!(!shows(&lab.harness, "Copy license text"));
    click_button(&mut lab.harness, "Back to the list");

    // The file appears, and the person asks to read it again.
    store.set(Ok(Some(licence_file(&packages()).into_bytes())));
    click_button(&mut lab.harness, "Read the file again");
    wait_for_text(&mut lab.harness, "4 entries");
    assert_eq!(store.reads(), 2);
    assert!(!shows(&lab.harness, "not beside the program"));
}

/// The list shows the short list and the refusal with `code`, and nothing of the file.
#[track_caller]
fn refused(test: &str, store: Arc<dyn easylabs_gui::LicenceStore>, code: &str) {
    let mut lab = start(test, WIDE, store, english);
    open_list(&mut lab.harness);
    expect(&lab.harness, "The license file is not shown");
    expect(
        &lab.harness,
        "this is the short list built into the program",
    );
    let details = technical_details(&mut lab.harness);
    assert!(details.contains(code), "{code}: {details}");
    // Nothing of the refused file is in the list: the search does not find its first package.
    // (The search field has the focus again only once it is asked for.)
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Search by name, version or license")
        .focus();
    calm(&mut lab.harness);
    lab.harness
        .event(egui::Event::Text("amber-parser".to_owned()));
    calm(&mut lab.harness);
    expect(&lab.harness, "Nothing matches “amber-parser”.");
}

#[test]
fn a_file_cut_off_is_refused_as_a_whole() {
    let whole = licence_file(&packages());
    let half = &whole[..whole.len() - 120];
    assert!(half.contains("4.1 amber-parser"), "the list is all there");
    refused("about-cut", Store::file(half), "EL-GUI-403");
}

#[test]
fn a_foreign_file_is_refused() {
    refused(
        "about-foreign",
        Store::file("Some other list\n\namber-parser 1.4.0\n"),
        "EL-GUI-403",
    );
}

#[test]
fn a_file_that_is_too_large_or_unreadable_is_refused_with_its_own_code() {
    refused(
        "about-large",
        Store::answering(Err(LicenceError::TooLarge { limit: 16 })),
        "EL-GUI-402",
    );
    let folder = common::scratch_folder("about-unreadable-file");
    let path = folder.join("THIRD-PARTY-LICENSES.txt");
    std::fs::create_dir(&path).unwrap();
    refused(
        "about-unreadable",
        Arc::new(LicenceFile::at(path)),
        "EL-GUI-401",
    );
}

#[test]
fn a_file_on_disk_is_read() {
    let folder = common::scratch_folder("about-disk-file");
    let path = folder.join("THIRD-PARTY-LICENSES.txt");
    std::fs::write(&path, licence_file(&packages())).unwrap();
    let mut lab = start("about-disk", WIDE, Arc::new(LicenceFile::at(path)), english);
    open_list(&mut lab.harness);
    expect(&lab.harness, "4 entries");
}

#[test]
fn the_search_finds_by_name_version_and_licence() {
    let store = Store::file(&licence_file(&packages()));
    let mut lab = start("about-search", WIDE, store, english);
    open_list(&mut lab.harness);
    // The search field has the focus when the list opens.
    assert_eq!(focused(&lab.harness), "Search by name, version or license");
    let type_text = |harness: &mut egui_kittest::Harness<'static, easylabs_gui::App>,
                     text: &str| {
        harness.key_press_modifiers(common::CTRL, Key::A);
        harness.event(egui::Event::Text(text.to_owned()));
        calm(harness);
    };
    type_text(&mut lab.harness, "BASA");
    assert_eq!(rows(&lab.harness), vec!["basalt 0.9.2, License: MIT"]);
    expect(&lab.harness, "1 of 4 entries");
    type_text(&mut lab.harness, "apache parser");
    assert_eq!(
        rows(&lab.harness),
        vec!["amber-parser 1.4.0, License: MIT OR Apache-2.0"]
    );
    type_text(&mut lab.harness, "3.1");
    assert_eq!(rows(&lab.harness), vec!["colored 3.1.1, License: MPL-2.0"]);
    type_text(&mut lab.harness, "nothing like this");
    assert!(rows(&lab.harness).is_empty());
    expect(&lab.harness, "Nothing matches “nothing like this”.");
    expect(&lab.harness, "0 of 4 entries");
    // Escape empties the search first, and only then closes the window.
    key(&mut lab.harness, Key::Escape);
    assert!(is_open(&lab.harness));
    assert_eq!(rows(&lab.harness).len(), 4);
    key(&mut lab.harness, Key::Escape);
    assert!(!is_open(&lab.harness));
}

#[test]
fn the_keyboard_alone_leads_through_the_window() {
    let store = Store::file(&licence_file(&packages()));
    let mut lab = start("about-keys", WIDE, store, english);
    open_about(&mut lab.harness, "about easylabs");
    assert_eq!(focused(&lab.harness), "EasyLabs");
    key(&mut lab.harness, Key::Tab);
    assert_eq!(focused(&lab.harness), "Third-party licenses");
    key(&mut lab.harness, Key::Enter);
    wait_for(&mut lab.harness, "read", |harness| {
        !harness.state().is_busy()
    });
    assert_eq!(focused(&lab.harness), "Search by name, version or license");

    key(&mut lab.harness, Key::ArrowDown);
    assert_eq!(focused(&lab.harness), "Font Inter v4.1, License: OFL-1.1");
    key(&mut lab.harness, Key::ArrowDown);
    assert_eq!(
        focused(&lab.harness),
        "amber-parser 1.4.0, License: MIT OR Apache-2.0"
    );
    key(&mut lab.harness, Key::End);
    assert_eq!(focused(&lab.harness), "colored 3.1.1, License: MPL-2.0");
    key(&mut lab.harness, Key::Home);
    assert_eq!(focused(&lab.harness), "Font Inter v4.1, License: OFL-1.1");
    key(&mut lab.harness, Key::ArrowUp);
    assert_eq!(focused(&lab.harness), "Search by name, version or license");

    // Enter in the search field opens the first entry found.
    lab.harness.event(egui::Event::Text("basalt".to_owned()));
    calm(&mut lab.harness);
    key(&mut lab.harness, Key::Enter);
    assert_eq!(focused(&lab.harness), "Back to the list");
    expect(&lab.harness, "The basalt text.");
    key(&mut lab.harness, Key::Escape);
    assert!(is_open(&lab.harness));
    assert_eq!(focused(&lab.harness), "basalt 0.9.2, License: MIT");
    key(&mut lab.harness, Key::Enter);
    assert_eq!(focused(&lab.harness), "Back to the list");
    key(&mut lab.harness, Key::Enter);
    assert_eq!(focused(&lab.harness), "basalt 0.9.2, License: MIT");
    key(&mut lab.harness, Key::Escape);
    assert!(is_open(&lab.harness), "Escape emptied the search");
    key(&mut lab.harness, Key::Escape);
    assert!(!is_open(&lab.harness));
}

/// Five hundred packages: only the entries in view are drawn, and the keyboard reaches the
/// last one.
#[test]
fn a_long_list_is_drawn_only_where_it_is_in_view() {
    let many: Vec<Package> = (0..500)
        .map(|number| {
            Package::new(
                &format!("crate-{number:03}"),
                "1.0.0",
                "MIT",
                &format!("Text {number}.\n"),
            )
        })
        .collect();
    let store = Store::file(&licence_file(&many));
    let mut lab = start("about-many", WIDE, store, english);
    open_list(&mut lab.harness);
    expect(&lab.harness, "501 entries");
    let drawn = rows(&lab.harness).len();
    assert!(drawn > 3 && drawn < 30, "{drawn} entries are drawn");

    key(&mut lab.harness, Key::ArrowDown);
    key(&mut lab.harness, Key::End);
    assert_eq!(focused(&lab.harness), "crate-499 1.0.0, License: MIT");
    let rows_now = rows(&lab.harness);
    assert!(rows_now.len() < 30, "{} entries are drawn", rows_now.len());
    assert!(!rows_now.iter().any(|row| row.starts_with("crate-000")));
    key(&mut lab.harness, Key::PageUp);
    assert_eq!(focused(&lab.harness), "crate-491 1.0.0, License: MIT");
    // Tab goes on to the next entry, also past the edge of what was drawn.
    key(&mut lab.harness, Key::Home);
    for _ in 0..40 {
        key(&mut lab.harness, Key::Tab);
    }
    assert_eq!(focused(&lab.harness), "crate-039 1.0.0, License: MIT");
}

#[test]
fn a_long_licence_text_is_drawn_only_where_it_is_in_view_and_scrolls_with_keys() {
    let long: String = (0..3000)
        .map(|number| format!("Clause {number:04} of the long licence.\n"))
        .collect();
    let store = Store::file(&licence_file(&[Package::new(
        "wordy", "1.0.0", "MIT", &long,
    )]));
    let mut lab = start("about-long", WIDE, store, english);
    open_list(&mut lab.harness);
    click_button(&mut lab.harness, "wordy 1.0.0, License: MIT");
    let clauses = |harness: &egui_kittest::Harness<'static, easylabs_gui::App>| -> Vec<String> {
        harness
            .query_all_by_label_contains("of the long licence.")
            // A line is a plain text, whose words are its value.
            .filter_map(|node| node.accesskit_node().value())
            .collect()
    };
    let top = clauses(&lab.harness);
    assert!(top.len() < 60, "{} lines are drawn", top.len());
    assert!(
        top.iter().any(|line| line.contains("Clause 0000")),
        "{top:?}"
    );

    key(&mut lab.harness, Key::End);
    let bottom = clauses(&lab.harness);
    assert!(bottom.len() < 60, "{} lines are drawn", bottom.len());
    assert!(
        bottom.iter().any(|line| line.contains("Clause 2999")),
        "{bottom:?}"
    );
    key(&mut lab.harness, Key::Home);
    expect(&lab.harness, "Back to the list");

    // The text takes the focus, and the arrow keys then scroll it.
    lab.harness.get_by_label("License text of wordy").focus();
    calm(&mut lab.harness);
    let before = lab
        .harness
        .get_by_label_contains("Clause 0005 of")
        .rect()
        .top();
    key(&mut lab.harness, Key::ArrowDown);
    let after = lab
        .harness
        .get_by_label_contains("Clause 0005 of")
        .rect()
        .top();
    assert!(after < before, "the text moved up: {before} -> {after}");
    assert_eq!(focused(&lab.harness), "License text of wordy");
    key(&mut lab.harness, Key::PageDown);
    key(&mut lab.harness, Key::PageDown);
    assert!(!shows(&lab.harness, "Clause 0005 of"));
}

#[test]
fn a_window_opened_over_it_takes_escape_first() {
    let store = Store::missing();
    let mut lab = start("about-settings", WIDE, store, english);
    open_about(&mut lab.harness, "about easylabs");
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Comma);
    calm(&mut lab.harness);
    expect(&lab.harness, "Show all settings");
    key(&mut lab.harness, Key::Escape);
    assert!(!shows(&lab.harness, "Show all settings"));
    assert!(is_open(&lab.harness), "the window behind stays");
}

#[test]
fn the_window_fits_the_smallest_window_of_the_program() {
    let store = Store::file(&licence_file(&packages()));
    let size = vec2(480.0, 360.0);
    let mut lab = start("about-small", size, store, |settings| {
        english(settings);
        settings.appearance.text_size_percent = 200;
    });
    open_list(&mut lab.harness);
    let screen = lab.harness.ctx.content_rect();
    let close = lab.harness.get_by_label("Close").rect();
    assert!(screen.contains_rect(close), "{close:?} in {screen:?}");
    key(&mut lab.harness, Key::ArrowDown);
    key(&mut lab.harness, Key::End);
    assert_eq!(focused(&lab.harness), "colored 3.1.1, License: MPL-2.0");
    let row = lab
        .harness
        .get_by_label("colored 3.1.1, License: MPL-2.0")
        .rect();
    assert!(
        screen.intersects(row),
        "the focused entry is in view: {row:?}"
    );
}
