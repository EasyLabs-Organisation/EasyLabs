//! What the cap promises, checked from outside with real processes: the memory of all
//! capped processes together, the share of the processor, and the end of everything under a
//! cap when the program that holds it is ended from outside.
#![cfg(windows)]

use easylabs_caps::{CapLimits, Caps};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt as _;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const ROLE: &str = "EASYLABS_CAPS_TEST_ROLE";
const MIB: usize = 1024 * 1024;
/// `DETACHED_PROCESS`: the new process has no console.
const DETACHED_PROCESS: u32 = 0x0000_0008;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetConsoleWindow() -> *mut std::ffi::c_void;
}

fn part(role: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "capped_part", "--ignored", "--nocapture"])
        .env(ROLE, role)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn code_within(child: &mut Child, limit: Duration) -> Option<i32> {
    let started = Instant::now();
    while started.elapsed() < limit {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("the part did not end in {limit:?}");
}

#[test]
#[ignore = "the capped processes of the tests here; started by them, checks nothing alone"]
fn capped_part() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    match role.as_str() {
        // Holds 150 MiB and starts a second process that asks for as much.
        "holds_and_starts" => {
            let mut held = Vec::<u8>::new();
            if held.try_reserve_exact(150 * MIB).is_err() {
                std::process::exit(3);
            }
            let mut second = part("asks").spawn().unwrap();
            let code = code_within(&mut second, Duration::from_secs(60)).unwrap_or(4);
            drop(held);
            std::process::exit(code);
        }
        "asks" => {
            let mut more = Vec::<u8>::new();
            let refused = more.try_reserve_exact(150 * MIB).is_err();
            std::process::exit(if refused { 42 } else { 43 });
        }
        // Keeps every processor busy until it is ended.
        "spins" => {
            let threads = thread::available_parallelism().unwrap().get();
            for _ in 0..threads {
                thread::spawn(|| {
                    loop {
                        std::hint::spin_loop();
                    }
                });
            }
            thread::sleep(Duration::from_secs(60));
            std::process::exit(0);
        }
        // Says that it runs and then waits; its output closes when it ends.
        "waits" => {
            let mut output = std::io::stdout();
            output.write_all(b"\nREADY\n").unwrap();
            output.flush().unwrap();
            thread::sleep(Duration::from_secs(90));
            std::process::exit(0);
        }
        // Without a console itself, like a program with a window; starts a capped process.
        "windowed" => {
            let limits = CapLimits {
                cpu_percent: 100,
                memory_mib: 256,
            };
            let (mut worker, caps) = Caps::spawn(&mut part("looks_for_console"), limits).unwrap();
            let code = code_within(&mut worker, Duration::from_secs(60)).unwrap_or(4);
            drop(caps);
            std::process::exit(code);
        }
        "looks_for_console" => {
            // SAFETY: the function takes nothing and has no preconditions.
            let window = unsafe { GetConsoleWindow() };
            std::process::exit(if window.is_null() { 42 } else { 43 });
        }
        other => panic!("unknown part {other}"),
    }
}

/// The bound on memory holds for a process and the processes it starts together.
#[test]
fn the_memory_bound_counts_child_processes_together() {
    let limits = CapLimits {
        cpu_percent: 100,
        memory_mib: 256,
    };
    let (mut child, caps) = Caps::spawn(&mut part("holds_and_starts"), limits).unwrap();
    let code = code_within(&mut child, Duration::from_secs(90));
    drop(caps);
    assert_eq!(code, Some(42), "the second process was given the memory");
}

/// The processor time that the process `id` has used, in seconds.
fn processor_seconds(id: u32) -> f64 {
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("[long](Get-Process -Id {id}).TotalProcessorTime.TotalMilliseconds"),
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    text.trim().parse::<f64>().unwrap() / 1000.0
}

/// The processor share is a ceiling also when the rest of the machine is idle.
#[test]
fn the_processor_share_is_a_ceiling() {
    let threads = thread::available_parallelism().unwrap().get() as f64;
    let limits = CapLimits {
        cpu_percent: 10,
        memory_mib: 256,
    };
    let (mut child, caps) = Caps::spawn(&mut part("spins"), limits).unwrap();
    thread::sleep(Duration::from_secs(2));
    let (from, begun) = (processor_seconds(child.id()), Instant::now());
    thread::sleep(Duration::from_secs(5));
    let used = processor_seconds(child.id()) - from;
    // The reading itself takes a moment, which only lowers the share found here.
    let share = used / (begun.elapsed().as_secs_f64() * threads);
    drop(caps);
    let _ = child.wait();
    println!("share of the processors: {share:.3}");
    assert!(used > 0.0, "the part did not run");
    assert!(
        share < 0.2,
        "it used {share:.3} of the machine under a cap of 0.1"
    );
}

/// Ending `easylabs-cap` from outside, as the task manager does, ends what it runs.
#[test]
fn ending_the_launcher_ends_the_program_it_runs() {
    let mut launcher = Command::new(env!("CARGO_BIN_EXE_easylabs-cap"))
        .args(["--memory-mib", "256", "--cpu-percent", "50", "--"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "capped_part", "--ignored", "--nocapture"])
        .env(ROLE, "waits")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut output = launcher.stdout.take().unwrap();
    let mut seen = Vec::new();
    let mut byte = [0_u8; 1];
    while !seen.ends_with(b"READY\n") {
        assert_eq!(
            output.read(&mut byte).unwrap(),
            1,
            "the program did not run"
        );
        seen.push(byte[0]);
    }
    launcher.kill().unwrap();
    launcher.wait().unwrap();
    // The program holds the other end of the pipe: it closes when the program ends.
    let killed = Instant::now();
    let mut rest = Vec::new();
    output.read_to_end(&mut rest).unwrap();
    assert!(
        killed.elapsed() < Duration::from_secs(30),
        "the program outlived its launcher"
    );
}

/// A program with a window has no console; a worker it starts must not open one, because
/// that is a black window in front of the person at every start.
#[test]
fn a_worker_of_a_program_without_a_console_opens_no_console_window() {
    let mut program = part("windowed")
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .unwrap();
    let code = code_within(&mut program, Duration::from_secs(90));
    assert_eq!(code, Some(42), "the worker has a console window of its own");
}
