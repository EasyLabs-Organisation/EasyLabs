//! The commands a machine gets for a run (`easylabs-worker remote ...`), with the real program
//! on this computer: the run goes on without the command that started it, a follow continues at
//! any line, a cancel arrives whenever it comes, and the cap of the run holds.

mod common;

use common::{Lab, finish, steps};
use easylabs_core::{JobEnd, SegmentOrder, WorkerTimes, protocol::TrainJob};
use easylabs_ir::{
    DatasetManifest, Event, EventLog, Graph, Hardware, JsonFile, Recipe, RunStatus, SafetyProfile,
};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

/// How long the end of a test waits for its run to stop.
const PATIENCE: Duration = Duration::from_secs(90);
/// The beginning of every line for EasyLabs.
const PREFIX: &str = "@easylabs/1 ";

/// The files of the run `r1` as a machine gets them, in the project of a lab.
struct Machine {
    lab: Lab,
    folder: PathBuf,
    recipe: Recipe,
    order: SegmentOrder,
}

impl Machine {
    /// A machine with a run of `steps` steps of the template `tiny-bytes`, for a computer with
    /// `memory_mib` MiB.
    fn new(name: &str, steps: u64, memory_mib: u64) -> Self {
        let lab = Lab::new(name);
        let recipe = Recipe {
            steps,
            ..lab.recipe("recipes/default.json")
        };
        Self::with(lab, recipe, memory_mib)
    }

    /// A machine with a run of `recipe`.
    fn with(lab: Lab, recipe: Recipe, memory_mib: u64) -> Self {
        let folder = lab.run_path("r1");
        fs::create_dir_all(&folder).unwrap();
        let graph = fs::read(lab.project.folder.join(&recipe.graph)).unwrap();
        let data = fs::read(lab.project.folder.join(&recipe.data)).unwrap();
        fs::write(folder.join("recipe.json"), recipe.to_json().unwrap()).unwrap();
        fs::write(folder.join("graph.json"), &graph).unwrap();
        fs::write(folder.join("dataset.json"), &data).unwrap();
        let job = TrainJob {
            project: lab.project.folder.clone(),
            run_folder: "runs/r1".to_owned(),
            run_id: "r1".to_owned(),
            recipe_sha256: recipe.fingerprint().unwrap(),
            graph_sha256: Graph::from_json(&graph).unwrap().fingerprint().unwrap(),
            dataset_sha256: DatasetManifest::from_json(&data)
                .unwrap()
                .fingerprint()
                .unwrap(),
            blocks: Vec::new(),
            limits: SafetyProfile::Learning.limits(&Hardware { memory_mib }),
            staging_folder: "staging".to_owned(),
            resume: None,
            start: None,
            stop_after: None,
        };
        let times = WorkerTimes {
            greeting: Duration::from_secs(120),
            answer: Duration::from_secs(120),
            silence: Duration::from_secs(120),
            cancel: Duration::from_secs(60),
            exit: Duration::from_secs(30),
        };
        let order = SegmentOrder::new(&job, &times);
        fs::write(folder.join("job.json"), order.to_json().unwrap()).unwrap();
        Self {
            lab,
            folder,
            recipe,
            order,
        }
    }

    fn events(&self) -> PathBuf {
        self.folder.join("events.jsonl")
    }

    /// The command `name` with its options, not started yet.
    fn command(&self, name: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_easylabs-worker"));
        command
            .args(["remote", name])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        match name {
            "start" | "run" => {
                command.arg("--job").arg(self.folder.join("job.json"));
                command.arg("--events").arg(self.events());
                command.arg("--run-dir").arg(&self.folder);
            }
            "cancel" => {
                command.arg("--run-dir").arg(&self.folder);
            }
            _ => {}
        }
        command
    }

    /// Runs the command `name` to its end and returns the lines it printed for EasyLabs.
    fn call(&self, name: &str) -> Vec<String> {
        let Output { stdout, .. } = self.command(name).output().unwrap();
        String::from_utf8(stdout)
            .unwrap()
            .lines()
            .map(|line| line.strip_prefix(PREFIX).unwrap().to_owned())
            .collect()
    }

