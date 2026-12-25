//! On the real core and the real worker, from the window alone: a small transformer is
//! trained, a second run goes on from it with an adapter (LoRA), and that run is exported and
//! tried out; then one click trains on from the first run.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::real::live_core;
use common::{WIDE, harness_with, home, press, project_folder, save_settings, scratch_folder};
use easylabs_gui::{App, Areas, FileDialogs, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::{JsonFile, ParamValue, SafetyProfile, StartWeights};
use easylabs_workbench::{
    AdapterChoice, Core, Milestone, NewProject, ProjectInfo, RunId, RunState, TaskContext,
};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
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

/// Steps frames until `done` says so.
#[track_caller]
fn until(harness: &mut Harness<'_, App>, what: &str, done: impl Fn(&Harness<'_, App>) -> bool) {
    let started = Instant::now();
    while !done(harness) {
        assert!(started.elapsed() < RUN_PATIENCE, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
        harness.step();
    }
}

/// Steps frames until the window shows `part`.
#[track_caller]
fn until_shown(harness: &mut Harness<'_, App>, part: &str) {
    until(harness, part, |harness| {
        harness.query_all_by_label_contains(part).next().is_some()
    });
}

/// Clicks the control `label` of the kind `role` and draws one frame.
#[track_caller]
fn click(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    common::control(harness, role, label).scroll_to_me();
    // What the model has learned appears bit by bit, so the window need not come to rest.
    harness.run_steps(4);
    common::control(harness, role, label).click();
    harness.step();
}

/// Waits until `count` runs of `project` are finished and the window has seen it; gives the
/// newest one.
#[track_caller]
fn finished(
    harness: &mut Harness<'_, App>,
    core: &Arc<dyn Core>,
    project: &ProjectInfo,
    count: usize,
) -> RunId {
    until(harness, "the run finishes", |_| {
        let runs = core.runs(project).unwrap();
        let done = |state: &RunState| *state == RunState::Finished;
        runs.iter().filter(|run| done(&run.state)).count() == count
    });
    common::wait_until_idle(harness);
    core.runs(project).unwrap().pop().unwrap().run
}

#[test]
fn a_run_goes_on_from_another_with_an_adapter_and_is_exported_and_tried_out() {
    let scratch = scratch_folder("real-start-lora");
    save_settings(&scratch, |_| {});
    let core = live_core(&scratch);
    let request = NewProject {
        template: "tiny-transformer".to_owned(),
        folder: project_folder(&scratch),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    let task = TaskContext::detached();
    let project = core.create_project(&request, &task).unwrap();
    let mut recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    recipe.steps = 4;
    recipe.checkpoint_every = 2;
    // The template raises the learning rate over more steps than this run has.
    let raised_over = recipe.schedule.params.get_mut("warmup").unwrap();
    *raised_over = ParamValue::Int(1);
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

    // Run A starts from random numbers: there is nothing else yet.
    until_shown(&mut harness, "More settings");
    common::wait_until_idle(&mut harness);
    click(&mut harness, Role::Button, "Start training");
    let first = finished(&mut harness, &core, &project, 1);
    until_shown(&mut harness, "Train on from here");

    // What a run builds on stays folded until somebody asks for it, also once there is one.
    for line in [
        "More settings",
        "What to start from? Now: new, with random numbers",
        "Kind of training: Train normally",
    ] {
        until_shown(&mut harness, line);
        common::wait_until_idle(&mut harness);
        click(&mut harness, Role::DisclosureTriangle, line);
    }
    until_shown(&mut harness, "Adapt with LoRA");

    // Run B starts from run A and trains only an addition to it.
    click(&mut harness, Role::RadioButton, "From a run");
    until_shown(&mut harness, "Fits: the run starts with the numbers from");
    click(&mut harness, Role::RadioButton, "Adapt with LoRA");
    until_shown(&mut harness, "Trains ");
    let usual =
        harness.get_by_role_and_label(Role::RadioButton, "Query and value of the attention");
    assert_eq!(usual.accesskit_node().toggled(), Some(Toggled::True));
    common::wait_until_idle(&mut harness);
    click(&mut harness, Role::Button, "Start training");
    let second = finished(&mut harness, &core, &project, 2);
    assert_ne!(first, second);
    let detail = core.run_detail(&project, &second).unwrap();
    let start = detail.manifest.start.unwrap().source;
    let wanted = StartWeights::Run {
        run: first.as_str().to_owned(),
        step: Some(4),
    };
    assert_eq!(start, wanted);
    let graph = core.load_graph(&project, &recipe.graph).unwrap();
    let adapter = detail.recipe.adapter.unwrap();
    assert_eq!(adapter.targets, AdapterChoice::QueryValue.targets(&graph));

    // The run says what it trained and where that is.
    until_shown(&mut harness, "LoRA, rank 8 · trains ");
    until_shown(&mut harness, "Learned addition saved: ");
    until_shown(&mut harness, "Began with the numbers of the run ");
    until_shown(&mut harness, "This run only trained an addition (LoRA)");
    let milestones = &harness.state().state().milestones;
    assert!(milestones.contains(&Milestone::StartedFromARun));
    assert!(milestones.contains(&Milestone::TrainedWithAdapter));

    click(&mut harness, Role::Button, "Export the selected run…");
    until_shown(&mut harness, "Exported step 4 to my-model.");
    assert!(target.join("model.safetensors").is_file());
    common::wait_until_idle(&mut harness);

    // The button of the run stands below the one in the header of the window.
    let button = harness.get_all_by_role_and_label(Role::Button, "Try it");
    button.last().unwrap().scroll_to_me();
    harness.run();
    let button = harness.get_all_by_role_and_label(Role::Button, "Try it");
    button.last().unwrap().click();
    harness.step();
    // Who comes from a run needs no further click: its model is asked at once.
    until_shown(&mut harness, "The answer has reached its set length.");
    // Beside the first run, also where both were made in the same minute.
    let runs = [first.as_str(), second.as_str()];
    let names = harness.state().texts().run_names(&runs);
    until_shown(&mut harness, &format!("{}, step 4", names[1]));
}

#[test]
fn one_click_trains_on_from_the_run_that_has_just_finished() {
    let scratch = scratch_folder("real-go-on");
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
    let services = common::services_of(Arc::clone(&core), &scratch);
    let mut harness = harness_with(services, Areas::standard(), WIDE);
    common::open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    until_shown(&mut harness, "More settings");
    common::wait_until_idle(&mut harness);
    click(&mut harness, Role::Button, "Start training");
    let first = finished(&mut harness, &core, &project, 1);

    until_shown(&mut harness, "Train on from here");
    click(&mut harness, Role::Button, "Train on from here");
    let second = finished(&mut harness, &core, &project, 2);
    let detail = core.run_detail(&project, &second).unwrap();
    let wanted = StartWeights::Run {
        run: first.as_str().to_owned(),
        step: Some(2),
    };
    assert_eq!(detail.manifest.start.unwrap().source, wanted);
}
