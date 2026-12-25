//! What the tests of the window "About EasyLabs" share: a licence file in the layout of
//! the generator, a store that answers from memory, and a window with it.

#![allow(dead_code)]

use crate::common::{fake_core, harness, save_settings, scratch_folder, services};
use crate::library_support::{RecordingOpener, all_labels, calm, wait_for};
use easylabs_gui::{App, LicenceError, LicenceStore, UpdateNetwork};
use easylabs_update::ReleaseSource;
use easylabs_workbench::AppSettings;
use egui::accesskit::Role;
use egui::{Key, Modifiers, OutputCommand, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicUsize, Ordering},
};

const DOUBLE: &str =
    "==========================================================================================";
const RULE: &str =
    "------------------------------------------------------------------------------------------";

/// A package of a made-up licence file.
#[derive(Debug, Clone)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub licence: String,
    pub text: String,
}

impl Package {
    pub fn new(name: &str, version: &str, licence: &str, text: &str) -> Self {
        Self {
            name: name.to_owned(),
            version: version.to_owned(),
            licence: licence.to_owned(),
            text: text.to_owned(),
        }
    }
}

/// Three packages with short texts.
pub fn packages() -> Vec<Package> {
    vec![
        Package::new(
            "amber-parser",
            "1.4.0",
            "MIT OR Apache-2.0",
            "Permission is hereby granted, free of charge, to any person.\nThe amber text.\n",
        ),
        Package::new("basalt", "0.9.2", "MIT", "The basalt text.\n"),
        Package::new(
            "colored",
            "3.1.1",
            "MPL-2.0",
            "Mozilla Public License Version 2.0\nThe colored text.\n",
        ),
    ]
}

/// A licence file with one font and `packages`, each with a text of its own.
pub fn licence_file(packages: &[Package]) -> String {
    let field = |label: &str, value: &str| format!("  {label:<13}{value}\n");
    let mut out = format!(
        "EasyLabs - third-party licences\n===============================\n\nContents\n\n  \
         1. EasyLabs\n  2. Fonts (1)\n  3. Code and data taken over into EasyLabs (0)\n  4. \
         Rust packages built into the programs ({})\n  5. Licence texts ({})\n\n",
        packages.len(),
        packages.len() + 1
    );
    let section = |out: &mut String, title: &str| {
        out.push_str(&format!("{DOUBLE}\n{title}\n{DOUBLE}\n\n"));
    };
    section(&mut out, "1. EasyLabs");
    out.push_str("MIT License\n\n");
    section(&mut out, "2. Fonts");
    out.push_str("2.1 Inter v4.1\n");
    out.push_str(&field("Folder:", "assets/fonts/inter"));
    out.push_str(&field("Files:", "InterVariable.ttf"));
    out.push_str(&field("Licence:", "OFL-1.1"));
    out.push_str(&field("Source:", "https://example.org/inter"));
    out.push_str(&field("Copyright:", "Copyright Inter"));
    out.push_str(&field("Texts:", "[T1] LICENSE.txt"));
    out.push('\n');
    section(&mut out, "3. Code and data taken over into EasyLabs");
    out.push_str("None.\n\n");
    section(&mut out, "4. Rust packages built into the programs");
    for (index, package) in packages.iter().enumerate() {
        let (name, version) = (&package.name, &package.version);
        out.push_str(&format!("4.{} {name} {version}\n", index + 1));
        out.push_str(&field("Licence:", &package.licence));
        out.push_str(&field(
            "Source code:",
            &format!("https://crates.io/crates/{name}/{version}"),
        ));
        out.push_str(&field(
            "Repository:",
            &format!("https://example.org/{name}"),
        ));
        out.push_str(&field("Authors:", &format!("The {name} authors")));
        out.push_str(&field("Texts:", &format!("[T{}] LICENSE", index + 2)));
        out.push('\n');
    }
    section(&mut out, "5. Licence texts");
    let text = |out: &mut String, number: usize, who: &str, body: &str| {
        out.push_str(&format!(
            "[T{number}] MIT\nUsed by:\n  - {who}: LICENSE\n{RULE}\n{body}{RULE}\n\n"
        ));
    };
    text(&mut out, 1, "Inter v4.1", "SIL OPEN FONT LICENSE\n");
    for (index, package) in packages.iter().enumerate() {
        text(&mut out, index + 2, &package.name, &package.text);
    }
    out
}

/// A store that answers from memory, counts how often it was asked, and can hold the
/// answer back.
#[derive(Debug)]
pub struct Store {
    answer: Mutex<Result<Option<Vec<u8>>, LicenceError>>,
    reads: AtomicUsize,
    open: Mutex<bool>,
    changed: Condvar,
}

impl Store {
    pub fn answering(answer: Result<Option<Vec<u8>>, LicenceError>) -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(answer),
            reads: AtomicUsize::new(0),
            open: Mutex::new(true),
            changed: Condvar::new(),
        })
    }

    pub fn file(content: &str) -> Arc<Self> {
        Self::answering(Ok(Some(content.as_bytes().to_vec())))
    }

    pub fn missing() -> Arc<Self> {
        Self::answering(Ok(None))
    }

    /// The same as [`Store::file`], holding the answer until [`Store::release`].
    pub fn held(content: &str) -> Arc<Self> {
        let store = Self::file(content);
        *store.open.lock().unwrap() = false;
        store
    }

    pub fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }

    pub fn set(&self, answer: Result<Option<Vec<u8>>, LicenceError>) {
        *self.answer.lock().unwrap() = answer;
    }

    pub fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl LicenceStore for Store {
    fn read(&self) -> Result<Option<Vec<u8>>, LicenceError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.changed.wait(open).unwrap();
        }
        self.answer.lock().unwrap().clone()
    }
}

