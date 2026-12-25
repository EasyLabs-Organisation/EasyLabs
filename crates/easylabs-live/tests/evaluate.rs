//! Measuring runs through the gateway with the real worker, the way the area Compare does:
//! the groups of a project, each of their runs on data it has not seen, and what a cancel and a
//! refusal say.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::{Scratch, TIMES, live, new_project, worker};
use easylabs_core::{CoreConfig, GroupEnd, GroupRunOptions, Project, WorkerProgram, WorkerTimes};
use easylabs_ir::{Hardware, JsonFile as _};
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, EvaluationChoice, ProjectInfo, RunState, SeedGroupId, TaskContext};
use std::{fs, time::Duration};

/// The recipe of the runs here: that of the template with few steps.
const SHORT: &str = "recipes/short.json";
/// The dataset of the template.
const DATA: &str = "data/tiny.json";

/// Writes the recipe [`SHORT`] of the project and opens the project with the core itself.
fn with_short_recipe(core: &LiveCore, project: &ProjectInfo) -> Project {
    let opened = core.core().open_project(&project.folder).unwrap();
    let mut recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    recipe.steps = 2;
    recipe.checkpoint_every = 1;
    fs::write(project.folder.join(SHORT), recipe.to_json().unwrap()).unwrap();
    opened
}

/// Makes a group of `seeds` and computes every run of it.
fn finished_group(core: &LiveCore, project: &ProjectInfo, seeds: &[u64]) -> SeedGroupId {
    let opened = with_short_recipe(core, project);
    let group = core
        .core()
        .create_seed_group(&opened, SHORT, seeds)
        .unwrap();
    let end = core
        .core()
        .run_seed_group(
            &opened,
            &group.group_id,
            &GroupRunOptions::default(),
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(end, GroupEnd::Finished);
    SeedGroupId::new(group.group_id)
}

fn choice(split: &str) -> EvaluationChoice {
    EvaluationChoice {
        step: None,
        dataset_file: Some(DATA.to_owned()),
        split: split.to_owned(),
    }
}

#[test]
fn the_runs_of_a_group_are_listed_and_measured_on_data_they_have_not_seen() {
    let scratch = Scratch::new("evaluate-group");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let task = TaskContext::detached();
    assert!(core.seed_groups(&project, &task).unwrap().is_empty());
    let id = finished_group(&core, &project, &[1, 2, 3]);

    assert_eq!(
        core.seed_groups(&project, &task).unwrap(),
        std::slice::from_ref(&id)
    );
    let group = core.seed_group(&project, &id, &task).unwrap();
    assert_eq!(group.group, id);
    assert_eq!(group.graph, "graphs/main.json");
    assert_eq!(group.steps, 2);
    assert!(group.is_finished());
    let seeds: Vec<u64> = group.members.iter().map(|member| member.seed).collect();
    assert_eq!(seeds, [1, 2, 3]);

    let mut losses = Vec::new();
    for member in &group.members {
        let run = member.run.as_ref().unwrap();
        assert_eq!(run.state, RunState::Finished);
        assert_eq!(run.graph.as_deref(), Some("graphs/main.json"));
        assert_eq!(run.seed, Some(member.seed));
        let info = core
            .evaluate_run(&project, &run.run, &choice("validation"), &task)
            .unwrap();
        assert_eq!(info.run, run.run);
        assert_eq!(info.step, 2);
        assert_eq!(info.split, "validation");
        assert!(!info.trained_on);
        assert!(!info.other_data);
        assert!(info.sequences > 0);
        assert!(info.loss.is_finite() && info.loss > 0.0);
        losses.push(info.loss);
        // An earlier checkpoint, and the data the run learned from.
        let early = EvaluationChoice {
            step: Some(1),
            ..choice("train")
        };
        let early = core
            .evaluate_run(&project, &run.run, &early, &task)
            .unwrap();
        assert_eq!(early.step, 1);
        assert!(early.trained_on);
    }
    // Another seed is another model.
    assert_ne!(losses[0], losses[1]);
    assert_ne!(losses[1], losses[2]);
}

#[test]
fn a_measurement_is_no_short_order_and_says_what_is_wrong() {
    let scratch = Scratch::new("evaluate-refused");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let id = finished_group(&core, &project, &[5]);
    let task = TaskContext::detached();
    let group = core.seed_group(&project, &id, &task).unwrap();
    let run = group.members[0].run.as_ref().unwrap().run.clone();

    // A core that gives a short order no time at all still measures the run.
    let hasty = LiveCore::new(CoreConfig {
        settings: scratch.path("home"),
        hardware: Hardware { memory_mib: 8_192 },
        worker: WorkerProgram::new(worker()),
        times: WorkerTimes {
            answer: Duration::ZERO,
            ..TIMES
        },
    });
    let info = hasty
        .evaluate_run(&project, &run, &choice("validation"), &task)
        .unwrap();
    assert_eq!(info.step, 2);

    let refused = core
        .evaluate_run(&project, &run, &choice("test"), &task)
        .unwrap_err();
    assert_eq!(refused.code, "EL-CORE-121", "{}", refused.message);
    let missing = EvaluationChoice {
        step: Some(9),
        ..choice("validation")
    };
    let missing = core
        .evaluate_run(&project, &run, &missing, &task)
        .unwrap_err();
    assert_eq!(missing.code, "EL-CORE-122", "{}", missing.message);
    let unknown = core
        .seed_group(&project, &SeedGroupId::new("group-none"), &task)
        .unwrap_err();
    assert_eq!(unknown.code, "EL-CORE-105", "{}", unknown.message);
    let without_worker = LiveCore::new(CoreConfig {
        settings: scratch.path("home"),
        hardware: Hardware { memory_mib: 8_192 },
        worker: WorkerProgram::new(scratch.path("private").join("missing-worker.exe")),
        times: TIMES,
    });
    let not_started = without_worker
        .evaluate_run(&project, &run, &choice("validation"), &task)
        .unwrap_err();
    assert_eq!(not_started.code, "EL-CORE-009", "{}", not_started.message);
    // None of them names a folder of the machine.
    for failure in [&refused, &missing, &unknown, &not_started] {
        assert!(
            !failure.message.contains("evaluate-refused"),
            "{}",
            failure.message
        );
    }

    let cancelled = TaskContext::detached();
    cancelled.cancel();
    let ended = core
        .evaluate_run(&project, &run, &choice("validation"), &cancelled)
        .unwrap_err();
    assert!(ended.is_cancelled(), "{ended:?}");
}
