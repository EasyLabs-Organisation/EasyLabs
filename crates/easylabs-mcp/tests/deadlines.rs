//! Every step of a session has a deadline: waiting for a message, handling it, writing its
//! answer. A watchdog of its own notices a step that takes too long, also while the step is
//! blocked, calls the program once, and the session then handles nothing more. In a process
//! of its own, the program ends the process there.

mod support;

use easylabs_mcp::{Deadlines, Overdue, SessionEnd, SessionStep, TransportError};
use std::{
    io::{self, BufReader, Read, Write},
    process::{Command, Stdio},
    sync::{Arc, Mutex, atomic::AtomicUsize},
    thread,
    time::{Duration, Instant},
};
use support::*;

/// Input that hands out `before`, then blocks until the gate is open, then hands out
/// `after` and ends.
struct GatedInput {
    before: io::Cursor<Vec<u8>>,
    gate: Arc<Gate>,
    after: io::Cursor<Vec<u8>>,
}

impl Read for GatedInput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.before.read(buffer)?;
        if read > 0 {
            return Ok(read);
        }
        self.gate.wait();
        self.after.read(buffer)
    }
}

/// Input that hands out `before`, then one byte every 20 ms, never a line break, until the
/// gate is open, and then ends.
struct DripInput {
    before: io::Cursor<Vec<u8>>,
    gate: Arc<Gate>,
}

impl Read for DripInput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.before.read(buffer)?;
        if read > 0 || buffer.is_empty() || self.gate.is_open() {
            return Ok(read);
        }
        thread::sleep(Duration::from_millis(20));
        buffer[0] = b'x';
        Ok(1)
    }
}

