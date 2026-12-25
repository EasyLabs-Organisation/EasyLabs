//! The scenarios of runs another machine computes. The machine is a folder of this computer:
//! it gets copies of the files, computes with a fake worker through `compute_segment`, and its
//! connection breaks when a scenario says so.

use super::{Lab, config, failed_with, fake};
use crate::run_cases::snapshot;
use easylabs_core::{
    Agreed, AwayEnd, AwayLink, AwaySegment, Core, CoreError, Elsewhere, Failure, JobEnd, JobHandle,
    JobMessage, Left, MachineNews, MachineReport, PartKind, PartSize, RunOptions, RunState,
    RunSummary, SegmentOrder, SegmentRecord, Wish, WorkerProgram, compute_segment,
};
use easylabs_ir::{EngineInfo, Event, Hardware, JsonFile, RunManifest, RunStatus};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// How long a scenario waits for the machine.
const PATIENCE: Duration = Duration::from_secs(60);

/// A machine that is a folder.
#[derive(Debug, Clone)]
struct Nearby {
    name: &'static str,
    folder: PathBuf,
    program: WorkerProgram,
    /// The connection breaks once this many events of a call were reported.
    breaks_after: Option<usize>,
    /// When the connection breaks, the machine has stopped the run and only its files stay
    /// there, as after an event that did not fit.
    leaves_files: bool,
    /// The file in the folder of the run here whose place a folder takes, so that this computer
    /// can neither read nor write it: one that was fetched as soon as it is there, any other
    /// before the machine reports anything ([`unblock`]).
    blocks: Option<&'static str>,
    /// When the machine is asked for a run again, the note about it is kept as `remote.aside`,
    /// as a crash of this computer leaves it at this moment, and nothing is reported.
    crashes: bool,
    /// The identifier of the connection.
    connection: &'static str,
    /// How often the machine was asked for something.
    asked: Arc<AtomicUsize>,
}

/// The run on the machine: writes its events to a file and looks for the mark of a cancel.
struct Record(PathBuf);

impl SegmentRecord for Record {
    fn greeted(&mut self, engine: &EngineInfo, _process: u32) -> Result<(), CoreError> {
        fs::write(
            self.0.join("engine"),
            format!("{}\n{}", engine.name, engine.version),
        )
        .unwrap();
        Ok(())
    }

    fn event(&mut self, event: &Event) -> Result<(), CoreError> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.0.join("events.jsonl"))
            .unwrap();
        file.write_all(event.to_line().unwrap().as_bytes()).unwrap();
        Ok(())
    }

    fn cancelled(&mut self) -> bool {
        self.0.join("cancel").exists()
    }
}

impl Nearby {
    fn new(lab: &Lab, mode: &str) -> Self {
        Self {
            name: "next door",
            folder: lab.scratch.path("machine"),
            program: fake(mode),
            breaks_after: None,
            leaves_files: false,
            blocks: None,
            crashes: false,
            connection: "first",
            asked: Arc::default(),
        }
    }

    /// The same machine whose connection breaks after `events` events.
    fn breaking_after(&self, events: usize) -> Self {
        Self {
            breaks_after: Some(events),
            ..self.clone()
        }
    }

    fn boxed(&self) -> Box<dyn Elsewhere> {
        Box::new(self.clone())
    }

    fn run_folder(&self, segment: &AwaySegment) -> PathBuf {
        self.folder
            .join(&segment.place)
            .join("lab")
            .join(&segment.run_folder)
    }

    /// Says which engine computes the run, once the machine knows it.
    fn greet(&self, segment: &AwaySegment, link: &AwayLink) {
        if let Ok(engine) = fs::read_to_string(self.run_folder(segment).join("engine")) {
            let (name, version) = engine.split_once('\n').unwrap();
            link.engine(&EngineInfo {
                name: name.to_owned(),
                version: version.to_owned(),
            });
        }
    }

    /// Blocks the file that is to be blocked if `is_due` says so of it.
    fn block(&self, segment: &AwaySegment, is_due: impl Fn(&str) -> bool) {
        let Some(file) = self.blocks.filter(|file| is_due(file)) else {
            return;
        };
        let path = segment.run_path.join(file);
        if path.exists() {
            fs::rename(&path, path.with_extension("aside")).unwrap();
        }
        fs::create_dir_all(path).unwrap();
    }

    /// Every event was reported: the files go only if the core took them all.
    fn over(&self, segment: &AwaySegment, link: &AwayLink) -> AwayEnd {
        let taken = link.all_taken();
        if taken {
            fs::remove_dir_all(self.folder.join(&segment.place)).unwrap();
        }
        AwayEnd {
            failure: None,
            left: if taken { Left::Nothing } else { Left::Files },
        }
    }

