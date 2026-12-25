//! The programs of the fake runtime: a few shell tools and the EasyLabs worker.

use super::{
    fake::{State, lock},
    kernel::{Shell, advance_now, hex, start_run},
};
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const RESOURCES: &str = r#"{"schema_version":1,"at_ms":1500,"cpu_percent":41,"ram_used_mib":2048,"ram_total_mib":12976,"ram_limit_mib":null,"process_rss_mib":900,"process_peak_mib":950,"gpus":[{"index":0,"name":"Tesla T4","mem_used_mib":3000,"mem_total_mib":15360,"util_percent":88,"temperature_c":61}]}"#;

fn key(path: &str) -> String {
    path.trim_start_matches('/').to_owned()
}

fn option<'a>(words: &'a [String], name: &str) -> Option<&'a str> {
    words
        .iter()
        .position(|word| word == name)
        .and_then(|index| words.get(index + 1))
        .map(String::as_str)
}

fn running(shared: &Arc<Mutex<State>>, id: &str, kernel_id: &str, execution: u64) -> bool {
    lock(shared)
        .runtimes
        .get(id)
        .and_then(|runtime| runtime.kernels.get(kernel_id))
        .is_some_and(|kernel| kernel.running == Some(execution))
}

/// Runs the program of `words`. Returns false when the connection is gone.
pub fn run(
    shared: &Arc<Mutex<State>>,
    id: &str,
    kernel_id: &str,
    execution: u64,
    words: &[String],
    shell: &mut Shell<'_, '_>,
) -> bool {
    let program = words.first().map(String::as_str).unwrap_or("");
    let args = &words[1.min(words.len())..];
    let hook = lock(shared).program_cancel.take();
    if let Some(hook) = hook {
        hook.cancel.cancel();
        if hook.cut {
            shell.cut();
            return false;
        }
    }
    match program {
        "echo" => shell.out(&format!("{}\n", args.join(" "))) && shell.exit(0),
        "count" => {
            let count: usize = args.first().and_then(|n| n.parse().ok()).unwrap_or(0);
            for line in 1..=count {
                let alive = if line % 4 == 0 {
                    shell.err(&format!("note {line}\n"))
                } else {
                    shell.out(&format!("line {line}\n"))
                };
                if !alive {
                    return false;
                }
            }
            shell.exit(0)
        }
        "exit" => shell.exit(args.first().and_then(|code| code.parse().ok()).unwrap_or(1)),
        "hang" => {
            while running(shared, id, kernel_id, execution) {
                if !shell.pause() {
                    return false;
                }
            }
            true
        }
        "trickle" => {
            // Bytes and pings without end, but never a whole line.
            while running(shared, id, kernel_id, execution) {
                if !(shell.out(".") && shell.ping()) {
                    return false;
                }
            }
            true
        }
        "vanish" => {
            // Gives the signal of the test, then the connection breaks at once. The pauses
            // first let the client settle in its wait for the next message.
            let _ = shell.pause() && shell.pause();
            let signal = lock(shared).vanish_cancel.take();
            if let Some(signal) = signal {
                signal.cancel();
            }
            shell.cut();
            false
        }
        "show-token" => {
            // A machine that prints its own token, in every form, on both streams.
            let token = lock(shared)
                .runtimes
                .get(id)
                .map(|runtime| runtime.proxy_token.clone())
                .unwrap_or_default();
            for form in super::encodings::variants(&token) {
                if !(shell.out(&format!("said {form} here\n"))
                    && shell.err(&format!("warned {form} here\n")))
                {
                    return false;
                }
            }
            shell.exit(0)
        }
        "sha256sum" if lock(shared).checksum_takes.is_some() => {
            // The tool works for a while and says nothing: the time passes in small steps, with
            // a look of the client at its clock after each.
            let (clock, step, steps) = match lock(shared).checksum_takes.take() {
                Some(takes) => takes,
                None => return false,
            };
            for _ in 0..steps {
                let seen = clock.reads();
                while clock.reads() < seen + 2 {
                    if !running(shared, id, kernel_id, execution) {
                        return true;
                    }
                    if !shell.pause() {
                        return false;
                    }
                }
                clock.advance(step);
            }
            run(shared, id, kernel_id, execution, words, shell)
        }
        "sha256sum" if lock(shared).checksum_flood => {
            while running(shared, id, kernel_id, execution) {
                if !shell
                    .out("0000000000000000000000000000000000000000000000000000000000000000  x\n")
                {
                    return false;
                }
            }
            true
        }
        "sha256sum" => {
            let path = args.first().cloned().unwrap_or_default();
            let bytes = lock(shared)
                .runtimes
                .get(id)
                .and_then(|runtime| runtime.files.get(&key(&path)))
                .cloned();
            match bytes {
                Some(bytes) => {
                    shell.out(&format!("{}  {path}\n", hex(&Sha256::digest(&bytes))))
                        && shell.exit(0)
                }
                None => {
                    shell.err(&format!("sha256sum: {path}: No such file or directory\n"))
                        && shell.exit(1)
                }
            }
        }
        "mkdir" => {
            // With `-p` the folders above it are made too.
            let folder = key(args.last().map(String::as_str).unwrap_or(""));
            {
                let mut state = lock(shared);
                let Some(runtime) = state.runtimes.get_mut(id) else {
                    return false;
                };
                let above = folder.match_indices('/').map(|(end, _)| end);
                for end in above.chain([folder.len()]) {
                    runtime.dirs.insert(folder[..end].to_owned());
                }
            }
            shell.exit(0)
        }
        "rm" => {
            let folder = format!("{}/", key(args.last().map(String::as_str).unwrap_or("")));
            {
                let mut state = lock(shared);
                let Some(runtime) = state.runtimes.get_mut(id) else {
                    return false;
                };
                runtime.files.retain(|path, _| !path.starts_with(&folder));
            }
            shell.exit(0)
        }
        "chmod" => {
            let path = key(args.get(1).map(String::as_str).unwrap_or(""));
            let mut state = lock(shared);
            let Some(runtime) = state.runtimes.get_mut(id) else {
                return false;
            };
            if runtime.files.contains_key(&path) {
                runtime.executable.insert(path);
                drop(state);
                shell.exit(0)
            } else if runtime.dirs.contains(&path) {
                drop(state);
                shell.exit(0)
            } else {
                drop(state);
                shell.err("chmod: cannot access: No such file or directory\n") && shell.exit(1)
            }
        }
        worker if args.first().map(String::as_str) == Some("remote") => {
            let executable = lock(shared)
                .runtimes
                .get(id)
                .is_some_and(|runtime| runtime.executable.contains(&key(worker)));
            if !executable {
                return shell.err(&format!("sh: 1: {worker}: Permission denied\n"))
                    && shell.exit(126);
            }
            remote(shared, id, kernel_id, execution, &args[1..], shell)
        }
        _ => shell.err(&format!("sh: 1: {program}: not found\n")) && shell.exit(127),
    }
}