/// Output that blocks every write until the gate is open, and keeps what is written.
struct GatedOutput {
    gate: Option<Arc<Gate>>,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Write for GatedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(gate) = &self.gate {
            gate.wait();
        }
        self.written.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The lines of the start of a session, each with its line break.
fn opening() -> String {
    format!(
        "{}\n{}\n",
        initialize("2025-11-25"),
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
}

fn deadlines(waiting: u64, handling: u64, writing: u64) -> Deadlines {
    Deadlines {
        waiting: Duration::from_millis(waiting),
        handling: Duration::from_millis(handling),
        writing: Duration::from_millis(writing),
    }
}

/// A session within deadlines answers exactly as one without them, and the program is
/// never called; also with deadlines too far away to be reached.
#[test]
fn a_session_within_its_deadlines_answers_as_one_without_them() {
    let input = format!(
        "{}{}\n{}\n",
        opening(),
        request(1, "tools/list", serde_json::json!({})),
        call(2, "explain_block", serde_json::json!({"block": "dense"}))
    );
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut plain, _) = server("deadlines_plain", &reached);
    let mut expected = Vec::new();
    assert_eq!(
        plain.serve(input.as_bytes(), &mut expected).unwrap(),
        SessionEnd::InputClosed
    );
    for (index, limits) in [
        deadlines(10_000, 10_000, 10_000),
        Deadlines {
            waiting: Duration::MAX,
            handling: Duration::MAX,
            writing: Duration::MAX,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let (mut watched, _) = server(&format!("deadlines_watched_{index}"), &reached);
        let mut output = Vec::new();
        let ended = watched.serve_within(input.as_bytes(), &mut output, limits, |overdue| {
            panic!("no step is overdue: {overdue:?}")
        });
        assert_eq!(ended.unwrap(), SessionEnd::InputClosed);
        assert_eq!(output, expected);
    }
}

/// Which step a test keeps blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Blocked {
    /// The client sends nothing more.
    Silent,
    /// The client sends half a line and then nothing.
    HalfLine,
    /// The client sends one byte after the other, slowly, and never ends the line.
    Drip,
    /// The command does not return.
    Command,
    /// Nobody reads the answers.
    Output,
}

/// Each step that takes longer than its deadline is noticed while it is still blocked, no
/// sooner than its deadline: the program is called once with that step, and once the step
/// returns, the session stops with `EL-MCP-013` and handles no further message.
#[test]
fn every_step_that_takes_too_long_is_stopped() {
    const LIMIT: u64 = 300;
    let after = format!(
        "{}\n",
        call(9, "explain_block", serde_json::json!({"block": "dense"}))
    );
    for blocked in [
        Blocked::Silent,
        Blocked::HalfLine,
        Blocked::Drip,
        Blocked::Command,
        Blocked::Output,
    ] {
        let gate = Arc::new(Gate::default());
        let reached = Arc::new(AtomicUsize::new(0));
        let (mut server, _) = server_with(
            &format!("deadlines_{blocked:?}"),
            registry_with_gate(&reached, &gate),
            settings(),
        );
        let mut before = opening();
        match blocked {
            Blocked::Silent | Blocked::Output | Blocked::Drip => {}
            Blocked::HalfLine => before.push_str(r#"{"jsonrpc": "2.0", "id": 5, "meth"#),
            Blocked::Command => {
                before.push_str(&call(5, "wait_at_gate", serde_json::json!({})));
                before.push('\n');
            }
        }
        if blocked == Blocked::Output {
            before.push_str(&request(5, "ping", serde_json::json!({})));
            before.push('\n');
        }
        let input: Box<dyn Read> = if blocked == Blocked::Drip {
            Box::new(DripInput {
                before: io::Cursor::new(before.into_bytes()),
                gate: Arc::clone(&gate),
            })
        } else {
            Box::new(GatedInput {
                before: io::Cursor::new(before.into_bytes()),
                gate: Arc::clone(&gate),
                after: io::Cursor::new(after.clone().into_bytes()),
            })
        };
        let input = BufReader::new(input);
        let written = Arc::new(Mutex::new(Vec::new()));
        let output = GatedOutput {
            gate: (blocked == Blocked::Output).then(|| Arc::clone(&gate)),
            written: Arc::clone(&written),
        };
        let called: Arc<Mutex<Vec<(Overdue, Duration)>>> = Arc::default();
        let started = Instant::now();
        let (record, opener) = (Arc::clone(&called), Arc::clone(&gate));
        let ended = server.serve_within(
            input,
            output,
            deadlines(LIMIT, LIMIT, LIMIT),
            move |overdue| {
                record.lock().unwrap().push((overdue, started.elapsed()));
                // What a program in a process of its own would do by ending the process:
                // let the blocked step return.
                opener.open();
            },
        );
        let expected_step = match blocked {
            Blocked::Silent | Blocked::HalfLine | Blocked::Drip => SessionStep::Waiting,
            Blocked::Command => SessionStep::Handling,
            Blocked::Output => SessionStep::Writing,
        };
        let called = called.lock().unwrap().clone();
        assert_eq!(called.len(), 1, "{blocked:?}: {called:?}");
        let (overdue, when) = called[0];
        assert_eq!(
            overdue,
            Overdue {
                step: expected_step,
                limit: Duration::from_millis(LIMIT)
            },
            "{blocked:?}"
        );
        assert!(
            when >= Duration::from_millis(LIMIT),
            "{blocked:?}: {when:?}"
        );
        let error = ended.unwrap_err();
        assert_eq!(error.code(), "EL-MCP-013", "{blocked:?}: {error}");
        assert!(
            matches!(error, TransportError::Overdue { step, .. } if step == expected_step),
            "{blocked:?}: {error}"
        );
        // The message after the gate is never answered.
        let text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        assert!(!text.contains("\"id\":9"), "{blocked:?}: {text}");
    }
}

const HELPER: &str = "EASYLABS_MCP_TEST_DEADLINE_CHILD";

/// The child process of `a_process_whose_client_sends_nothing_is_ended`: serves stdin and
/// stdout with deadlines and ends the process when one passes.
#[test]
#[ignore = "the child process of a_process_whose_client_sends_nothing_is_ended"]
fn deadline_child() {
    if std::env::var(HELPER).is_err() {
        return;
    }
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _) = server("deadlines_child", &reached);
    let ended = server.serve_within(
        io::stdin().lock(),
        io::stdout().lock(),
        deadlines(300, 300, 300),
        |_| std::process::exit(17),
    );
    // Never reached while the parent keeps the input open.
    std::process::exit(if ended.is_ok() { 0 } else { 1 });
}

/// A server in a process of its own whose client keeps the input open and sends nothing is
/// ended by the watchdog when the deadline passes, with the exit code the program chose.
#[test]
fn a_process_whose_client_sends_nothing_is_ended() {
    let started = Instant::now();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["deadline_child", "--exact", "--ignored", "--nocapture"])
        .env(HELPER, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // The input stays open and empty.
    let _input = child.stdin.take();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(60) {
            child.kill().unwrap();
            panic!("the watchdog did not end the process");
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(17));
    assert!(started.elapsed() >= Duration::from_millis(300));
}
