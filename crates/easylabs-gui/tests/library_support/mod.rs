//! Helpers for the tests of the area Library: a source of components in a scratch folder
//! that counts every call and can hold a download, a fixed list of devices, an opener that
//! records, catalogs written by hand, and a harness with the area in front.
//!
//! Nothing here reaches the network, the real EasyLabs folder or a graphics card.

#![allow(dead_code)]

mod devices;
mod source;

// Each test file uses a part of these.
#[allow(unused_imports)]
pub use devices::{FixedDetector, fixed_inventory};
#[allow(unused_imports)]
pub use source::{Gate, TestEntry, TestSource, catalog, standard_entries};

use crate::common::{WIDE, fake_core, harness_with, save_settings, services};
use easylabs_components::FreeSpace;
use easylabs_gui::areas::{Detector, LibraryArea};
use easylabs_gui::{App, Areas, ExternalOpener, GuiError, LibraryNetwork, NoTransport, Services};
use easylabs_workbench::AppSettings;
use egui::{Key, Modifiers, Vec2, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// A disk whose free space the test sets; 100 GiB unless it changes it.
#[derive(Debug)]
pub struct TestDisk {
    pub free_bytes: AtomicU64,
}

impl FreeSpace for TestDisk {
    fn available_bytes(&self, _folder: &Path) -> std::io::Result<u64> {
        Ok(self.free_bytes.load(Ordering::SeqCst))
    }
}

/// An opener that records what it was given (a file, a web address or a folder) and opens
/// nothing.
#[derive(Debug, Default)]
pub struct RecordingOpener {
    pub opened: Mutex<Vec<PathBuf>>,
}

impl ExternalOpener for RecordingOpener {
    fn open_in_editor(&self, _project: &Path, path: &Path) -> Result<(), GuiError> {
        self.opened.lock().unwrap().push(path.to_owned());
        Ok(())
    }

    fn open_web_page(&self, address: &str) -> Result<(), GuiError> {
        self.opened.lock().unwrap().push(PathBuf::from(address));
        Ok(())
    }

    fn show_folder(&self, folder: &Path) -> Result<(), GuiError> {
        self.opened.lock().unwrap().push(folder.to_owned());
        Ok(())
    }
}

/// Everything a test of the area holds.
pub struct Lab {
    pub scratch: PathBuf,
    pub source: Arc<TestSource>,
    pub detector: Arc<FixedDetector>,
    pub opener: Arc<RecordingOpener>,
    pub disk: Arc<TestDisk>,
}

impl Lab {
    pub fn new(scratch: PathBuf) -> Self {
        let source = TestSource::new(scratch.join("source"));
        Self {
            scratch,
            source,
            detector: FixedDetector::new(),
            opener: Arc::new(RecordingOpener::default()),
            disk: Arc::new(TestDisk {
                free_bytes: AtomicU64::new(100 * 1024 * 1024 * 1024),
            }),
        }
    }

    pub fn services(&self) -> Services {
        services(fake_core(Duration::ZERO), &self.scratch)
            .with_components(self.source.clone())
            .with_opener(self.opener.clone())
            .with_library_network(LibraryNetwork {
                transport: Arc::new(NoTransport),
                space: self.disk.clone(),
            })
    }

    /// The folder of the installed entry `id` in the scratch EasyLabs folder.
    pub fn installed(&self, id: &str) -> PathBuf {
        crate::common::home(&self.scratch)
            .components_folder()
            .join("installed")
            .join(id)
    }

    /// A window of `size` with the settings `change`, the area Library in front, after it
    /// has read the components.
    pub fn open_with(
        &self,
        size: Vec2,
        change: impl FnOnce(&mut AppSettings),
    ) -> Harness<'static, App> {
        save_settings(&self.scratch, change);
        let detector: Arc<dyn Detector> = self.detector.clone();
        let areas = Areas::standard().with(Box::new(LibraryArea::new(detector)));
        let mut harness = harness_with(self.services(), areas, size);
        // The first read of the components may finish while the key is handled, which asks
        // for more frames than a single settling allows.
        harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
        calm(&mut harness);
        // The area opens on "Models & data"; these tests look at the components, which
        // are offered because the window has a source of components.
        click(&mut harness, "Components");
        wait_for(&mut harness, "the components are read", |harness| {
            harness
                .query_all_by_label_contains("List built into EasyLabs")
                .next()
                .is_some()
                || harness
                    .query_all_by_label_contains("List downloaded from the source")
                    .next()
                    .is_some()
        });
        harness
    }

    pub fn open(&self) -> Harness<'static, App> {
        self.open_with(WIDE, |_| {})
    }
}

