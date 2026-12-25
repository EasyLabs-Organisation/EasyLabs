//! Runs of the core on an SSH machine, from the click to the last file: the real core, the
//! real worker, and the test double of `ssh` between them.

mod common;

use common::{
    TempDir, limits,
    ssh::{Lab, WORK_DIR, real_worker},
};
use easylabs_core::{
    Agreed, Core, CoreConfig, Elsewhere, JobEnd, JobHandle, JobMessage, Left, MachineNews,
    MachineReport, Project, RunOptions, RunState, RunSummary, WorkerProgram, WorkerTimes,
};
use easylabs_ir::{Event, EventLog, Hardware, Recipe, SafetyProfile};
use easylabs_remote::{
    Cancel, MachineError, RemoteLimits, RemoteMachine, RemotePath, SshRuntime, check_machine_with,
};
use serde_json::{Value, json};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// How long a test waits for something a run does.
const PATIENCE: Duration = Duration::from_secs(300);

/// A project, a core and a machine.
struct Desk {
    lab: Lab,
    dir: TempDir,
    core: Core,
    project: Project,
    recipe: Recipe,
}

impl Desk {
    fn new(name: &str, steps: u64, mut scenario: Value) -> Self {
        scenario["real_worker"] = json!(real_worker());
        let lab = Lab::with(&format!("{name}-machine"), scenario);
        let dir = TempDir::new(name);
        let core = Self::core_in(&dir);
        let project = core
            .create_project(&dir.path().join("lab"), "lab", "tiny-bytes")
            .expect("project");
        let recipe = Recipe {
            steps,
            ..core
                .load_recipe(&project, "recipes/default.json")
                .expect("recipe")
        };
        Self {
            lab,
            dir,
            core,
            project,
            recipe,
        }
    }

    /// A desk whose run goes on for much longer than it takes to connect to it a few times: every
    /// step learns from many sequences.
    fn with_long_run(name: &str) -> Self {
        let mut desk = Self::new(name, 2_000, json!({}));
        desk.project = desk
            .core
            .trust_project(&desk.project.folder, SafetyProfile::Standard)
            .expect("a project with larger batches");
        desk.recipe.batch = 512;
        desk.recipe.checkpoint_every = 25;
        desk
    }

    fn core_in(dir: &TempDir) -> Core {
        let second = Duration::from_secs(1);
        Core::new(CoreConfig {
            settings: dir.path().join("settings"),
            hardware: Hardware { memory_mib: 16_384 },
            worker: WorkerProgram::new(real_worker()),
            times: WorkerTimes {
                greeting: second * 120,
                answer: second * 120,
                silence: second * 120,
                cancel: second * 60,
                exit: second * 30,
            },
        })
    }

    /// The machine of the lab. The double starts the real program; what is sent only stands
    /// for it.
    fn machine(&self) -> Box<dyn Elsewhere> {
        self.machine_over(self.lab.roomy_runtime())
    }

    fn machine_over(&self, runtime: SshRuntime) -> Box<dyn Elsewhere> {
        let worker = self.dir.file("easylabs-worker", b"stands for the worker");
        self.machine_with(runtime, worker)
    }

    fn machine_with(&self, runtime: SshRuntime, worker: PathBuf) -> Box<dyn Elsewhere> {
        let id = runtime.machine_id().clone();
        Box::new(RemoteMachine::new(
            "Attic".to_owned(),
            Hardware { memory_mib: 16_384 },
            Box::new(runtime),
            id,
            RemotePath::new(WORK_DIR).expect("work dir"),
            worker,
        ))
    }

    /// The machine of the lab as somebody entered it anew with the folder `work_dir`: its
    /// connection has another identifier.
    fn entered_anew(&self, work_dir: &str) -> Box<dyn Elsewhere> {
        let runtime = self.lab.roomy_runtime();
        let id = runtime.machine_id().clone();
        let machine = RemoteMachine::new(
            "Attic".to_owned(),
            Hardware { memory_mib: 16_384 },
            Box::new(runtime),
            id,
            RemotePath::new(work_dir).expect("folder"),
            self.dir.file("easylabs-worker", b"stands for the worker"),
        );
        Box::new(machine.with_connection("another".to_owned()))
    }

    fn start(&self) -> JobHandle {
        self.core
            .start_run_on(
                &self.project,
                &self.recipe,
                RunOptions::default(),
                self.machine(),
                &self.agreed(),
            )
            .expect("start")
    }

    /// What the user sees before a start.
    fn agreed(&self) -> Agreed {
        Agreed {
            files: self
                .core
                .files_to_send(&self.project, &self.recipe)
                .expect("files"),
            connection: self.machine().connection().to_owned(),
        }
    }

    fn listed(&self, run: &str) -> RunSummary {
        let runs = self.core.runs(&self.project).expect("runs");
        runs.into_iter()
            .find(|summary| summary.run_id == run)
            .expect("the run is in the list")
    }

    fn log(&self, run: &str) -> Vec<Event> {
        let path = self.project.folder.join("runs").join(run);
        let bytes = std::fs::read(path.join("events.jsonl")).expect("log");
        EventLog::parse(&bytes).expect("events").events
    }

    /// The folder of the segment of `run` on the machine.
    fn place(&self, run: &str) -> PathBuf {
        let run_folder = self.project.folder.join("runs").join(run);
        let note = std::fs::read(run_folder.join("remote.json")).expect("note");
        let note: Value = serde_json::from_slice(&note).expect("JSON");
        let place = note["place"].as_str().expect("the place of the segment");
        self.lab.file(WORK_DIR).join(place)
    }

