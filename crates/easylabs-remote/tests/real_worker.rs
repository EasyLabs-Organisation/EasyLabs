//! A whole run on an SSH machine with the real worker: the test double of `ssh` starts the
//! program `easylabs-worker` of this computer in the folder that stands for the machine.
//!
//! The worker is the program next to the test double; `cargo test --workspace` builds it.

mod common;

use common::{
    TempDir, remote,
    ssh::{LARGEST, Lab, WORK_DIR, real_worker},
};
use easylabs_core::{
    Core, CoreConfig, SegmentOrder, WorkerProgram, WorkerTimes, protocol::TrainJob,
};
use easylabs_ir::{
    DatasetManifest, EngineInfo, Event, EventLog, Graph, Hardware, JsonFile, Recipe, RunStatus,
    SafetyProfile,
};
use easylabs_remote::{
    Cancel, FollowSettings, RunObserver, RunPhase, RunPlan, Upload, follow_run, remove_run,
    run_remote,
};
use serde_json::json;
use std::{path::PathBuf, time::Duration};

/// The plan of a run of `steps` steps of the template `tiny-bytes`, with its files in `dir`.
fn plan(dir: &TempDir, steps: u64) -> RunPlan {
    let second = Duration::from_secs(1);
    let times = WorkerTimes {
        greeting: second * 120,
        answer: second * 120,
        silence: second * 120,
        cancel: second * 60,
        exit: second * 30,
    };
    let core = Core::new(CoreConfig {
        settings: dir.path().join("settings"),
        hardware: Hardware { memory_mib: 16_384 },
        worker: WorkerProgram::new(real_worker()),
        times,
    });
    let project = core
        .create_project(&dir.path().join("lab"), "lab", "tiny-bytes")
        .expect("project");
    let read = |file: &str| std::fs::read(project.folder.join(file)).expect("file of the project");
    let recipe = Recipe {
        steps,
        ..core
            .load_recipe(&project, "recipes/default.json")
            .expect("recipe")
    };
    let (graph, data) = (read(&recipe.graph), read(&recipe.data));
    let dataset = DatasetManifest::from_json(&data).expect("dataset");
    let job = TrainJob {
        project: project.folder.clone(),
        run_folder: "runs/r1".to_owned(),
        run_id: "r1".to_owned(),
        recipe_sha256: recipe.fingerprint().expect("recipe"),
        graph_sha256: Graph::from_json(&graph)
            .and_then(|graph| graph.fingerprint())
            .expect("graph"),
        dataset_sha256: dataset.fingerprint().expect("dataset"),
        blocks: Vec::new(),
        limits: SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 }),
        staging_folder: "staging".to_owned(),
        resume: None,
        start: None,
        stop_after: None,
    };
    let folder = format!("{WORK_DIR}/x1");
    let run_dir = format!("{folder}/lab/runs/r1");
    let upload = |local: PathBuf, path: String| Upload {
        local,
        remote: remote(&path),
    };
    let order = SegmentOrder::new(&job, &times).to_json().expect("order");
    let recipe = recipe.to_json().expect("recipe");
    let mut files: Vec<Upload> = [
        ("job.json", &order),
        ("recipe.json", &recipe),
        ("graph.json", &graph),
        ("dataset.json", &data),
    ]
    .into_iter()
    .map(|(name, bytes)| upload(dir.file(name, bytes), format!("{run_dir}/{name}")))
    .collect();
    files.extend(dataset.splits.iter().map(|split| {
        upload(
            project.folder.join(&split.file),
            format!("{folder}/lab/{}", split.file),
        )
    }));
    RunPlan {
        run_id: "r1".to_owned(),
        folder: remote(&folder),
        // The double starts the real program; what is sent only stands for it.
        worker: upload(
            dir.file("easylabs-worker", b"stands for the worker"),
            format!("{folder}/easylabs-worker"),
        ),
        files,
        job: remote(&format!("{run_dir}/job.json")),
        run_dir: remote(&run_dir),
        events: remote(&format!("{run_dir}/events.jsonl")),
        local_events: dir.path().join("events.jsonl"),
        local_checkpoints: dir.path().join("fetched"),
        only_in: None,
        max_checkpoint_bytes: LARGEST,
        max_file_bytes: LARGEST,
        follow: FollowSettings {
            heartbeat: Duration::from_millis(100),
            resources_every: Duration::from_millis(100),
        },
        max_reconnects: 3,
        cancel_grace: Duration::from_secs(60),
    }
}

#[derive(Default)]
struct Watcher {
    events: Vec<Event>,
    engine: Option<EngineInfo>,
    /// Whether the engine was known when the first event came.
    engine_first: bool,
    reconnects: usize,
    cancel_at_step: Option<(u64, Cancel)>,
}

impl RunObserver for Watcher {
    fn phase(&mut self, phase: &RunPhase) {
        self.reconnects += usize::from(matches!(phase, RunPhase::Reconnecting { .. }));
    }

