//! Comparison pictures of "Models & data" in every state a person meets: the catalog as
//! cards, an offer that asks for consent, a load that runs, a loaded entry, too little
//! room, a load that failed, and an entry that is not available yet; in English and in
//! German.
//!
//! The pictures use the list that ships where they can. An entry that is not available needs
//! a list with models, and a load needs files whose checksums the test knows, so those
//! pictures use lists written for the test. Nothing is sent anywhere: the transport answers
//! from memory.

mod common;
mod library_support;
mod models_support;

use common::{WIDE, fake_core, harness_with, save_settings, scratch_folder, services};
use easylabs_components::LibraryCatalog;
use easylabs_gui::areas::LibraryArea;
use easylabs_gui::{App, Areas, LibraryNetwork, Services};
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, ThemeChoice};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use egui_kittest::{Harness, SnapshotResults};
use library_support::{FixedDetector, all_labels, calm, click, wait_for, wait_for_text};
use models_support::{
    Gate, ModelServer, Reply, Space, TestEntry, catalog, content, file_url, plenty, shipped,
    with_models,
};
use std::{sync::Arc, time::Duration};

/// A window with the library of `list`, the network `server`, a disk with `free` bytes
/// and the settings `change`, the area in front and read.
fn open(
    test: &str,
    list: LibraryCatalog,
    server: &Arc<ModelServer>,
    free: Arc<Space>,
    change: impl FnOnce(&mut AppSettings),
) -> Harness<'static, App> {
    open_in(&scratch_folder(test), list, server, free, change)
}

/// [`open`] in the folder `scratch`.
fn open_in(
    scratch: &std::path::Path,
    list: LibraryCatalog,
    server: &Arc<ModelServer>,
    free: Arc<Space>,
    change: impl FnOnce(&mut AppSettings),
) -> Harness<'static, App> {
    let scratch = scratch.to_path_buf();
    save_settings(&scratch, change);
    let transport: Arc<ModelServer> = Arc::clone(server);
    let services: Services =
        services(fake_core(Duration::ZERO), &scratch).with_library_network(LibraryNetwork {
            transport,
            space: free,
        });
    let area = LibraryArea::new(FixedDetector::new()).with_library_catalog(list);
    let areas = Areas::standard().with(Box::new(area));
    let mut harness = harness_with(services, areas, WIDE);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
    calm(&mut harness);
    wait_for(&mut harness, "the library is read", |harness| {
        harness
            .query_all_by_label_contains("Nothing is downloaded before you agree")
            .next()
            .is_some()
            || harness
                .query_all_by_label_contains("Es wird nichts heruntergeladen, bevor du zustimmst")
                .next()
                .is_some()
    });
    harness
}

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

/// A test dataset of `length` bytes in one file, with the address it is loaded from.
fn stories(length: usize) -> (TestEntry, Vec<u8>, String) {
    let bytes = content(length, 5);
    let entry = TestEntry::dataset("data.stories", "Short stories", &[("train.txt", &bytes)]);
    let url = file_url(&entry.repository, "train.txt");
    (entry, bytes, url)
}

#[test]
fn pictures_of_the_catalog_the_offer_and_an_entry_not_available_yet() {
    let mut results = SnapshotResults::new();
    let server = ModelServer::new();

    let mut harness = open("pic-catalog-de", shipped(), &server, plenty(), german);
    picture(&mut harness, &mut results, "library_catalog_de");

    let mut harness = open("pic-offer-en", shipped(), &server, plenty(), english);
    click(&mut harness, "Download…: TinyStories (small)");
    picture(&mut harness, &mut results, "library_offer_en");

    let mut harness = open("pic-offer-de", shipped(), &server, plenty(), dark_german);
    click(&mut harness, "Nur zum Ansehen · 2");
    click(&mut harness, "Herunterladen …: databricks-dolly-15k");
    picture(&mut harness, &mut results, "library_offer_de_dark");

    let mut harness = open("pic-held-en", with_models(), &server, plenty(), english);
    click(&mut harness, "Why not yet?: Qwen2.5-0.5B-Instruct");
    picture(&mut harness, &mut results, "library_held_en");

    let mut harness = open("pic-held-de", with_models(), &server, plenty(), dark_german);
    click(&mut harness, "Warum noch nicht?: SmolLM2-135M");
    picture(&mut harness, &mut results, "library_held_de_dark");

    assert!(server.requests().is_empty(), "no picture sends anything");
}