    /// Whether anything of a run lies on the machine.
    fn anything_there(&self) -> bool {
        std::fs::read_dir(self.lab.file(WORK_DIR)).is_ok_and(|mut entries| entries.next().is_some())
    }

    /// Whether the machine was ever asked to stop a run.
    fn asked_to_stop(&self) -> bool {
        let mut calls = self.lab.calls().into_iter();
        calls.any(|args| args.last().is_some_and(|line| line.contains("'cancel'")))
    }
}

/// The events of `job`, its end and what its machine did.
fn finish(job: &JobHandle) -> (Vec<Event>, JobEnd, Vec<MachineNews>) {
    let mut events = Vec::new();
    let mut news = Vec::new();
    let end = job.wait_with(&mut |message| match message {
        JobMessage::Event(event) => events.push(event.clone()),
        JobMessage::Machine(MachineReport::News(told)) => news.push(told.clone()),
        _ => {}
    });
    (events, end, news)
}

/// Reads the messages of `job` until its run reports a step, and returns the events.
fn until_a_step(job: &JobHandle) -> Vec<Event> {
    let started = Instant::now();
    let mut events = Vec::new();
    while started.elapsed() < PATIENCE {
        match job.next(Duration::from_secs(1)) {
            Some(JobMessage::Event(event)) => {
                let step = matches!(event, Event::Step { .. });
                events.push(event);
                if step {
                    return events;
                }
            }
            Some(JobMessage::Ended(end)) => panic!("the run ended before a step: {end:?}"),
            _ => {}
        }
    }
    panic!("no step came");
}

/// Waits until the run whose events the machine writes to `events` has finished there, and
/// returns what the file holds.
fn once_finished(events: &Path) -> Vec<u8> {
    let started = Instant::now();
    while started.elapsed() < PATIENCE {
        let bytes = std::fs::read(events).unwrap_or_default();
        let log = EventLog::parse(&bytes);
        if log.is_ok_and(|log| matches!(log.events.last(), Some(Event::Finished { .. }))) {
            return bytes;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the run did not finish on the machine");
}

/// Every file of the run in `folder` with the checksum of its bytes, the lock aside.
fn files_in(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("folder") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                folders.push(path);
            } else if !path.ends_with("run.lock") {
                let bytes = std::fs::read(&path).expect("file");
                files.push((path, easylabs_ir::fingerprint(&bytes)));
            }
        }
    }
    files.sort();
    files
}

fn code_of(end: &JobEnd) -> &str {
    match end {
        JobEnd::Failed(failure) => &failure.code,
        other => panic!("expected a failure, got {other:?}"),
    }
}

/// The code of what lies behind the failure `end` is, if it names one.
fn cause_of(end: &JobEnd) -> Option<&str> {
    match end {
        JobEnd::Failed(failure) => failure.cause.as_deref(),
        other => panic!("expected a failure, got {other:?}"),
    }
}