    /// Reports the events of the machine from the first one that `known` does not count.
    fn follow(&self, segment: &AwaySegment, link: &AwayLink, known: usize) -> AwayEnd {
        let there = self.run_folder(segment);
        let gone_on = |reason: &str| AwayEnd {
            failure: Some(Failure::new("EL-REMOTE-055", reason)),
            left: if self.leaves_files {
                Left::Files
            } else {
                Left::Run
            },
        };
        let mut done = known;
        let started = Instant::now();
        link.news(MachineNews::Computing);
        loop {
            assert!(started.elapsed() < PATIENCE, "the machine fell silent");
            match link.wish() {
                Wish::GoOn => {}
                Wish::Stop => fs::write(there.join("cancel"), "").unwrap(),
                Wish::Leave => return gone_on("let go of"),
            }
            let text = fs::read_to_string(there.join("events.jsonl")).unwrap_or_default();
            let whole = text.rfind('\n').map_or("", |end| &text[..=end]);
            for line in whole.lines().skip(done) {
                if self.breaks_after.is_some_and(|most| done - known >= most) {
                    return gone_on("the cable is out");
                }
                self.greet(segment, link);
                let event = Event::from_line(line).unwrap();
                if let Event::Checkpoint { file, .. } | Event::File { file, .. } = &event {
                    let target = segment.run_path.join(file);
                    fs::create_dir_all(target.parent().unwrap()).unwrap();
                    fs::copy(there.join(file), target).unwrap();
                    self.block(segment, |blocked| blocked == file);
                }
                let mut copy = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&segment.events_copy)
                    .unwrap();
                copy.write_all(format!("{line}\n").as_bytes()).unwrap();
                done += 1;
                link.event(&event);
                if event.is_final() {
                    return self.over(segment, link);
                }
            }
            if self.breaks_after == Some(0) {
                return gone_on("the cable is out");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Elsewhere for Nearby {
    fn name(&self) -> &str {
        self.name
    }

    fn connection(&self) -> &str {
        self.connection
    }

    fn hardware(&self) -> Hardware {
        Hardware { memory_mib: 8_192 }
    }

    fn find(&mut self, segment: &AwaySegment, _link: &AwayLink) -> Result<(), Failure> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.folder.join(&segment.place).is_dir() {
            Ok(())
        } else {
            Err(Failure::new("EL-REMOTE-124", "the run has no folder there"))
        }
    }

    fn compute(&mut self, segment: &AwaySegment, link: &AwayLink) -> AwayEnd {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let project = self.folder.join(&segment.place).join("lab");
        for part in &segment.files {
            let target = project.join(&part.file);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            assert_eq!(fs::copy(&part.local, target).unwrap(), part.bytes);
        }
        let order = SegmentOrder::from_json(&fs::read(&segment.order).unwrap()).unwrap();
        let there = self.run_folder(segment);
        fs::create_dir_all(there.join(&order.job.staging_folder)).unwrap();
        let program = self.program.clone();
        thread::spawn(move || {
            compute_segment(&order, &project, &program, &mut Record(there)).unwrap();
        });
        self.block(segment, |file| !file.starts_with("staging/"));
        self.follow(segment, link, 0)
    }

    fn rejoin(&mut self, segment: &AwaySegment, link: &AwayLink) -> AwayEnd {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.crashes {
            let note = segment.run_path.join("remote.json");
            fs::copy(&note, note.with_extension("aside")).unwrap();
            return AwayEnd {
                failure: Some(Failure::new("EL-REMOTE-055", "this computer crashed")),
                left: Left::Run,
            };
        }
        self.block(segment, |file| !file.starts_with("staging/"));
        let copy = fs::read_to_string(&segment.events_copy).unwrap_or_default();
        let known: Vec<Event> = copy
            .lines()
            .map(|line| Event::from_line(line).unwrap())
            .collect();
        if !known.is_empty() {
            self.greet(segment, link);
        }
        for event in &known {
            link.event(event);
        }
        if known.last().is_some_and(Event::is_final) {
            return self.over(segment, link);
        }
        self.follow(segment, link, known.len())
    }

    fn clear(&mut self, segment: &AwaySegment, _link: &AwayLink) -> AwayEnd {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let place = self.folder.join(&segment.place);
        if !place.is_dir() {
            return AwayEnd {
                failure: Some(Failure::new("EL-REMOTE-123", "the run has no folder there")),
                left: Left::Files,
            };
        }
        let _ = fs::remove_dir_all(place);
        AwayEnd {
            failure: None,
            left: Left::Nothing,
        }
    }
}

/// Every event of `job`, how it ended, and how often its machine said that it computes.
fn finish(job: &JobHandle) -> (Vec<Event>, JobEnd, usize) {
    let mut events = Vec::new();
    let mut computing = 0;
    let end = job.wait_with(&mut |message| match message {
        JobMessage::Event(event) => events.push(event.clone()),
        JobMessage::Machine(MachineReport::News(MachineNews::Computing)) => computing += 1,
        JobMessage::Machine(_) => {}
        other => panic!("unexpected: {other:?}"),
    });
    (events, end, computing)
}

fn start(lab: &Lab, core: &Core, machine: &Nearby) -> JobHandle {
    core.start_run_on(
        &lab.project,
        &lab.recipe,
        RunOptions::default(),
        machine.boxed(),
        &agreed(lab, core, machine),
    )
    .unwrap()
}

/// What the user sees before a new run goes to `machine`.
fn agreed(lab: &Lab, core: &Core, machine: &Nearby) -> Agreed {
    Agreed {
        files: core.files_to_send(&lab.project, &lab.recipe).unwrap(),
        connection: machine.connection.to_owned(),
    }
}

fn listed(lab: &Lab, core: &Core, run: &str) -> RunSummary {
    core.runs(&lab.project)
        .unwrap()
        .into_iter()
        .find(|summary| summary.run_id == run)
        .unwrap()
}

/// The files below `folder`, none if it is not there.
fn anything_in(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some())
}

/// The code of what lies behind the failure `end` is, if it names one.
fn cause_of(end: &JobEnd) -> Option<&str> {
    match end {
        JobEnd::Failed(failure) => failure.cause.as_deref(),
        other => panic!("expected a failure, got {other:?}"),
    }
}

/// Reads the messages of `job` until its run reports a step.
fn until_a_step(job: &JobHandle) {
    let started = Instant::now();
    while !matches!(
        job.next(Duration::from_secs(1)),
        Some(JobMessage::Event(Event::Step { .. }))
    ) {
        assert!(started.elapsed() < PATIENCE, "no step came");
    }
}

/// Gives the file `file` of `run`, which a machine blocked, its place back.
fn unblock(lab: &Lab, run: &str, file: &str) {
    let path = lab.run_path(run).join(file);
    fs::remove_dir(&path).unwrap();
    let aside = path.with_extension("aside");
    if aside.exists() {
        fs::rename(aside, path).unwrap();
    }
}

/// Waits until `machine` has computed `run` to its end, whoever listens.
fn until_finished_there(machine: &Nearby, run: &str) {
    let started = Instant::now();
    let done = || {
        fs::read_dir(&machine.folder).unwrap().any(|place| {
            let events = place
                .unwrap()
                .path()
                .join("lab/runs")
                .join(run)
                .join("events.jsonl");
            fs::read_to_string(events).is_ok_and(|text| text.contains("\"finished\""))
        })
    };
    while !done() {
        assert!(started.elapsed() < PATIENCE);
        thread::sleep(Duration::from_millis(10));
    }
}

/// A run on another machine is a run like any other: the same log, the same names of its
/// checkpoints, the limits of the machine; and nothing of it stays there.
pub fn runs_like_here() {
    let lab = Lab::new("away-run");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let parts = core.files_to_send(&lab.project, &lab.recipe).unwrap();
    assert!(parts.iter().any(|part| part.kind == PartKind::Data));
    assert!(parts.iter().any(|part| part.file == "recipe.json"));
    let job = start(&lab, &core, &machine);
    assert_eq!(job.machine(), Some("next door"));
    let (events, end, computing) = finish(&job);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert!(computing > 0);
    let here = lab.start(&core, None);
    let (events_here, _) = super::finish(&here);
    let shape = |events: &[Event]| -> Vec<Event> {
        // The first event names the run and its record.
        events[1..].to_vec()
    };
    assert_eq!(shape(&events), shape(&events_here));
    assert_eq!(lab.log(job.run_id()).events, events);
    let detail = core.run_detail(&lab.project, job.run_id()).unwrap();
    assert_eq!(detail.summary.state, RunState::Finished);
    let place = detail.summary.remote.unwrap();
    assert_eq!(place.machine.as_deref(), Some("next door"));
    assert_eq!(place.left, Left::Nothing);
    // A quarter of the memory of the machine, not of this computer.
    assert_eq!(detail.manifest.limits.worker.memory_mib, 2_048);
    assert!(!anything_in(&machine.folder));
    assert!(!lab.run_path(job.run_id()).join("staging").exists());
    // The order that was sent names no folder of this computer.
    let exchange = lab.run_path(job.run_id()).join("remote");
    let order = fs::read_to_string(exchange.join("part1.order.json")).unwrap();
    let scratch = lab.scratch.root.file_name().unwrap().to_str().unwrap();
    assert!(!order.contains(scratch), "{order}");
}

/// When the connection breaks, the run goes on, is not computed here meanwhile, and connecting
/// again brings every event once, wherever the connection broke.
pub fn survives_a_break() {
    for breaks_after in [0, 1, 2, 11, 12, 13, 30] {
        let lab = Lab::new("away-break");
        let core = lab.core("good");
        let machine = Nearby::new(&lab, "slow");
        let job = start(&lab, &core, &machine.breaking_after(breaks_after));
        let run = job.run_id().to_owned();
        let (mut events, end, _) = finish(&job);
        let message = failed_with(&end, "EL-CORE-181");
        assert!(message.contains("next door"), "{message}");
        // The code alone too, so that whoever shows the failure can explain it.
        assert_eq!(cause_of(&end), Some("EL-REMOTE-055"), "{message}");
        assert_eq!(events.len(), breaks_after);
        let summary = listed(&lab, &core, &run);
        assert_eq!(summary.state, RunState::Interrupted, "{breaks_after}");
        assert_eq!(summary.remote.unwrap().left, Left::Run);
        assert!(!summary.resumable);
        let refused = core.resume_run(&lab.project, &run, RunOptions::default());
        let code = refused.err().unwrap().code().to_owned();
        assert_eq!(code, "EL-CORE-180", "{breaks_after}");
        let again = core
            .reconnect_run(&lab.project, &run, machine.boxed())
            .unwrap();
        let (rest, end, _) = finish(&again);
        assert_eq!(end, JobEnd::Finished, "{breaks_after}: {rest:?}");
        events.extend(rest);
        let log = lab.log(&run);
        assert_eq!(log.events, events, "{breaks_after}");
        assert_eq!(log.status(), RunStatus::Finished);
        let summary = listed(&lab, &core, &run);
        assert_eq!(summary.state, RunState::Finished, "{:?}", summary.problem);
        assert_eq!(summary.remote.unwrap().left, Left::Nothing);
        assert!(!anything_in(&machine.folder));
        let gone = core.reconnect_run(&lab.project, &run, machine.boxed());
        assert_eq!(gone.err().unwrap().code(), "EL-CORE-183");
    }
}

/// The core stopped after it named a checkpoint and before the log recorded it, or before the
/// new run had its manifest: connecting again takes up both.
pub fn takes_up_what_was_half_done() {
    let lab = Lab::new("away-half");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let job = start(&lab, &core, &machine.breaking_after(13));
    let run = job.run_id().to_owned();
    let (events, _, _) = finish(&job);
    let place = events
        .iter()
        .position(|event| matches!(event, Event::Checkpoint { .. }))
        .unwrap();
    // The log as it was before the checkpoint, whose file has its name already.
    let folder = lab.run_path(&run);
    let text = fs::read_to_string(folder.join("events.jsonl")).unwrap();
    let kept: String = text.split_inclusive('\n').take(place).collect();
    fs::write(folder.join("events.jsonl"), kept).unwrap();
    let again = core
        .reconnect_run(&lab.project, &run, machine.boxed())
        .unwrap();
    let (_, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Finished);
    let state = listed(&lab, &core, &run).state;
    assert_eq!(state, RunState::Finished);

    // A new run whose log has its start and that has no manifest yet.
    let job = start(&lab, &core, &machine.breaking_after(1));
    let run = job.run_id().to_owned();
    finish(&job);
    before_its_manifest(&lab, &run);
    assert_eq!(listed(&lab, &core, &run).state, RunState::Interrupted);
    let again = core
        .reconnect_run(&lab.project, &run, machine.boxed())
        .unwrap();
    let (events, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Finished);
    assert_eq!(lab.log(&run).events, events);
    assert_eq!(listed(&lab, &core, &run).state, RunState::Finished);
}

/// EasyLabs stopped right after it gave a fetched checkpoint its name: for a moment the file still
/// has the one it was fetched under as well. Both are the same file, so connecting again takes it.
pub fn takes_a_checkpoint_that_has_both_names() {
    let lab = Lab::new("away-both-names");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let job = start(&lab, &core, &machine.breaking_after(12));
    let run = job.run_id();
    finish(&job);
    let folder = lab.run_path(run);
    let log = folder.join("events.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    let last = text.trim_end().rfind('\n').unwrap() + 1;
    assert!(text[last..].contains("\"checkpoint\""), "{text}");
    fs::write(&log, &text[..last]).unwrap();
    fs::copy(
        folder.join("checkpoints/part1/step10.safetensors"),
        folder.join("staging/step10.safetensors"),
    )
    .unwrap();
    let again = core
        .reconnect_run(&lab.project, run, machine.boxed())
        .unwrap();
    let (events, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    let first = events.first().expect("the checkpoint");
    assert!(matches!(first, Event::Checkpoint { step: 10, .. }));
    let summary = listed(&lab, &core, run);
    assert_eq!(summary.state, RunState::Finished, "{:?}", summary.problem);
    assert!(!folder.join("staging").exists());
}

/// Makes the folder of `run`, which has finished on `machine`, what it is after everything was
/// fetched, the log took nothing more of it, and the folder where fetched files wait for their
/// names was emptied. Returns the folder of the run on the machine.
fn lose_what_was_fetched(lab: &Lab, machine: &Nearby, run: &str) -> PathBuf {
    let place = note_of(lab, run)["place"].as_str().unwrap().to_owned();
    let there = machine.folder.join(place).join("lab/runs").join(run);
    let here = lab.run_path(run);
    let copy = here.join("remote/part1.jsonl");
    fs::copy(there.join("events.jsonl"), copy).unwrap();
    fs::remove_dir_all(here.join("staging")).unwrap();
    there
}

/// A fetched file waits in a folder here until the log has it, and that folder can be emptied
/// before: an export of the run does so, or somebody who tidies up. The machine has everything
/// still, so what is gone is fetched once more when somebody connects, and nothing else is. Every
/// event comes once, and nothing that was reported before is thrown away.
pub fn fetches_once_more_what_is_gone_here() {
    for in_the_log in [0, 12] {
        let mut lab = Lab::new("away-gone-here");
        let core = lab.core("good");
        let first = super::finished_run(&lab, &core);
        // The last file of the run is no checkpoint.
        lab.recipe = super::adapting(&lab, &first);
        lab.recipe.steps = 40;
        let machine = Nearby::new(&lab, "good");
        let job = start(&lab, &core, &machine.breaking_after(in_the_log));
        let run = job.run_id();
        let (mut events, _, _) = finish(&job);
        assert_eq!(events.len(), in_the_log);
        until_finished_there(&machine, run);
        let there = lose_what_was_fetched(&lab, &machine, run);
        let here = lab.run_path(run);
        if in_the_log > 0 {
            // The first checkpoint has its name here and the second one still waits for it. On the
            // machine they are gone, so nobody can fetch them again.
            fs::remove_file(there.join("staging/step10.safetensors")).unwrap();
            fs::create_dir(here.join("staging")).unwrap();
            let second = "staging/step20.safetensors";
            fs::rename(there.join(second), here.join(second)).unwrap();
        }
        let reported = fs::read_to_string(there.join("events.jsonl")).unwrap();
        let again = core
            .reconnect_run(&lab.project, run, machine.boxed())
            .unwrap();
        let (rest, end, _) = finish(&again);
        assert_eq!(end, JobEnd::Finished, "{in_the_log}: {rest:?}");
        events.extend(rest);
        assert_eq!(lab.log(run).events, events, "{in_the_log}");
        let summary = listed(&lab, &core, run);
        assert_eq!(summary.state, RunState::Finished, "{:?}", summary.problem);
        assert_eq!(summary.remote.unwrap().left, Left::Nothing);
        assert!(!anything_in(&machine.folder));
        for copy in ["part1.jsonl", "part1.whole-1.jsonl"] {
            let copy = fs::read_to_string(here.join("remote").join(copy)).unwrap();
            assert_eq!(copy, reported, "{in_the_log}");
        }
    }
}

/// The note about the machine of `run`.
fn note_of(lab: &Lab, run: &str) -> serde_json::Value {
    let note = fs::read(lab.run_path(run).join("remote.json")).unwrap();
    serde_json::from_slice(&note).unwrap()
}

/// Makes the folder of `run`, whose log has its start alone, what it was before the core wrote the
/// manifest: the note holds the draft of it.
fn before_its_manifest(lab: &Lab, run: &str) {
    let folder = lab.run_path(run);
    let manifest = fs::read(folder.join("manifest.json")).unwrap();
    let mut draft = RunManifest::from_json(&manifest).unwrap();
    draft.device = String::new();
    let mut note = note_of(lab, run);
    note["draft"] = serde_json::to_value(&draft).unwrap();
    fs::write(folder.join("remote.json"), note.to_string()).unwrap();
    fs::remove_file(folder.join("manifest.json")).unwrap();
}

/// A cancel reaches the machine; the run keeps its checkpoint and goes on later on this
/// computer.
pub fn stops_and_goes_on_here() {
    let mut lab = Lab::new("away-cancel");
    // Long enough that the cancel comes before the end.
    lab.recipe.steps = 300;
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "slow");
    let job = start(&lab, &core, &machine);
    let started = Instant::now();
    let mut seen = 0;
    while seen < 12 {
        assert!(started.elapsed() < PATIENCE);
        if let Some(JobMessage::Event(_)) = job.next(Duration::from_secs(5)) {
            seen += 1;
        }
    }
    job.cancel();
    let (_, end, _) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled);
    assert!(!anything_in(&machine.folder));
    let summary = listed(&lab, &core, job.run_id());
    assert_eq!(summary.state, RunState::Cancelled);
    assert!(summary.resumable, "{summary:?}");
    let here = core
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap();
    assert_eq!(super::finish(&here).1, JobEnd::Finished);
    // The last segment was computed here.
    assert_eq!(listed(&lab, &core, job.run_id()).remote, None);
}

/// A worker that fails, or ends without a word, on another machine leaves the run as it would
/// here, and nothing there.
pub fn reports_failures() {
    let lab = Lab::new("away-failure");
    let core = lab.core("good");
    let job = start(&lab, &core, &Nearby::new(&lab, "failure"));
    let (events, end, _) = finish(&job);
    assert!(matches!(end, JobEnd::Failed(_)), "{end:?} {events:?}");
    assert!(!anything_in(&lab.scratch.path("machine")));
    let job = start(&lab, &core, &Nearby::new(&lab, "exit-after-checkpoint"));
    let (events, end, _) = finish(&job);
    failed_with(&end, "EL-CORE-013");
    assert_eq!(cause_of(&end), None);
    assert!(matches!(events.last(), Some(Event::Failed { .. })));
    let summary = listed(&lab, &core, job.run_id());
    assert_eq!(summary.state, RunState::Failed);
    assert!(summary.resumable);
}

/// Ending the program lets go of a run on another machine instead of stopping it.
pub fn dropping_the_core_lets_go() {
    let mut lab = Lab::new("away-drop");
    lab.recipe.steps = 100;
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "slow");
    let job = start(&lab, &core, &machine);
    while !matches!(
        job.next(PATIENCE),
        Some(JobMessage::Event(Event::Step { .. }))
    ) {}
    drop(core);
    let (_, end, _) = finish(&job);
    failed_with(&end, "EL-CORE-181");
    // Nothing went wrong, so there is nothing to explain.
    assert_eq!(cause_of(&end), None);
    let core = lab.core("good");
    let again = core
        .reconnect_run(&lab.project, job.run_id(), machine.boxed())
        .unwrap();
    assert_eq!(finish(&again).1, JobEnd::Finished);
}

