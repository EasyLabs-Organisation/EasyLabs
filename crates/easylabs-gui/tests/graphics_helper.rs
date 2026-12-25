//! The window looks for graphics cards through helpers, so that a driver that crashes does not
//! end it. A helper is the program itself, started once more: then it answers and ends, before
//! it does anything a window needs.

use std::io::Read as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Only a guard: a program that does not know what a helper is opens its window and stays.
const PATIENCE: Duration = Duration::from_secs(60);

#[test]
fn started_as_a_helper_the_program_answers_and_opens_no_window() {
    let mut helper = Command::new(env!("CARGO_BIN_EXE_easylabs-gui"))
        // No interface has this name, so no driver is loaded.
        .args(["--look-at-graphics", "none"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let ended = loop {
        if let Some(status) = helper.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > PATIENCE {
            let _ = helper.kill();
            let _ = helper.wait();
            panic!("the program did not end by itself; did it open its window?");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut answer = String::new();
    let mut output = helper.stdout.take().unwrap();
    output.read_to_string(&mut answer).unwrap();
    assert!(ended.success(), "{ended}: {answer}");
    assert!(answer.contains("unsupported"), "{answer}");
}