/// The step and the checksum of every checkpoint in `events`.
fn checkpoints(events: &[Event]) -> Vec<(u64, &str)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Checkpoint { step, sha256, .. } => Some((*step, sha256.as_str())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_run_on_the_machine_is_a_run_like_any_other_and_nothing_of_it_stays_there() {
    let desk = Desk::new(
        "core-run",
        30,
        json!({"counts": {"follow_cut": 2}, "follow_cut_after": 5}),
    );
    let job = desk.start();
    assert_eq!(job.machine(), Some("Attic"));
    let (events, end, news) = finish(&job);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert_eq!(desk.log(job.run_id()), events);
    let summary = desk.listed(job.run_id());
    assert_eq!(summary.state, RunState::Finished, "{:?}", summary.problem);
    let place = summary.remote.expect("the run was on a machine");
    assert_eq!(place.machine.as_deref(), Some("Attic"));
    assert_eq!(place.left, Left::Nothing);
    let folder = desk.project.folder.join("runs").join(job.run_id());
    let mut checkpoints = 0;
    for event in &events {
        if let Event::Checkpoint { file, sha256, .. } = event {
            let bytes = std::fs::read(folder.join(file)).expect("checkpoint");
            assert_eq!(&easylabs_ir::fingerprint(&bytes), sha256);
            checkpoints += 1;
        }
    }
    assert_eq!(checkpoints, 3);
    // Only the latest news waits for a slow reader, but the last one is always told.
    assert!(news.contains(&MachineNews::Clearing), "{news:?}");
    assert!(!desk.anything_there());
    assert_eq!(desk.lab.violations(), "");
}

#[test]
fn a_run_that_was_let_go_of_is_found_again_and_every_event_comes_once() {
    let desk = Desk::new("core-leave", 60, json!({}));
    let job = desk.start();
    let mut events = until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    let (more, end, _) = finish(&job);
    events.extend(more);
    assert_eq!(code_of(&end), "EL-CORE-181");
    let summary = desk.listed(job.run_id());
    assert_eq!(summary.state, RunState::Interrupted);
    assert_eq!(summary.remote.map(|place| place.left), Some(Left::Run));
    // As after a restart of the program.
    let core = Desk::core_in(&desk.dir);
    let again = core
        .reconnect_run(&desk.project, job.run_id(), desk.machine())
        .expect("reconnect");
    let (rest, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Finished, "{rest:?}");
    events.extend(rest);
    assert_eq!(desk.log(job.run_id()), events);
    assert_eq!(desk.listed(job.run_id()).state, RunState::Finished);
    assert!(!desk.anything_there());
}

/// The copy of the events is not flushed to the disk here with every event, so a power cut can
/// damage it. The machine has all of them: the copy is made anew, and the run is not lost.
#[test]
fn a_damaged_copy_of_the_events_is_read_from_the_machine_once_more() {
    let desk = Desk::new("core-copy-damaged", 60, json!({}));
    let job = desk.start();
    let mut events = until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    events.extend(finish(&job).0);
    let run = job.run_id();
    let exchange = desk.project.folder.join("runs").join(run).join("remote");
    let mut copy = std::fs::read(exchange.join("part1.jsonl")).expect("copy");
    copy[1..5].fill(0);
    std::fs::write(exchange.join("part1.jsonl"), &copy).expect("damage");
    let again = desk
        .core
        .reconnect_run(&desk.project, run, desk.machine())
        .expect("reconnect");
    let (rest, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Finished, "{rest:?}");
    events.extend(rest);
    assert_eq!(desk.log(run), events);
    assert!(!desk.anything_there());
    // Whoever wants to know what happened still finds it.
    let aside = std::fs::read(exchange.join("part1.damaged.jsonl"));
    assert_eq!(aside.expect("the damaged copy"), copy);
}

/// Marks `file` as one nobody may write to, or takes the mark away.
fn mark(file: &Path, read_only: bool) {
    let mut permissions = std::fs::metadata(file).expect("file").permissions();
    permissions.set_readonly(read_only);
    std::fs::set_permissions(file, permissions).expect("mark");
}

/// Whether that mark binds the account of this test: elsewhere than on Windows it does not
/// bind the administrator.
fn marks_bind() -> bool {
    let own = TempDir::new("core-marks");
    easylabs_ir::test_links::rights_bind(own.path())
}

/// What lets a log be written again.
type Release = Box<dyn FnOnce()>;

/// Connects to `run`, which goes on, and stops it once it has reported a new step. Then the log
/// has every step of it, each once, and nothing of it is on the machine any more.
fn takes_up_and_stops(desk: &Desk, run: &str) {
    let again = desk
        .core
        .reconnect_run(&desk.project, run, desk.machine())
        .expect("reconnect");
    until_a_step(&again);
    again.cancel();
    let (_, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Cancelled);
    let log = desk.log(run);
    let last = log.last().expect("the end of the run");
    let steps = log
        .iter()
        .filter(|event| matches!(event, Event::Step { .. }))
        .map(Event::step);
    assert!(steps.eq(1..=last.step()), "{last:?}");
    let left = desk.listed(run).remote.map(|place| place.left);
    assert_eq!(left, Some(Left::Nothing));
    assert!(!desk.anything_there());
}

/// A run was let go of, and when it is connected to again, its log here cannot be written:
/// `block` sees to that. The run is healthy and goes on there without being asked to stop, and
/// the end says why nobody follows it. Once the log can be written, connecting takes it up.
fn goes_on_while_the_log_takes_nothing(name: &str, block: impl FnOnce(&Path) -> Release) {
    let desk = Desk::with_long_run(name);
    let job = desk.start();
    until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    finish(&job);
    let run = job.run_id();
    let before = desk.log(run);
    let folder = desk.project.folder.join("runs").join(run);
    let release = block(&folder.join("events.jsonl"));
    let again = desk
        .core
        .reconnect_run(&desk.project, run, desk.machine())
        .expect("reconnect");
    let (events, end, _) = finish(&again);
    assert_eq!(code_of(&end), "EL-CORE-181", "{end:?}");
    assert_eq!(cause_of(&end), Some("EL-CORE-001"), "{end:?}");
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(desk.log(run), before);
    let summary = desk.listed(run);
    assert_eq!(summary.state, RunState::Interrupted);
    assert_eq!(summary.remote.map(|place| place.left), Some(Left::Run));
    assert!(!desk.asked_to_stop());
    release();
    takes_up_and_stops(&desk, run);
}

/// Whoever only wants to stop a run that was let go of asks for it before the machine was
/// reached. The stop does not break the connection off: it waits for it, and the run gets it.
#[test]
fn a_stop_that_comes_before_the_connection_still_reaches_the_run() {
    let desk = Desk::with_long_run("core-pause");
    let job = desk.start();
    until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    finish(&job);
    let again = desk
        .core
        .reconnect_run(&desk.project, job.run_id(), desk.machine())
        .expect("reconnect");
    again.cancel();
    let (events, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    assert!(desk.asked_to_stop());
    assert!(!desk.anything_there());
    let summary = desk.listed(job.run_id());
    assert_eq!(summary.state, RunState::Cancelled);
    assert!(summary.resumable, "{summary:?}");
}

#[test]
fn a_log_that_cannot_be_opened_here_does_not_stop_the_run_on_the_machine() {
    if !marks_bind() {
        return;
    }
    goes_on_while_the_log_takes_nothing("core-log-closed", |log| {
        let log = log.to_path_buf();
        mark(&log, true);
        Box::new(move || mark(&log, false))
    });
}

/// As on a full disk: the log is open, and no event can be added to it. On Windows a lock keeps
/// everyone from writing; elsewhere it binds only those who ask for it.
#[cfg(windows)]
#[test]
fn a_log_that_takes_no_more_events_does_not_stop_the_run_on_the_machine() {
    goes_on_while_the_log_takes_nothing("core-log-full", |log| {
        let held = std::fs::File::open(log).expect("log");
        held.lock_shared().expect("lock");
        Box::new(move || drop(held))
    });
}

/// The files of a run just started cannot be fetched, as on a full disk: something else has the
/// place of the folder for them here. The run is healthy, so it goes on, and once there is room,
/// connecting brings what it has saved.
#[test]
fn a_run_whose_files_find_no_room_here_goes_on_on_the_machine() {
    let desk = Desk::with_long_run("core-no-room");
    let job = desk.start();
    until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    finish(&job);
    let run = job.run_id();
    let staging = desk.project.folder.join("runs").join(run).join("staging");
    std::fs::remove_dir_all(&staging).expect("the folder for what is fetched");
    std::fs::write(&staging, b"in the way").expect("a file in its place");
    let again = desk
        .core
        .reconnect_run(&desk.project, run, desk.machine())
        .expect("reconnect");
    let (events, end, _) = finish(&again);
    assert_eq!(code_of(&end), "EL-CORE-181", "{events:?}");
    assert_eq!(cause_of(&end), Some("EL-REMOTE-033"), "{end:?}");
    assert!(checkpoints(&events).is_empty(), "{events:?}");
    let left = desk.listed(run).remote.map(|place| place.left);
    assert_eq!(left, Some(Left::Run));
    assert!(!desk.asked_to_stop());
    std::fs::remove_file(&staging).expect("room again");
    takes_up_and_stops(&desk, run);
    assert!(!checkpoints(&desk.log(run)).is_empty());
}

/// This computer stopped after everything was fetched and before the log had it, and then the
/// folder on the machine was removed. What was fetched is all there is, so it waits until the log
/// can take it.
#[test]
fn what_was_fetched_is_kept_when_its_folder_on_the_machine_is_gone() {
    if !marks_bind() {
        return;
    }
    let desk = Desk::new("core-fetched", 60, json!({}));
    let job = desk.start();
    until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    finish(&job);
    let run = job.run_id();
    let connect = || {
        let again = desk
            .core
            .reconnect_run(&desk.project, run, desk.machine())
            .expect("reconnect");
        finish(&again).1
    };
    let left = || desk.listed(run).remote.map(|place| place.left);
    let folder = desk.project.folder.join("runs").join(run);
    let place = desk.place(run);
    let there = place.join("project").join("runs").join(run);
    let fetched = once_finished(&there.join("events.jsonl"));
    std::fs::write(folder.join("remote").join("part1.jsonl"), &fetched).expect("events");
    std::fs::create_dir_all(folder.join("staging")).expect("the folder for what is fetched");
    for entry in std::fs::read_dir(there.join("staging")).expect("files") {
        let entry = entry.expect("file");
        let target = folder.join("staging").join(entry.file_name());
        std::fs::copy(entry.path(), target).expect("fetch");
    }
    let started = Instant::now();
    while place.exists() {
        // The process of the run may still hold its folder open.
        let _ = std::fs::remove_dir_all(&place);
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(50));
    }
    let log = folder.join("events.jsonl");
    mark(&log, true);
    assert_eq!(code_of(&connect()), "EL-CORE-001");
    assert_eq!(left(), Some(Left::Files), "the run has not taken it yet");
    mark(&log, false);
    assert_eq!(connect(), JobEnd::Finished);
    let computed = EventLog::parse(&fetched).expect("events").events;
    let here = desk.log(run);
    assert!(!checkpoints(&here).is_empty(), "{here:?}");
    assert_eq!(checkpoints(&here), checkpoints(&computed));
    // Nothing is missing here any more, but nobody knows where the folder went.
    assert_eq!(left(), Some(Left::Files));
}

/// Everything of a run was fetched, and before the log had it, the folder where fetched files wait
/// for their names was emptied, as an export of the run does. The machine still has all of them, so
/// connecting fetches what is gone once more, and every event comes once.
#[test]
fn what_was_fetched_and_is_gone_here_is_fetched_once_more() {
    let desk = Desk::new("core-fetched-gone", 60, json!({}));
    let job = desk.start();
    let mut events = until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    events.extend(finish(&job).0);
    let run = job.run_id();
    let there = desk.place(run).join("project").join("runs").join(run);
    let reported = once_finished(&there.join("events.jsonl"));
    let folder = desk.project.folder.join("runs").join(run);
    let exchange = folder.join("remote");
    std::fs::write(exchange.join("part1.jsonl"), &reported).expect("events");
    std::fs::remove_dir_all(folder.join("staging")).expect("the folder for what is fetched");
    let again = desk
        .core
        .reconnect_run(&desk.project, run, desk.machine())
        .expect("reconnect");
    let (rest, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Finished, "{rest:?}");
    events.extend(rest);
    assert_eq!(desk.log(run), events);
    let computed = EventLog::parse(&reported).expect("events").events;
    assert_eq!(checkpoints(&events), checkpoints(&computed));
    let copy = std::fs::read(exchange.join("part1.jsonl")).expect("copy");
    assert!(copy == reported, "the copy is not what the machine wrote");
    assert!(!desk.anything_there());
}

#[test]
fn a_cancel_stops_the_run_on_the_machine_and_it_goes_on_here() {
    let desk = Desk::new("core-cancel", 2_000, json!({}));
    let job = desk.start();
    until_a_step(&job);
    job.cancel();
    let (_, end, _) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled);
    assert!(!desk.anything_there());
    let summary = desk.listed(job.run_id());
    assert_eq!(summary.state, RunState::Cancelled);
    assert!(summary.resumable, "{summary:?}");
    let reached = summary.checkpoint_step.expect("a checkpoint came over");
    let options = RunOptions {
        stop_after: Some(reached + 2),
        ..RunOptions::default()
    };
    let here = desk
        .core
        .resume_run(&desk.project, job.run_id(), options)
        .expect("resume");
    let (events, end, _) = finish(&here);
    assert_eq!(end, JobEnd::Cancelled, "stopped after two more steps");
    let steps: Vec<u64> = events
        .iter()
        .filter(|event| matches!(event, Event::Step { .. }))
        .map(Event::step)
        .collect();
    assert_eq!(steps, [reached + 1, reached + 2], "{events:?}");
}