/// How long a test waits for something before it gives up.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// Steps frames until `done` holds; fails after [`PATIENCE`].
#[track_caller]
pub fn wait_for(
    harness: &mut Harness<'static, App>,
    what: &str,
    done: impl Fn(&Harness<'static, App>) -> bool,
) {
    let started = Instant::now();
    loop {
        harness.step();
        if done(harness) {
            calm(harness);
            return;
        }
        assert!(started.elapsed() < PATIENCE, "gave up waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether some node's label holds `text`.
pub fn shows(harness: &Harness<'static, App>, text: &str) -> bool {
    harness.query_all_by_label_contains(text).next().is_some()
}

/// Waits until some node's label holds `text`.
#[track_caller]
pub fn wait_for_text(harness: &mut Harness<'static, App>, text: &str) {
    let wanted = text.to_owned();
    wait_for(harness, text, move |harness| shows(harness, &wanted));
}

/// Clicks the first node whose label holds `text`.
#[track_caller]
pub fn click(harness: &mut Harness<'static, App>, text: &str) {
    match harness.query_all_by_label_contains(text).next() {
        Some(node) => node.scroll_to_me(),
        None => panic!("nothing to click holds “{text}”: {:?}", all_labels(harness)),
    }
    calm(harness);
    match harness.query_all_by_label_contains(text).next() {
        Some(node) => node.click(),
        None => panic!("“{text}” went away while scrolling to it"),
    }
    calm(harness);
}

/// Moves the keyboard focus to the first node whose label holds `text` and presses
/// `key` there: the keyboard way to use a control.
#[track_caller]
pub fn press_on(harness: &mut Harness<'static, App>, text: &str, key: Key) {
    match harness.query_all_by_label_contains(text).next() {
        Some(node) => node.focus(),
        None => panic!("nothing to focus holds “{text}”: {:?}", all_labels(harness)),
    }
    calm(harness);
    let focused = harness
        .query_all_by_label_contains(text)
        .any(|node| node.accesskit_node().is_focused());
    assert!(focused, "“{text}” has the keyboard focus");
    harness.key_press(key);
    calm(harness);
}

/// Fails unless the button `safe` has the keyboard focus and stands before `other`: the
/// answer to a question that keeps everything is the one Enter gives.
#[track_caller]
pub fn expect_safe_answer(harness: &Harness<'static, App>, safe: &str, other: &str) {
    let safe = harness.get_by_role_and_label(Role::Button, safe);
    let other = harness.get_by_role_and_label(Role::Button, other);
    assert!(safe.accesskit_node().is_focused(), "it has the focus");
    let (safe, other) = (safe.rect(), other.rect());
    assert!(
        safe.left() < other.left() || safe.bottom() <= other.top(),
        "it comes first: {safe:?} and {other:?}"
    );
}

/// Runs frames until the window asks for no frame at once; a change of layout (a scroll
/// area that grows) or the wake of a background task can take more than the few frames
/// `run` allows.
pub fn calm(harness: &mut Harness<'static, App>) {
    for _ in 0..50 {
        if harness.run_ok().is_some() {
            return;
        }
    }
    panic!("the window never came to rest");
}

/// Fails with the labels of the window if no label holds `text`.
#[track_caller]
pub fn expect(harness: &Harness<'static, App>, text: &str) {
    assert!(
        shows(harness, text),
        "nothing shows “{text}”; the window shows: {:?}",
        all_labels(harness)
    );
}

/// Loads the catalog of the source by a click and waits until it is in use.
#[track_caller]
pub fn load_catalog(harness: &mut Harness<'static, App>) {
    click(harness, "Download the catalog from the source");
    wait_for(harness, "the catalog is loaded", |harness| {
        !harness.state().is_busy()
            && (shows(harness, "The catalog is now revision")
                || shows(harness, "The source offers the revision you have")
                || shows(harness, "The catalog could not be downloaded"))
    });
}

/// Waits until no background task runs.
#[track_caller]
pub fn settle(harness: &mut Harness<'static, App>) {
    wait_for(harness, "the background tasks end", |harness| {
        !harness.state().is_busy()
    });
}

/// Every text in the window, for checks over the whole tree: the names of the controls and
/// what the plain texts say.
pub fn all_labels(harness: &Harness<'static, App>) -> Vec<String> {
    harness
        .root()
        .children_recursive()
        .filter_map(|node| {
            let node = node.accesskit_node();
            // A plain text has its words as its value, and once more in a part for each line.
            if node.role() == Role::TextRun {
                return None;
            }
            node.label().or_else(|| node.value())
        })
        .collect()
}

/// Opens the technical details of the message card in view and returns their text: the
/// code and the technical message, as the read-only field holds them.
#[track_caller]
pub fn technical_details(harness: &mut Harness<'static, App>) -> String {
    click(harness, "Technical details");
    harness
        .query_all_by_label("Technical details")
        .filter_map(|node| node.value())
        .collect::<Vec<_>>()
        .join("\n")
}