fn remote(
    shared: &Arc<Mutex<State>>,
    id: &str,
    kernel_id: &str,
    execution: u64,
    args: &[String],
    shell: &mut Shell<'_, '_>,
) -> bool {
    match args.first().map(String::as_str) {
        Some("start") => {
            let (Some(job), Some(events), Some(run_dir)) = (
                option(args, "--job"),
                option(args, "--events"),
                option(args, "--run-dir"),
            ) else {
                return shell.out("@easylabs/1 error EL-WORKER-001 missing arguments\n")
                    && shell.exit(2);
            };
            let mut state = lock(shared);
            let has_job = state
                .runtimes
                .get(id)
                .is_some_and(|runtime| runtime.files.contains_key(&key(job)));
            if !has_job {
                drop(state);
                return shell.out("@easylabs/1 error EL-WORKER-031 the job file is missing\n")
                    && shell.exit(2);
            }
            if state.cancelled_folders.contains(&key(run_dir)) {
                drop(state);
                return shell.out(
                    "@easylabs/1 error EL-WORKER-032 the run was cancelled before it began\n",
                ) && shell.exit(2);
            }
            let run_id = run_dir.rsplit('/').next().unwrap_or("run").to_owned();
            start_run(&mut state, id, &run_id, events, run_dir);
            drop(state);
            shell.out("@easylabs/1 started 4242\n") && shell.exit(0)
        }
        Some("cancel") => {
            let run_dir = key(option(args, "--run-dir").unwrap_or(""));
            let mut state = lock(shared);
            // The mark a later start finds, whether a run is there or not.
            state.cancelled_folders.insert(run_dir.clone());
            let found = match state
                .runtimes
                .get_mut(id)
                .and_then(|runtime| runtime.runs.get_mut(&run_dir))
            {
                Some(run) if !run.done => {
                    run.cancelled = true;
                    true
                }
                _ => false,
            };
            advance_now(&mut state, id, None);
            drop(state);
            let frame = if found { "cancel-sent" } else { "not-running" };
            shell.out(&format!("@easylabs/1 {frame}\n")) && shell.exit(0)
        }
        Some("follow") => follow(shared, id, kernel_id, execution, args, shell),
        _ => shell.out("@easylabs/1 error EL-WORKER-003 unknown command\n") && shell.exit(2),
    }
}