/// The core drops the report of a checkpoint when a cancel comes while it checks the file; the
/// machine reports it again after the next connection. The events after it are in the log
/// already and must not count as new ones.
pub fn a_checkpoint_the_log_lacks() {
    let lab = Lab::new("away-dropped-checkpoint");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let job = start(&lab, &core, &machine.breaking_after(14));
    let run = job.run_id().to_owned();
    let (events, _, _) = finish(&job);
    let place = events
        .iter()
        .position(|event| matches!(event, Event::Checkpoint { .. }))
        .unwrap();
    assert!(place + 1 < events.len(), "a step follows: {events:?}");
    let log = lab.run_path(&run).join("events.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    let kept: String = text
        .split_inclusive('\n')
        .enumerate()
        .filter(|(index, _)| *index != place)
        .map(|(_, line)| line)
        .collect();
    fs::write(&log, kept).unwrap();
    let again = core
        .reconnect_run(&lab.project, &run, machine.boxed())
        .unwrap();
    let (rest, end, _) = finish(&again);
    assert_eq!(end, JobEnd::Finished, "{rest:?}");
}

/// The run was stopped on the machine, and a later checkpoint is there only. Connecting again
/// brings it here before the machine is cleared.
pub fn fetches_before_it_clears() {
    let lab = Lab::new("away-fetch-first");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let full = Nearby {
        leaves_files: true,
        ..machine.breaking_after(13)
    };
    let job = start(&lab, &core, &full);
    let run = job.run_id().to_owned();
    finish(&job);
    let before = listed(&lab, &core, &run);
    assert_eq!(before.remote.unwrap().left, Left::Files);
    let first = before.checkpoint_step.unwrap();
    until_finished_there(&machine, &run);
    let again = core
        .reconnect_run(&lab.project, &run, machine.boxed())
        .unwrap();
    finish(&again);
    let after = listed(&lab, &core, &run).checkpoint_step.unwrap();
    assert!(
        after > first,
        "the later checkpoint is gone, here and there"
    );
}

/// The newest checkpoint of a run is on the machine only. If the run went on here first, its log
/// would take another way than the machine did, and connecting later would remove that
/// checkpoint without fetching it. So the run is connected to first, and the list does not offer
/// to continue it before.
pub fn fetches_before_it_goes_on_here() {
    let lab = Lab::new("away-here-later");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let full = Nearby {
        leaves_files: true,
        ..machine.breaking_after(13)
    };
    let job = start(&lab, &core, &full);
    let run = job.run_id().to_owned();
    finish(&job);
    until_finished_there(&machine, &run);
    let before = listed(&lab, &core, &run);
    assert_eq!(before.remote.unwrap().left, Left::Files);
    let log = lab.log(&run).events;
    let refused = core.resume_run(&lab.project, &run, RunOptions::default());
    let error = refused.expect_err("the run goes on without the checkpoint on the machine");
    assert_eq!(error.code(), "EL-CORE-187");
    assert!(!before.resumable);
    assert_eq!(lab.log(&run).events, log);
    let again = core
        .reconnect_run(&lab.project, &run, machine.boxed())
        .unwrap();
    finish(&again);
    let after = listed(&lab, &core, &run);
    assert!(after.checkpoint_step > before.checkpoint_step);
    assert_eq!(after.remote.unwrap().left, Left::Nothing);
}

/// EasyLabs was closed before the machine had said anything about a segment, and the machine
/// computed it to its end. When somebody connects again, this computer cannot write the log at
/// that moment. Nothing is wrong with what the machine computed, so all of it stays until the log
/// can take it: for a new run, and for one that went on there.
pub fn keeps_what_the_log_cannot_take() {
    let lab = Lab::new("away-blocked-log");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let unheard = machine.breaking_after(0);
    let job = start(&lab, &core, &unheard);
    assert!(finish(&job).0.is_empty());
    comes_through_a_blocked_log(&lab, &core, &machine, job.run_id());

    // A run keeps its limits wherever it goes on, so this one begins under those the machine
    // can give.
    let alike = lab.core_with("good", |config| config.hardware = machine.hardware());
    let here = lab.start(&alike, Some(5));
    assert_eq!(super::finish(&here).1, JobEnd::Cancelled);
    let run = here.run_id();
    let agreed = Agreed {
        files: core.files_to_send_again(&lab.project, run).unwrap(),
        connection: machine.connection.to_owned(),
    };
    let there = core
        .resume_run_on(
            &lab.project,
            run,
            RunOptions::default(),
            unheard.boxed(),
            &agreed,
        )
        .unwrap();
    assert!(finish(&there).0.is_empty());
    comes_through_a_blocked_log(&lab, &core, &machine, run);
    assert_eq!(listed(&lab, &core, run).segments, 2);
}

/// This computer fails while the machine computes: the log cannot be written, as on a full disk,
/// or a file that was fetched cannot be read or has no place. None of that says anything against
/// the run, so nobody stops it. It goes on, the end says so and why nobody follows it, and once
/// the cause is gone, connecting takes it up.
pub fn goes_on_when_this_computer_fails() {
    const LOG: &str = "events.jsonl";
    for (heard_before, file, cause) in [
        // The job that sent the run, then one that connects to it with nothing in the log yet,
        // then one that has to find the end of the log first.
        (None, LOG, "EL-CORE-001"),
        (Some(0), LOG, "EL-CORE-001"),
        (Some(5), LOG, "EL-CORE-001"),
        (None, "checkpoints/part1/step10.safetensors", "EL-CORE-008"),
        (None, "staging/step10.safetensors", "EL-IR-311"),
    ] {
        let case = format!("{file} after {heard_before:?}");
        let mut lab = Lab::new("away-fails-here");
        // Long enough that the run is not over before somebody stops it.
        lab.recipe.steps = 300;
        let core = lab.core("good");
        let machine = Nearby::new(&lab, "slow");
        let blocked = Nearby {
            blocks: Some(file),
            ..machine.clone()
        };
        let mut job = match heard_before {
            None => start(&lab, &core, &blocked),
            Some(events) => start(&lab, &core, &machine.breaking_after(events)),
        };
        let run = job.run_id().to_owned();
        if heard_before.is_some() {
            finish(&job);
            job = core
                .reconnect_run(&lab.project, &run, blocked.boxed())
                .unwrap();
        }
        let (_, end, _) = finish(&job);
        let message = failed_with(&end, "EL-CORE-181");
        assert_eq!(cause_of(&end), Some(cause), "{case}: {message}");
        unblock(&lab, &run, file);
        let before = listed(&lab, &core, &run);
        assert_eq!(before.state, RunState::Interrupted, "{case}");
        assert_eq!(before.remote.unwrap().left, Left::Run, "{case}");
        let place = note_of(&lab, &run)["place"].as_str().unwrap().to_owned();
        let there = machine.folder.join(place).join("lab/runs").join(&run);
        assert!(there.is_dir(), "{case}");
        assert!(!there.join("cancel").exists(), "{case}: it was stopped");
        let log = fs::read_to_string(lab.run_path(&run).join(LOG)).unwrap_or_default();
        assert!(!log.contains("\"failed\""), "{case}: {log}");
        let again = core
            .reconnect_run(&lab.project, &run, machine.boxed())
            .unwrap();
        until_a_step(&again);
        again.cancel();
        let (_, end, _) = finish(&again);
        assert_eq!(end, JobEnd::Cancelled, "{case}");
        let after = listed(&lab, &core, &run);
        assert_eq!(after.state, RunState::Cancelled, "{case}");
        assert_eq!(after.remote.unwrap().left, Left::Nothing, "{case}");
        assert!(!anything_in(&machine.folder), "{case}");
    }
}

/// Connects to `run`, whose segment on `machine` has no event in the log yet, while the log
/// cannot be written, and once more when it can.
fn comes_through_a_blocked_log(lab: &Lab, core: &Core, machine: &Nearby, run: &str) {
    until_finished_there(machine, run);
    let blocked = Nearby {
        blocks: Some("events.jsonl"),
        ..machine.clone()
    };
    let job = core
        .reconnect_run(&lab.project, run, blocked.boxed())
        .unwrap();
    let (events, end, _) = finish(&job);
    assert!(events.is_empty(), "{events:?}");
    assert!(matches!(end, JobEnd::Failed(_)), "{end:?}");
    assert!(
        anything_in(&machine.folder),
        "what the machine computed is gone, and nothing of it is here"
    );
    unblock(lab, run, "events.jsonl");
    let place = listed(lab, core, run).remote.unwrap();
    assert_eq!(place.left, Left::Files);
    let job = core
        .reconnect_run(&lab.project, run, machine.boxed())
        .unwrap();
    let (events, end, _) = finish(&job);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    let summary = listed(lab, core, run);
    assert_eq!(summary.state, RunState::Finished, "{:?}", summary.problem);
    assert_eq!(summary.remote.unwrap().left, Left::Nothing);
    assert!(!anything_in(&machine.folder));
}

/// EasyLabs crashed while it was connected to a run its log has nothing of, right after the copy
/// of the events was removed to be read from the machine once more. The folder of the run then
/// looks as if the run had never begun, but everything is on the machine, so it is not cleared.
pub fn a_crash_while_connected() {
    let lab = Lab::new("away-crash");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let job = start(&lab, &core, &machine.breaking_after(0));
    let run = job.run_id();
    finish(&job);
    until_finished_there(&machine, run);
    let connect = |machine: &Nearby| {
        let job = core
            .reconnect_run(&lab.project, run, machine.boxed())
            .unwrap();
        finish(&job)
    };
    // The log cannot take the run yet: its files stay there, and the copy of its events here.
    connect(&Nearby {
        blocks: Some("events.jsonl"),
        ..machine.clone()
    });
    let folder = lab.run_path(run);
    unblock(&lab, run, "events.jsonl");
    assert_eq!(listed(&lab, &core, run).remote.unwrap().left, Left::Files);
    connect(&Nearby {
        crashes: true,
        ..machine.clone()
    });
    fs::rename(folder.join("remote.aside"), folder.join("remote.json")).unwrap();
    fs::remove_file(folder.join("remote").join("part1.jsonl")).unwrap();
    let (events, end, _) = connect(&machine);
    assert!(
        matches!(events.last(), Some(Event::Finished { .. })),
        "the machine was cleared, and nothing of the run is here: {end:?} {events:?}"
    );
    assert_eq!(listed(&lab, &core, run).state, RunState::Finished);
    assert!(!anything_in(&machine.folder));
}

/// The first word about a run nobody had heard of is one this version of EasyLabs does not take.
/// That says nothing about what the machine computed, so all of it stays there.
pub fn keeps_a_run_whose_start_it_refuses() {
    let lab = Lab::new("away-refused-start");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let job = start(&lab, &core, &machine.breaking_after(0));
    let run = job.run_id();
    finish(&job);
    until_finished_there(&machine, run);
    let mut places = fs::read_dir(&machine.folder).unwrap();
    let place = places.next().unwrap().unwrap().path();
    let events = place.join("lab/runs").join(run).join("events.jsonl");
    let reported = fs::read_to_string(&events).unwrap();
    let other = reported.replacen("\"step\":0,", "\"step\":5,", 1);
    assert_ne!(other, reported);
    fs::write(&events, other).unwrap();
    let job = core
        .reconnect_run(&lab.project, run, machine.boxed())
        .unwrap();
    let (taken, end, _) = finish(&job);
    assert!(taken.is_empty(), "{taken:?}");
    assert!(matches!(end, JobEnd::Failed(_)), "{end:?}");
    assert!(
        events.is_file(),
        "what the machine computed is gone, and nothing of it is here"
    );
    assert_eq!(listed(&lab, &core, run).remote.unwrap().left, Left::Files);
}

/// Files of an earlier segment that stayed on a machine are not forgotten when the run goes on
/// on a machine: it is refused until they are gone, or they go with it.
pub fn remembers_what_is_left() {
    let lab = Lab::new("away-left-files");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let full = Nearby {
        leaves_files: true,
        ..machine.breaking_after(13)
    };
    let job = start(&lab, &core, &full);
    let run = job.run_id().to_owned();
    finish(&job);
    assert_eq!(listed(&lab, &core, &run).remote.unwrap().left, Left::Files);
    // Nobody is shown files for something that cannot be done yet.
    let shown = core.files_to_send_again(&lab.project, &run);
    assert_eq!(shown.err().unwrap().code(), "EL-CORE-187");
    let agreed = Agreed {
        files: Vec::new(),
        connection: machine.connection.to_owned(),
    };
    let next = core.resume_run_on(
        &lab.project,
        &run,
        RunOptions::default(),
        machine.boxed(),
        &agreed,
    );
    assert_eq!(next.err().unwrap().code(), "EL-CORE-187");
    assert_eq!(listed(&lab, &core, &run).remote.unwrap().left, Left::Files);
}

/// The machine is gone for good. The run is given up without asking it for anything, and then
/// goes on here from the last checkpoint that was fetched. One that is not away has nothing to
/// give up.
pub fn gives_a_run_up() {
    let lab = Lab::new("away-given-up");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "slow");
    let job = start(&lab, &core, &machine.breaking_after(12));
    let run = job.run_id().to_owned();
    finish(&job);
    let asked = machine.asked.load(Ordering::SeqCst);
    let before = listed(&lab, &core, &run);
    assert!(!before.resumable, "it may still compute there");
    let given_up = core.give_up_run(&lab.project, &run).unwrap();
    assert_eq!(given_up.checkpoint, before.checkpoint_step);
    assert!(machine.folder.join(&given_up.folder).is_dir(), "it stays");
    assert_eq!(
        machine.asked.load(Ordering::SeqCst),
        asked,
        "nothing was asked"
    );
    let after = listed(&lab, &core, &run);
    assert_eq!(after.remote.unwrap().left, Left::Nothing);
    assert!(after.resumable);
    let again = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&again).1, JobEnd::Finished);
    let twice = core.give_up_run(&lab.project, &run).unwrap_err();
    assert_eq!(twice.code(), "EL-CORE-183");
}

