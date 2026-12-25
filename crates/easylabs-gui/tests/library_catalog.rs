//! The area Library, the catalog: opening it reaches no source; the catalog of the source
//! comes only after a click; every value of an offer is shown before anything is
//! downloaded; search and filters; text from a catalog cannot hide anything; the fit to
//! the computer, with "unknown" never shown as fitting, the free space of the disk and the
//! memory of the graphics card.

mod common;
mod library_support;

use common::{WIDE, fake_core, harness_with, save_settings, scratch_folder, services};
use easylabs_egui_kit::testing::assert_named;
use easylabs_gui::areas::{Detector, LibraryArea};
use easylabs_gui::{App, Areas, Services};
use easylabs_workbench::Area;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{
    Lab, TestEntry, catalog, click, load_catalog, press_on, settle, shows, standard_entries,
    wait_for_text,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn lab_with_standard_catalog(test: &str) -> Lab {
    let lab = Lab::new(scratch_folder(test));
    let entries = standard_entries();
    lab.source.publish(&catalog(2, &entries));
    lab.source.put_all(&entries);
    lab
}

#[test]
fn opening_the_area_reaches_no_source_and_shows_the_built_in_list() {
    let lab = lab_with_standard_catalog("library-offline");
    let mut harness = lab.open();
    assert_eq!(
        common::told_with_the_status_bar(&harness),
        "Offline: nothing is downloaded without your click."
    );
    library_support::expect(&harness, "List built into EasyLabs, revision 1");
    library_support::expect(&harness, "NVIDIA (CUDA) · Not published yet");
    click(&mut harness, "NVIDIA (CUDA) · ");
    library_support::expect(&harness, "What you agree to");
    click(&mut harness, "Computer");
    settle(&mut harness);
    click(&mut harness, "Components");
    assert_eq!(
        lab.source.calls(),
        0,
        "nothing asked the source before a click"
    );
    assert_named(&harness);
}

/// A window on the Start area that has not opened the library yet.
fn window_of(services: Services, lab: &Lab) -> Harness<'static, App> {
    save_settings(&lab.scratch, |_| {});
    let detector: Arc<dyn Detector> = lab.detector.clone();
    let areas = Areas::standard().with(Box::new(LibraryArea::new(detector)));
    harness_with(services, areas, WIDE)
}

/// Runs "Open components" from the command palette.
fn open_components(harness: &mut Harness<'static, App>) {
    harness.key_press_modifiers(Modifiers::CTRL, Key::K);
    library_support::calm(harness);
    harness
        .get_by_role(Role::TextInput)
        .type_text("open components");
    library_support::calm(harness);
    harness.key_press(Key::Enter);
    library_support::calm(harness);
    assert_eq!(harness.state().state().area, Area::Library);
    assert!(
        harness.state().state().dialogs.is_empty(),
        "no window opens"
    );
}

#[test]
fn the_command_for_components_shows_them_in_the_library() {
    let lab = lab_with_standard_catalog("library-command");
    let mut harness = window_of(lab.services(), &lab);
    open_components(&mut harness);
    wait_for_text(&mut harness, "List built into EasyLabs, revision 1");
    assert_eq!(
        lab.source.calls(),
        0,
        "nothing asked the source before a click"
    );
}

#[test]
fn without_a_source_of_components_the_command_only_shows_the_library() {
    let lab = Lab::new(scratch_folder("library-command-no-source"));
    let mut harness = window_of(services(fake_core(Duration::ZERO), &lab.scratch), &lab);
    open_components(&mut harness);
    settle(&mut harness);
    assert!(!shows(&harness, "List built into EasyLabs"));
}

