//! What the tests of the update with one click share: an EasyLabs of the version the window
//! names, unpacked to a folder of its own, a newer version with its signed text, and a window
//! that gets both from memory.
//!
//! Nothing is sent anywhere, and no program is started: the computer of these tests reads in
//! the file of a program what that program would say.

#![allow(dead_code)]

/// Signatures, packages and a computer for the tests of an update.
#[path = "../../../easylabs-update/tests/support/mod.rs"]
pub mod parts;

use crate::common::{
    PROJECTS_NOWHERE, VERSION, WIDE, fake_core, harness_after_two_frames, harness_started,
    save_settings, scratch_folder,
};
use crate::library_support::{PATIENCE, RecordingOpener, all_labels, calm, wait_for_text};
use crate::update_support::{Gate, Releases, ask_for_updates, network, release};
use easylabs_components::library::{HttpRequest, HttpResponse, Transport, TransportError};
use easylabs_gui::{App, Areas, SelfUpdate, Services};
use easylabs_i18n::Language;
use easylabs_update::{InUse, InstallError, Installation, Note, Open, System, Version};
use easylabs_workbench::{AppSettings, FakeCore};
use eframe::App as _;
use egui::{Vec2, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::{Harness, kittest::Queryable as _};
use parts::{FakeMachine, Release, Scratch, TestSignatures, Window, sha256};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

/// The newer version of these tests.
pub const NEWER: &str = "0.2.0";

/// What the signed text of [`NEWER`] says about it.
pub const CHANGES: &str =
    "## What is new\n- Training starts faster.\n- New lesson: reading loss curves.\n";

/// What the list of releases says about it, which nobody signed.
pub const UNSIGNED: &str = "Words of the list";

/// The text about the version `version` with a package of `bytes` bytes, not signed yet.
pub fn text_about(version: &str, bytes: usize, sha256: &str, changes: &str) -> String {
    format!(
        "EasyLabs update 1\nversion {version}\nsystem windows-x86_64\nbytes {bytes}\n\
         sha256 {sha256}\n\n{changes}"
    )
}

/// The files of the newer version as its release has them.
pub struct Files {
    /// The signed text; `None` if the release has none.
    pub signed: Option<Vec<u8>>,
    /// The package.
    pub package: Vec<u8>,
    /// Holds the second half of the package back until it is opened.
    pub gate: Option<Arc<Gate>>,
    asked: Mutex<Vec<String>>,
}

impl Files {
    fn new() -> Self {
        let package = Release::new(NEWER).package();
        let text = text_about(NEWER, package.len(), &sha256(&package), CHANGES);
        Self {
            signed: Some(TestSignatures::OURS.sign(&text)),
            package,
            gate: None,
            asked: Mutex::default(),
        }
    }

    /// The addresses asked so far.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// A body that gives its first half at once, and the rest only through its gate.
struct Halves {
    bytes: Cursor<Vec<u8>>,
    gate: Arc<Gate>,
}

impl Read for Halves {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let half = self.bytes.get_ref().len() / 2;
        let at = usize::try_from(self.bytes.position()).unwrap();
        let most = if at < half {
            half - at
        } else {
            self.gate.pass();
            buffer.len()
        };
        let end = buffer.len().min(most);
        self.bytes.read(&mut buffer[..end])
    }
}

impl Transport for Files {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let address = request.url.to_string();
        self.asked.lock().unwrap().push(address.clone());
        let is_package = address.ends_with(".zip");
        let file = if is_package {
            Some(self.package.clone())
        } else {
            self.signed.clone()
        };
        let status = if file.is_some() { 200 } else { 404 };
        let bytes = Cursor::new(file.unwrap_or_default());
        let content_length = Some(bytes.get_ref().len() as u64);
        let body: Box<dyn Read + Send> = match &self.gate {
            Some(gate) if is_package => Box::new(Halves {
                bytes,
                gate: Arc::clone(gate),
            }),
            _ => Box::new(bytes),
        };
        Ok(HttpResponse {
            status,
            content_length,
            content_range: None,
            location: None,
            body,
        })
    }
}