/// The run is over and everything of it is here, but its folder is not on the machine: somebody
/// removed it, or it lies on a disk that is missing. EasyLabs did not remove it and does not say
/// so; whoever knows that it is gone gives the run up there.
#[test]
fn a_folder_that_is_missing_on_the_machine_does_not_count_as_removed() {
    let desk = Desk::new("core-gone", 2_000, json!({}));
    let job = desk.start();
    until_a_step(&job);
    job.cancel();
    finish(&job);
    let run = job.run_id();
    // The note of a program that ended before it learned that the run was over.
    let folder = desk.project.folder.join("runs").join(run);
    let note = folder.join("remote.json");
    let text = std::fs::read_to_string(&note).expect("note");
    std::fs::write(&note, text.replace("\"nothing\"", "\"run\"")).expect("note");
    let left = || desk.listed(run).remote.map(|place| place.left);
    for _ in 0..2 {
        let again = desk
            .core
            .reconnect_run(&desk.project, run, desk.machine())
            .expect("reconnect");
        assert_eq!(code_of(&finish(&again).1), "EL-REMOTE-123");
        assert_eq!(left(), Some(Left::Files));
    }
    desk.core
        .give_up_run(&desk.project, run)
        .expect("given up there");
    assert_eq!(left(), Some(Left::Nothing));
}

