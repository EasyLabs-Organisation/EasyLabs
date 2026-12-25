//! On the real core and the real worker, from the window alone: a small model is trained on
//! text, a second run adapts it with preference pairs, the window says how often it picks the
//! preferred answer before and now, and the run is exported with its adapter added in. The
//! same with a file of pairs that is added in the window and has a part held back.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::real::live_core;
use common::{WIDE, harness_with, home, press, project_folder, save_settings, scratch_folder};
use easylabs_gui::{App, Areas, CoreDatasets, DataArea, FileDialogs, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, JsonFile, PreferenceSpec, SCHEMA_VERSION,
    SafetyProfile, StartWeights, fingerprint,
};
use easylabs_workbench::{Core, Milestone, NewProject, ProjectInfo, RunId, RunState, TaskContext};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long the window may take for what the real worker computes; only a bound for a
/// test that fails, never a reason to pass.
const RUN_PATIENCE: Duration = Duration::from_secs(300);
const START: &str = "Start training";

/// Pairs to learn from: the preferred answer is in lower case. The model of the template reads
/// 16 bytes at once.
const PAIRS: [[&str; 3]; 4] = [
    ["say one: ", "one", "ONE!"],
    ["say two: ", "two two", "TWO"],
    ["the ", "dog runs", "DOG RUNS"],
    ["say it: ", "it is so", "IT"],
];
/// Pairs that are held back.
const KEPT: [[&str; 3]; 3] = [
    ["say three: ", "three", "THREE"],
    ["her ", "garden", "GARDEN"],
    ["c: ", "c", "C"],
];

/// Dialogs that give these folders, one after another, and always this file.
struct Chosen {
    folders: Mutex<Vec<PathBuf>>,
    file: Option<PathBuf>,
}

impl FileDialogs for Chosen {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        Some(self.folders.lock().unwrap().remove(0))
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        self.file.clone()
    }
}

/// Writes the dataset `pairs` with a part to learn from and one held back into `project`.
fn write_pairs(project: &Path) {
    std::fs::create_dir_all(project.join("data/pairs")).unwrap();
    let splits = [("train", &PAIRS[..]), ("validation", &KEPT[..])]
        .into_iter()
        .map(|(part, pairs)| {
            let text: String = pairs
                .iter()
                .map(|[prompt, chosen, rejected]| {
                    format!(
                        "{{\"prompt\":\"{prompt}\",\"chosen\":\"{chosen}\",\
                         \"rejected\":\"{rejected}\"}}\n"
                    )
                })
                .collect();
            let file = format!("data/pairs/{part}.jsonl");
            std::fs::write(project.join(&file), &text).unwrap();
            DatasetSplit {
                name: part.to_owned(),
                file,
                sha256: fingerprint(text.as_bytes()),
                bytes: text.len() as u64,
            }
        })
        .collect();
    let manifest = DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: "pairs".to_owned(),
        title: None,
        format: DatasetFormat::JsonLines,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits,
    };
    let bytes = manifest.to_json().unwrap();
    std::fs::write(project.join("data/pairs.json"), bytes).unwrap();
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

/// Opens the two choices about what a run builds on. They stay folded until somebody asks for
/// them, also once there is a run to build on.
#[track_caller]
fn unfold_what_a_run_builds_on(harness: &mut Harness<'_, App>) {
    for line in [
        "More settings",
        "What to start from? Now: new, with random numbers",
        "Kind of training: Train normally",
    ] {
        until_shown(harness, line);
        common::wait_until_idle(harness);
        click(harness, Role::DisclosureTriangle, line);
    }
    until_shown(harness, "Adapt with preferences (DPO)");
}