#[test]
fn the_catalog_comes_only_after_a_click_and_every_value_of_an_offer_shows() {
    let lab = lab_with_standard_catalog("library-offer");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    assert_eq!(lab.source.catalog_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        lab.source.file_calls.load(Ordering::SeqCst),
        0,
        "no file before an install"
    );
    library_support::expect(&harness, "The catalog is now revision 2 (was 1).");
    library_support::expect(
        &harness,
        "List downloaded from the source earlier, revision 2",
    );

    click(&mut harness, "Tiny model · Not installed");
    let sha = easylabs_ir::fingerprint(b"tiny model weights");
    for expected in [
        "Version: 1.0.0",
        "Size: 25 B (25 bytes)",
        "License: Apache-2.0",
        "Source: https://models.example.org/models.tiny",
        "Server: models.example.org",
        "From catalog revision: 2",
        "2 files",
        sha.as_str(),
        "EasyLabs folder › components › installed › models.tiny",
        "files/model.bin",
        "receipt.json",
        "Your click agrees to exactly this offer",
        "Install (25 B)",
    ] {
        assert!(shows(&harness, expected), "the offer shows “{expected}”");
    }
    assert_eq!(lab.source.file_calls.load(Ordering::SeqCst), 0);
    assert_named(&harness);
}

#[test]
fn the_catalog_is_loaded_by_keyboard_too() {
    let lab = lab_with_standard_catalog("library-keyboard-load");
    let mut harness = lab.open();
    press_on(
        &mut harness,
        "Download the catalog from the source",
        Key::Enter,
    );
    wait_for_text(&mut harness, "The catalog is now revision 2");
    press_on(&mut harness, "Tiny model · Not installed", Key::Space);
    library_support::expect(&harness, "Version: 1.0.0");
}

#[test]
fn search_and_filters_narrow_the_list_and_an_empty_result_offers_the_way_back() {
    let lab = lab_with_standard_catalog("library-search");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    harness.get_by_label("Search components").click();
    library_support::calm(&mut harness);
    harness
        .get_by_label("Search components")
        .type_text("stories");
    library_support::calm(&mut harness);
    library_support::expect(&harness, "Short stories · ");
    assert!(!shows(&harness, "Tiny model · "));
    library_support::expect(&harness, "1 of 4");

    click(&mut harness, "Show Data");
    library_support::expect(&harness, "No entry fits the search");
    click(&mut harness, "Clear the search");
    library_support::expect(&harness, "Tiny model · ");
    library_support::expect(&harness, "Short stories · ");

    click(&mut harness, "Show Models");
    assert!(!shows(&harness, "Tiny model · "));
    library_support::expect(&harness, "Test CUDA · ");
    click(&mut harness, "Show Models");
    click(&mut harness, "Installed");
    library_support::expect(&harness, "No entry fits the search");
    click(&mut harness, "All");
    library_support::expect(&harness, "Tiny model · ");
}

#[test]
fn text_from_a_catalog_cannot_hide_anything_and_only_web_addresses_open() {
    let lab = Lab::new(scratch_folder("library-untrusted"));
    let mut evil = TestEntry::new(
        "models.evil",
        "Report\u{202E}txt.exe",
        "1.0.0",
        &[("a.bin", b"a")],
    );
    evil.source = "https://models.example.org@other.example/evil".to_owned();
    evil.license = "javascript://alert".to_owned();
    lab.source.publish(&catalog(2, &[evil.clone()]));
    lab.source.put_all(&[evil]);
    let mut harness = lab.open();
    load_catalog(&mut harness);
    library_support::expect(&harness, "Report[U+202E]txt.exe · ");
    assert!(
        !shows(&harness, "\u{202E}"),
        "it never reaches the screen as itself"
    );
    click(&mut harness, "Report[U+202E]txt.exe · ");
    library_support::expect(&harness, "This text holds characters you could not see");
    library_support::expect(
        &harness,
        "Source: https://models.example.org@other.example/evil",
    );
    library_support::expect(&harness, "Server: other.example");
    library_support::expect(&harness, "Careful: the address names something before “@”.");
    assert!(
        !shows(&harness, "Open the license"),
        "a javascript address is no link"
    );

    click(&mut harness, "Open the source in the browser");
    settle(&mut harness);
    let opened = lab.opener.opened.lock().unwrap().clone();
    assert_eq!(
        opened,
        [std::path::PathBuf::from(
            "https://models.example.org@other.example/evil"
        )],
        "the opener of the window gets exactly the address shown"
    );
}