#[test]
fn what_keeps_a_run_from_starting_is_named_and_leaves_no_run_behind() {
    let desk = Desk::new("core-refused", 30, json!({"auth": "rejected"}));
    let (events, end, _) = finish(&desk.start());
    assert_eq!(code_of(&end), "EL-REMOTE-104", "{events:?}");
    assert!(desk.core.runs(&desk.project).expect("runs").is_empty());
    // Without the worker nothing is asked of the machine.
    let calls = desk.lab.calls().len();
    let machine = desk.machine_with(desk.lab.roomy_runtime(), desk.dir.path().join("missing"));
    let job = desk
        .core
        .start_run_on(
            &desk.project,
            &desk.recipe,
            RunOptions::default(),
            machine,
            &desk.agreed(),
        )
        .expect("start");
    let (_, end, _) = finish(&job);
    assert_eq!(code_of(&end), "EL-REMOTE-117");
    assert_eq!(desk.lab.calls().len(), calls);
}

/// A file of the project disappears before it was sent. Nothing computes on the machine yet, so
/// the failure does not say that the run goes on there, and nothing of it stays.
#[test]
fn a_file_that_is_missing_here_before_the_start_leaves_no_run_behind() {
    let held = json!({"hold_call": 1, "hold_then": "go on"});
    let desk = Desk::new("core-file-gone", 30, held);
    let job = desk.start();
    let started = Instant::now();
    while !desk.lab.home.join("held.txt").exists() {
        assert!(started.elapsed() < PATIENCE, "nothing was asked");
        std::thread::sleep(Duration::from_millis(5));
    }
    let data = desk.project.folder.join("data").join("tiny");
    std::fs::remove_file(data.join("train.txt")).expect("the data of the project");
    std::fs::write(desk.lab.home.join("release.txt"), "go").expect("release the call");
    let (events, end, _) = finish(&job);
    assert_eq!(code_of(&end), "EL-REMOTE-033", "{events:?}");
    assert!(desk.core.runs(&desk.project).expect("runs").is_empty());
    assert!(!desk.anything_there());
}

#[test]
fn a_check_says_what_the_machine_has_and_whether_runs_can_be_computed_there() {
    let lab = Lab::with("check", json!({"gpu": "Tesla T4"}));
    let check = check_machine_with(&mut lab.runtime(), &Cancel::new()).expect("check");
    assert_eq!((&*check.system, &*check.architecture), ("Linux", "x86_64"));
    // The container of the simulated machine may use less than there is.
    assert_eq!(check.memory_mib, 2_048);
    assert_eq!(check.cards.len(), 1);
    assert_eq!(check.cards[0].name, "Tesla T4");
    assert!(check.at_unix > 1_700_000_000);
    lab.set(json!({"system": "mac"}));
    let error = check_machine_with(&mut lab.runtime(), &Cancel::new()).expect_err("a Mac");
    assert!(matches!(error, MachineError::Unfit { .. }), "{error}");
    assert_eq!(error.code(), "EL-REMOTE-116");
    assert!(error.to_string().contains("Darwin"), "{error}");
}

#[test]
fn the_check_finds_the_limit_of_a_container_of_the_older_kind() {
    let lab = Lab::with("check-older", json!({"older_container": true}));
    let check = check_machine_with(&mut lab.runtime(), &Cancel::new()).expect("check");
    assert_eq!(check.memory_mib, 3_072);
    assert_eq!(lab.violations(), "");
}

/// In place of its cards a driver that is broken has its program say a sentence and end with any
/// code. The machine can compute all the same.
#[test]
fn a_driver_that_does_not_answer_does_not_fail_the_check() {
    let lost = "Unable to determine the device handle for GPU 0000:01:00.0: Unknown Error\n";
    let one_of_two = "0, Tesla T4, 3000, 15360, 88, 61\n1, Tesla T4, [Unknown Error], \
                      [Unknown Error], [Unknown Error], [Unknown Error]\n";
    for (scenario, cards, silent) in [
        (json!({}), 0, false),
        (json!({"gpu": "Tesla T4"}), 1, false),
        (json!({"gpu_broken": true}), 0, true),
        // The code `ssh` ends with when the connection fails.
        (json!({"smi_says": lost, "smi_code": 255}), 0, true),
        (json!({"smi_says": "No devices were found\n"}), 0, true),
        (json!({"smi_says": one_of_two}), 1, false),
    ] {
        let lab = Lab::with("check-driver", scenario.clone());
        let check = check_machine_with(&mut lab.runtime(), &Cancel::new())
            .unwrap_or_else(|error| panic!("{scenario}: {error}"));
        assert_eq!(check.cards.len(), cards, "{scenario}");
        assert_eq!(check.silent_driver, silent, "{scenario}");
        assert_eq!(check.memory_mib, 2_048, "{scenario}");
        assert_eq!(lab.violations(), "", "{scenario}");
    }
}