/// The note about the machine is there, but it cannot be read: it is damaged, another version of
/// EasyLabs wrote it, another program holds it, or its rights keep everyone out. The run may still
/// compute somewhere, so it goes on nowhere, and nothing is asked of a machine. Giving it up needs
/// no note, and the one nobody could read is kept.
pub fn a_note_nobody_can_read() {
    let lab = Lab::new("away-unreadable");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "slow");
    let job = start(&lab, &core, &machine.breaking_after(12));
    let run = job.run_id().to_owned();
    finish(&job);
    let folder = lab.run_path(&run);
    let note = folder.join("remote.json");
    let written = fs::read_to_string(&note).unwrap();
    let events = lab.log(&run).events;
    let asked = machine.asked.load(Ordering::SeqCst);
    let goes_nowhere = |because: &str| {
        let summary = listed(&lab, &core, &run);
        let place = summary.remote.expect("it may be on a machine");
        assert_eq!((place.machine, place.left), (None, Left::Run), "{because}");
        assert!(!summary.resumable, "{because}");
        let (project, options) = (&lab.project, RunOptions::default);
        let agreed = Agreed::default();
        let there = core.resume_run_on(project, &run, options(), machine.boxed(), &agreed);
        for (way, error) in [
            ("here", core.resume_run(project, &run, options()).err()),
            ("on a machine", there.err()),
            (
                "connected",
                core.reconnect_run(project, &run, machine.boxed()).err(),
            ),
            (
                "connected to the same machine",
                core.reconnect_run_same_machine(project, &run, machine.boxed())
                    .err(),
            ),
            ("files", core.files_to_send_again(project, &run).err()),
            ("machine", core.machine_of(project, &run).err()),
            (
                "connection",
                core.check_connection(project, &run, "next door", "first")
                    .err(),
            ),
        ] {
            let code = error.map(|error| error.code().to_owned());
            assert_eq!(code.as_deref(), Some("EL-CORE-189"), "{way}: {because}");
        }
    };
    let unusable = [
        String::new(),
        // What a power cut can leave of a file.
        "\0".repeat(written.len()),
        written[..written.len() / 2].to_owned(),
        written.replacen("\"schema_version\": 1", "\"schema_version\": 2", 1),
        written.replacen("\"place\"", "\"folder\"", 1),
        written.replacen("easylabs-", "", 1),
    ];
    for text in &unusable {
        assert_ne!(*text, written);
        fs::write(&note, text).unwrap();
        goes_nowhere(text);
    }
    fs::write(&note, &written).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        let held = OpenOptions::new().read(true).share_mode(0).open(&note);
        goes_nowhere("another program holds it");
        // Nor can it be set aside then, and nothing is changed.
        assert!(core.give_up_run(&lab.project, &run).is_err());
        drop(held.unwrap());
        assert_eq!(fs::read_to_string(&note).unwrap(), written);
    }
    #[cfg(unix)]
    if crate::common::links::rights_bind(&note) {
        use std::os::unix::fs::PermissionsExt as _;
        let allow = |mode| fs::set_permissions(&note, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o200);
        goes_nowhere("nobody may read it");
        // Nor can it be set aside then, and nothing is changed.
        assert!(core.give_up_run(&lab.project, &run).is_err());
        allow(0o600);
        assert_eq!(fs::read_to_string(&note).unwrap(), written);
    }
    let place = listed(&lab, &core, &run).remote.unwrap();
    assert_eq!(place.machine.as_deref(), Some("next door"));
    assert_eq!(
        machine.asked.load(Ordering::SeqCst),
        asked,
        "nothing was asked"
    );
    assert_eq!(lab.log(&run).events, events);

    let damaged = unusable[2].as_str();
    fs::write(&note, damaged).unwrap();
    let before = listed(&lab, &core, &run);
    let given_up = core.give_up_run(&lab.project, &run).unwrap();
    assert_eq!(given_up.machine, None);
    assert_eq!(given_up.checkpoint, before.checkpoint_step);
    // Which folder it is there is not known, only how the folders of this run are called.
    let mut places = fs::read_dir(&machine.folder).unwrap();
    let there = places.next().unwrap().unwrap().file_name();
    let begins = given_up.folder.strip_suffix('*').unwrap();
    assert!(
        there.to_str().unwrap().starts_with(begins),
        "{there:?} {begins}"
    );
    assert!(!note.exists());
    let kept = fs::read_to_string(folder.join("remote.unreadable-1.json"));
    assert_eq!(kept.unwrap(), damaged);
    let after = listed(&lab, &core, &run);
    assert_eq!(after.remote, None);
    assert!(after.resumable);
    let again = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&again).1, JobEnd::Finished);
}

