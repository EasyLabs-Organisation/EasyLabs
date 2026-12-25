//! The area Library, installing: by pointer and by keyboard; cancel and load again; a
//! wrong checksum; an offer that changes after the click, also through another window.

mod common;
mod library_support;

use common::scratch_folder;
use easylabs_egui_kit::testing::{assert_named, region_rect};
use egui::Key;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{
    Gate, Lab, TestEntry, catalog, click, load_catalog, press_on, settle, shows, standard_entries,
    wait_for, wait_for_text,
};
use std::sync::{Arc, atomic::Ordering};

fn lab_with_standard_catalog(test: &str) -> Lab {
    let lab = Lab::new(scratch_folder(test));
    let entries = standard_entries();
    lab.source.publish(&catalog(2, &entries));
    lab.source.put_all(&entries);
    lab
}

/// Detects the computer, so that the fit is known and no consent box is in the way.
fn detect(harness: &mut egui_kittest::Harness<'static, easylabs_gui::App>) {
    click(harness, "Detect this computer");
    wait_for_text(harness, "Detected: Windows");
}

#[test]
fn an_entry_is_installed_by_pointer_and_its_files_are_on_disk() {
    let lab = lab_with_standard_catalog("library-install-pointer");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    detect(&mut harness);
    click(&mut harness, "Tiny model · ");
    click(&mut harness, "Install (25 B)");
    wait_for_text(
        &mut harness,
        "Tiny model 1.0.0 is installed (25 B), every file checked.",
    );
    library_support::expect(&harness, "Tiny model · Installed (1.0.0)");
    let files = lab.installed("models.tiny").join("files");
    assert_eq!(
        std::fs::read(files.join("model.bin")).unwrap(),
        b"tiny model weights"
    );
    assert_eq!(
        std::fs::read(files.join("config.json")).unwrap(),
        b"{\"d\":1}"
    );
    assert_eq!(lab.source.file_calls.load(Ordering::SeqCst), 2);

    click(&mut harness, "Check the files");
    wait_for_text(&mut harness, "All 2 files (25 B) match their checksums.");
    assert_named(&harness);
}

#[test]
fn an_entry_is_installed_by_keyboard() {
    let lab = lab_with_standard_catalog("library-install-keyboard");
    let mut harness = lab.open();
    press_on(
        &mut harness,
        "Download the catalog from the source",
        Key::Enter,
    );
    wait_for_text(&mut harness, "The catalog is now revision 2");
    press_on(&mut harness, "Detect this computer", Key::Enter);
    wait_for_text(&mut harness, "Detected: Windows");
    press_on(&mut harness, "Tiny model · ", Key::Enter);
    press_on(&mut harness, "Install (25 B)", Key::Enter);
    wait_for_text(&mut harness, "Tiny model 1.0.0 is installed");
    assert!(
        lab.installed("models.tiny")
            .join("files")
            .join("model.bin")
            .exists()
    );
}

#[test]
fn without_detection_installing_asks_first_and_then_works() {
    let lab = lab_with_standard_catalog("library-install-unknown");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    click(&mut harness, "Tiny model · ");
    let button = harness.get_by_label("Install (25 B)");
    assert!(
        button.accesskit_node().is_disabled(),
        "unknown fit: not without consent"
    );
    click(&mut harness, "Install without knowing whether it fits");
    click(&mut harness, "Install (25 B)");
    wait_for_text(&mut harness, "Tiny model 1.0.0 is installed");
}

#[test]
fn a_cancelled_install_keeps_nothing_and_can_be_loaded_again() {
    let lab = lab_with_standard_catalog("library-cancel");
    let gate = Arc::new(Gate::default());
    *lab.source.hold_files.lock().unwrap() = Some(Arc::clone(&gate));
    let mut harness = lab.open();
    load_catalog(&mut harness);
    detect(&mut harness);
    click(&mut harness, "Short stories · ");
    click(&mut harness, "Install (293 KB)");
    wait_for(&mut harness, "the download waits at the gate", |harness| {
        harness.state().is_busy() && shows(harness, "Downloading and checking")
    });
    library_support::expect(&harness, "Installing Short stories");
    // The pane holds a cancel button of its own, besides the one of the status bar.
    harness
        .query_all_by_label("Downloading and checking")
        .next()
        .unwrap()
        .scroll_to_me();
    library_support::calm(&mut harness);
    let details = region_rect(&harness, "Details").expect("the detail pane is shown");
    pane_cancel(&harness, details).click();
    library_support::calm(&mut harness);
    gate.open();
    wait_for_text(&mut harness, "Installing Short stories was cancelled");
    settle(&mut harness);
    let details = library_support::technical_details(&mut harness);
    assert!(details.contains("EL-COMP-310"), "{details}");
    assert!(
        !lab.installed("data.stories").exists(),
        "nothing of it was kept"
    );
    let staging = common::home(&lab.scratch)
        .components_folder()
        .join("staging");
    assert_eq!(
        std::fs::read_dir(&staging).unwrap().count(),
        0,
        "no half download stays"
    );

    click(&mut harness, "Download again (starts from the beginning)");
    wait_for_text(&mut harness, "Short stories 1.0.0 is installed");
    assert_eq!(
        std::fs::read(
            lab.installed("data.stories")
                .join("files")
                .join("stories.txt")
        )
        .unwrap()
        .len(),
        300_000
    );
}