    /// Starts to follow the run from the byte `from`.
    fn follow(&self, from: u64) -> Follow {
        let mut command = self.command("follow");
        command.arg("--events").arg(self.events());
        command.args(["--from", &from.to_string()]);
        command.args(["--heartbeat-ms", "200", "--resources-ms", "200"]);
        let mut child = command.spawn().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Follow { child, output }
    }

    /// Follows the run until nothing of it lives any more, and returns its events. The
    /// watchdog of the lab ends the test if that never comes.
    fn await_end(&self) -> Vec<Event> {
        let mut follow = self.follow(0);
        while follow.event().is_ok() {}
        // This is no log yet: a run that ends before it begins reports nothing but its end.
        let text = fs::read_to_string(self.events()).unwrap();
        assert!(text.ends_with('\n'), "{text}");
        text.lines()
            .map(|line| Event::from_line(line).unwrap())
            .collect()
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        // No run outlives its test, however that ends; and only then can its folder go.
        let started = Instant::now();
        while started.elapsed() < PATIENCE {
            match self.command("cancel").output() {
                Ok(output) if output.stdout.ends_with(b"cancel-sent\n") => {
                    thread::sleep(Duration::from_millis(50));
                }
                _ => return,
            }
        }
    }
}

/// A running `remote follow`; dropping it ends it, as a broken connection does.
struct Follow {
    child: Child,
    output: BufReader<std::process::ChildStdout>,
}

impl Follow {
    /// The next line for EasyLabs; none at the end of the output.
    fn line(&mut self) -> Option<String> {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let line = line.strip_suffix('\n')?;
        Some(line.strip_prefix(PREFIX).unwrap().to_owned())
    }

