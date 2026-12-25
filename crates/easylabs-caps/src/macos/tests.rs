//! The cap against real processes: this test program, started again as the capped child.

use super::{SIGNAL_KILL, THREADS_VARIABLE, timebase, usage_of};
use crate::{CapLimits, Caps, Ended, SpawnError, limits::BYTES_PER_MIB};
use std::{
    io::{Read, Write},
    os::unix::process::ExitStatusExt,
    process::{Child, ChildStdout, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Set in the capped child; its value selects what the child does.
const ROLE: &str = "EASYLABS_CAPS_TEST_MAC_ROLE";
/// The longest a child lives, whatever happens to the test.
const CHILD_LIFE: Duration = Duration::from_secs(120);
/// The longest a test waits for something that is done in moments.
const PATIENCE: Duration = Duration::from_secs(30);

/// This test program as a child in `role`.
fn helper(role: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "macos::tests::capped_child",
            "--ignored",
            "--nocapture",
        ])
        .env(ROLE, role)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

/// The child in `role` under a cap, once it said that it has begun.
fn capped(role: &str, cpu_percent: u8, memory_mib: u32) -> (Child, ChildStdout, Caps) {
    let limits = CapLimits {
        cpu_percent,
        memory_mib,
    };
    let (mut child, caps) = Caps::spawn(&mut helper(role), limits).unwrap();
    assert_eq!(caps.limits(), limits);
    let output = child.stdout.take().unwrap();
    (child, output, caps)
}

/// Reads `output` until the child says "ready"; `false` if it ended before.
fn is_ready(output: &mut ChildStdout) -> bool {
    let mut seen = Vec::new();
    let mut byte = [0];
    while !seen.ends_with(b"ready") {
        if output.read(&mut byte).unwrap() == 0 {
            return false;
        }
        seen.push(byte[0]);
    }
    true
}

/// How `child` ends, which it does within [`PATIENCE`].
fn end_of(child: &mut Child) -> ExitStatus {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if started.elapsed() > PATIENCE {
            let _ = child.kill();
            panic!("the child did not end");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// How many cores `caps` had at work on average within `time`.
fn cores_at_work(child: &Child, time: Duration) -> f64 {
    let id = i32::try_from(child.id()).unwrap();
    let base = timebase().unwrap();
    let used = || -> Duration { usage_of(id, base).unwrap().processor.values().sum() };
    let (before, started) = (used(), Instant::now());
    thread::sleep(time);
    (used() - before).as_secs_f64() / started.elapsed().as_secs_f64()
}

/// Takes `mib` MiB of memory, writes into every page of it, says so and keeps it.
fn hold(mib: usize) {
    let mut memory = vec![0_u8; mib * BYTES_PER_MIB];
    for (byte, count) in memory.iter_mut().step_by(1024).zip(0_u32..) {
        *byte = count.to_le_bytes()[0] | 1;
    }
    say_ready();
    thread::sleep(CHILD_LIFE);
    std::hint::black_box(&memory);
}

fn say_ready() {
    println!("ready");
    std::io::stdout().flush().unwrap();
}

/// Not a check: the part of the tests here that runs in the capped child. It is ignored, so
/// that an ordinary run lists it as ignored instead of counting it as passed; the child is
/// started with `--ignored`.
#[test]
#[ignore = "the capped child of the tests here; started by them, checks nothing alone"]
fn capped_child() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let (what, number) = role.split_once(':').unwrap();
    let number: usize = number.parse().unwrap();
    match what {
        "hold" => hold(number),
        "family" => {
            // A child of the child, which holds the same and the output open as well.
            let mut grandchild = helper(&format!("hold:{number}"))
                .stdout(Stdio::inherit())
                .spawn()
                .unwrap();
            hold(number);
            let _ = grandchild.wait();
        }
        "work" => {
            for _ in 0..number {
                thread::spawn(|| {
                    let mut value = 1_u64;
                    loop {
                        value = std::hint::black_box(value.wrapping_mul(3));
                    }
                });
            }
            say_ready();
            thread::sleep(CHILD_LIFE);
        }
        "threads" => {
            let threads = std::env::var(THREADS_VARIABLE).unwrap();
            std::process::exit(threads.parse().unwrap());
        }
        other => panic!("unknown role {other}"),
    }
}

#[test]
fn a_child_that_takes_too_much_memory_is_ended_and_the_cap_says_why() {
    let (mut child, _output, caps) = capped("hold:600", 100, 300);
    assert_eq!(end_of(&mut child).signal(), Some(SIGNAL_KILL));
    match caps.ended() {
        Some(Ended::OverMemory {
            held_mib,
            allowed_mib: 300,
        }) if held_mib > 300 => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_child_within_its_memory_is_left_alone() {
    let (mut child, mut output, caps) = capped("hold:150", 100, 300);
    assert!(is_ready(&mut output));
    thread::sleep(Duration::from_millis(500));
    assert_eq!(child.try_wait().unwrap(), None);
    assert_eq!(caps.ended(), None);
    drop(caps);
    end_of(&mut child);
}

/// Each of the two stays below the bound; it holds for both of them together.
#[test]
fn what_a_child_starts_counts_together_with_it() {
    let (mut child, mut output, caps) = capped("family:200", 100, 300);
    // The output ends only when the last process that holds it is gone.
    output.read_to_end(&mut Vec::new()).unwrap();
    assert_eq!(end_of(&mut child).signal(), Some(SIGNAL_KILL));
    assert!(
        matches!(caps.ended(), Some(Ended::OverMemory { .. })),
        "{:?}",
        caps.ended()
    );
}

/// Without a cap that holds it back, a thread that never rests keeps one core at work: so the
/// time the kernel counts is read in the right unit.
#[test]
fn the_processor_time_of_a_child_is_real_time() {
    let (mut child, mut output, caps) = capped("work:1", 100, 300);
    assert!(is_ready(&mut output));
    let cores = cores_at_work(&child, Duration::from_secs(2));
    drop(caps);
    end_of(&mut child);
    assert!((0.4..1.3).contains(&cores), "{cores} cores");
}

#[test]
fn a_child_that_uses_more_than_its_share_is_held_back_to_it() {
    let all = thread::available_parallelism().unwrap().get();
    if all < 2 {
        eprintln!("NOT CHECKED: this Mac has one core, which is the smallest share");
        return;
    }
    // One percent of the cores is one core.
    let (mut child, mut output, caps) = capped(&format!("work:{all}"), 1, 300);
    assert!(is_ready(&mut output));
    let cores = cores_at_work(&child, Duration::from_secs(4));
    assert!((0.4..1.5).contains(&cores), "{cores} of {all} cores");
    assert_eq!(caps.ended(), None);
    // Whether it is just stopped or not, it ends with its cap.
    drop(caps);
    assert_eq!(end_of(&mut child).signal(), Some(SIGNAL_KILL));
}

#[test]
fn a_child_is_told_how_many_threads_it_may_start() {
    let all = thread::available_parallelism().unwrap().get();
    for (percent, threads) in [(100, all), (1, 1)] {
        let (mut child, _output, _caps) = capped("threads:0", percent, 300);
        let told = end_of(&mut child).code();
        assert_eq!(told, i32::try_from(threads).ok(), "{percent} percent");
    }
}

#[test]
fn dropping_the_cap_ends_the_child_and_what_it_started() {
    let (mut child, mut output, caps) = capped("family:1", 100, 1024);
    assert!(is_ready(&mut output));
    let started = Instant::now();
    drop(caps);
    // The output ends only when the last process that holds it is gone.
    output.read_to_end(&mut Vec::new()).unwrap();
    end_of(&mut child);
    assert!(started.elapsed() < PATIENCE);
}

#[test]
fn a_program_that_does_not_exist_is_an_error_of_the_start() {
    let limits = CapLimits {
        cpu_percent: 50,
        memory_mib: 256,
    };
    let mut command = Command::new("/usr/bin/no-program-of-this-name");
    let refused = Caps::spawn(&mut command, limits).map(|_| ());
    assert!(matches!(refused, Err(SpawnError::Start(_))), "{refused:?}");
}
