//! On the real core and the real worker: "Open project…" on a folder with every sample of the
//! earlier application offers to take it over; the window shows what is lost, takes it over
//! and opens the new project for reading only; once the user approves it, the worker checks a
//! graph of it. A folder that holds other things gets a new one for the project, and folders
//! that do not suit are refused with what helps.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::real::live_core;
use common::{WIDE, harness_with, home, press, save_settings, scratch_folder};
use easylabs_gui::{App, Areas, CoreGraphStore, DesignArea, FileDialogs, NoFonts, Services};
use easylabs_workbench::{Core, LEGACY_FOLDER, REPORT_FILE};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long the window may take for what the real core and the real worker do; only a bound
/// for a test that fails, never a reason to pass.
const RUN_PATIENCE: Duration = Duration::from_secs(300);

const START: &str = "Take over project";
const OTHER_NEW: &str = "Choose another new folder…";
const OWN: &str = "The folder you chose holds other things, so EasyLabs makes this new one in it.";

/// Dialogs that give these folders, one after another.
struct Folders(Mutex<Vec<PathBuf>>);

impl FileDialogs for Folders {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        Some(self.0.lock().unwrap().remove(0))
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }
}

/// Every file under `folder`, by path, with its content.
fn files_of(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let inside = path.strip_prefix(folder).unwrap().to_owned();
                files.insert(inside, fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// Copies every sample of the earlier application into `old`; gives what is in it then.
fn write_samples(old: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let samples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-legacy-import/tests/data");
    let files = files_of(&samples);
    for (file, bytes) in &files {
        let path = old.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    files
}

/// The window on `core`, whose dialogs give `folders`, on a computer where the earlier
/// application left its folder.
fn window(core: &Arc<dyn Core>, scratch: &Path, folders: Vec<PathBuf>) -> Harness<'static, App> {
    save_settings(scratch, |_| {});
    let graphs = Arc::new(CoreGraphStore::new(Arc::clone(core)));
    let areas = Areas::standard().with(Box::new(DesignArea::with_store(graphs)));
    let local = scratch.join("local");
    fs::create_dir_all(local.join(LEGACY_FOLDER)).unwrap();
    let services = Services::new(Arc::clone(core), home(scratch))
        .with_legacy_folder(local)
        .with_files(Arc::new(Folders(Mutex::new(folders))))
        .with_fonts(Arc::new(NoFonts));
    harness_with(services, areas, WIDE)
}

/// Steps frames until the window shows one of `parts`.
#[track_caller]
fn until_shown(harness: &mut Harness<'_, App>, parts: &[&str]) {
    let started = Instant::now();
    let shown = |harness: &Harness<'_, App>, part: &str| {
        harness.query_all_by_label_contains(part).next().is_some()
    };
    while !parts.iter().any(|part| shown(harness, part)) {
        assert!(started.elapsed() < RUN_PATIENCE, "never shown: {parts:?}");
        std::thread::sleep(Duration::from_millis(20));
        harness.step();
    }
}

/// Clicks the button `label` and lets the work it starts begin.
#[track_caller]
fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness
        .get_by_role_and_label(Role::Button, label)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.step();
}

fn enabled(harness: &Harness<'_, App>, label: &str) -> bool {
    !harness
        .get_by_role_and_label(Role::Button, label)
        .accesskit_node()
        .is_disabled()
}