#[test]
fn a_wrong_checksum_installs_nothing_and_says_so_with_its_code() {
    let lab = lab_with_standard_catalog("library-checksum");
    lab.source
        .put("models.tiny", "1.0.0", "model.bin", b"TINY MODEL WEIGHTS");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    detect(&mut harness);
    click(&mut harness, "Tiny model · ");
    click(&mut harness, "Install (25 B)");
    wait_for_text(&mut harness, "Tiny model: the change failed");
    library_support::expect(&harness, "is not the one the catalog describes.");
    let details = library_support::technical_details(&mut harness);
    assert!(details.contains("EL-COMP-309"), "{details}");
    assert!(details.contains("has the SHA-256 checksum"), "{details}");
    assert!(
        !lab.installed("models.tiny").exists(),
        "nothing was installed"
    );
    library_support::expect(&harness, "Tiny model · Not installed");
    assert_named(&harness);
}

#[test]
fn an_offer_that_changes_after_the_click_installs_nothing() {
    let lab = lab_with_standard_catalog("library-offer-changed");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    detect(&mut harness);
    click(&mut harness, "Tiny model · ");
    library_support::expect(&harness, "Version: 1.0.0");

    // The source now lists another version; its catalog arrives only when the test lets
    // it, while the person has already clicked "Install" on the offer of version 1.0.0.
    let mut entries = standard_entries();
    entries[0] = TestEntry::new(
        "models.tiny",
        "Tiny model",
        "1.1.0",
        &[("model.bin", b"newer weights")],
    );
    lab.source.publish(&catalog(3, &entries));
    lab.source.put_all(&entries);
    let gate = Arc::new(Gate::default());
    *lab.source.hold_catalog.lock().unwrap() = Some(Arc::clone(&gate));
    click(&mut harness, "Download the catalog from the source");
    click(&mut harness, "Install (25 B)");
    gate.open();
    wait_for_text(
        &mut harness,
        "Tiny model was not installed: the offer changed",
    );
    settle(&mut harness);
    library_support::expect(
        &harness,
        "you agreed to version 1.0.0, the list now names 1.1.0",
    );
    let details = library_support::technical_details(&mut harness);
    assert!(details.contains("EL-COMP-315"), "{details}");
    assert!(
        !lab.installed("models.tiny").exists(),
        "nothing was installed"
    );
    library_support::expect(&harness, "Version: 1.1.0");
    assert_eq!(
        lab.source.file_calls.load(Ordering::SeqCst),
        0,
        "no file was downloaded"
    );
}

/// The cancel button inside the detail pane `details`, not the one of the status bar.
fn pane_cancel<'h>(
    harness: &'h egui_kittest::Harness<'static, easylabs_gui::App>,
    details: egui::Rect,
) -> egui_kittest::Node<'h> {
    harness
        .query_all_by_label("Cancel")
        .find(|node| details.contains_rect(node.rect()))
        .unwrap_or_else(|| {
            let found: Vec<_> = harness
                .query_all_by_label("Cancel")
                .map(|node| node.rect())
                .collect();
            panic!("no cancel button inside the detail pane {details:?}: {found:?}")
        })
}

#[test]
fn an_offer_another_manager_changed_is_asked_for_again() {
    let lab = lab_with_standard_catalog("library-offer-elsewhere");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    detect(&mut harness);
    click(&mut harness, "Tiny model · ");
    library_support::expect(&harness, "Version: 1.0.0");

    // Another window on the same EasyLabs folder stores a newer catalog that lists
    // another version, after this window showed the offer of version 1.0.0.
    let mut entries = standard_entries();
    entries[0] = TestEntry::new(
        "models.tiny",
        "Tiny model",
        "1.1.0",
        &[("model.bin", b"newer weights")],
    );
    lab.source.publish(&catalog(3, &entries));
    lab.source.put_all(&entries);
    let limits = easylabs_components::CatalogLimits {
        max_catalog_bytes: 1024 * 1024,
        max_entries: 64,
        max_files_per_entry: 16,
        max_file_bytes: 1024 * 1024,
        max_dependencies: 8,
        max_name_bytes: 64,
        max_path_bytes: 200,
        max_text_bytes: 1_000,
    };
    let shipped = easylabs_components::Catalog::from_json(
        catalog(2, &standard_entries()).as_bytes(),
        &limits,
    )
    .unwrap();
    let elsewhere = easylabs_components::Components::open(
        common::home(&lab.scratch).components_folder(),
        shipped,
        limits,
    )
    .unwrap();
    elsewhere.check_for_updates(lab.source.as_ref()).unwrap();
    drop(elsewhere);

    click(&mut harness, "Install (25 B)");
    wait_for_text(
        &mut harness,
        "Tiny model was not installed: the offer changed",
    );
    settle(&mut harness);
    library_support::expect(
        &harness,
        "you agreed to version 1.0.0, the list now names 1.1.0",
    );
    assert!(
        !lab.installed("models.tiny").exists(),
        "nothing was installed"
    );
    assert_eq!(lab.source.file_calls.load(Ordering::SeqCst), 0);

    // The new offer is shown and has to be agreed to by its own click.
    library_support::expect(&harness, "Version: 1.1.0");
    click(&mut harness, "Dismiss");
    click(&mut harness, "Install (13 B)");
    wait_for_text(
        &mut harness,
        "Tiny model 1.1.0 is installed (13 B), every file checked.",
    );
    assert_eq!(
        std::fs::read(lab.installed("models.tiny").join("files").join("model.bin")).unwrap(),
        b"newer weights"
    );
}