/// The same for a run of which nothing came back: the note is all this project knows of it. It
/// stays in the list until it is given up. Nothing is removed then, because nobody can say what
/// the note was about.
pub fn an_unreadable_note_alone() {
    let lab = Lab::new("away-unreadable-alone");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "slow");
    let job = start(&lab, &core, &machine.breaking_after(0));
    let run = job.run_id().to_owned();
    finish(&job);
    let folder = lab.run_path(&run);
    fs::write(folder.join("remote.json"), "").unwrap();
    let before = listed(&lab, &core, &run);
    assert_eq!(before.state, RunState::Interrupted);
    assert_eq!(before.remote.unwrap().machine, None);
    let given_up = core.give_up_run(&lab.project, &run).unwrap();
    assert_eq!((given_up.machine, given_up.checkpoint), (None, None));
    assert!(core.runs(&lab.project).unwrap().is_empty());
    for kept in ["recipe.json", "remote.unreadable-1.json"] {
        assert!(folder.join(kept).is_file(), "{kept}");
    }
}

/// A start failed, and what was sent could not be removed again. The run stays in the list with
/// its note, does not go to a machine before that is cleared, and connecting clears it.
pub fn clears_after_a_failed_start() {
    let lab = Lab::new("away-failed-start");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "slow");
    let failing = Nearby {
        leaves_files: true,
        ..machine.breaking_after(0)
    };
    let job = start(&lab, &core, &failing);
    let run = job.run_id().to_owned();
    let (events, end, _) = finish(&job);
    assert!(events.is_empty(), "{events:?}");
    failed_with(&end, "EL-REMOTE-055");
    assert_eq!(listed(&lab, &core, &run).remote.unwrap().left, Left::Files);
    assert!(anything_in(&machine.folder));
    let clear = core
        .reconnect_run(&lab.project, &run, machine.boxed())
        .unwrap();
    assert_eq!(finish(&clear).1, JobEnd::Finished);
    assert!(!anything_in(&machine.folder));
    assert!(core.runs(&lab.project).unwrap().is_empty());
}

