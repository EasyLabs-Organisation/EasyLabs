//! The fake worker: the test program started with `--fake-worker <mode>`. It speaks the
//! protocol of the core, honestly in the mode `good` and wrongly in every other mode.

use easylabs_api::PortTypes;
use easylabs_core::{
    Failure,
    protocol::{
        BlockSummary, BlockVerdict, CheckSummary, DeviceSummary, EvaluationAnswer, GraphProblem,
        IdChance, LineRead, NodeSummary, PortSummary, Request, SourceFault, TrainJob, TryOutPiece,
        TryOutStop, WorkerMessage, decode_line, read_line_bounded,
    },
};
use easylabs_ir::{
    BlockId, DType, DeviceChoice, Dim, EngineInfo, Event, Graph, JsonFile, MAX_JSON_BYTES, NodeId,
    Recipe, RunFileKind, TensorType, fingerprint,
};
use easylabs_weights::{WeightLimits, WeightsBuilder};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufReader, Write, stdin, stdout},
    process::{Command, ExitCode, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// The name of the device the fake worker reports.
pub const DEVICE: &str = "fake device";
/// The name of the device the fake worker reports in the mode `other-device`.
pub const OTHER_DEVICE: &str = "other fake device";
/// The names of the graphics card the fake worker reports in the modes `old-driver` and
/// `new-driver`: the same card, before and after its driver was updated.
pub const CARD_DRIVERS: [&str; 2] = [
    "fake card (Vulkan, driver FAKE 1.0)",
    "fake card (Vulkan, driver FAKE 2.0)",
];
/// The length of the long texts of the modes that test the bounds of messages: the text
/// budget of the learning profile, so a text of the worker passes alone but not with what
/// the core adds to it.
pub const LONG_TEXT: usize = 8_192;
/// The length of the texts of the modes `dirty` and `huge-device`: far beyond what the core
/// passes on, but within the text limit of the standard profile, so that only the bound of
/// what is passed on can cut them, and small enough that a dozen fit one line.
pub const DIRTY_BYTES: usize = 40_000;

/// A text of the mode `dirty`: [`DIRTY_BYTES`] long, with control sequences at its start,
/// inside and at its end.
pub fn dirty_text() -> String {
    let half = "y".repeat(DIRTY_BYTES / 2);
    format!("\u{1b}[31m{half}\r\u{7}{half}\u{1b}[2J")
}

fn send(message: &WorkerMessage) {
    let mut line = serde_json::to_string(message).unwrap();
    line.push('\n');
    let mut out = stdout().lock();
    let _ = out.write_all(line.as_bytes());
    let _ = out.flush();
}

fn raw(bytes: &[u8]) {
    let mut out = stdout().lock();
    let _ = out.write_all(bytes);
    let _ = out.flush();
}

fn event(event: Event) {
    send(&WorkerMessage::Event { event });
}

fn hang() -> ! {
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

/// What a training order says, with the recipe read from the run folder.
struct Order {
    job: TrainJob,
    steps: u64,
    every: u64,
    /// Whether the recipe trains an adapter.
    adapter: bool,
}

fn read_order() -> (Order, BufReader<std::io::Stdin>) {
    let mut reader = BufReader::new(stdin());
    let LineRead::Line(line) = read_line_bounded(&mut reader, MAX_JSON_BYTES).unwrap() else {
        std::process::exit(2);
    };
    let Request::Train { job, .. } = decode_line::<Request>(&line).unwrap() else {
        std::process::exit(2);
    };
    let recipe_path = job.project.join(&job.run_folder).join("recipe.json");
    let recipe = Recipe::from_json(&fs::read(recipe_path).unwrap()).unwrap();
    let order = Order {
        steps: recipe.steps,
        every: recipe.checkpoint_every,
        adapter: recipe.adapter.is_some(),
        job,
    };
    (order, reader)
}

fn started(job: &TrainJob, step: u64) -> Event {
    Event::Started {
        schema_version: 1,
        run_id: job.run_id.clone(),
        step,
        device: if std::env::args().any(|argument| argument == "other-device") {
            OTHER_DEVICE.to_owned()
        } else if std::env::args().any(|argument| argument == "old-driver") {
            CARD_DRIVERS[0].to_owned()
        } else if std::env::args().any(|argument| argument == "new-driver") {
            CARD_DRIVERS[1].to_owned()
        } else if std::env::args().any(|argument| argument == "long-device") {
            "d".repeat(LONG_TEXT)
        } else if std::env::args().any(|argument| argument == "huge-device") {
            "d".repeat(DIRTY_BYTES)
        } else {
            DEVICE.to_owned()
        },
        inputs_sha256: None,
    }
}

/// How many numbers train, said at `step`.
fn counts(step: u64) -> Event {
    Event::Parameters {
        step,
        trainable: 12,
        frozen: 0,
    }
}

fn step(step: u64) -> Event {
    Event::Step {
        step,
        loss: 1.0 / step as f64,
        learning_rate: 0.1,
    }
}

/// The bytes of the checkpoint of `step`: a text, or in the modes `weights`,
/// `foreign-weights` and `adapter-weights` a weight file with one tensor, of a node of the
/// graph, of a node it does not have, and of an adapter.
fn checkpoint_bytes(step: u64) -> Vec<u8> {
    let named = |mode: &str| std::env::args().any(|argument| argument == mode);
    let tensor = if named("weights") {
        "emb/table"
    } else if named("foreign-weights") {
        "elsewhere/table"
    } else if named("adapter-weights") {
        "lora:emb/table:a"
    } else {
        return format!("fake checkpoint of step {step}").into_bytes();
    };
    let mut weights = WeightsBuilder::new();
    weights.add_f32(tensor, vec![1], &[step as f32]).unwrap();
    weights.to_bytes(&WeightLimits::unbounded()).unwrap()
}

/// Writes a checkpoint file of `step` to the staging folder of `job` and returns its event.
fn checkpoint(job: &TrainJob, step: u64) -> Event {
    let bytes = checkpoint_bytes(step);
    let file = format!("{}/step{step}.safetensors", job.staging_folder);
    let path = job.project.join(&job.run_folder).join(&file);
    fs::write(path, &bytes).unwrap();
    Event::Checkpoint {
        step,
        file,
        sha256: fingerprint(&bytes),
    }
}

/// Writes the file of the adapter trained for `step` steps to the staging folder of `job` and
/// returns its event; in the mode `short-adapter` it states one byte too much.
fn adapter(job: &TrainJob, step: u64) -> Event {
    let bytes = format!("fake adapter of step {step}").into_bytes();
    let file = format!("{}/adapter.safetensors", job.staging_folder);
    fs::write(job.project.join(&job.run_folder).join(&file), &bytes).unwrap();
    let extra = u64::from(std::env::args().any(|argument| argument == "short-adapter"));
    Event::File {
        step,
        kind: RunFileKind::Adapter,
        file,
        sha256: fingerprint(&bytes),
        bytes: bytes.len() as u64 + extra,
    }
}

/// Trains honestly: every step, checkpoints, a stop on request or after `stop_after`. With
/// `held`, it waits after its first step until it is cancelled, so that a test sees the run
/// running however busy the computer is.
fn honest(
    order: &Order,
    reader: BufReader<std::io::Stdin>,
    delay: Duration,
    held: bool,
) -> ExitCode {
    let cancel = Arc::new(AtomicBool::new(false));
    let watched = Arc::clone(&cancel);
    thread::spawn(move || {
        let mut reader = reader;
        let _ = read_line_bounded(&mut reader, MAX_JSON_BYTES);
        watched.store(true, Ordering::SeqCst);
    });
    let job = &order.job;
    let first = job.resume.as_ref().map_or(0, |resume| resume.step);
    let mut saved = job.resume.as_ref().map(|resume| resume.step);
    event(started(job, first));
    if std::env::args().any(|argument| argument == "counts") {
        event(counts(first));
    }
    let mut done = first;
    while done < order.steps {
        while held && done > first && !cancel.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(5));
        }
        let stop = job.stop_after.is_some_and(|after| done >= after);
        if cancel.load(Ordering::SeqCst) || stop {
            if done > 0 && saved != Some(done) {
                event(checkpoint(job, done));
            }
            event(Event::Cancelled { step: done });
            return ExitCode::SUCCESS;
        }
        thread::sleep(delay);
        done += 1;
        event(step(done));
        if done < order.steps && done.is_multiple_of(order.every) {
            event(checkpoint(job, done));
            saved = Some(done);
        }
    }
    if saved != Some(done) {
        event(checkpoint(job, done));
    }
    let forgets = std::env::args().any(|argument| argument == "no-adapter");
    if order.adapter && !forgets {
        event(adapter(job, done));
    }
    event(Event::Finished {
        step: done,
        loss: 1.0 / done as f64,
    });
    ExitCode::SUCCESS
}