    /// The next event and the byte after it; the last line instead once the follow ends.
    fn event(&mut self) -> Result<(u64, Event), String> {
        loop {
            let line = self.line().expect("the follow ends with an end line");
            if let Some(rest) = line.strip_prefix("event ") {
                let (end, event) = rest.split_once(' ').unwrap();
                return Ok((end.parse().unwrap(), Event::from_line(event).unwrap()));
            }
            if line.starts_with("end ") || line.starts_with("error ") {
                return Err(line);
            }
        }
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_run_goes_on_alone_and_every_event_arrives_once_over_broken_connections() {
    let machine = Machine::new("remote-follow", 30, 16_384);
    let started = machine.call("start");
    let [line] = &started[..] else {
        panic!("{started:?}");
    };
    let pid: u32 = line.strip_prefix("started ").unwrap().parse().unwrap();
    assert!(pid > 0);
    // Each connection breaks after four events, somewhere in the run.
    let mut events = Vec::new();
    let mut from = 0;
    let end = 'connections: loop {
        let mut follow = machine.follow(from);
        for _ in 0..4 {
            match follow.event() {
                Ok((offset, event)) => {
                    from = offset;
                    events.push(event);
                }
                Err(end) => break 'connections end,
            }
        }
    };
    let bytes = fs::read(machine.events()).unwrap();
    assert_eq!(end, format!("end {} final", bytes.len()));
    assert_eq!(from, u64::try_from(bytes.len()).unwrap());
    assert_eq!(events, EventLog::parse(&bytes).unwrap().events);
    // The files of the checkpoints are the ones the events name.
    let mut checkpoints = Vec::new();
    for event in &events {
        if let Event::Checkpoint { step, file, sha256 } = event {
            let bytes = fs::read(machine.folder.join(file)).unwrap();
            assert_eq!(&easylabs_ir::fingerprint(&bytes), sha256);
            checkpoints.push(*step);
        }
    }
    assert_eq!(checkpoints, [10, 20, 30]);
    // The run computed what the same run computes for the core of this computer.
    let here = machine.lab.start(&machine.recipe, None);
    let (events_here, end) = finish(&here);
    assert_eq!(end, JobEnd::Finished);
    assert_eq!(steps(&events), steps(&events_here));
    // Following a run that is over ends at once, with its engine told before the first event.
    let mut follow = machine.follow(0);
    let first = follow.line().unwrap();
    assert!(
        first.starts_with("engine {") && first.contains("\"burn\""),
        "{first}"
    );
    assert_eq!(machine.call("cancel"), ["not-running"]);
}

#[test]
fn a_cancel_stops_the_run_with_a_checkpoint_and_can_be_repeated() {
    let machine = Machine::new("remote-cancel", 2_000, 16_384);
    assert!(machine.call("start")[0].starts_with("started "));
    let mut follow = machine.follow(0);
    // The run computes: a step has arrived.
    while !matches!(follow.event().unwrap().1, Event::Step { .. }) {}
    assert_eq!(machine.call("cancel"), ["cancel-sent"]);
    let end = loop {
        if let Err(end) = follow.event() {
            break end;
        }
    };
    assert!(end.ends_with(" final"), "{end}");
    let events = machine.await_end();
    let [
        ..,
        Event::Checkpoint { step: kept, .. },
        Event::Cancelled { step },
    ] = &events[..]
    else {
        panic!("{:?}", events.last());
    };
    assert_eq!(kept, step);
    assert!(*step < 2_000);
}

#[test]
fn a_cancel_before_the_start_keeps_the_run_from_ever_beginning() {
    let machine = Machine::new("remote-cancel-first", 30, 16_384);
    assert_eq!(machine.call("cancel"), ["not-running"]);
    let refused = machine.call("start");
    assert!(
        refused[0].starts_with("error EL-WORKER-032 "),
        "{refused:?}"
    );
    assert!(!machine.events().exists());
    assert!(!machine.folder.join("staging").exists());
}

#[test]
fn a_cancel_at_the_moment_of_the_start_leaves_nothing_running() {
    for pause in [0, 10, 40, 160, 640] {
        let machine = Machine::new("remote-cancel-race", 2_000, 16_384);
        let start = machine.command("start").spawn().unwrap();
        thread::sleep(Duration::from_millis(pause));
        let answer = machine.call("cancel");
        let output = start.wait_with_output().unwrap();
        let started = String::from_utf8(output.stdout).unwrap();
        if started.starts_with("@easylabs/1 started ") {
            // The run lives and is told to stop, or it found the mark by itself and is over
            // by the time the cancel looks.
            assert!(
                answer == ["cancel-sent"] || answer == ["not-running"],
                "after {pause} ms: {answer:?}"
            );
            let events = machine.await_end();
            assert!(
                matches!(events.last(), Some(Event::Cancelled { .. })),
                "after {pause} ms: {:?}",
                events.last()
            );
        } else {
            assert!(
                started.contains(" error EL-WORKER-032 "),
                "after {pause} ms: {started}"
            );
            assert_eq!(answer, ["not-running"], "after {pause} ms");
            assert!(!machine.events().exists(), "after {pause} ms");
        }
    }
}

#[test]
fn a_run_is_started_only_once_and_only_from_a_whole_order_in_its_own_folder() {
    let mut machine = Machine::new("remote-start", 30, 16_384);
    let job = machine.folder.join("job.json");
    let whole = fs::read(&job).unwrap();
    let refused = |machine: &Machine, code: &str| {
        let lines = machine.call("start");
        assert!(lines[0].starts_with(&format!("error {code} ")), "{lines:?}");
        assert!(!machine.events().exists(), "{code}");
        // Nothing of this computer is in the message.
        assert!(!lines[0].contains("easylabs-worker-remote"), "{lines:?}");
    };
    fs::write(&job, &whole[..whole.len() / 2]).unwrap();
    refused(&machine, "EL-WORKER-031");
    fs::remove_file(&job).unwrap();
    refused(&machine, "EL-WORKER-031");
    machine.order.job.run_folder = "runs/r2".to_owned();
    fs::write(&job, machine.order.to_json().unwrap()).unwrap();
    refused(&machine, "EL-WORKER-031");
    // The event file elsewhere.
    fs::write(&job, &whole).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_easylabs-worker"));
    command.args(["remote", "start", "--job"]).arg(&job);
    let elsewhere = machine.lab.scratch.path("elsewhere.jsonl");
    command.arg("--events").arg(&elsewhere);
    command.arg("--run-dir").arg(&machine.folder);
    let output = command.output().unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains(" error EL-WORKER-030 "));
    assert!(!elsewhere.exists());
    // None of these kept the run from being started, once.
    assert!(machine.call("start")[0].starts_with("started "));
    let again = machine.call("start");
    assert!(again[0].starts_with("error EL-WORKER-033 "), "{again:?}");
    machine.await_end();
}