/// How the program with the window began.
// A test holds one of these at a time: its size costs nothing.
#[allow(clippy::large_enum_variant)]
pub enum Began {
    /// Like every program, with what is to be said about an update before.
    Alone(Result<InUse, InstallError>, Option<Note>),
    /// Opened by an update that waits for it as long as this says so.
    Awaited(Arc<AtomicBool>),
}

impl Began {
    /// What the program of the version the window names holds that begins in `folder`.
    fn in_folder(folder: &Scratch, machine: &FakeMachine) -> Self {
        let installation = Installation::new(folder.folder(), System::WINDOWS);
        let current = Version::parse(VERSION).unwrap();
        let open = installation
            .before_window(&current, &[], machine, Duration::ZERO)
            .unwrap();
        let Open::Now { in_use, note } = open else {
            panic!("{open:?}");
        };
        Self::Alone(in_use, note)
    }
}

/// An EasyLabs that was unpacked to a folder, before its window opens.
pub struct Home {
    /// The folder of its settings, and of the project that a dialog chooses.
    pub scratch: PathBuf,
    pub folder: Scratch,
    pub files: Files,
    pub machine: FakeMachine,
    pub began: Began,
    pub areas: Areas,
    pub core: Arc<FakeCore>,
    pub size: Vec2,
}

impl Home {
    /// One of the version the window names, for which [`NEWER`] is published.
    pub fn new(test: &str) -> Self {
        let folder = Scratch::new(test);
        for (path, content) in Release::new(VERSION).folder() {
            folder.write(&path, &content);
        }
        let machine = FakeMachine::new(Window::Opens);
        let began = Began::in_folder(&folder, &machine);
        Self {
            scratch: scratch_folder(test),
            folder,
            files: Files::new(),
            machine,
            began,
            areas: Areas::standard(),
            core: fake_core(Duration::ZERO),
            size: WIDE,
        }
    }

    /// Begins once more, as a program that may only read the folder: nothing can be made in the
    /// folder of the update, because a file has its name.
    pub fn may_only_read(&mut self) {
        // The program that began lets go of the folder.
        self.began = Began::Alone(Err(InstallError::BeingReplaced), None);
        std::fs::remove_dir_all(self.folder.path("easylabs-update")).unwrap();
        self.folder.write("easylabs-update", b"");
        self.began = Began::in_folder(&self.folder, &self.machine);
    }

    /// Opens the window with the settings `change`, and draws it until it rests.
    pub fn open(self, change: impl FnOnce(&mut AppSettings)) -> Lab {
        let mut lab = self.open_unseen(change);
        calm(&mut lab.harness);
        lab
    }

    /// Opens the window with the settings `change`.
    pub fn open_unseen(self, change: impl FnOnce(&mut AppSettings)) -> Lab {
        self.open_drawn(change, harness_started)
    }

    /// Opens the window with the settings `change` and draws two frames, whatever it still wants
    /// to do.
    pub fn open_for_two_frames(self, change: impl FnOnce(&mut AppSettings)) -> Lab {
        self.open_drawn(change, harness_after_two_frames)
    }

    fn open_drawn(
        self,
        change: impl FnOnce(&mut AppSettings),
        draw: fn(Services, Areas, Vec2) -> Harness<'static, App>,
    ) -> Lab {
        let installation = Installation::new(self.folder.folder(), System::WINDOWS);
        let (files, machine) = (Arc::new(self.files), Arc::new(self.machine));
        let update = match self.began {
            Began::Alone(in_use, note) => SelfUpdate::new(installation, in_use, note),
            Began::Awaited(waits) => SelfUpdate::awaited(installation, waits),
        };
        let signatures = Arc::new(TestSignatures::OURS);
        let update = Arc::new(update.with(signatures, files.clone(), machine.clone()));
        let list = Releases::answering(&[release(&format!("v{NEWER}"), UNSIGNED, UNSIGNED)]);
        save_settings(&self.scratch, change);
        let opener = Arc::new(RecordingOpener::default());
        let services = crate::common::services(self.core, &self.scratch)
            .with_opener(opener.clone())
            .with_projects_folder(PROJECTS_NOWHERE)
            .with_update_network(network(&list))
            .with_self_update(update.clone());
        let harness = draw(services, self.areas, self.size);
        Lab {
            harness,
            files,
            machine,
            list,
            update,
            opener,
            folder: self.folder,
        }
    }
}

