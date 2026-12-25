//! Tests of the program `easylabs-cap`. They start the program for real; the program it
//! runs is this test program a second time, where `program_worker` plays the capped child.

use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Set in the capped child; its value selects what the child does.
const WORKER_VARIABLE: &str = "EASYLABS_CAP_PROGRAM_WORKER";
const BYTES_PER_MIB: usize = 1024 * 1024;

/// Runs `easylabs-cap` with `arguments` and returns what it printed and how it ended.
fn cap_program(arguments: &[&str], worker: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_easylabs-cap"))
        .args(arguments)
        .env(WORKER_VARIABLE, worker)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Keep a hanging program from hanging the test run. The outputs are short, so they
    // fit into the pipes while this loop waits.
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("easylabs-cap did not end");
        }
        thread::sleep(Duration::from_millis(15));
    }
    child.wait_with_output().unwrap()
}

/// Runs this test program as the capped child, with `worker` selecting its behaviour.
fn capped_worker(memory_mib: &str, worker: &str) -> Output {
    let this_program = std::env::current_exe().unwrap();
    cap_program(
        &[
            "--memory-mib",
            memory_mib,
            "--cpu-percent",
            "50",
            "--",
            this_program.to_str().unwrap(),
            "--exact",
            "program_worker",
            "--ignored",
            "--nocapture",
        ],
        worker,
    )
}

fn error_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Not a check: the capped child of the tests here. It is ignored, so that an ordinary run
/// lists it as ignored instead of counting it as passed; the child is started with
/// `--ignored`.
#[test]
#[ignore = "the capped child of the tests of the program; started by them, checks nothing alone"]
fn program_worker() {
    let Ok(worker) = std::env::var(WORKER_VARIABLE) else {
        return;
    };
    let (action, number) = worker.split_once(':').unwrap();
    let number: usize = number.parse().unwrap();
    match action {
        // Asks for memory and reports through the exit status whether it was granted.
        "reserve" => {
            let mut buffer = Vec::<u8>::new();
            let refused = buffer.try_reserve_exact(number * BYTES_PER_MIB).is_err();
            std::process::exit(if refused { 42 } else { 0 });
        }
        // Takes memory the way ordinary code does and uses it.
        "fill" => {
            let buffer = vec![1_u8; number * BYTES_PER_MIB];
            let used = buffer
                .iter()
                .step_by(4096)
                .map(|&byte| usize::from(byte))
                .sum::<usize>();
            std::process::exit(if used > 0 { 0 } else { 1 });
        }
        "exit" => std::process::exit(i32::try_from(number).unwrap()),
        other => panic!("unknown worker action {other}"),
    }
}

#[test]
fn help_explains_the_command_line() {
    let output = cap_program(&["--help"], "");
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Usage: easylabs-cap --memory-mib <N> --cpu-percent <P> -- <program>"));
}

#[test]
fn a_refused_command_line_ends_with_125_and_a_code() {
    let output = cap_program(&["--memory-mib", "64", "--", "x"], "");
    assert_eq!(output.status.code(), Some(125));
    let text = error_text(&output);
    assert!(text.contains("--cpu-percent"), "{text}");
    assert!(text.contains("[EL-CAPS-101]"), "{text}");
    assert!(text.contains("Usage:"), "{text}");
}

#[test]
fn bounds_outside_their_range_end_with_125_and_start_nothing() {
    let output = capped_worker("0", "exit:7");
    assert_eq!(output.status.code(), Some(125), "{}", error_text(&output));
    assert!(error_text(&output).contains("[EL-CAPS-002]"));
}

#[cfg(not(windows))]
#[test]
fn other_systems_refuse_to_run_uncapped() {
    let output = capped_worker("512", "exit:0");
    assert_eq!(output.status.code(), Some(125));
    assert!(error_text(&output).contains("[EL-CAPS-003]"));
}

#[cfg(windows)]
mod windows {
    use super::{cap_program, capped_worker, error_text};

    #[test]
    fn a_child_that_reserves_more_than_allowed_is_refused() {
        let output = capped_worker("128", "reserve:256");
        assert_eq!(output.status.code(), Some(42), "{}", error_text(&output));
    }

    #[test]
    fn a_child_that_uses_more_than_allowed_fails() {
        let output = capped_worker("128", "fill:256");
        assert!(!output.status.success(), "{:?}", output.status);
        assert_ne!(output.status.code(), Some(125), "{}", error_text(&output));
        assert_ne!(output.status.code(), Some(126), "{}", error_text(&output));
    }

    #[test]
    fn a_child_within_the_bound_succeeds() {
        for worker in ["reserve:256", "fill:256"] {
            let output = capped_worker("1024", worker);
            assert_eq!(
                output.status.code(),
                Some(0),
                "{worker}: {}",
                error_text(&output)
            );
        }
    }

    #[test]
    fn the_exit_status_of_the_child_is_passed_on() {
        let output = capped_worker("512", "exit:7");
        assert_eq!(output.status.code(), Some(7), "{}", error_text(&output));
    }

    #[test]
    fn a_program_that_does_not_exist_ends_with_126_and_a_code() {
        let output = cap_program(
            &[
                "--memory-mib",
                "512",
                "--cpu-percent",
                "50",
                "--",
                "easylabs-cap-test-no-such-program",
            ],
            "",
        );
        assert_eq!(output.status.code(), Some(126), "{}", error_text(&output));
        let text = error_text(&output);
        assert!(text.contains("easylabs-cap-test-no-such-program"), "{text}");
        assert!(text.contains("[EL-CAPS-107]"), "{text}");
    }
}