#[test]
fn pictures_of_a_load_that_runs_and_of_a_loaded_entry() {
    let mut results = SnapshotResults::new();
    let (entry, bytes, url) = stories(3_000_000);
    let gate = Gate::new();
    let server = ModelServer::new();
    server.on(
        &url,
        vec![Reply::Held(bytes.clone(), 1_200_000, Arc::clone(&gate))],
    );
    let list = catalog(1, &[entry]);
    let mut harness = open("pic-loading-de", list.clone(), &server, plenty(), german);
    click(&mut harness, "Herunterladen …: Short stories");
    click(&mut harness, "Zustimmen und herunterladen (");
    wait_for(&mut harness, "the load reaches the gate", |_| {
        gate.reached()
    });
    wait_for_text(&mut harness, "Wird heruntergeladen");
    // The progress is reported between frames; it stands once the window is calm.
    calm(&mut harness);
    picture(&mut harness, &mut results, "library_loading_de");
    gate.open();
    wait_for_text(&mut harness, "Heruntergeladen und geprüft:");
    picture(&mut harness, &mut results, "library_loaded_de");

    let server = ModelServer::new();
    server.on(&url, vec![Reply::File(bytes)]);
    let mut harness = open("pic-loaded-en", list, &server, plenty(), dark_english);
    click(&mut harness, "Download…: Short stories");
    click(&mut harness, "Agree and download (");
    wait_for_text(&mut harness, "Downloaded and checked:");
    picture(&mut harness, &mut results, "library_loaded_en_dark");
}

#[test]
fn pictures_of_too_little_room_and_of_a_load_that_failed() {
    let mut results = SnapshotResults::new();
    let (entry, bytes, url) = stories(3_000_000);
    let list = catalog(1, &[entry]);

    // Too little room: the offer warns, and the load stops before it sends anything.
    let server = ModelServer::new();
    let mut harness = open(
        "pic-no-room-de",
        list.clone(),
        &server,
        Arc::new(Space(1_000_000)),
        german,
    );
    click(&mut harness, "Herunterladen …: Short stories");
    click(&mut harness, "Zustimmen und herunterladen (");
    wait_for_text(&mut harness, "Der Download hat nicht geklappt");
    picture(&mut harness, &mut results, "library_no_room_de");
    assert!(server.requests().is_empty(), "nothing was sent");

    // The source sends other bytes than the list names: nothing is put into place.
    let mut wrong = bytes;
    wrong[0] ^= 0xff;
    let server = ModelServer::new();
    server.on(&url, vec![Reply::File(wrong)]);
    let mut harness = open("pic-failed-en", list, &server, plenty(), english);
    click(&mut harness, "Download…: Short stories");
    click(&mut harness, "Agree and download (");
    wait_for_text(&mut harness, "The download did not work");
    picture(&mut harness, &mut results, "library_failed_en");
}

#[test]
fn picture_of_an_entry_whose_check_found_a_changed_file() {
    let mut results = SnapshotResults::new();
    let (entry, bytes, url) = stories(300_000);
    let list = catalog(1, &[entry]);
    let gate = Gate::new();
    let repair = Reply::Held(bytes.clone(), 100_000, Arc::clone(&gate));
    let server = ModelServer::new();
    server.on(&url, vec![Reply::File(bytes), repair]);
    let scratch = common::scratch_folder("pic-damaged-de");
    let mut harness = open_in(&scratch, list.clone(), &server, plenty(), german);
    click(&mut harness, "Herunterladen …: Short stories");
    click(&mut harness, "Zustimmen und herunterladen (");
    wait_for_text(&mut harness, "Heruntergeladen und geprüft:");
    drop(harness);

    // Another program changes a byte; the next use checks the entry and finds it.
    let root = scratch.join("home").join("library");
    let file = root
        .join("installed")
        .join("data.stories")
        .join("files")
        .join("train.txt");
    let mut changed = std::fs::read(&file).unwrap();
    changed[0] ^= 0xff;
    std::fs::write(&file, changed).unwrap();
    let limits = easylabs_components::LibraryLimits {
        catalog: easylabs_components::CatalogLimits {
            max_catalog_bytes: 256 * 1024,
            max_entries: 64,
            max_files_per_entry: 16,
            max_file_bytes: 2 * 1024 * 1024 * 1024,
            max_dependencies: 8,
            max_name_bytes: 128,
            max_path_bytes: 512,
            max_text_bytes: 4096,
        },
        max_entry_bytes: 1 << 30,
        max_redirects: 5,
        max_answer_bytes: 1 << 20,
        space_reserve_bytes: 0,
    };
    let library = easylabs_components::Library::open(&root, list.clone(), limits).unwrap();
    assert_eq!(
        library.open_for_use("data.stories").unwrap_err().code(),
        "EL-COMP-603"
    );
    drop(library);

    let mut harness = open_in(&scratch, list, &server, plenty(), german);
    click(&mut harness, "Reparieren …: Short stories");
    wait_for_text(&mut harness, "anderen Inhalt gefunden");
    // What becomes of the changed file stands where the person agrees to it, and there alone.
    let labels = all_labels(&harness);
    let told = labels.iter().filter(|label| label.contains("changed-"));
    assert_eq!(told.count(), 1, "{labels:?}");
    picture(&mut harness, &mut results, "library_damaged_de");

    // While the repair runs there is nothing to agree to; the page says that one can stop.
    click(&mut harness, "Neu herunterladen und reparieren (");
    wait_for(&mut harness, "the repair reaches the gate", |_| {
        gate.reached()
    });
    wait_for_text(&mut harness, "und später geht es dort weiter");
    gate.open();
    wait_for_text(&mut harness, "Heruntergeladen und geprüft:");
}