/// Between the list on screen and the start the dataset or the connection changed: nothing is
/// sent, and no run is made.
pub fn sends_only_what_was_shown() {
    let lab = Lab::new("away-not-shown");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let shown = agreed(&lab, &core, &machine);
    let refused = |machine: &Nearby, agreed: &Agreed| {
        core.start_run_on(
            &lab.project,
            &lab.recipe,
            RunOptions::default(),
            machine.boxed(),
            agreed,
        )
        .err()
        .unwrap()
        .code()
        .to_owned()
    };
    let moved = Nearby {
        connection: "second",
        ..machine.clone()
    };
    assert_eq!(refused(&moved, &shown), "EL-CORE-188");
    let mut fewer = shown.clone();
    fewer.files.pop();
    assert_eq!(refused(&machine, &fewer), "EL-CORE-188");
    let mut smaller = shown.clone();
    let data = |part: &&mut PartSize| part.kind == PartKind::Data;
    smaller.files.iter_mut().find(data).unwrap().bytes -= 1;
    assert_eq!(refused(&machine, &smaller), "EL-CORE-188");
    assert_eq!(machine.asked.load(Ordering::SeqCst), 0);
    assert!(core.runs(&lab.project).unwrap().is_empty());
}

/// The log holds an event the machine never reported. Nothing the machine says after it can be
/// put into the log, so the log stays as it is.
pub fn a_log_the_machine_does_not_know() {
    let lab = Lab::new("away-unknown-event");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "slow");
    let job = start(&lab, &core, &machine.breaking_after(8));
    let run = job.run_id().to_owned();
    let (events, _, _) = finish(&job);
    let Some(Event::Step { step, loss, .. }) = events.last() else {
        panic!("the last event is a step: {events:?}");
    };
    let other = Event::Step {
        step: *step,
        loss: *loss,
        learning_rate: 0.123,
    };
    let log = lab.run_path(&run).join("events.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    lines.pop();
    let changed = lines.concat() + other.to_line().unwrap().as_str();
    fs::write(&log, &changed).unwrap();
    let again = core
        .reconnect_run(&lab.project, &run, machine.boxed())
        .unwrap();
    failed_with(&finish(&again).1, "EL-CORE-186");
    assert_eq!(fs::read_to_string(&log).unwrap(), changed);
    assert!(anything_in(&machine.folder), "nothing is removed there");
    assert_ne!(
        listed(&lab, &core, &run).remote.unwrap().left,
        Left::Nothing
    );
}

