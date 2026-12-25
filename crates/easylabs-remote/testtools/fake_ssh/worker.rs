//! The EasyLabs worker as the simulated machine runs it: `remote start|follow|cancel`.
//!
//! Nothing runs in the background: the "run" lives in a state file in its folder, and
//! every call of the double (`follow`, `cancel`) first catches the run up to the time
//! that has passed since `start`, under a lock file. So the run goes on whatever happens
//! to the connections, but only a real machine shows that a real worker, in a process
//! group of its own, survives the end of an SSH session.
//!
//! With `real_worker` in the scenario the program `easylabs-worker` of this computer does all
//! that instead, for real.

use crate::{Ctx, remote::hex, say, warn};
use easylabs_ir::{Event, EventLog};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const RESOURCES: &str = r#"{"schema_version":1,"at_ms":1500,"cpu_percent":41,"ram_used_mib":2048,"ram_total_mib":12976,"ram_limit_mib":null,"process_rss_mib":900,"process_peak_mib":950,"gpus":[{"index":0,"name":"Tesla T4","mem_used_mib":3000,"mem_total_mib":15360,"util_percent":88,"temperature_c":61}]}"#;

const LIFETIME: Duration = Duration::from_secs(120);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|word| word == name)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

pub fn run(ctx: &Ctx, program: &str, args: &[String]) -> u8 {
    let Some(file) = ctx.scenario.map(program).filter(|path| path.is_file()) else {
        warn(&format!("sh: 1: {program}: not found\n"));
        return 127;
    };
    let mut marker = file.into_os_string();
    marker.push(".exec");
    if !Path::new(&marker).is_file() {
        warn(&format!("sh: 1: {program}: Permission denied\n"));
        return 126;
    }
    if ctx.scenario.worker_ends_with != 0 {
        warn(&format!(
            "{program}: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.39' not found\n"
        ));
        return ctx.scenario.worker_ends_with;
    }
    let [remote, sub, rest @ ..] = args else {
        say("@easylabs/1 error EL-WORKER-003 unknown command\n");
        return 2;
    };
    if remote != "remote" {
        say("@easylabs/1 error EL-WORKER-003 unknown command\n");
        return 2;
    }
    if !ctx.scenario.real_worker.as_os_str().is_empty() {
        return real(ctx, sub, args);
    }
    match sub.as_str() {
        "start" => start(ctx, rest),
        "cancel" => cancel(ctx, rest),
        "follow" => follow(ctx, rest),
        _ => {
            say("@easylabs/1 error EL-WORKER-003 unknown command\n");
            2
        }
    }
}

/// Runs the real worker with `args`, whose command is `sub`, and passes on what it prints. The
/// faults `start_cut` and `follow_cut` break the connection as with the simulated worker,
/// `follow_lost` and `cancel_lost` before the worker does anything.
fn real(ctx: &Ctx, sub: &str, args: &[String]) -> u8 {
    let fault = match sub {
        "start" => "start_cut",
        "follow" => "follow_lost",
        _ => "cancel_lost",
    };
    if ctx.scenario.take(&ctx.home, fault) {
        return break_connection(ctx);
    }
    if sub == "start" && ctx.scenario.spoils_data {
        spoil_data(ctx, args);
    }
    let cut = sub == "follow" && ctx.scenario.take(&ctx.home, "follow_cut");
    let in_one_piece = sub == "follow" && ctx.scenario.closes_after_ms > 0;
    // What the worker leaves running must not hold the output of this program open. On other
    // systems a program inherits only what it is given.
    #[cfg(windows)]
    easylabs_caps::handles::keep_standard_handles();
    let mapped = args.iter().map(|arg| match ctx.scenario.map(arg) {
        Some(path) => path.into_os_string(),
        None => arg.into(),
    });
    let started = Command::new(&ctx.scenario.real_worker)
        .args(mapped)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut worker) = started else {
        warn("sh: 1: the real worker cannot be started\n");
        return 126;
    };
    let mut emitted = 0u64;
    let mut held = String::new();
    if let Some(output) = worker.stdout.take() {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if in_one_piece {
                held.push_str(&line);
                held.push('\n');
                continue;
            }
            let line = if ctx.scenario.wrong_folder {
                in_wrong_folder(ctx, args, &line)
            } else {
                line
            };
            let heard = say(&format!("{line}\n"));
            emitted += u64::from(line.starts_with("@easylabs/1 event "));
            if !heard || (cut && emitted >= ctx.scenario.follow_cut_after.max(1)) {
                let _ = worker.kill();
                let _ = worker.wait();
                return break_connection(ctx);
            }
        }
    }
    if in_one_piece {
        say(&held);
        std::thread::sleep(Duration::from_millis(ctx.scenario.closes_after_ms));
    }
    worker
        .wait()
        .ok()
        .and_then(|status| status.code())
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or(1)
}