#[test]
fn a_run_that_fails_before_its_first_step_says_why_and_names_no_folder() {
    let machine = Machine::new("remote-fails", 30, 16_384);
    let bytes = fs::read(machine.folder.join("dataset.json")).unwrap();
    for split in DatasetManifest::from_json(&bytes).unwrap().splits {
        fs::remove_file(machine.lab.project.folder.join(split.file)).unwrap();
    }
    assert!(machine.call("start")[0].starts_with("started "));
    let events = machine.await_end();
    let [
        Event::Failed {
            step: 0, message, ..
        },
    ] = &events[..]
    else {
        panic!("{events:?}");
    };
    let folder = machine.lab.scratch.root.file_name().unwrap();
    assert!(!message.contains(folder.to_str().unwrap()), "{message}");
}

#[test]
fn the_cap_of_the_order_holds_for_the_run() {
    let lab = Lab::new("remote-cap");
    let recipe = common::big_data(&lab, 96 * 1024 * 1024);
    // The order of a computer with 256 MiB: the worker gets 64 MiB.
    let machine = Machine::with(lab, recipe, 256);
    assert!(machine.call("start")[0].starts_with("started "));
    let events = machine.await_end();
    let [Event::Failed { code, message, .. }] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(code, common::OVER_THE_CAP, "{message}");
    assert!(message.contains("64 MiB"), "{message}");
}

#[test]
fn a_run_whose_process_is_killed_is_reported_as_gone() {
    let machine = Machine::new("remote-gone", 2_000, 16_384);
    // What a start does, except that the run is a child of this test, which can end it.
    fs::write(machine.events(), "").unwrap();
    let mut run = machine.command("run").spawn().unwrap();
    while !machine.folder.join("remote.pid").exists() {
        assert!(run.try_wait().unwrap().is_none(), "the run ended");
        thread::sleep(Duration::from_millis(20));
    }
    let mut follow = machine.follow(0);
    while !matches!(follow.event().unwrap().1, Event::Step { .. }) {}
    run.kill().unwrap();
    run.wait().unwrap();
    let end = loop {
        if let Err(end) = follow.event() {
            break end;
        }
    };
    assert!(end.ends_with(" gone"), "{end}");
    let log = EventLog::load(&machine.events(), 1 << 24).unwrap();
    assert_eq!(log.status(), RunStatus::Incomplete);
    assert_eq!(machine.call("cancel"), ["not-running"]);
}

/// A power cut takes back the steps that were not on the disk of the machine yet, also those
/// somebody read already. The run is over, and nothing comes after what was read. An error
/// would come again with every connection.
#[test]
fn a_run_whose_machine_lost_the_last_steps_it_reported_is_gone() {
    let machine = Machine::new("remote-power-cut", 2_000, 16_384);
    // As above, the run is a child of this test, which can end it.
    fs::write(machine.events(), "").unwrap();
    let mut run = machine.command("run").spawn().unwrap();
    while !machine.folder.join("remote.pid").exists() {
        assert!(run.try_wait().unwrap().is_none(), "the run ended");
        thread::sleep(Duration::from_millis(20));
    }
    let mut follow = machine.follow(0);
    let mut kept = 0;
    let read = loop {
        let (end, event) = follow.event().unwrap();
        if matches!(event, Event::Step { .. }) {
            break end;
        }
        kept = end;
    };
    drop(follow);
    run.kill().unwrap();
    run.wait().unwrap();
    // The disk has the lines before that step, and the beginning of its line. The file ends
    // there, or it kept its length and is empty from there on.
    let bytes = fs::read(machine.events()).unwrap();
    let kept = usize::try_from(kept).unwrap() + 5;
    let mut blank = bytes.clone();
    blank[kept..].fill(0);
    for left in [&bytes[..kept], &blank[..]] {
        fs::write(machine.events(), left).unwrap();
        let end = machine.follow(read).event().unwrap_err();
        assert_eq!(end, format!("end {read} gone"), "{} bytes", left.len());
    }
}