#[test]
fn a_driver_that_hangs_is_asked_once_and_does_not_fail_the_check() {
    let lab = Lab::with("check-hangs", json!({"smi_hangs": true}));
    let keeper = lab.keep_silence(limits().request_timeout);
    let check = check_machine_with(&mut lab.runtime(), &Cancel::new()).expect("check");
    assert!(check.cards.is_empty() && check.silent_driver, "{check:?}");
    assert_eq!(check.memory_mib, 2_048);
    assert_eq!(keeper.stop(), 1);
}

#[test]
fn a_run_is_not_given_up_because_the_machine_was_given_another_folder() {
    let desk = Desk::new("core-moved", 60, json!({}));
    let job = desk.start();
    until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    finish(&job);
    // The user changed the folder in the settings; the name of the machine stays.
    let runtime = desk.lab.roomy_runtime();
    let id = runtime.machine_id().clone();
    let moved = Box::new(RemoteMachine::new(
        "Attic".to_owned(),
        Hardware { memory_mib: 16_384 },
        Box::new(runtime),
        id,
        RemotePath::new("/home/anna/other").expect("folder"),
        desk.dir.file("easylabs-worker", b"stands for the worker"),
    ));
    if let Ok(again) = desk.core.reconnect_run(&desk.project, job.run_id(), moved) {
        finish(&again);
    }
    assert!(desk.anything_there(), "the run is where it was sent");
    let summary = desk.listed(job.run_id());
    assert_eq!(summary.remote.map(|place| place.left), Some(Left::Run));
    assert_eq!(summary.state, RunState::Interrupted);
}

#[test]
fn a_connection_with_another_identifier_is_refused_before_anything_is_asked() {
    let desk = Desk::new("core-other-way", 60, json!({}));
    let job = desk.start();
    until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    finish(&job);
    let other = desk.entered_anew(WORK_DIR);
    let calls = desk.lab.calls().len();
    let refused = desk.core.reconnect_run(&desk.project, job.run_id(), other);
    assert_eq!(refused.expect_err("refused").code(), "EL-CORE-185");
    assert_eq!(desk.lab.calls().len(), calls);
}

/// The user says that it is the same machine, and the folder of the run is there, which proves
/// it: the run goes on, every event comes once, and nothing of it stays on the machine.
#[test]
fn the_folder_of_the_run_proves_the_machine_over_another_connection() {
    let desk = Desk::new("core-same-machine", 60, json!({}));
    let job = desk.start();
    let mut events = until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    events.extend(finish(&job).0);
    let run = job.run_id();
    let again = desk
        .core
        .reconnect_run_same_machine(&desk.project, run, desk.entered_anew(WORK_DIR))
        .expect("connect");
    let (rest, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Finished, "{rest:?}");
    events.extend(rest);
    assert_eq!(desk.log(run), events);
    let left = desk.listed(run).remote.map(|place| place.left);
    assert_eq!(left, Some(Left::Nothing));
    assert!(!desk.anything_there());
    assert_eq!(desk.lab.violations(), "");
}

/// The user says that it is the same machine, and the folder of the run is not where the new
/// connection leads, or that connection leads nowhere. Nothing but the system of the machine and
/// the folder is asked for, and nothing changes, here or there: the connection the run was sent
/// over still finds it.
#[test]
fn a_machine_without_the_folder_of_the_run_changes_nothing() {
    let desk = Desk::new("core-not-there", 60, json!({}));
    let job = desk.start();
    until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    finish(&job);
    let run = job.run_id();
    let folder = desk.project.folder.join("runs").join(run);
    let before = files_in(&folder);
    let place = desk.place(run);
    let place = place.file_name().and_then(OsStr::to_str).expect("a name");
    let proves_nothing = |work_dir: &str, cause: &str, lines: &[&str]| {
        let calls = desk.lab.calls().len();
        let asked = desk
            .core
            .reconnect_run_same_machine(&desk.project, run, desk.entered_anew(work_dir))
            .expect("connect");
        let (events, end, _) = finish(&asked);
        assert!(events.is_empty(), "{cause}: {events:?}");
        let JobEnd::Failed(failure) = &end else {
            panic!("{cause}: {end:?}");
        };
        // The run may go on where it is, and this is why there is no connection to it.
        assert_eq!(failure.code, "EL-CORE-181", "{failure}");
        assert_eq!(failure.cause.as_deref(), Some(cause), "{failure}");
        assert_eq!(files_in(&folder), before, "{cause}");
        let sent = desk.lab.calls().split_off(calls);
        let sent: Vec<&str> = sent
            .iter()
            .filter_map(|call| call.last().map(String::as_str))
            .collect();
        assert_eq!(sent, lines, "{cause}: what was asked there");
    };
    // Every new connection asks for the system first: its answer shows that the shell there
    // reads a command as it is meant.
    let system = "'uname' '-sm'";
    let other = "/home/anna/other";
    let whether_there = format!("'chmod' '700' '{other}/{place}'");
    proves_nothing(other, "EL-REMOTE-124", &[system, &whether_there]);
    assert!(!desk.lab.file(other).exists());
    let working = json!({"real_worker": real_worker()});
    desk.lab.set(json!({"auth": "rejected"}));
    proves_nothing(WORK_DIR, "EL-REMOTE-104", &[system]);
    desk.lab.set(working);
    let again = desk
        .core
        .reconnect_run(&desk.project, run, desk.machine())
        .expect("reconnect");
    assert_eq!(finish(&again).1, JobEnd::Finished);
}