#[test]
fn an_old_folder_becomes_a_project_whose_graph_the_worker_checks_once_it_is_approved() {
    let scratch = scratch_folder("real-old");
    let (old, new) = (scratch.join("old"), scratch.join("Letters"));
    let before = write_samples(&old);
    fs::create_dir(&new).unwrap();
    let core = live_core(&scratch);
    let mut harness = window(&core, &scratch, vec![old.clone(), new.clone()]);

    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    until_shown(&mut harness, &["Taken over with losses: "]);
    let recognized = "The folder you wanted to open is a project of the earlier application.";
    until_shown(&mut harness, &[recognized]);
    assert!(files_of(&new).is_empty(), "nothing is written yet");
    assert!(!enabled(&harness, START));

    click(&mut harness, "Choose new folder…");
    until_shown(&mut harness, &["The folder is empty. You can begin."]);
    click(&mut harness, START);
    until_shown(&mut harness, &["“Letters” is taken over"]);
    until_shown(&mut harness, &["The new project is open for reading only"]);
    assert!(files_of(&old) == before, "the old folder changed");
    assert!(new.join(REPORT_FILE).is_file());
    let project = core.open_project(&new).unwrap();
    assert_eq!(project.file.name, "Letters");
    assert_eq!(project.profile.profile(), None, "nobody approved it");

    click(&mut harness, "Approve…");
    until_shown(&mut harness, &["Do you trust this project?"]);
    click(&mut harness, "Approve");
    until_shown(&mut harness, &["The project is approved. You can work"]);
    common::wait_until_idle(&mut harness);
    click(&mut harness, "Look at the project");
    common::settle(&mut harness, "the graph opens", |app| {
        let project = app.state().project.as_ref();
        project.is_some_and(|open| open.graph.is_some()) && !app.is_busy()
    });
    press(&mut harness, Modifiers::NONE, Key::F7);
    // A graph may hold blocks of the earlier application that EasyLabs does not have.
    let answers = [
        "Model checked: no problems.",
        "Checked. The model still needs an output.",
        "Model checked, problems: ",
    ];
    until_shown(&mut harness, &answers);
}

#[test]
fn folders_that_do_not_suit_are_refused_with_what_helps() {
    let scratch = scratch_folder("real-old-refused");
    let (old, letters) = (scratch.join("old"), scratch.join("letters"));
    let before = write_samples(&old);
    fs::create_dir(&letters).unwrap();
    fs::write(letters.join("a.txt"), "mine").unwrap();
    let core = live_core(&scratch);
    let folders = vec![
        letters.clone(),
        old.clone(),
        letters.clone(),
        old.join("inside"),
        scratch.join("new"),
    ];
    let mut harness = window(&core, &scratch, folders);

    click(&mut harness, "Take over old project…");
    until_shown(&mut harness, &["1. The old project"]);
    click(&mut harness, "Choose old folder…");
    until_shown(
        &mut harness,
        &["No old project was recognized in this folder."],
    );
    click(&mut harness, "Choose another old folder…");
    until_shown(&mut harness, &["Taken over with losses: "]);
    click(&mut harness, "Choose new folder…");
    until_shown(&mut harness, &[OWN]);
    assert!(enabled(&harness, START));
    click(&mut harness, OTHER_NEW);
    until_shown(&mut harness, &["This folder cannot hold the new project."]);
    assert!(!enabled(&harness, START));
    click(&mut harness, OTHER_NEW);
    until_shown(&mut harness, &["The folder is empty. You can begin."]);
    assert!(enabled(&harness, START));
    assert!(files_of(&old) == before, "the old folder changed");
    let made = [letters.join("old"), old.join("inside"), scratch.join("new")];
    assert!(
        !made.iter().any(|new| new.exists()),
        "looking writes nothing"
    );
    assert_eq!(files_of(&letters).len(), 1);
}

#[test]
fn the_folder_around_the_old_one_gets_the_new_project_beside_it() {
    let scratch = scratch_folder("real-old-beside");
    let documents = scratch.join("documents");
    let old = documents.join("Letters");
    let before = write_samples(&old);
    let core = live_core(&scratch);
    let mut harness = window(&core, &scratch, vec![old.clone(), documents.clone()]);
    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    until_shown(&mut harness, &["Taken over with losses: "]);
    click(&mut harness, "Choose new folder…");
    until_shown(&mut harness, &[OWN]);
    click(&mut harness, START);
    until_shown(&mut harness, &["“Letters 2” is taken over"]);
    assert!(files_of(&old) == before, "the old folder changed");
    let new = documents.join("Letters 2");
    assert!(new.join(REPORT_FILE).is_file());
    assert_eq!(core.open_project(&new).unwrap().file.name, "Letters 2");
}