/// Trains honestly to the end, reports the finish, waits until the core closes its input,
/// and only then deletes the checkpoint of its last step, under the name the core gave it in
/// the folder of the first segment: the file the finish rests on.
fn vanish(order: &Order, mut reader: BufReader<std::io::Stdin>) -> ExitCode {
    let job = &order.job;
    event(started(job, 0));
    for done in 1..=order.steps {
        event(step(done));
        if done.is_multiple_of(order.every) || done == order.steps {
            event(checkpoint(job, done));
        }
    }
    event(Event::Finished {
        step: order.steps,
        loss: 1.0 / order.steps as f64,
    });
    while let Ok(LineRead::Line(_)) = read_line_bounded(&mut reader, MAX_JSON_BYTES) {}
    let last = format!("checkpoints/part1/step{}.safetensors", order.steps);
    let _ = fs::remove_file(job.project.join(&job.run_folder).join(last));
    ExitCode::SUCCESS
}

/// Trains up to its first checkpoint and ends in the middle of writing it, as a worker the
/// cap or a crash ends does. It writes as the real worker does, into the staging folder:
/// the engine makes a temporary file there and gives it its name through a hard link. It
/// ends at `point` 1 once the temporary file is there, at 2 once the checkpoint has its
/// name in the staging folder, never reporting it, and at 3 right after it reported it.
fn die_writing(order: &Order, point: u8) -> ExitCode {
    let job = &order.job;
    let saved = order.every.min(order.steps);
    event(started(job, 0));
    for done in 1..=saved {
        event(step(done));
    }
    if point >= 3 {
        event(checkpoint(job, saved));
    } else {
        let folder = job.project.join(&job.run_folder).join(&job.staging_folder);
        let temporary = folder.join(format!(
            ".step{saved}.safetensors.{}.0.tmp",
            std::process::id()
        ));
        fs::write(&temporary, b"a checkpoint being written").unwrap();
        if point >= 2 {
            fs::hard_link(&temporary, folder.join(format!("step{saved}.safetensors"))).unwrap();
        }
    }
    eprintln!("fake worker ended while it wrote a checkpoint");
    ExitCode::from(3)
}

