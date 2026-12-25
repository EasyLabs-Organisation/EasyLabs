//! On the real core and the real worker: a folder of pictures and sounds is counted, taken
//! in, described and checked in the window; one with too many files is refused before a file
//! is copied; and a training on text runs beside the media dataset.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;
#[path = "../../easylabs-core/tests/common/media_files.rs"]
mod media_files;

use common::real::live_core;
use common::{WIDE, harness_with, home, press, project_folder, save_settings, scratch_folder};
use easylabs_gui::{App, Areas, CoreDatasets, DataArea, FileDialogs, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{NewProject, RunState, TaskContext};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use media_files::write_pets;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long the window may take for what the real worker computes; only a bound for a
/// test that fails, never a reason to pass.
const RUN_PATIENCE: Duration = Duration::from_secs(300);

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

/// Steps frames until the window shows `part`.
#[track_caller]
fn until_shown(harness: &mut Harness<'_, App>, part: &str) {
    let started = Instant::now();
    while harness.query_all_by_label_contains(part).next().is_none() {
        assert!(started.elapsed() < RUN_PATIENCE, "never shown: {part}");
        std::thread::sleep(Duration::from_millis(20));
        harness.step();
    }
}

/// Clicks the button `label` and waits until the window is idle.
#[track_caller]
fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness
        .get_by_role_and_label(Role::Button, label)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, label).click();
    common::wait_until_idle(harness);
}

#[test]
fn a_folder_of_pictures_and_sounds_is_taken_in_and_text_still_trains() {
    let scratch = scratch_folder("real-media");
    save_settings(&scratch, |settings| {
        settings.workspace.arrangement = easylabs_workbench::Arrangement::Expert;
    });
    let many = scratch.join("many");
    std::fs::create_dir_all(&many).unwrap();
    for number in 0..=SafetyProfile::Learning.max_media_entries() {
        std::fs::write(many.join(format!("{number}.png")), b"").unwrap();
    }
    let photos = scratch.join("My pets");
    write_pets(&photos);

    let core = live_core(&scratch);
    let folder = project_folder(&scratch);
    let request = NewProject {
        template: "tiny-bytes".to_owned(),
        folder: folder.clone(),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    let task = TaskContext::detached();
    let project = core.create_project(&request, &task).unwrap();
    let datasets = Arc::new(CoreDatasets::new(Arc::clone(&core)));
    let areas = Areas::standard().with(Box::new(DataArea::with_source(datasets)));
    let folders = Folders(Mutex::new(vec![folder.clone(), many, photos.clone()]));
    let services = Services::new(Arc::clone(&core), home(&scratch))
        .with_files(Arc::new(folders))
        .with_fonts(Arc::new(NoFonts));
    let mut harness = harness_with(services, areas, WIDE);
    common::open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num3);

    // One file more than the profile allows: refused before anything is copied.
    until_shown(&mut harness, "Nothing here yet.");
    click(&mut harness, "Add pictures, sounds or videos…");
    until_shown(
        &mut harness,
        "2,001 files and subfolders, 2,000 are allowed.",
    );
    let take = harness.get_by_role_and_label(Role::Button, "Copy into the project");
    assert!(take.accesskit_node().is_disabled());
    assert!(!folder.join("data/many").exists());

    click(&mut harness, "Choose another folder…");
    until_shown(&mut harness, "The folder fits.");
    click(&mut harness, "Copy into the project");
    until_shown(&mut harness, "“my_pets” is in the project. Files: 4");
    until_shown(&mut harness, "notes.txt: ");
    assert!(folder.join("data/my_pets.json").is_file());
    assert!(folder.join("data/my_pets/000001.png").is_file());
    let list = core.media_datasets(&project, &task).unwrap();
    assert_eq!(list.datasets.len(), 1);
    assert!(list.unfinished.is_empty());

    click(&mut harness, "Look closer");
    until_shown(&mut harness, "Labels and their files");
    until_shown(&mut harness, "cats: 2");
    until_shown(&mut harness, "8 to 32 pixels");
    // A changed copy is noticed.
    std::fs::write(folder.join("data/my_pets/000001.png"), b"changed").unwrap();
    click(&mut harness, "Check the files");
    until_shown(&mut harness, "The check failed");

    // The dataset of media is in nobody's way: the recipe on text trains to its end.
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    until_shown(&mut harness, "Suits the model.");
    common::control(&harness, Role::Button, "Start training").click();
    harness.step();
    until_shown(&mut harness, "finished after 30 steps");
    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state, RunState::Finished);
    // The files it was made from are untouched.
    assert!(photos.join("cats/a.png").is_file());
}