/// The machine was given another address, account or folder under the same name. What is found
/// there says nothing about the run, so nothing is asked of it, and the run stays noted as being
/// where it was sent. The old connection finds it again.
pub fn refuses_another_connection() {
    let lab = Lab::new("away-moved");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "slow");
    let job = start(&lab, &core, &machine.breaking_after(12));
    let run = job.run_id().to_owned();
    finish(&job);
    let moved = Nearby {
        connection: "second",
        ..machine.clone()
    };
    let asked = machine.asked.load(Ordering::SeqCst);
    let refused = core.reconnect_run(&lab.project, &run, moved.boxed());
    let error = refused.err().unwrap();
    assert_eq!(error.code(), "EL-CORE-185");
    let message = error.to_string();
    assert!(
        message.contains("enter the old connection again"),
        "{message}"
    );
    assert!(message.contains("give the run up"), "{message}");
    let looked_up = core.check_connection(&lab.project, &run, "next door", "second");
    assert_eq!(looked_up.unwrap_err().code(), "EL-CORE-185");
    // Names of machines that differ only in capitals are the same name.
    let entered_anew = core.check_connection(&lab.project, &run, "Next Door", "first");
    assert!(entered_anew.is_ok(), "{entered_anew:?}");
    assert_eq!(
        machine.asked.load(Ordering::SeqCst),
        asked,
        "nothing was asked"
    );
    assert_eq!(listed(&lab, &core, &run).remote.unwrap().left, Left::Run);
    let again = core
        .reconnect_run(&lab.project, &run, machine.boxed())
        .unwrap();
    assert_eq!(finish(&again).1, JobEnd::Finished);
}

/// The machine has another connection now, for example because its address is another one, and
/// the user says that it is the same machine. The folder of the run is there, which proves it: the
/// run goes on, and its note names the new connection, so nobody has to say it again. The note says
/// so before anything else is asked of the machine: a crash loses nothing.
pub fn follows_the_same_machine_over_another_connection() {
    let lab = Lab::new("away-same-machine");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let moved = Nearby {
        connection: "second",
        ..machine.clone()
    };
    let full = Nearby {
        leaves_files: true,
        ..machine.breaking_after(13)
    };
    let job = start(&lab, &core, &full);
    let run = job.run_id();
    finish(&job);
    until_finished_there(&machine, run);
    assert_eq!(note_of(&lab, run)["left"], "files");
    // Another name is another machine, whatever the user says.
    let other = Nearby {
        name: "attic",
        ..moved.clone()
    };
    let refused = core.reconnect_run_same_machine(&lab.project, run, other.boxed());
    assert_eq!(refused.err().unwrap().code(), "EL-CORE-184");

    let crashing = Nearby {
        crashes: true,
        ..moved.clone()
    };
    let job = core
        .reconnect_run_same_machine(&lab.project, run, crashing.boxed())
        .unwrap();
    failed_with(&finish(&job).1, "EL-CORE-181");
    let aside = fs::read(lab.run_path(run).join("remote.aside")).unwrap();
    let noted: serde_json::Value = serde_json::from_slice(&aside).unwrap();
    assert_eq!(noted["connection"], "second");
    assert_eq!(noted["left"], "run");

    let old = core.reconnect_run(&lab.project, run, machine.boxed());
    assert_eq!(old.err().unwrap().code(), "EL-CORE-185");
    let job = core
        .reconnect_run(&lab.project, run, moved.boxed())
        .unwrap();
    let (events, end, _) = finish(&job);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    let summary = listed(&lab, &core, run);
    assert_eq!(summary.state, RunState::Finished, "{:?}", summary.problem);
    assert_eq!(summary.remote.unwrap().left, Left::Nothing);
    assert!(!anything_in(&machine.folder));

    // What a failed start left there goes in the same way.
    let failing = Nearby {
        leaves_files: true,
        ..machine.breaking_after(0)
    };
    let job = start(&lab, &core, &failing);
    finish(&job);
    until_finished_there(&machine, job.run_id());
    let clear = core
        .reconnect_run_same_machine(&lab.project, job.run_id(), moved.boxed())
        .unwrap();
    assert_eq!(finish(&clear).1, JobEnd::Finished);
    assert!(!anything_in(&machine.folder));
    assert_eq!(lab.run_count(), 1);
}