/// Trains to its first checkpoint, reports one more step, writes the checkpoint of a later
/// step it never reports, as a worker that runs ahead of the core does, and ends.
fn ahead(order: &Order) -> ExitCode {
    let job = &order.job;
    event(started(job, 0));
    event(step(1));
    event(step(2));
    event(checkpoint(job, 2));
    event(step(3));
    let _ = checkpoint(job, 4);
    eprintln!("fake worker ended ahead of the core");
    ExitCode::from(3)
}

/// Does one step and then waits, without a clock, until the core cancels (a line on its
/// input or the end of its input); then writes the checkpoint of that step, with `extra`
/// more bytes in it, and reports the stop. It never finishes on its own.
fn until_cancel(order: &Order, mut reader: BufReader<std::io::Stdin>, extra: usize) -> ExitCode {
    let job = &order.job;
    event(started(job, 0));
    event(step(1));
    let _ = read_line_bounded(&mut reader, MAX_JSON_BYTES);
    let mut bytes = b"fake checkpoint of step 1".to_vec();
    bytes.resize(bytes.len() + extra, 7);
    let file = format!("{}/step1.safetensors", job.staging_folder);
    fs::write(job.project.join(&job.run_folder).join(&file), &bytes).unwrap();
    event(Event::Checkpoint {
        step: 1,
        file,
        sha256: fingerprint(&bytes),
    });
    event(Event::Cancelled { step: 1 });
    ExitCode::SUCCESS
}

/// Does every step up to the one it has to stop after, or else to the end, writes one large
/// checkpoint, of its last step, and says by the file `checkpoint.reported` in the project
/// folder that it reported it. Then it reports its end, whatever the core asks of it: nothing is
/// left to stop.
fn large_at_the_end(order: &Order) -> ExitCode {
    let job = &order.job;
    let last = job
        .stop_after
        .map_or(order.steps, |after| after.min(order.steps));
    event(started(job, 0));
    for done in 1..=last {
        event(step(done));
    }
    let bytes = vec![7_u8; 128 << 20];
    let file = format!("{}/step{last}.safetensors", job.staging_folder);
    fs::write(job.project.join(&job.run_folder).join(&file), &bytes).unwrap();
    event(Event::Checkpoint {
        step: last,
        file,
        sha256: fingerprint(&bytes),
    });
    fs::write(job.project.join("checkpoint.reported"), b"reported").unwrap();
    event(if last < order.steps {
        Event::Cancelled { step: last }
    } else {
        Event::Finished {
            step: last,
            loss: 1.0 / last as f64,
        }
    });
    ExitCode::SUCCESS
}

/// The child of the mode `silent-with-child`: it locks the file `rest[0]`, says so by
/// making the file `rest[1]`, and then waits until it is ended. Its lock ends with it.
fn hold_lock(rest: &[String]) -> ExitCode {
    let (Some(lock), Some(ready)) = (rest.first(), rest.get(1)) else {
        return ExitCode::from(2);
    };
    let Ok(file) = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)
    else {
        return ExitCode::from(2);
    };
    if file.lock().is_err() || fs::write(ready, b"locked").is_err() {
        return ExitCode::from(2);
    }
    hang()
}