    fn engine(&mut self, engine: &EngineInfo) {
        self.engine = Some(engine.clone());
    }

    fn event(&mut self, event: &Event) {
        if self.events.is_empty() {
            self.engine_first = self.engine.is_some();
        }
        self.events.push(event.clone());
        if let (Some((at, cancel)), Event::Step { step, .. }) = (&self.cancel_at_step, event)
            && step >= at
        {
            cancel.cancel();
        }
    }
}

/// The event file on the machine and its local copy hold the same bytes, and the observer got
/// every event once.
fn assert_every_event_once(lab: &Lab, plan: &RunPlan, watcher: &Watcher) {
    let there = std::fs::read(lab.file(plan.events.as_str())).expect("events of the machine");
    let here = std::fs::read(&plan.local_events).expect("local events");
    assert_eq!(
        String::from_utf8_lossy(&here),
        String::from_utf8_lossy(&there)
    );
    assert_eq!(
        EventLog::parse(&here).expect("events").events,
        watcher.events
    );
}

#[test]
fn a_real_run_survives_broken_connections_and_brings_its_checkpoints() {
    let dir = TempDir::new("real-worker");
    let lab = Lab::with(
        "real-worker-machine",
        json!({
            "real_worker": real_worker(),
            "counts": {"follow_cut": 3},
            "follow_cut_after": 5,
        }),
    );
    let plan = plan(&dir, 30);
    let mut runtime = lab.roomy_runtime();
    let machine = runtime.machine_id().clone();
    let mut watcher = Watcher::default();
    let outcome =
        run_remote(&mut runtime, &machine, &plan, &mut watcher, &Cancel::new()).expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(outcome.last_step, Some(30));
    // At least the first follow broke; another may have ended at a checkpoint before that.
    assert!(
        (1..=3).contains(&watcher.reconnects),
        "{}",
        watcher.reconnects
    );
    assert_eq!(
        watcher.engine.as_ref().map(|engine| &*engine.name),
        Some("burn")
    );
    assert!(watcher.engine_first);
    assert_every_event_once(&lab, &plan, &watcher);
    let mut checkpoints = Vec::new();
    for event in &watcher.events {
        if let Event::Checkpoint { step, file, sha256 } = event {
            let bytes = std::fs::read(plan.local_checkpoints.join(file)).expect("checkpoint");
            assert_eq!(&easylabs_ir::fingerprint(&bytes), sha256);
            checkpoints.push(*step);
        }
    }
    assert_eq!(checkpoints, [10, 20, 30]);
    // Following once more finds the end again and changes nothing.
    let mut again = Watcher::default();
    let outcome = follow_run(&mut runtime, &machine, &plan, &mut again, &Cancel::new())
        .expect("follow again");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert!(again.events.is_empty());
    remove_run(&mut runtime, &machine, &plan, &Cancel::new()).expect("removed");
    assert!(!lab.file(plan.folder.as_str()).exists());
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_cancel_reaches_the_real_run_and_its_last_checkpoint_comes_back() {
    let dir = TempDir::new("real-worker-cancel");
    let lab = Lab::with(
        "real-worker-cancel-machine",
        json!({"real_worker": real_worker()}),
    );
    let plan = plan(&dir, 2_000);
    let mut runtime = lab.roomy_runtime();
    let machine = runtime.machine_id().clone();
    let cancel = Cancel::new();
    let mut watcher = Watcher {
        cancel_at_step: Some((2, cancel.clone())),
        ..Watcher::default()
    };
    let outcome =
        run_remote(&mut runtime, &machine, &plan, &mut watcher, &cancel).expect("cancelled run");
    assert_eq!(outcome.status, RunStatus::Cancelled);
    assert_every_event_once(&lab, &plan, &watcher);
    let [
        ..,
        Event::Checkpoint {
            step: kept, file, ..
        },
        Event::Cancelled { step },
    ] = &watcher.events[..]
    else {
        panic!("{:?}", watcher.events.last());
    };
    assert_eq!(kept, step);
    assert!(plan.local_checkpoints.join(file).is_file());
}

#[test]
fn a_start_whose_answer_is_lost_leaves_nothing_running_or_lying_there() {
    let dir = TempDir::new("real-worker-start-cut");
    let lab = Lab::with(
        "real-worker-start-cut-machine",
        json!({"real_worker": real_worker(), "counts": {"start_cut": 1}}),
    );
    let plan = plan(&dir, 30);
    let mut runtime = lab.roomy_runtime();
    let machine = runtime.machine_id().clone();
    let error = run_remote(
        &mut runtime,
        &machine,
        &plan,
        &mut Watcher::default(),
        &Cancel::new(),
    )
    .expect_err("the start was cut");
    // The cancel left its mark first, so no start that is still on its way begins the run.
    assert_eq!(error.code(), "EL-REMOTE-053", "{error}");
    assert!(!lab.file(plan.folder.as_str()).exists());
}