/// Gives the data of the run whose order `args` name other bytes, as many as before.
fn spoil_data(ctx: &Ctx, args: &[String]) {
    let Some(order) = option(args, "--job").and_then(|job| ctx.scenario.map(job)) else {
        return;
    };
    let data = order.with_file_name("project").join("data").join("tiny");
    for entry in std::fs::read_dir(data).into_iter().flatten().flatten() {
        if let Ok(bytes) = std::fs::read(entry.path()) {
            let _ = std::fs::write(entry.path(), vec![0; bytes.len()]);
        }
    }
}

/// `line` with the checkpoint it names under another folder, whose name is as long, so that
/// every byte position still fits. The file is copied there.
fn in_wrong_folder(ctx: &Ctx, args: &[String], line: &str) -> String {
    let folder = option(args, "--events")
        .and_then(|events| ctx.scenario.map(events))
        .and_then(|events| events.parent().map(Path::to_path_buf));
    if let Some(folder) = folder
        && line.contains("staging/step")
    {
        let wrong = folder.join("files").join("x");
        let _ = std::fs::create_dir_all(&wrong);
        for entry in std::fs::read_dir(folder.join("staging"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let _ = std::fs::copy(entry.path(), wrong.join(entry.file_name()));
        }
    }
    line.replace("staging/step", "files/x/step")
}

/// Appends events to the event file in one write.
fn append_events(events: &Path, new: &[Event]) -> std::io::Result<()> {
    let mut text = String::new();
    for event in new {
        text.push_str(
            &event
                .to_line()
                .map_err(|error| std::io::Error::other(error.to_string()))?,
        );
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(events)?;
    file.write_all(text.as_bytes())
}

/// The connection breaks before the worker does anything, with `start_cut`.
fn start(ctx: &Ctx, args: &[String]) -> u8 {
    if ctx.scenario.take(&ctx.home, "start_cut") {
        return break_connection(ctx);
    }
    let (Some(job), Some(events), Some(run_dir)) = (
        option(args, "--job"),
        option(args, "--events"),
        option(args, "--run-dir"),
    ) else {
        say("@easylabs/1 error EL-WORKER-001 missing arguments\n");
        return 2;
    };
    let (Some(job), Some(events), Some(dir)) = (
        ctx.scenario.map(job),
        ctx.scenario.map(events),
        ctx.scenario.map(run_dir),
    ) else {
        return 97;
    };
    if !job.is_file() {
        say("@easylabs/1 error EL-WORKER-031 the job file is missing\n");
        return 2;
    }
    if dir.join("cancel").exists() {
        say("@easylabs/1 error EL-WORKER-032 the run was cancelled before it began\n");
        return 2;
    }
    let run_id = dir.file_name().map_or_else(
        || "run".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let started = Event::Started {
        schema_version: 1,
        run_id,
        step: 0,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    };
    let state = json!({"started_ms": now_ms()});
    let written = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join("sim.json"), state.to_string()))
        .and_then(|()| append_events(&events, &[started]));
    if written.is_err() {
        say("@easylabs/1 error EL-WORKER-004 the run folder cannot be written\n");
        return 2;
    }
    say("@easylabs/1 started 4242\n");
    0
}

/// A lock on the simulated run, held by one program at a time. It is a lock of the
/// operating system on a file, so it ends with the program that holds it: the runtime kills
/// a follow when it wants to fetch a checkpoint, and that may happen in the middle of a
/// look at the run.
struct Lock(std::fs::File);

impl Lock {
    fn take(path: PathBuf) -> Option<Self> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .ok()?;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            match file.try_lock() {
                Ok(()) => return Some(Self(file)),
                Err(std::fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(3));
                }
                Err(std::fs::TryLockError::Error(_)) => return None,
            }
        }
        None
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn checkpoint_bytes(step: u64, length: usize) -> Vec<u8> {
    (0..length)
        .map(|index| (index as u64 * 31 + step) as u8)
        .collect()
}

