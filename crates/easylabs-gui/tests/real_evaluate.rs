//! A group of runs evaluated in the window with the real core and the real worker: the
//! three runs are measured on the part of the dataset held out from training, and the view
//! shows their mean with its interval.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::real::gateway;
use common::{
    FixedFolder, WIDE, harness_with, home, project_folder, save_settings, scratch_folder,
};
use easylabs_core::{GroupEnd, GroupRunOptions};
use easylabs_gui::{App, Areas, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::{JsonFile as _, SafetyProfile};
use easylabs_workbench::{Core, NewProject, TaskContext};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};

/// How long the window may take for what the real worker computes; only a bound for a
/// test that fails, never a reason to pass.
const PATIENCE: Duration = Duration::from_secs(300);
/// The recipe of the runs: that of the template with few steps.
const SHORT: &str = "recipes/short.json";

fn shows(harness: &Harness<'_, App>, part: &str) -> bool {
    harness.query_all_by_label_contains(part).next().is_some()
}

/// Steps frames until the window shows `part`.
#[track_caller]
fn until_shown(harness: &mut Harness<'_, App>, part: &str) {
    let started = Instant::now();
    while !shows(harness, part) {
        assert!(started.elapsed() < PATIENCE, "never shown: {part}");
        std::thread::sleep(Duration::from_millis(20));
        harness.step();
    }
}

#[track_caller]
fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness
        .get_by_role_and_label(Role::Button, label)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.run_steps(3);
}

#[test]
fn a_group_of_three_real_runs_is_evaluated_on_held_out_data() {
    let scratch = scratch_folder("real-evaluate");
    save_settings(&scratch, |_| {});
    let live = gateway(&scratch);
    let folder = project_folder(&scratch);
    let request = NewProject {
        template: "tiny-bytes".to_owned(),
        folder: folder.clone(),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    live.create_project(&request, &TaskContext::detached())
        .unwrap();
    let project = live.core().open_project(&folder).unwrap();
    let mut recipe = live
        .core()
        .load_recipe(&project, "recipes/default.json")
        .unwrap();
    recipe.steps = 2;
    recipe.checkpoint_every = 1;
    fs::write(folder.join(SHORT), recipe.to_json().unwrap()).unwrap();
    let group = live
        .core()
        .create_seed_group(&project, SHORT, &[1, 2, 3])
        .unwrap();
    let end = live
        .core()
        .run_seed_group(
            &project,
            &group.group_id,
            &GroupRunOptions::default(),
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(end, GroupEnd::Finished);

    let core: Arc<dyn Core> = live;
    let services = Services::new(core, home(&scratch))
        .with_files(Arc::new(FixedFolder(folder)))
        .with_fonts(Arc::new(NoFonts));
    let mut harness = harness_with(services, Areas::standard(), WIDE);
    common::open_project(&mut harness);
    common::press(&mut harness, Modifiers::CTRL, Key::Num5);
    until_shown(&mut harness, "More for the runs");
    common::wait_until_idle(&mut harness);
    click(&mut harness, "More for the runs");
    click(&mut harness, "Check on unseen data…");
    click(&mut harness, "Groups with several seeds");
    common::wait_until_idle(&mut harness);
    click(&mut harness, "Check the finished runs (3)");
    until_shown(&mut harness, "Based on: 3 of 3 runs");
    assert!(shows(&harness, "Mean loss with its 95% interval"));
    assert!(shows(
        &harness,
        "On the part “For checking” of the dataset “tiny”."
    ));
    assert!(!shows(&harness, "This is the data the run was trained on"));
}
