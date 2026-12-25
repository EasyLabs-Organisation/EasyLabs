//! What the area Library tells the person when the program could not do or see something:
//! an unread list of accelerators, and a web page that is not opened. No request is sent
//! and no other program is started.

mod common;
mod library_support;
mod models_support;

use common::{WIDE, fake_core, harness_with, save_settings, scratch_folder, services};
use easylabs_devices::{Inventory, ProbeKind, SystemPart, Undetermined};
use easylabs_gui::areas::LibraryArea;
use easylabs_gui::{App, Areas, ExternalOpener, GuiError, LibraryNetwork, Services};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use library_support::{
    FixedDetector, all_labels, calm, click, fixed_inventory, shows, technical_details,
    wait_for_text,
};
use models_support::{ModelServer, TestEntry, catalog, plenty};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Services with a network in memory and plenty of room.
fn offline(scratch: &Path) -> Services {
    let transport: Arc<ModelServer> = ModelServer::new();
    services(fake_core(Duration::ZERO), scratch).with_library_network(LibraryNetwork {
        transport,
        space: plenty(),
    })
}

/// A window with `area` in front, after the library was read.
fn open(scratch: &Path, services: Services, area: LibraryArea) -> Harness<'static, App> {
    save_settings(scratch, |_| {});
    let areas = Areas::standard().with(Box::new(area));
    let mut harness = harness_with(services, areas, WIDE);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
    calm(&mut harness);
    wait_for_text(&mut harness, "Nothing is downloaded before you agree");
    harness
}

/// Every text of the window with the computer section in front, after a detection that found
/// `inventory`.
fn computer_section(name: &str, inventory: Inventory) -> Vec<String> {
    let scratch = scratch_folder(name);
    let detector = Arc::new(FixedDetector {
        inventory,
        limits: Mutex::new(Vec::new()),
    });
    let mut harness = open(&scratch, offline(&scratch), LibraryArea::new(detector));
    click(&mut harness, "Computer");
    wait_for_text(&mut harness, "Your computer can train");
    all_labels(&harness)
}

/// A list the program could not read has to look different from a computer without any.
#[test]
fn an_unread_list_of_accelerators_is_not_shown_as_none() {
    let mut none = fixed_inventory();
    none.accelerators.clear();
    let mut unread = none.clone();
    unread.undetermined.push(Undetermined {
        probe: ProbeKind::System,
        part: SystemPart::Accelerators,
    });
    let without = computer_section("honesty-no-accelerator", none);
    let unknown = computer_section("honesty-unread-accelerators", unread);
    let told: Vec<&String> = unknown
        .iter()
        .filter(|text| !without.contains(text))
        .collect();
    assert!(
        told.iter()
            .any(|text| text.contains("something may be missing here: AI chips (NPU)")),
        "the window says the same for “none” and for “could not look”: {told:?}"
    );
}

/// Refuses like the opener that ships, whatever that one does later.
struct Refusing;

impl ExternalOpener for Refusing {
    fn open_in_editor(&self, _project: &Path, _path: &Path) -> Result<(), GuiError> {
        panic!("no file is opened here")
    }
}

/// The message after "Open the source page" must be about a web page, not about a file.
#[test]
fn a_web_page_that_is_not_opened_is_not_called_a_file_for_an_editor() {
    let scratch = scratch_folder("honesty-source-page");
    let entry = TestEntry::dataset("data.stories", "Short stories", &[("train.txt", b"text")]);
    let area = LibraryArea::new(FixedDetector::new()).with_library_catalog(catalog(1, &[entry]));
    let services = offline(&scratch).with_opener(Arc::new(Refusing));
    let mut harness = open(&scratch, services, area);
    click(&mut harness, "Download…: Short stories");
    click(&mut harness, "Details and license");
    click(&mut harness, "Open the source page");
    wait_for_text(&mut harness, "That could not be shown");
    assert!(
        !shows(&harness, "was not opened in an editor"),
        "{:?}",
        all_labels(&harness)
    );
    assert!(shows(&harness, "The web page https://"));
    assert!(shows(&harness, "Copy the address"));
    // The code stands in the technical details, folded away until they are opened.
    let details = technical_details(&mut harness);
    assert!(details.contains("EL-GUI-014"), "{details}");
}