/// Starts a child of this program that holds a lock on `child.lock` in the project folder
/// and returns once it holds it. The child inherits the output of the worker.
fn start_child(job: &TrainJob) {
    let lock = job.project.join("child.lock");
    let ready = job.project.join("child.ready");
    let started = Command::new(std::env::current_exe().unwrap())
        .args(["--fake-worker", "hold-lock"])
        .arg(&lock)
        .arg(&ready)
        .stdin(Stdio::null())
        .spawn();
    if started.is_err() {
        std::process::exit(2);
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ready.exists() {
        if Instant::now() > deadline {
            std::process::exit(2);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Acts as a worker in `mode`; `rest` are the arguments after the mode.
pub fn act(mode: &str, rest: &[String]) -> ExitCode {
    let engine = |name: &str| EngineInfo {
        name: name.to_owned(),
        version: "1.0".to_owned(),
    };
    match mode {
        "silent" => return ExitCode::SUCCESS,
        "hang-before-hello" => hang(),
        "hold-lock" => return hold_lock(rest),
        "unknown-type-first" => {
            unknown_type();
            hang();
        }
        "bad-long-first" => {
            bad_long();
            return ExitCode::from(1);
        }
        "loud-exit-first" => return loud_exit(),
        _ => {}
    }
    let name = match mode {
        "other-engine" => "other".to_owned(),
        "long-engine" => "e".repeat(LONG_TEXT),
        _ => "fake".to_owned(),
    };
    send(&WorkerMessage::Hello {
        schema_version: 1,
        engine: engine(&name),
    });
    if mode == "unknown-answer" {
        let mut reader = BufReader::new(stdin());
        let _ = read_line_bounded(&mut reader, MAX_JSON_BYTES);
        unknown_type();
        hang();
    }
    if mode == "long-problem" {
        return long_problem();
    }
    if mode == "bad-code" {
        send(&WorkerMessage::Failure {
            failure: Failure::new("NOPE", "a code that is not one"),
        });
        return ExitCode::from(1);
    }
    if mode == "deaf" {
        // Greets and then never reads its input, however much the core writes to it.
        hang();
    }
    if mode == "echo" {
        return echo();
    }
    if mode == "dirty" {
        return dirty();
    }
    if let Some(way) = mode.strip_prefix("survey-") {
        return survey(way);
    }
    if let Some(way) = mode.strip_prefix("evaluate-") {
        return evaluation(way);
    }
    if let Some(how) = mode.strip_prefix("try-") {
        return try_out(how);
    }
    let (order, reader) = read_order();
    let job = &order.job;
    match mode {
        "good" | "other-engine" | "other-device" | "old-driver" | "new-driver" | "long-device"
        | "huge-device" | "long-engine" | "weights" | "foreign-weights" | "adapter-weights"
        | "no-adapter" | "short-adapter" => {
            return honest(&order, reader, Duration::ZERO, false);
        }
        "slow" => return honest(&order, reader, Duration::from_millis(40), false),
        "counts" => return honest(&order, reader, Duration::ZERO, false),
        "record-start" => {
            // Notes the weights each order starts from beside the project, then trains
            // honestly.
            let mut line = serde_json::to_string(&job.start).unwrap();
            line.push('\n');
            let mut notes = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(job.project.join("worker-starts.jsonl"))
                .unwrap();
            notes.write_all(line.as_bytes()).unwrap();
            drop(notes);
            return honest(&order, reader, Duration::ZERO, false);
        }
        "held" => return honest(&order, reader, Duration::ZERO, true),
        "record-limits" => {
            // Notes the limits of each order it gets beside the project, then trains honestly.
            let mut line = serde_json::to_string(&job.limits).unwrap();
            line.push('\n');
            let mut notes = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(job.project.join("worker-limits.jsonl"))
                .unwrap();
            notes.write_all(line.as_bytes()).unwrap();
            drop(notes);
            return honest(&order, reader, Duration::ZERO, false);
        }
        "until-cancel" => return until_cancel(&order, reader, 0),
        "until-cancel-large" => return until_cancel(&order, reader, 16 << 20),
        "large-at-the-end" => return large_at_the_end(&order),
        "vanish" => return vanish(&order, reader),
        "die-writing-1" => return die_writing(&order, 1),
        "die-writing-2" => return die_writing(&order, 2),
        "die-writing-3" => return die_writing(&order, 3),
        "ahead" => return ahead(&order),
        "allocate" => {
            let mut memory: Vec<u8> = Vec::new();
            let message = match memory.try_reserve_exact(1 << 30) {
                Ok(()) => "granted",
                Err(_) => "refused",
            };
            // macOS grants every program all it asks for. There the cap ends the one that uses
            // too much of it, a moment later.
            if cfg!(target_os = "macos") {
                memory = vec![1; 1 << 30];
                std::hint::black_box(&memory);
                std::thread::sleep(Duration::from_secs(1));
            }
            send(&WorkerMessage::Failure {
                failure: Failure::new("EL-TEST-001", format!("1 GiB was {message}")),
            });
            return ExitCode::from(1);
        }
        "wrong-run-id" => {
            let mut wrong = job.clone();
            wrong.run_id = "another-run".to_owned();
            event(started(&wrong, 0));
            hang();
        }
        "silent-with-child" => start_child(job),
        _ => {}
    }
    event(started(job, 0));
    event(step(1));
    match mode {
        "garbage" => raw(b"this is not a line of the protocol\n"),
        "unknown-type" => unknown_type(),
        "huge-checkpoint" => {
            // A large file of zeros, made at once; its checksum is wrong.
            let file = format!("{}/step1.safetensors", job.staging_folder);
            let path = job.project.join(&job.run_folder).join(&file);
            fs::File::create(&path)
                .and_then(|made| made.set_len(512 << 20))
                .unwrap();
            event(Event::Checkpoint {
                step: 1,
                file,
                sha256: "0".repeat(64),
            });
        }
        "bad-long" => {
            bad_long();
            return ExitCode::from(1);
        }
        "loud-exit" => return loud_exit(),
        "huge-line" => {
            raw(&vec![b'x'; MAX_JSON_BYTES + 10]);
            raw(b"\n");
        }
        "wrong-step" => event(step(3)),
        "late-counts" => event(counts(1)),
        "bad-checksum" => {
            let Event::Checkpoint { step, file, .. } = checkpoint(job, 1) else {
                unreachable!()
            };
            event(Event::Checkpoint {
                step,
                file,
                sha256: "0".repeat(64),
            });
        }
        "foreign-checkpoint" => {
            // A worker that names its checkpoint itself, as only the core may.
            let Event::Checkpoint { step, file, sha256 } = checkpoint(job, 1) else {
                unreachable!()
            };
            let named = "checkpoints/part1/step1.safetensors";
            let folder = job.project.join(&job.run_folder);
            fs::create_dir_all(folder.join("checkpoints/part1")).unwrap();
            fs::hard_link(folder.join(&file), folder.join(named)).unwrap();
            event(Event::Checkpoint {
                step,
                file: named.to_owned(),
                sha256,
            });
        }
        "escape-checkpoint" => event(Event::Checkpoint {
            step: 1,
            file: "../../escape.safetensors".to_owned(),
            sha256: "0".repeat(64),
        }),
        "failed-event" => event(Event::Failed {
            step: 1,
            code: "NOT-A-CODE".to_owned(),
            message: "A".repeat(200_000),
        }),
        "lying-finished" => event(Event::Finished {
            step: order.steps,
            loss: 0.5,
        }),
        "exit-early" => {
            event(step(2));
            eprintln!("fake worker gave up");
            return ExitCode::from(3);
        }
        "exit-after-checkpoint" => {
            for done in 2..=12 {
                event(step(done));
                if done == 10 {
                    event(checkpoint(job, 10));
                }
            }
            eprintln!("fake worker gave up after a checkpoint");
            return ExitCode::from(3);
        }
        "panic" => panic!("fake worker panics on purpose"),
        "abort" => std::process::abort(),
        "crash-mid-line" => {
            raw(b"{\"message\":\"event\",\"ev");
            return ExitCode::SUCCESS;
        }
        "odd-left-over" => {
            // A checkpoint whose temporary file has a name of the worker's own and stays; the
            // worker goes on once the test says so.
            let saved = checkpoint(job, 1);
            let Event::Checkpoint { file: target, .. } = &saved else {
                unreachable!()
            };
            let folder = job.project.join(&job.run_folder).join(&job.staging_folder);
            fs::write(folder.join("step1.safetensors.partial"), b"half").unwrap();
            send(&WorkerMessage::LeftOver {
                target: target.clone(),
                file: "step1.safetensors.partial".to_owned(),
                reason: "a scanner holds it".to_owned(),
            });
            event(saved);
            let go = job.project.join("go");
            let deadline = Instant::now() + Duration::from_secs(20);
            while !go.exists() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            send(&WorkerMessage::Failure {
                failure: Failure::new("EL-TEST-002", "stops on purpose"),
            });
            return ExitCode::from(1);
        }
        "failure" => {
            let mut failure =
                Failure::new("EL-API-403", "node \"hidden\": \u{1b}[31mbad\u{7} value");
            failure.node = Some(NodeId::new("hidden"));
            send(&WorkerMessage::Failure { failure });
            return ExitCode::from(1);
        }
        "flood" => {
            // Steps, each with a large checkpoint the core has to read, as fast as the pipe
            // takes them. The checkpoints are hard links of one file, so they cost the core
            // much more time than this worker.
            let bytes = vec![7_u8; 16 << 20];
            let source = job.project.join("flood.bin");
            fs::write(&source, &bytes).unwrap();
            let sha256 = fingerprint(&bytes);
            let folder = job.project.join(&job.run_folder);
            for done in 2..order.steps {
                event(step(done));
                let file = format!("{}/step{done}.safetensors", job.staging_folder);
                fs::hard_link(&source, folder.join(&file)).unwrap();
                event(Event::Checkpoint {
                    step: done,
                    file,
                    sha256: sha256.clone(),
                });
            }
        }
        "hang-after-start" | "silent-with-child" => {}
        other => {
            eprintln!("unknown fake mode {other}");
            return ExitCode::from(2);
        }
    }
    hang()
}

/// The worker of the mode `echo`: answers a short order with what the core sent it. The
/// limits of a check come back in its result: the most nodes as the parameter count, the
/// processor share and the memory as its outputs. A list of blocks comes back as one block
/// whose title names the most nodes and the project folder. A list of devices comes back as
/// the folder the worker runs in and the names of the variables of its environment.
fn echo() -> ExitCode {
    let mut reader = BufReader::new(stdin());
    let LineRead::Line(line) = read_line_bounded(&mut reader, MAX_JSON_BYTES).unwrap() else {
        return ExitCode::from(2);
    };
    let answer = match decode_line::<Request>(&line).unwrap() {
        Request::Check { check, .. } => WorkerMessage::Checked {
            report: CheckSummary {
                parameter_count: u64::try_from(check.limits.graph.max_nodes).unwrap_or(u64::MAX),
                frozen_parameter_count: None,
                adapter_matrices: Vec::new(),
                pairs: None,
                outputs: vec![
                    format!("cpu {}", check.limits.worker.cpu_percent),
                    format!("memory {}", check.limits.worker.memory_mib),
                ],
                sequence_length: None,
                data_bytes: None,
                device: None,
                nodes: Vec::new(),
                problems: Vec::new(),
            },
        },
        Request::Blocks {
            project, limits, ..
        } => WorkerMessage::Blocks {
            blocks: vec![BlockSummary {
                id: BlockId::new("echo"),
                kind: "layer".to_owned(),
                title: format!(
                    "nodes {} project {}",
                    limits.graph.max_nodes,
                    serde_json::to_string(&project).unwrap()
                ),
                summary: String::new(),
                source: "native".to_owned(),
                file: None,
                origin: None,
                inputs: Vec::new(),
                outputs: Vec::new(),
                verdict: BlockVerdict::BuiltIn,
                params: Vec::new(),
                refuses_tokens: false,
                problem: None,
                fault: None,
            }],
        },
        Request::Devices { .. } => WorkerMessage::Devices {
            devices: environment()
                .into_iter()
                .map(|name| DeviceSummary {
                    kind: DeviceChoice::Cpu,
                    name,
                    repeats_exactly: true,
                })
                .collect(),
        },
        Request::Train { .. }
        | Request::Evaluate { .. }
        | Request::TryOut { .. }
        | Request::Merge { .. } => return ExitCode::from(2),
    };
    send(&answer);
    ExitCode::SUCCESS
}

/// A port of a layer whose texts are `text`.
fn dirty_port(text: &str) -> PortSummary {
    PortSummary {
        name: text.to_owned(),
        summary: text.to_owned(),
        from_batch: false,
    }
}

/// The number of batches the worker of [`evaluation`] reports.
const BATCHES: u64 = 8;

fn batches_done(done: u64) {
    send(&WorkerMessage::Progress {
        done,
        total: BATCHES,
    });
}

/// The worker of the modes `evaluate-<way>`: reports the progress of an evaluation, half a
/// second between two lines. In the way `slow` it goes on to the end and answers; in `stuck`
/// it falls silent after half of the batches; in `backwards` it then counts back.
fn evaluation(way: &str) -> ExitCode {
    let mut reader = BufReader::new(stdin());
    let LineRead::Line(line) = read_line_bounded(&mut reader, MAX_JSON_BYTES).unwrap() else {
        return ExitCode::from(2);
    };
    let Request::Evaluate { job, .. } = decode_line::<Request>(&line).unwrap() else {
        return ExitCode::from(2);
    };
    for done in 0..=BATCHES {
        if done > BATCHES / 2 {
            match way {
                "slow" => {}
                "stuck" => hang(),
                _ => {
                    batches_done(0);
                    hang();
                }
            }
        }
        batches_done(done);
        thread::sleep(Duration::from_millis(500));
    }
    let recipe_path = job.project.join(&job.run_folder).join("recipe.json");
    let recipe = Recipe::from_json(&fs::read(recipe_path).unwrap()).unwrap();
    send(&WorkerMessage::Evaluated {
        report: EvaluationAnswer {
            step: job.checkpoint.step,
            sequence_length: 1,
            sequences: BATCHES * u64::from(recipe.batch),
            batches: BATCHES,
            loss_bits: 1.5_f64.to_bits(),
            correct: None,
            pairs: None,
        },
    });
    ExitCode::SUCCESS
}

/// The worker of the mode `dirty`: answers a short order with every text a
/// [`dirty_text`], the identifier of its block and the value of its parameter too, and the
/// problem of its block with a code of EasyLabs and a dirty message.
fn dirty() -> ExitCode {
    let mut reader = BufReader::new(stdin());
    let LineRead::Line(line) = read_line_bounded(&mut reader, MAX_JSON_BYTES).unwrap() else {
        return ExitCode::from(2);
    };
    let text = dirty_text();
    let answer = match decode_line::<Request>(&line).unwrap() {
        Request::Check { .. } => WorkerMessage::Checked {
            report: CheckSummary {
                parameter_count: 1,
                frozen_parameter_count: None,
                adapter_matrices: Vec::new(),
                pairs: None,
                outputs: vec![text.clone(), text.clone()],
                sequence_length: None,
                data_bytes: None,
                device: Some(text),
                nodes: Vec::new(),
                problems: Vec::new(),
            },
        },
        Request::Blocks { .. } => WorkerMessage::Blocks {
            blocks: vec![BlockSummary {
                id: BlockId::new(text.clone()),
                kind: text.clone(),
                title: text.clone(),
                summary: text.clone(),
                source: text.clone(),
                file: Some(text.clone()),
                origin: Some(BlockId::new(text.clone())),
                inputs: vec![dirty_port(&text)],
                outputs: vec![dirty_port(&text)],
                verdict: BlockVerdict::Rejected {
                    file: Some(text.clone()),
                    line: Some(1),
                    column: None,
                },
                params: vec![easylabs_core::protocol::ParamSummary {
                    name: text.clone(),
                    kind: text.clone(),
                    default: Some(easylabs_ir::ParamValue::Text(text.clone())),
                    summary: text.clone(),
                }],
                refuses_tokens: false,
                fault: Some(SourceFault {
                    code: "EL-FORMULA-008".to_owned(),
                    values: BTreeMap::from([
                        ("name".to_owned(), text.clone()),
                        (text.clone(), text.clone()),
                    ]),
                }),
                problem: Some(Failure::new("EL-API-232", text)),
            }],
        },
        Request::Devices { .. } => WorkerMessage::Devices {
            devices: vec![DeviceSummary {
                kind: DeviceChoice::Cpu,
                name: text,
                repeats_exactly: true,
            }],
        },
        Request::Train { .. }
        | Request::Evaluate { .. }
        | Request::TryOut { .. }
        | Request::Merge { .. } => return ExitCode::from(2),
    };
    send(&answer);
    ExitCode::SUCCESS
}

/// The worker of the modes `survey-...`: answers the check of a graph as [`surveyed`] says.
fn survey(way: &str) -> ExitCode {
    let mut reader = BufReader::new(stdin());
    let LineRead::Line(line) = read_line_bounded(&mut reader, MAX_JSON_BYTES).unwrap() else {
        return ExitCode::from(2);
    };
    let Request::Check { check, .. } = decode_line::<Request>(&line).unwrap() else {
        return ExitCode::from(2);
    };
    send(&WorkerMessage::Checked {
        report: surveyed(way, &check.graph),
    });
    ExitCode::SUCCESS
}

/// What the worker of the mode `survey-<way>` says about `graph`: something of its first node,
/// and a problem of it and of a node the graph does not have, every text a [`dirty_text`]. In
/// the mode `survey-twice` it speaks of the first node twice, in the mode `survey-stranger` of
/// a node the graph does not have in its place.
fn surveyed(way: &str, graph: &Graph) -> CheckSummary {
    let first = graph.nodes[0].id.clone();
    let stranger = NodeId::new("stranger");
    let of_length_three = |axes| TensorType {
        dtype: DType::F32,
        shape: vec![Dim::Fixed(3); axes],
    };
    let known = |node: &NodeId| NodeSummary {
        node: node.clone(),
        outputs: PortTypes::from([
            ("out".to_owned(), of_length_three(1)),
            ("wide".to_owned(), of_length_three(DIRTY_BYTES)),
            (dirty_text(), of_length_three(1)),
        ]),
        parameter_count: 7,
    };
    let problem = |node: &NodeId| GraphProblem {
        failure: Failure {
            node: Some(node.clone()),
            ..Failure::new("EL-API-232", dirty_text())
        },
        values: BTreeMap::from([(dirty_text(), dirty_text())]),
    };
    CheckSummary {
        parameter_count: 7,
        frozen_parameter_count: None,
        adapter_matrices: Vec::new(),
        pairs: None,
        outputs: Vec::new(),
        sequence_length: None,
        data_bytes: None,
        device: None,
        nodes: match way {
            "twice" => vec![known(&first), known(&first)],
            "stranger" => vec![known(&stranger)],
            _ => vec![known(&first)],
        },
        problems: vec![problem(&first), problem(&stranger)],
    }
}

/// The worker of the modes `try-...`: reads an order to try a model out and answers it,
/// honestly in the mode `try-good`, whose answer repeats the input, and wrongly, late or
/// never in every other mode.
fn try_out(how: &str) -> ExitCode {
    let mut reader = BufReader::new(stdin());
    let LineRead::Line(line) = read_line_bounded(&mut reader, MAX_JSON_BYTES).unwrap() else {
        return ExitCode::from(2);
    };
    let Request::TryOut { job, .. } = decode_line::<Request>(&line).unwrap() else {
        return ExitCode::from(2);
    };
    let chance = |id: u32| IdChance {
        id,
        probability: 0.5,
    };
    let token = |index: u32, id: u32| {
        let piece = TryOutPiece::Token {
            index,
            id,
            probability: 0.5,
            best: vec![chance(id)],
        };
        send(&WorkerMessage::Tried { piece });
    };
    let end = |end: TryOutStop| send(&WorkerMessage::TriedOut { end });
    let first = job.ids[0];
    match how {
        "good" => {
            for (index, id) in (0..job.settings.length).zip(job.ids.iter().cycle()) {
                token(index, *id);
            }
            end(TryOutStop::Length);
        }
        "until-cancel" => {
            token(0, first);
            let _ = read_line_bounded(&mut reader, MAX_JSON_BYTES);
            end(TryOutStop::Cancelled);
        }
        "deaf" => {
            token(0, first);
            hang();
        }
        "silent" => hang(),
        "skip" => token(1, first),
        "too-many" => {
            for index in 0..=job.settings.length {
                token(index, first);
            }
        }
        "unknown-id" => token(0, 256),
        "classes-late" => {
            token(0, first);
            let piece = TryOutPiece::Classes {
                count: 2,
                best: vec![chance(0), chance(1)],
            };
            send(&WorkerMessage::Tried { piece });
        }
        "early-end" => {
            token(0, first);
            end(TryOutStop::Length);
        }
        "unasked-stop" => end(TryOutStop::Cancelled),
        "other-answer" => send(&WorkerMessage::Devices {
            devices: Vec::new(),
        }),
        "garbage" => {
            token(0, first);
            raw(b"this is not a line of the protocol\n");
        }
        "crash" => {
            token(0, first);
            eprintln!("fake worker gave up");
            return ExitCode::from(3);
        }
        "failure" => {
            send(&WorkerMessage::Failure {
                failure: Failure::new("EL-WORKER-021", "there is no answer to show"),
            });
            return ExitCode::from(1);
        }
        _ => return ExitCode::from(2),
    }
    ExitCode::SUCCESS
}

/// The folder this process runs in, `folder <path>`, and the name of every variable of its
/// environment, `variable <name>`.
fn environment() -> Vec<String> {
    let folder = std::env::current_dir()
        .map(|folder| folder.display().to_string())
        .unwrap_or_default();
    let mut lines = vec![format!("folder {folder}")];
    lines.extend(
        std::env::vars_os().map(|(name, _)| format!("variable {}", name.to_string_lossy())),
    );
    lines
}

/// A line of a message type the protocol does not know, whose name is 100000 characters
/// long: the decoder of the core names the type in its error.
fn unknown_type() {
    raw(format!("{{\"message\":\"{}\"}}\n", "u".repeat(100_000)).as_bytes());
}

/// A failure with a code that is not one and a message as long as the text budget, in
/// which control characters hide.
fn bad_long() {
    let mut message = "\u{1b}[31m".to_owned();
    message.push_str(&"m".repeat(LONG_TEXT));
    send(&WorkerMessage::Failure {
        failure: Failure::new("NOT-A-CODE\u{7}", message),
    });
}

/// Writes far more to its error output than the core keeps, with control characters, and
/// ends with exit code 3.
fn loud_exit() -> ExitCode {
    let mut error = std::io::stderr().lock();
    for _ in 0..100 {
        let _ = error.write_all(format!("{}\u{1b}[2J\r", "e".repeat(1_000)).as_bytes());
    }
    let _ = error.flush();
    ExitCode::from(3)
}

/// Answers a list of blocks with one block whose texts are all too long and whose problem
/// has a code that is not one and a long message.
fn long_problem() -> ExitCode {
    let mut reader = BufReader::new(stdin());
    let _ = read_line_bounded(&mut reader, MAX_JSON_BYTES);
    let long = format!("\u{1b}[1m{}", "t".repeat(LONG_TEXT * 2));
    let mut problem = Failure::new("NOT-A-CODE", long.clone());
    problem.node = Some(NodeId::new("n"));
    send(&WorkerMessage::Blocks {
        blocks: vec![BlockSummary {
            id: BlockId::new("long"),
            kind: long.clone(),
            title: long.clone(),
            summary: long.clone(),
            source: long.clone(),
            file: Some(long.clone()),
            origin: None,
            inputs: Vec::new(),
            outputs: Vec::new(),
            verdict: BlockVerdict::Rejected {
                file: Some(long.clone()),
                line: None,
                column: None,
            },
            params: Vec::new(),
            refuses_tokens: false,
            fault: Some(SourceFault {
                code: "NOT-A-CODE".to_owned(),
                values: BTreeMap::new(),
            }),
            problem: Some(problem),
        }],
    });
    ExitCode::SUCCESS
}