fn follow(
    shared: &Arc<Mutex<State>>,
    id: &str,
    kernel_id: &str,
    execution: u64,
    args: &[String],
    shell: &mut Shell<'_, '_>,
) -> bool {
    let events = key(option(args, "--events").unwrap_or(""));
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
    {
        let mut state = lock(shared);
        state.follow_from.push(offset);
        if state.drop_follow_after_events == Some(0) && state.follow_drops_left > 0 {
            state.follow_drops_left -= 1;
            drop(state);
            shell.cut();
            return false;
        }
    }
    // Every follow starts with a sample of the resources, so that even a follow that finds
    // the run already over brings one.
    if !shell.out(&format!("@easylabs/1 resources {RESOURCES}\n")) {
        return false;
    }
    let (mut last_beat, mut last_resources) = (Instant::now(), Instant::now());
    let mut sent = 0;
    loop {
        if !running(shared, id, kernel_id, execution) {
            return true;
        }
        let (bytes, done, drop_after) = {
            let mut state = lock(shared);
            advance_now(&mut state, id, None);
            let runtime = state.runtimes.get(id);
            let bytes = runtime
                .and_then(|runtime| runtime.files.get(&events))
                .cloned()
                .unwrap_or_default();
            let done = runtime
                .map(|runtime| runtime.runs.values().all(|run| run.done))
                .unwrap_or(true);
            let drop_after = if state.follow_drops_left > 0 {
                state.drop_follow_after_events
            } else {
                None
            };
            (bytes, done, drop_after)
        };
        let mut position = offset as usize;
        while let Some(end) = bytes[position.min(bytes.len())..]
            .iter()
            .position(|byte| *byte == b'\n')
        {
            let line = String::from_utf8_lossy(&bytes[position..position + end]).into_owned();
            position += end + 1;
            if !shell.out(&format!("@easylabs/1 event {position} {line}\n")) {
                return false;
            }
            offset = position as u64;
            sent += 1;
            if drop_after == Some(sent) {
                lock(shared).follow_drops_left -= 1;
                shell.cut();
                return false;
            }
        }
        if done && offset as usize == bytes.len() {
            return shell.out(&format!("@easylabs/1 end {offset} final\n")) && shell.exit(0);
        }
        if last_beat.elapsed() >= beat_every {
            last_beat = Instant::now();
            if !shell.out(&format!("@easylabs/1 beat {offset} alive\n")) {
                return false;
            }
        }
        if last_resources.elapsed() >= resources_every {
            last_resources = Instant::now();
            if !shell.out(&format!("@easylabs/1 resources {RESOURCES}\n")) {
                return false;
            }
        }
        if !shell.pause() {
            return false;
        }
    }
}