/// Clicks the control `label` of the kind `role` and draws one frame.
#[track_caller]
fn click(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    common::control(harness, role, label).scroll_to_me();
    harness.run();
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

fn can_start(harness: &Harness<'_, App>) -> bool {
    !common::control(harness, Role::Button, START)
        .accesskit_node()
        .is_disabled()
}

/// A new project whose recipe trains for two steps, two examples at a time.
fn short_project(core: &Arc<dyn Core>, scratch: &Path) -> ProjectInfo {
    let request = NewProject {
        template: "tiny-bytes".to_owned(),
        folder: project_folder(scratch),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    let task = TaskContext::detached();
    let project = core.create_project(&request, &task).unwrap();
    let mut recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    recipe.steps = 2;
    recipe.checkpoint_every = 1;
    recipe.batch = 2;
    std::fs::write(
        project_folder(scratch).join("recipes/default.json"),
        recipe.to_json().unwrap(),
    )
    .unwrap();
    project
}

/// A window with the project of `scratch` open, whose dialogs give what `chosen` says. Its
/// area Data has the datasets of the core, as in the program.
fn window_with(core: &Arc<dyn Core>, scratch: &Path, chosen: Chosen) -> Harness<'static, App> {
    let datasets = Arc::new(CoreDatasets::new(Arc::clone(core)));
    let areas = Areas::standard().with(Box::new(DataArea::with_source(datasets)));
    let services = Services::new(Arc::clone(core), home(scratch))
        .with_files(Arc::new(chosen))
        .with_fonts(Arc::new(NoFonts));
    let mut harness = harness_with(services, areas, WIDE);
    common::open_project(&mut harness);
    harness
}

#[test]
fn a_model_is_adapted_with_preferences_says_before_and_now_and_is_exported() {
    let scratch = scratch_folder("real-preferences");
    save_settings(&scratch, |_| {});
    let core = live_core(&scratch);
    let project = short_project(&core, &scratch);
    write_pairs(&project_folder(&scratch));

    let target = scratch.join("my-model");
    let chosen = Chosen {
        folders: Mutex::new(vec![project_folder(&scratch), target.clone()]),
        file: None,
    };
    let mut harness = window_with(&core, &scratch, chosen);
    press(&mut harness, Modifiers::CTRL, Key::Num4);

    // A model that has learned something: nothing can be adapted before there is one.
    until_shown(&mut harness, "More settings");
    common::wait_until_idle(&mut harness);
    click(&mut harness, Role::Button, START);
    let first = finished(&mut harness, &core, &project, 1);
    until_shown(&mut harness, "Train on from here");
    unfold_what_a_run_builds_on(&mut harness);

    // Each thing that is missing is said before the start, one after another.
    click(
        &mut harness,
        Role::RadioButton,
        "Adapt with preferences (DPO)",
    );
    until_shown(
        &mut harness,
        "A model that has already learned something is missing.",
    );
    until_shown(
        &mut harness,
        "The choice of a dataset with pairs is missing.",
    );
    assert!(!can_start(&harness));
    click(&mut harness, Role::RadioButton, "From a run");
    click(&mut harness, Role::RadioButton, "pairs");
    until_shown(&mut harness, "Checked: the model can read your pairs.");
    common::wait_until_idle(&mut harness);
    assert!(can_start(&harness));

    click(&mut harness, Role::Button, START);
    let second = finished(&mut harness, &core, &project, 2);
    assert_ne!(first, second);
    until_shown(&mut harness, "Before the training: ");
    until_shown(&mut harness, "Now, after step 2: ");
    until_shown(&mut harness, "The dashed line is at ln 2, about 0.693.");
    let detail = core.run_detail(&project, &second).unwrap();
    assert_eq!(detail.recipe.data, "data/pairs.json");
    assert_eq!(detail.recipe.preference, Some(PreferenceSpec { beta: 0.1 }));
    assert!(detail.recipe.adapter.is_some());
    let wanted = StartWeights::Run {
        run: first.as_str().to_owned(),
        step: Some(2),
    };
    assert_eq!(detail.manifest.start.unwrap().source, wanted);
    let milestones = &harness.state().state().milestones;
    assert!(milestones.contains(&Milestone::TrainedWithPreferences));

    until_shown(&mut harness, "The export merges it with the model");
    click(&mut harness, Role::Button, "Export the selected run…");
    until_shown(&mut harness, "Exported step 2 to my-model.");
    until_shown(&mut harness, "is added into the model.");
    until_shown(
        &mut harness,
        "The addition alone is in adapter.safetensors.",
    );
    for file in ["model.safetensors", "adapter.safetensors"] {
        assert!(target.join(file).is_file(), "{file}");
    }
    common::wait_until_idle(&mut harness);

    // The area Data says what the pairs mean for such a run.
    press(&mut harness, Modifiers::CTRL, Key::Num3);
    until_shown(&mut harness, "pairs");
    click(&mut harness, Role::Button, "pairs");
    until_shown(&mut harness, "Pairs for checking: 3.");
    until_shown(&mut harness, "4 pairs are few.");
}

#[test]
fn pairs_added_in_the_window_have_a_part_held_back_and_show_before_and_now() {
    let scratch = scratch_folder("real-preferences-added");
    save_settings(&scratch, |_| {});
    let core = live_core(&scratch);
    let project = short_project(&core, &scratch);
    // Thirty questions, each short enough for the 16 bytes the model reads at once.
    let words = ["fox", "river", "wood", "night", "garden"];
    let pairs: String = (0..30)
        .map(|index| {
            let word = words[index % words.len()];
            let loud = word.to_uppercase();
            format!(
                "{{\"prompt\":\"say {index}: \",\"chosen\":\"{word}\",\"rejected\":\"{loud}\"}}\n"
            )
        })
        .collect();
    let file = scratch.join("My answers.jsonl");
    std::fs::write(&file, pairs).unwrap();
    let chosen = Chosen {
        folders: Mutex::new(vec![project_folder(&scratch)]),
        file: Some(file),
    };
    let mut harness = window_with(&core, &scratch, chosen);

    // The file becomes one dataset with both parts, and the window says that three are few.
    press(&mut harness, Modifiers::CTRL, Key::Num3);
    click(&mut harness, Role::Button, "Add a text file…");
    common::wait_until_idle(&mut harness);
    until_shown(&mut harness, "27 entries, ");
    until_shown(&mut harness, "3 entries, ");
    until_shown(&mut harness, "Pairs for checking: 3.");
    until_shown(&mut harness, "about 33 percentage points");
    common::wait_until_idle(&mut harness);
    let task = TaskContext::detached();
    let info = core
        .describe_preferences(&project, "my_answers", &task)
        .unwrap();
    let held: Vec<(&str, u64)> = info
        .splits
        .iter()
        .map(|part| (part.split.as_str(), part.pairs))
        .collect();
    assert_eq!(held, [("train", 27), ("validation", 3)]);

    press(&mut harness, Modifiers::CTRL, Key::Num4);
    until_shown(&mut harness, "More settings");
    common::wait_until_idle(&mut harness);
    click(&mut harness, Role::Button, START);
    finished(&mut harness, &core, &project, 1);
    until_shown(&mut harness, "Train on from here");
    unfold_what_a_run_builds_on(&mut harness);
    let adapt = "Adapt with preferences (DPO)";
    click(&mut harness, Role::RadioButton, adapt);
    until_shown(&mut harness, "From a run");
    click(&mut harness, Role::RadioButton, "From a run");
    click(&mut harness, Role::RadioButton, "my_answers");
    until_shown(&mut harness, "Checked: the model can read your pairs.");
    common::wait_until_idle(&mut harness);
    assert!(can_start(&harness));

    click(&mut harness, Role::Button, START);
    let run = finished(&mut harness, &core, &project, 2);
    until_shown(&mut harness, "Before the training: ");
    until_shown(&mut harness, "Now, after step 2: ");
    let detail = core.run_detail(&project, &run).unwrap();
    assert_eq!(detail.recipe.data, "data/my_answers.json");
}