#[test]
fn the_fit_is_unknown_until_the_computer_is_detected_and_then_fits_is_tight_or_not() {
    let lab = lab_with_standard_catalog("library-fit");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    click(&mut harness, "Tiny model · ");
    library_support::expect(&harness, "Tiny model · Not installed · 25 B · Unknown");
    library_support::expect(&harness, "This computer has not been detected yet.");
    assert!(
        !shows(&harness, "Fits"),
        "unknown is never shown as fitting"
    );
    assert!(
        harness
            .query_by_label("Install without knowing whether it fits")
            .is_some(),
        "installing without knowing asks first"
    );

    click(&mut harness, "Detect this computer");
    wait_for_text(&mut harness, "Detected: Windows, x86-64, graphics: Intel");
    library_support::expect(&harness, "Tiny model · Not installed · 25 B · Fits");
    library_support::expect(&harness, "Test CUDA · Not installed · 4 B · Does not fit");
    library_support::expect(&harness, "Large model · Not installed · 5 B · Tight");

    click(&mut harness, "Test CUDA · ");
    library_support::expect(&harness, "It needs a graphics card from NVIDIA.");
    assert!(
        harness
            .query_by_label("Install although it does not fit this computer")
            .is_some()
    );
    click(&mut harness, "Large model · ");
    library_support::expect(
        &harness,
        "It needs 14.6 GB of 16.0 GB main memory (91 %), more than the comfortable 80 %.",
    );
    library_support::expect(&harness, "Free on the disk: 100 GB.");
    assert_eq!(lab.detector.limits.lock().unwrap().len(), 1);
}

#[test]
fn too_little_room_on_the_disk_is_named_also_unknown_computer_and_not_overruled() {
    let lab = lab_with_standard_catalog("library-fit-disk");
    lab.disk.free_bytes.store(0, Ordering::SeqCst);
    let mut harness = lab.open();
    load_catalog(&mut harness);
    click(&mut harness, "Tiny model · ");
    // Without detecting the computer: the full disk is known all the same.
    library_support::expect(&harness, "Tiny model · Not installed · 25 B · Does not fit");
    library_support::expect(
        &harness,
        "It needs 1.0 MB of free space on the disk; 0 B are free.",
    );
    assert!(
        !shows(&harness, "Install without knowing whether it fits")
            && !shows(&harness, "Install although it does not fit this computer"),
        "too little room is not overruled"
    );
    let button = harness.get_by_label("Install (25 B)");
    assert!(button.accesskit_node().is_disabled(), "no room, no install");

    // Room again: the next read of the states says so.
    lab.disk
        .free_bytes
        .store(100 * 1024 * 1024 * 1024, Ordering::SeqCst);
    click(&mut harness, "Detect this computer");
    wait_for_text(&mut harness, "Detected: Windows, x86-64, graphics: Intel");
    library_support::expect(&harness, "Tiny model · Not installed · 25 B · Fits");
    library_support::expect(&harness, "Free on the disk: 100 GB.");
    assert_eq!(lab.source.file_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn graphics_memory_nobody_reported_is_named_and_never_counts_as_enough() {
    let lab = Lab::new(scratch_folder("library-fit-gpu-memory"));
    let mut entries = standard_entries();
    let mut large = TestEntry::new("models.vram", "Card model", "1.0.0", &[("w.bin", b"w")]);
    large.min_gpu_memory_mib = 8_192;
    entries.push(large);
    lab.source.publish(&catalog(2, &entries));
    lab.source.put_all(&entries);
    let mut harness = lab.open();
    load_catalog(&mut harness);
    click(&mut harness, "Detect this computer");
    wait_for_text(&mut harness, "Detected: Windows, x86-64, graphics: Intel");
    click(&mut harness, "Card model · ");
    library_support::expect(&harness, "Card model · Not installed · 1 B · Does not fit");
    library_support::expect(
        &harness,
        "It needs at least 8.0 GB of graphics memory; how much this computer has is unknown.",
    );
}