/// Everything a test of the window holds.
pub struct Lab {
    pub opener: Arc<RecordingOpener>,
    pub harness: Harness<'static, App>,
}

/// Like [`start`], with the list of releases at `releases`, so that the project has a page.
pub fn start_at(
    test: &str,
    size: Vec2,
    store: Arc<dyn LicenceStore>,
    releases: &str,
    change: impl FnOnce(&mut AppSettings),
) -> Lab {
    let mut network = UpdateNetwork::offline();
    network.source = ReleaseSource::parse(releases);
    let scratch = scratch_folder(test);
    save_settings(&scratch, change);
    let opener = Arc::new(RecordingOpener::default());
    let services = services(fake_core(std::time::Duration::ZERO), &scratch)
        .with_opener(opener.clone())
        .with_licences(store)
        .with_update_network(network);
    let mut harness = harness(services, size);
    calm(&mut harness);
    Lab { opener, harness }
}

/// An address that is not set up, whatever address the source has.
const NOT_SET_UP: &str = "https://api.somewhere.invalid/repos/some/project/releases";

/// A window of `size` whose licence file comes from `store`, in a program that has no list of
/// releases.
pub fn start(
    test: &str,
    size: Vec2,
    store: Arc<dyn LicenceStore>,
    change: impl FnOnce(&mut AppSettings),
) -> Lab {
    start_at(test, size, store, NOT_SET_UP, change)
}

/// Opens "About EasyLabs" through the command palette, as with the keyboard.
pub fn open_about(harness: &mut Harness<'static, App>, query: &str) {
    harness.key_press_modifiers(Modifiers::CTRL, Key::K);
    calm(harness);
    harness.event(egui::Event::Text(query.to_owned()));
    calm(harness);
    harness.key_press(Key::Enter);
    calm(harness);
}

/// Opens the window and shows the list, once the file is read.
pub fn open_list(harness: &mut Harness<'static, App>) {
    open_about(harness, "about easylabs");
    click_button(harness, "Third-party licenses");
    wait_for(harness, "the file is read", |harness| {
        !harness.state().is_busy()
    });
}

/// Clicks the button labelled exactly `label` in the window "About EasyLabs", brought into
/// view first as a person would.
#[track_caller]
pub fn click_button(harness: &mut Harness<'static, App>, label: &str) {
    match about_nodes(harness, label).next() {
        Some(node) => node.scroll_to_me(),
        None => panic!("no button “{label}”: {:?}", all_labels(harness)),
    }
    calm(harness);
    about_nodes(harness, label)
        .next()
        .expect("the button is still there")
        .click();
    calm(harness);
}

/// The buttons labelled exactly `label`.
fn about_nodes<'a>(
    harness: &'a Harness<'static, App>,
    label: &'a str,
) -> impl Iterator<Item = egui_kittest::Node<'a>> {
    harness
        .query_all_by_label(label)
        .filter(|node| node.accesskit_node().role() == Role::Button)
}

/// Whether the window is open: its named group stands in the tree.
pub fn is_open(harness: &Harness<'static, App>) -> bool {
    harness
        .query_all_by_label("About EasyLabs")
        .any(|node| node.accesskit_node().role() == Role::Group)
}

/// The labels of the entries of the list that are drawn: each names its licence.
pub fn rows(harness: &Harness<'static, App>) -> Vec<String> {
    harness
        .query_all_by_label_contains(", License: ")
        .filter(|node| node.accesskit_node().role() == Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .collect()
}

/// The label of the node with the keyboard focus.
pub fn focused(harness: &Harness<'static, App>) -> String {
    harness
        .root()
        .children_recursive()
        .find(|node| node.accesskit_node().is_focused())
        .and_then(|node| node.accesskit_node().label())
        .unwrap_or_default()
}

/// Presses `key` and lets the window come to rest.
pub fn key(harness: &mut Harness<'static, App>, key: Key) {
    harness.key_press(key);
    calm(harness);
}

/// Clicks `label` and returns what went to the clipboard.
#[track_caller]
pub fn copied_by(harness: &mut Harness<'static, App>, label: &str) -> String {
    match about_nodes(harness, label).next() {
        Some(node) => node.scroll_to_me(),
        None => panic!("no button “{label}”: {:?}", all_labels(harness)),
    }
    calm(harness);
    match about_nodes(harness, label).next() {
        Some(node) => node.click(),
        None => panic!("“{label}” went away"),
    }
    let mut copied = None;
    for _ in 0..6 {
        harness.step();
        for command in &harness.output().platform_output.commands {
            if let OutputCommand::CopyText(text) = command {
                copied = Some(text.clone());
            }
        }
    }
    calm(harness);
    copied.unwrap_or_else(|| panic!("“{label}” copied nothing"))
}