/// A window of an EasyLabs that can replace itself. The folder goes last, because Windows
/// removes no file that is held.
pub struct Lab {
    pub harness: Harness<'static, App>,
    pub files: Arc<Files>,
    pub machine: Arc<FakeMachine>,
    pub list: Arc<Releases>,
    pub update: Arc<SelfUpdate>,
    pub opener: Arc<RecordingOpener>,
    pub folder: Scratch,
}

impl Lab {
    /// Asks for updates by a click, and waits until the newer version is offered.
    #[track_caller]
    pub fn ask(&mut self) {
        ask_for_updates(&mut self.harness);
        let offered = match self.harness.state().language() {
            Language::En => "Version 0.2.0 is available",
            Language::De => "Version 0.2.0 ist erschienen",
        };
        wait_for_text(&mut self.harness, offered);
    }

    /// Presses the button `label` and draws no frame yet: what a frame asks of the system is
    /// seen in that frame only.
    #[track_caller]
    pub fn press(&mut self, label: &str) {
        match self.harness.query_all_by_label(label).next() {
            Some(button) => button.click(),
            None => panic!("no button “{label}”: {:?}", all_labels(&self.harness)),
        }
    }

    /// Whether a button is labelled `label`.
    pub fn has_button(&self, label: &str) -> bool {
        self.harness.query_all_by_label(label).next().is_some()
    }

    /// What the last frame asked of the system.
    fn commands(&self) -> Vec<ViewportCommand> {
        let output = &self.harness.output().viewport_output;
        let root = output.get(&ViewportId::ROOT);
        root.map(|root| root.commands.clone()).unwrap_or_default()
    }

    /// Draws frames until the window asks the system to close it.
    #[track_caller]
    pub fn wait_for_close(&mut self) {
        let started = Instant::now();
        loop {
            self.harness.step();
            if self.commands().contains(&ViewportCommand::Close) {
                return;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "the window never asked to close: {:?}",
                all_labels(&self.harness)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The system asks the window to close, as after a click on its X; whether it lets that
    /// happen.
    pub fn lets_close(&mut self) -> bool {
        let viewports = &mut self.harness.input_mut().viewports;
        let root = viewports.entry(ViewportId::ROOT).or_default();
        root.events.push(ViewportEvent::Close);
        self.harness.step();
        !self.commands().contains(&ViewportCommand::CancelClose)
    }

    /// The window is gone, and the program ends as `main` ends it.
    pub fn end(mut self) -> Ended {
        self.harness.state_mut().on_exit();
        drop(self.harness);
        self.update.finish().unwrap();
        Ended {
            folder: self.folder,
            machine: self.machine,
        }
    }

    /// Every file of the folder but those of the update itself.
    pub fn installed(&self) -> BTreeMap<String, Vec<u8>> {
        installed(&self.folder)
    }
}

/// What is left once the program has ended.
pub struct Ended {
    pub folder: Scratch,
    pub machine: Arc<FakeMachine>,
}

impl Ended {
    /// Every file of the folder but those of the update itself.
    pub fn installed(&self) -> BTreeMap<String, Vec<u8>> {
        installed(&self.folder)
    }

    /// The versions whose window the update opened.
    pub fn opened(&self) -> Vec<String> {
        self.machine.opened.lock().unwrap().clone()
    }
}

fn installed(folder: &Scratch) -> BTreeMap<String, Vec<u8>> {
    let mut files = folder.files("");
    files.retain(|path, _| !path.starts_with("easylabs-update/"));
    files
}