#[test]
fn a_machine_that_is_gone_for_good_does_not_end_the_run() {
    let desk = Desk::new("core-lost", 60, json!({}));
    let job = desk.start();
    until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    finish(&job);
    // The same address, but nothing of the run is there any more.
    let elsewhere = desk.lab.file("/home/anna/away");
    let started = Instant::now();
    while std::fs::rename(desk.lab.file(WORK_DIR), &elsewhere).is_err() {
        // The worker still holds its folder open.
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(50));
    }
    let again = desk
        .core
        .reconnect_run(&desk.project, job.run_id(), desk.machine())
        .expect("reconnect");
    let (_, end, _) = finish(&again);
    assert_eq!(code_of(&end), "EL-CORE-181", "{end:?}");
    let summary = desk.listed(job.run_id());
    assert_eq!(summary.state, RunState::Interrupted);
    assert_eq!(summary.remote.map(|place| place.left), Some(Left::Run));
}

/// The machine lost its power while the run was let go of. The last steps it had reported were
/// not on its disk yet, so its event file is shorter than the copy of it here. The run is over,
/// and everything the machine has of it is here: nothing holds the run any more.
#[test]
fn a_run_whose_machine_lost_its_last_steps_in_a_power_cut_is_free_again() {
    let desk = Desk::new("core-power-cut", 60, json!({}));
    let job = desk.start();
    until_a_step(&job);
    assert!(desk.core.leave_job(job.job()).expect("a job"));
    finish(&job);
    let run = job.run_id();
    let there = desk.place(run).join("project").join("runs").join(run);
    once_finished(&there.join("events.jsonl"));
    let started = Instant::now();
    let alive = there.join("remote.alive");
    while std::fs::File::open(&alive)
        .expect("the lock of the run")
        .try_lock_shared()
        .is_err()
    {
        // Its process has written the last event and is about to end.
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(20));
    }
    let folder = desk.project.folder.join("runs").join(run);
    let read = std::fs::read(folder.join("remote").join("part1.jsonl")).expect("copy");
    std::fs::write(there.join("events.jsonl"), &read[..read.len() - 5]).expect("power cut");
    let again = desk
        .core
        .reconnect_run(&desk.project, run, desk.machine())
        .expect("reconnect");
    let (events, end, _) = finish(&again);
    assert_eq!(code_of(&end), "EL-CORE-182", "{events:?}");
    let left = desk.listed(run).remote.map(|place| place.left);
    assert_eq!(left, Some(Left::Nothing));
    assert!(!desk.anything_there());
}

