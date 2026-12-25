//! On the real core and the real worker: a recipe is repeated with three seeds by one switch
//! and one start, and the model of the last run is exported to a folder.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::real::live_core;
use common::{WIDE, harness_with, home, press, project_folder, save_settings, scratch_folder};
use easylabs_gui::{App, Areas, FileDialogs, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::{JsonFile, SafetyProfile};
use easylabs_workbench::{NewProject, RunState, TaskContext};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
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

/// Clicks the control `label` of the kind `role` and draws one frame.
#[track_caller]
fn click(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    common::control(harness, role, label).scroll_to_me();
    harness.run();
    common::control(harness, role, label).click();
    harness.step();
}

#[test]
fn a_recipe_is_repeated_with_three_seeds_and_its_last_run_exported() {
    let scratch = scratch_folder("real-seeds-export");
    save_settings(&scratch, |_| {});
    let core = live_core(&scratch);
    let request = NewProject {
        template: "tiny-mlp".to_owned(),
        folder: project_folder(&scratch),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    let task = TaskContext::detached();
    let project = core.create_project(&request, &task).unwrap();
    let mut recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    recipe.steps = 2;
    recipe.checkpoint_every = 1;
    std::fs::write(
        project_folder(&scratch).join("recipes/default.json"),
        recipe.to_json().unwrap(),
    )
    .unwrap();

    let target = scratch.join("my-model");
    let folders = Folders(Mutex::new(vec![project_folder(&scratch), target.clone()]));
    let services = Services::new(Arc::clone(&core), home(&scratch))
        .with_files(Arc::new(folders))
        .with_fonts(Arc::new(NoFonts));
    let mut harness = harness_with(services, Areas::standard(), WIDE);
    common::open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);

    until_shown(&mut harness, "More settings");
    common::wait_until_idle(&mut harness);
    click(&mut harness, Role::DisclosureTriangle, "More settings");
    until_shown(&mut harness, "Repeat with 3 seeds");
    click(&mut harness, Role::CheckBox, "Repeat with 3 seeds");
    click(&mut harness, Role::Button, "Start training");
    until_shown(&mut harness, "are finished.");
    let groups = core.seed_groups(&project, &task).unwrap();
    assert_eq!(groups.len(), 1);
    let group = core.seed_group(&project, &groups[0], &task).unwrap();
    assert!(group.is_finished());
    let first = recipe.seed;
    let seeds: Vec<u64> = group.members.iter().map(|member| member.seed).collect();
    assert_eq!(seeds, [first, first + 1, first + 2]);
    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 3, "exactly one run for each seed");
    assert!(runs.iter().all(|run| run.state == RunState::Finished));

    // The last run is still on screen.
    common::wait_until_idle(&mut harness);
    click(&mut harness, Role::Button, "Export the selected run…");
    until_shown(&mut harness, "Exported step 2 to my-model.");
    assert!(target.join("model.safetensors").is_file());
    assert!(target.join("easylabs-export.json").is_file());
}