/// Catches the run up to the present. Returns whether it is over.
///
/// The event file is the state of the run: a look reads how far the run is from it and
/// appends what is new in one write. The runtime kills a follow when it wants to fetch a
/// checkpoint, and that may happen in the middle of a look; such a look leaves either
/// nothing or all of its lines behind, never half a step.
fn advance(ctx: &Ctx, events: &Path) -> bool {
    let Some(dir) = events.parent() else {
        return true;
    };
    let Some(_lock) = Lock::take(dir.join("sim.lock")) else {
        return false;
    };
    let Some(started) = std::fs::read(dir.join("sim.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|state| state["started_ms"].as_u64())
    else {
        return true;
    };
    let Some(last) = std::fs::read(events)
        .ok()
        .and_then(|bytes| EventLog::parse(&bytes).ok())
        .and_then(|log| log.events.last().cloned())
    else {
        return true;
    };
    if matches!(
        last,
        Event::Finished { .. } | Event::Failed { .. } | Event::Cancelled { .. }
    ) {
        return true;
    }
    let script = &ctx.scenario.run;
    let mut step = last.step();
    let mut new: Vec<Event> = Vec::new();
    if dir.join("cancel").exists() {
        new.push(Event::Cancelled { step });
    } else {
        // At most one step per look: on a slow computer the simulated run slows down with
        // the program that follows it, instead of running ahead of it by many steps.
        let due = (now_ms().saturating_sub(started) / script.step_ms.max(1))
            .min(script.steps)
            .min(step + 1);
        while step < due {
            step += 1;
            new.push(Event::Step {
                step,
                loss: 1.0 / step as f64,
                learning_rate: 0.01,
            });
            if script.checkpoint_every > 0 && step % script.checkpoint_every == 0 {
                let bytes = checkpoint_bytes(step, script.checkpoint_bytes);
                let relative = format!("checkpoints/step-{step}.bin");
                let target = dir.join(&relative);
                let written = target
                    .parent()
                    .is_some_and(|parent| std::fs::create_dir_all(parent).is_ok())
                    && std::fs::write(&target, &bytes).is_ok();
                if !written {
                    return false;
                }
                new.push(Event::Checkpoint {
                    step,
                    file: relative,
                    sha256: hex(&bytes),
                });
            }
        }
        if step >= script.steps {
            new.push(Event::Finished {
                step,
                loss: 1.0 / step.max(1) as f64,
            });
        }
    }
    let over = new
        .last()
        .is_some_and(|event| matches!(event, Event::Finished { .. } | Event::Cancelled { .. }));
    append_events(events, &new).is_ok() && over
}

/// Leaves the mark of a cancel in the run folder, whether the run is there, over or not yet
/// begun: a start that comes later finds it.
fn cancel(ctx: &Ctx, args: &[String]) -> u8 {
    let Some(dir) = option(args, "--run-dir").and_then(|dir| ctx.scenario.map(dir)) else {
        say("@easylabs/1 error EL-WORKER-001 missing arguments\n");
        return 2;
    };
    let over = advance(ctx, &dir.join("events.jsonl"));
    let marked =
        std::fs::create_dir_all(&dir).is_ok() && std::fs::write(dir.join("cancel"), b"").is_ok();
    if !marked {
        say("@easylabs/1 error EL-WORKER-010 the run folder cannot be written\n");
        return 2;
    }
    if over {
        say("@easylabs/1 not-running\n");
    } else {
        say("@easylabs/1 cancel-sent\n");
    }
    0
}

/// The connection breaks: whatever was printed stays, and ssh ends with 255.
fn break_connection(ctx: &Ctx) -> u8 {
    if ctx.scenario.follow_cut_mid_line {
        say("@easylabs/1 event 99999 {\"event\":\"st");
    }
    if ctx.scenario.client_killed {
        be_killed();
    }
    ctx.client_says("client_loop: send disconnect: Connection reset\r\n");
    255
}

/// Ends this program as something else on this computer would: it says no more, and what it
/// ends with is no exit code of its own.
fn be_killed() -> ! {
    if cfg!(windows) {
        // 0xC000013A, which Windows ends the programs of a console with that is closed.
        std::process::exit(-1_073_741_510);
    }
    let _ = Command::new("sh")
        .args(["-c", "kill -KILL \"$PPID\""])
        .status();
    std::process::abort()
}

fn follow(ctx: &Ctx, args: &[String]) -> u8 {
    let Some(events_path) = option(args, "--events") else {
        say("@easylabs/1 error EL-WORKER-001 missing arguments\n");
        return 2;
    };
    let Some(events) = ctx.scenario.map(events_path) else {
        return 97;
    };
    let mut offset: u64 = option(args, "--from")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let millis = |name: &str| {
        Duration::from_millis(
            option(args, name)
                .and_then(|n| n.parse().ok())
                .unwrap_or(1000),
        )
    };
    let (beat_every, resources_every) = (millis("--heartbeat-ms"), millis("--resources-ms"));
    let cut = ctx.scenario.take(&ctx.home, "follow_cut");
    if ctx.scenario.take(&ctx.home, "follow_hang") {
        ctx.fall_silent("follow");
        let started = Instant::now();
        while started.elapsed() < LIFETIME {
            std::thread::sleep(Duration::from_millis(50));
        }
        return 0;
    }
    if !ctx.scenario.follow_noise.is_empty() {
        warn(&format!("{}\n", ctx.scenario.follow_noise));
    }
    // Every follow starts with a sample of the resources, so that even a follow that finds
    // the run already over brings one.
    if !say(&format!("@easylabs/1 resources {RESOURCES}\n")) {
        return 1;
    }
    let (mut last_beat, mut last_resources) = (Instant::now(), Instant::now());
    let begin = Instant::now();
    let mut emitted = 0u64;
    while begin.elapsed() < LIFETIME {
        let done = advance(ctx, &events);
        let bytes = std::fs::read(&events).unwrap_or_default();
        let mut position = usize::try_from(offset).unwrap_or(usize::MAX);
        while let Some(length) = bytes[position.min(bytes.len())..]
            .iter()
            .position(|byte| *byte == b'\n')
        {
            let line = String::from_utf8_lossy(&bytes[position..position + length]).into_owned();
            position += length + 1;
            if !say(&format!("@easylabs/1 event {position} {line}\n")) {
                return 1;
            }
            offset = position as u64;
            emitted += 1;
            if cut && emitted >= ctx.scenario.follow_cut_after.max(1) {
                return break_connection(ctx);
            }
        }
        if done && offset as usize == bytes.len() {
            say(&format!("@easylabs/1 end {offset} final\n"));
            return 0;
        }
        if last_beat.elapsed() >= beat_every {
            last_beat = Instant::now();
            if !say(&format!("@easylabs/1 beat {offset} alive\n")) {
                return 1;
            }
        }
        if last_resources.elapsed() >= resources_every {
            last_resources = Instant::now();
            if !say(&format!("@easylabs/1 resources {RESOURCES}\n")) {
                return 1;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    0
}