/// The connection was lost before the machine had said anything of the run, and the run went on
/// there to its end. Whatever then keeps its events from coming, all of it is there only: it
/// stays, and the first connection without trouble brings it.
#[test]
fn a_run_nothing_was_heard_of_stays_there_until_its_events_are_here() {
    let desk = Desk::new(
        "core-unheard",
        30,
        json!({"counts": {"follow_lost": 1_000}}),
    );
    let job = desk.start();
    let run = job.run_id();
    let (events, end, _) = finish(&job);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(code_of(&end), "EL-CORE-181");
    // From now on the connection holds.
    desk.lab.set(json!({"real_worker": real_worker()}));
    std::fs::remove_dir_all(desk.lab.home.join("state")).expect("the counters");
    let place = desk.place(run);
    let events_there = place
        .join("project")
        .join("runs")
        .join(run)
        .join("events.jsonl");
    let computed = once_finished(&events_there);
    let stays = |trouble: &str, machine: Box<dyn Elsewhere>| {
        let again = desk
            .core
            .reconnect_run(&desk.project, run, machine)
            .expect("reconnect");
        let (events, end, _) = finish(&again);
        assert!(events.is_empty(), "{trouble}: {events:?}");
        assert!(
            events_there.is_file(),
            "{trouble}: what it computed is gone"
        );
        assert_eq!(code_of(&end), "EL-CORE-181", "{trouble}");
        let left = desk.listed(run).remote.map(|place| place.left);
        assert_eq!(left, Some(Left::Run), "{trouble}");
    };
    // The copy of the events here cannot grow, as on a full disk.
    let no_room = RemoteLimits {
        max_transfer_bytes: 10,
        ..limits()
    };
    let cramped = desk.machine_over(desk.lab.runtime_with(no_room));
    stays("no room here", cramped);
    // The worker there refuses its event file, although it is there.
    std::fs::write(&events_there, b"\xff\n").expect("damage");
    stays("events the worker cannot read", desk.machine());
    std::fs::write(&events_there, &computed).expect("repair");
    // Something there tidies up old programs.
    let (worker, aside) = (place.join("easylabs-worker"), place.join("aside"));
    std::fs::rename(&worker, &aside).expect("no worker");
    stays("no worker", desk.machine());
    std::fs::rename(&aside, &worker).expect("the worker again");
    let again = desk
        .core
        .reconnect_run(&desk.project, run, desk.machine())
        .expect("reconnect");
    let (events, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert_eq!(desk.log(run), events);
    assert!(!desk.anything_there());
}

/// The connection was lost between sending the files and starting the run, and it stayed unknown
/// whether the run began. It did not, so connecting clears the machine and forgets the run.
#[test]
fn a_run_that_never_began_there_is_cleared_and_forgotten() {
    let desk = Desk::new(
        "core-never-began",
        30,
        json!({"counts": {"start_cut": 1, "cancel_lost": 1}}),
    );
    let job = desk.start();
    let (events, end, _) = finish(&job);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(code_of(&end), "EL-CORE-181");
    assert!(desk.anything_there());
    let again = desk
        .core
        .reconnect_run(&desk.project, job.run_id(), desk.machine())
        .expect("reconnect");
    let (_, end, _) = finish(&again);
    assert_eq!(code_of(&end), "EL-REMOTE-119");
    assert!(!desk.anything_there());
    assert!(desk.core.runs(&desk.project).expect("runs").is_empty());
}

/// The run is refused on the machine, as one for a graphics card where there is none: here its
/// data are not those of the order. The core ends the job with the first word about it, while the
/// connection is still being closed, and nothing of the run is worth connecting for again.
#[test]
fn a_run_that_fails_there_before_its_first_step_is_cleared_and_forgotten() {
    let desk = Desk::new(
        "core-fails-early",
        30,
        json!({"spoils_data": true, "closes_after_ms": 2_000}),
    );
    let (events, end, news) = finish(&desk.start());
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(code_of(&end), "EL-IR-314", "{end:?}");
    assert!(!desk.anything_there(), "{news:?}");
    assert_eq!(news.last(), Some(&MachineNews::Clearing), "{news:?}");
    assert!(!desk.asked_to_stop(), "a run that is over has no stop");
    let runs = desk.core.runs(&desk.project).expect("runs");
    assert!(runs.is_empty(), "{runs:?}");
}

#[test]
fn a_worker_that_cannot_run_on_the_machine_leaves_no_run_that_is_never_free_again() {
    let desk = Desk::new("core-no-exec", 30, json!({}));
    // Every call of the worker ends with 126, as on a disk that starts no programs.
    let nowhere = desk.dir.path().join("no-such-worker");
    desk.lab.set(json!({"real_worker": nowhere}));
    let (events, end, _) = finish(&desk.start());
    assert!(matches!(end, JobEnd::Failed(_)), "{events:?}");
    assert_ne!(code_of(&end), "EL-CORE-181", "nothing computes there");
    assert_eq!(code_of(&end), "EL-REMOTE-122");
    assert!(desk.core.runs(&desk.project).expect("runs").is_empty());
    assert!(!desk.anything_there());
}

/// The machine finds the worker and may run it, but its system ends it before the first word: with
/// 1 if a library there is too old, with 127 if one is missing, and with 132 if the processor does
/// not know an instruction.
#[test]
fn a_worker_the_system_there_cannot_load_leaves_no_run_that_is_never_free_again() {
    for code in [1, 127, 132] {
        let name = format!("core-no-load-{code}");
        let desk = Desk::new(&name, 30, json!({"worker_ends_with": code}));
        let (events, end, _) = finish(&desk.start());
        assert_eq!(code_of(&end), "EL-REMOTE-122", "{code}: {events:?}");
        let runs = desk.core.runs(&desk.project).expect("runs");
        assert!(runs.is_empty(), "{code}: {runs:?}");
        assert!(!desk.anything_there(), "{code}");
    }
}

#[test]
fn a_machine_that_names_a_file_outside_of_staging_puts_nothing_into_the_run() {
    let desk = Desk::new("core-wrong-folder", 30, json!({"wrong_folder": true}));
    let job = desk.start();
    let (_, end, _) = finish(&job);
    assert!(matches!(end, JobEnd::Failed(_)), "{end:?}");
    let folder = desk.project.folder.join("runs").join(job.run_id());
    assert!(
        !folder.join("files").join("x").exists(),
        "a file the machine chose the place of lies in the run"
    );
    let summary = desk.listed(job.run_id());
    assert_eq!(summary.state, RunState::Failed, "{:?}", summary.problem);
}

/// What the advice of the error says: once the cause is gone, connecting brings what the machine
/// still has, and then the run goes on from its last checkpoint.
#[test]
fn a_run_stopped_on_the_machine_is_connected_to_and_then_continued() {
    let desk = Desk::new("core-stopped", 2_000, json!({"wrong_folder": true}));
    let job = desk.start();
    let run = job.run_id();
    let (_, end, _) = finish(&job);
    assert_eq!(code_of(&end), "EL-REMOTE-053");
    let stopped = desk.listed(run);
    assert_eq!(stopped.checkpoint_step, None);
    assert_eq!(stopped.remote.map(|place| place.left), Some(Left::Files));
    // The machine names its files as it should from now on.
    desk.lab.set(json!({"real_worker": real_worker()}));
    let again = desk
        .core
        .reconnect_run(&desk.project, run, desk.machine())
        .expect("reconnect");
    let (events, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    assert!(!desk.anything_there());
    let fetched = desk.listed(run);
    assert!(fetched.resumable, "{fetched:?}");
    let reached = fetched.checkpoint_step.expect("a checkpoint came over");
    let options = RunOptions {
        stop_after: Some(reached + 1),
        ..RunOptions::default()
    };
    let here = desk
        .core
        .resume_run(&desk.project, run, options)
        .expect("resume");
    let (events, _, _) = finish(&here);
    let first = events
        .iter()
        .find(|event| matches!(event, Event::Step { .. }));
    assert_eq!(first.map(Event::step), Some(reached + 1), "{events:?}");
}