/// The user says that it is the same machine, and the folder of the run is not there: a disk may be
/// missing, or it is another machine after all. That says nothing about the run, so nothing
/// changes, here or there, and the connection the run was sent over finds it as before.
pub fn changes_nothing_where_the_folder_of_the_run_is_missing() {
    let lab = Lab::new("away-not-there");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let elsewhere = Nearby {
        folder: lab.scratch.path("elsewhere"),
        connection: "second",
        ..machine.clone()
    };
    fs::create_dir_all(elsewhere.folder.join("easylabs-other-part1-1f")).unwrap();
    let stays_as_it_is = |state: &str, run: &str| {
        let folders = [lab.run_path(run), elsewhere.folder.clone()];
        let before = folders.each_ref().map(|folder| snapshot(folder));
        let job = core
            .reconnect_run_same_machine(&lab.project, run, elsewhere.boxed())
            .unwrap();
        let (events, end, _) = finish(&job);
        assert!(events.is_empty(), "{state}: {events:?}");
        let JobEnd::Failed(failure) = &end else {
            panic!("{state}: {end:?}");
        };
        // For a run that may go on there it is what lies behind the code.
        let named = failure.cause.as_ref().unwrap_or(&failure.code);
        assert_eq!(named, "EL-REMOTE-124", "{state}: {failure}");
        let after = folders.each_ref().map(|folder| snapshot(folder));
        assert_eq!(after, before, "{state}");
        let job = core
            .reconnect_run(&lab.project, run, machine.boxed())
            .unwrap();
        assert_eq!(finish(&job).1, JobEnd::Finished, "{state}");
    };
    let files_there = |events| Nearby {
        leaves_files: true,
        ..machine.breaking_after(events)
    };
    for (state, first) in [
        ("it may go on there", machine.breaking_after(12)),
        ("files of it are there", files_there(13)),
        ("nothing was heard of it", machine.breaking_after(0)),
        ("its start failed", files_there(0)),
    ] {
        let job = start(&lab, &core, &first);
        finish(&job);
        until_finished_there(&machine, job.run_id());
        stays_as_it_is(state, job.run_id());
    }
    let job = start(&lab, &core, &machine.breaking_after(1));
    finish(&job);
    until_finished_there(&machine, job.run_id());
    before_its_manifest(&lab, job.run_id());
    stays_as_it_is("only its start is here", job.run_id());
    let job = start(&lab, &core, &machine.breaking_after(12));
    finish(&job);
    until_finished_there(&machine, job.run_id());
    lose_what_was_fetched(&lab, &machine, job.run_id());
    stays_as_it_is("what was fetched is gone here", job.run_id());
    // Everything of it is here, and only its folder there could not be removed.
    let run = finished_with_files_there(&lab, &core, &machine);
    let place = note_of(&lab, &run)["place"].as_str().unwrap().to_owned();
    fs::create_dir_all(machine.folder.join(place)).unwrap();
    stays_as_it_is("it is over", &run);
}

/// A run that has finished on `machine` and is all here, noted as one whose files are still there.
fn finished_with_files_there(lab: &Lab, core: &Core, machine: &Nearby) -> String {
    let job = start(lab, core, machine);
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let mut note = note_of(lab, job.run_id());
    note["left"] = "files".into();
    let file = lab.run_path(job.run_id()).join("remote.json");
    fs::write(file, note.to_string()).unwrap();
    job.run_id().to_owned()
}

/// EasyLabs removed no folder that it did not find. Files of the run may still be there, on a disk
/// that is missing just now, so the run stays noted like that until somebody gives it up.
pub fn a_missing_folder_is_not_a_removed_one() {
    let lab = Lab::new("away-missing-folder");
    let core = lab.core("good");
    let machine = Nearby::new(&lab, "good");
    let failing = Nearby {
        leaves_files: true,
        ..machine.breaking_after(0)
    };
    let unmade = start(&lab, &core, &failing);
    finish(&unmade);
    until_finished_there(&machine, unmade.run_id());
    fs::remove_dir_all(&machine.folder).unwrap();
    let over = finished_with_files_there(&lab, &core, &machine);
    for run in [unmade.run_id(), over.as_str()] {
        let clear = core
            .reconnect_run(&lab.project, run, machine.boxed())
            .unwrap();
        failed_with(&finish(&clear).1, "EL-REMOTE-123");
        let left = listed(&lab, &core, run).remote.map(|place| place.left);
        assert_eq!(left, Some(Left::Files), "{run}");
        core.give_up_run(&lab.project, run).unwrap();
    }
    // The one that never began is gone.
    let runs = core.runs(&lab.project).unwrap();
    let left = |summary: &RunSummary| summary.remote.as_ref().map(|place| place.left);
    let left: Vec<_> = runs.iter().map(left).collect();
    assert_eq!(left, [Some(Left::Nothing)]);
}

/// A project open for reading only is not computed with on another machine: no run of it starts,
/// goes on or is connected to there, whatever the note in its run folder says.
pub fn refuses_a_project_open_for_reading_only() {
    let lab = Lab::new("away-read-only");
    let machine = Nearby::new(&lab, "slow");
    let core = lab.core("good");
    let job = start(&lab, &core, &machine.breaking_after(12));
    let run = job.run_id().to_owned();
    finish(&job);
    let note = || fs::read(lab.run_path(&run).join("remote.json")).unwrap();
    let before = (lab.run_count(), note(), lab.log(&run).events);
    // The same folder for a user who has not decided about it.
    let stranger = Core::new(config(&lab.scratch.path("other-settings"), fake("good")));
    let project = stranger.open_project(&lab.project.folder).unwrap();
    assert_eq!(project.effective.profile(), None);
    let options = RunOptions::default;
    for refused in [
        stranger.start_run_on(
            &project,
            &lab.recipe,
            options(),
            machine.boxed(),
            &Agreed::default(),
        ),
        stranger.resume_run_on(
            &project,
            &run,
            options(),
            machine.boxed(),
            &Agreed::default(),
        ),
        stranger.reconnect_run(&project, &run, machine.boxed()),
        stranger.reconnect_run_same_machine(&project, &run, machine.boxed()),
    ] {
        assert_eq!(refused.err().unwrap().code(), "EL-IR-321");
    }
    assert_eq!((lab.run_count(), note(), lab.log(&run).events), before);
}
