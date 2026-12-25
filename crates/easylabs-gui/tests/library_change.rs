//! The area Library, changes of an installed entry: removing shows first what goes and
//! what stays, asks, and keeps a file EasyLabs did not write; updating shows its preview
//! and replaces the old version.

mod common;
mod library_support;

use common::scratch_folder;
use easylabs_egui_kit::testing::assert_named;
use egui::Key;
use library_support::{
    Lab, TestEntry, calm, catalog, click, expect_safe_answer, load_catalog, press_on, settle,
    shows, standard_entries, wait_for_text,
};

fn installed_tiny(test: &str) -> (Lab, egui_kittest::Harness<'static, easylabs_gui::App>) {
    let lab = Lab::new(scratch_folder(test));
    let entries = standard_entries();
    lab.source.publish(&catalog(2, &entries));
    lab.source.put_all(&entries);
    let mut harness = lab.open();
    load_catalog(&mut harness);
    click(&mut harness, "Detect this computer");
    wait_for_text(&mut harness, "Detected: Windows");
    click(&mut harness, "Tiny model · ");
    click(&mut harness, "Install (25 B)");
    wait_for_text(&mut harness, "Tiny model 1.0.0 is installed");
    (lab, harness)
}

#[test]
fn removing_shows_what_stays_asks_and_keeps_a_file_easylabs_did_not_write() {
    let (lab, mut harness) = installed_tiny("library-remove");
    let notes = lab.installed("models.tiny").join("files").join("notes.txt");
    std::fs::write(&notes, "my own notes").unwrap();

    click(&mut harness, "Remove…");
    wait_for_text(&mut harness, "Removing Tiny model");
    settle(&mut harness);
    library_support::expect(
        &harness,
        "Deleted (written by EasyLabs, unchanged): files/config.json; files/model.bin",
    );
    library_support::expect(&harness, "Kept: files/notes.txt");
    library_support::expect(
        &harness,
        "Remove Tiny model? Only the files under “Deleted” go.",
    );
    assert!(
        lab.installed("models.tiny")
            .join("files")
            .join("model.bin")
            .exists(),
        "nothing yet"
    );

    click(&mut harness, "Yes, remove");
    wait_for_text(&mut harness, "Tiny model is removed: 2 files were deleted.");
    library_support::expect(&harness, "Kept: files/notes.txt");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "my own notes");
    assert!(
        !lab.installed("models.tiny")
            .join("files")
            .join("model.bin")
            .exists()
    );
    library_support::expect(
        &harness,
        "Because files were kept, the folder of the entry stays",
    );
    library_support::expect(&harness, "Tiny model · Incomplete or damaged");
    assert_named(&harness);
}

#[test]
fn keeping_everything_removes_nothing() {
    let (lab, mut harness) = installed_tiny("library-remove-keep");
    press_on(&mut harness, "Remove…", Key::Enter);
    wait_for_text(&mut harness, "Yes, remove");
    settle(&mut harness);
    expect_safe_answer(&harness, "Keep everything as it is", "Yes, remove");
    harness.key_press(Key::Enter);
    calm(&mut harness);
    assert!(!shows(&harness, "Yes, remove"));
    assert!(
        lab.installed("models.tiny")
            .join("files")
            .join("model.bin")
            .exists()
    );
    library_support::expect(&harness, "Tiny model · Installed (1.0.0)");
}

#[test]
fn an_update_shows_its_preview_and_replaces_the_old_version() {
    let (lab, mut harness) = installed_tiny("library-update");
    let mut entries = standard_entries();
    entries[0] = TestEntry::new(
        "models.tiny",
        "Tiny model",
        "2.0.0",
        &[("model.bin", b"better weights")],
    );
    lab.source.publish(&catalog(3, &entries));
    lab.source.put_all(&entries);
    load_catalog(&mut harness);
    library_support::expect(&harness, "Tiny model · Update available (1.0.0 to 2.0.0)");
    click(&mut harness, "Tiny model · ");
    click(&mut harness, "Update to 2.0.0…");
    wait_for_text(&mut harness, "Updating Tiny model");
    settle(&mut harness);
    library_support::expect(&harness, "Downloaded and checked: files/model.bin");
    assert!(
        shows(&harness, "Decided by the list of installed files"),
        "the list of files of the old version is not known here, and the preview says so"
    );
    click(&mut harness, "Install version 2.0.0 now");
    wait_for_text(&mut harness, "Tiny model 2.0.0 is installed");
    library_support::expect(&harness, "It replaced version 1.0.0.");
    let files = lab.installed("models.tiny").join("files");
    assert_eq!(
        std::fs::read(files.join("model.bin")).unwrap(),
        b"better weights"
    );
    assert!(
        !files.join("config.json").exists(),
        "the old file of EasyLabs is gone"
    );
}
