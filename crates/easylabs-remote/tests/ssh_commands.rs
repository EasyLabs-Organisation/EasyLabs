//! Commands on an SSH machine against the test double of `ssh`: quoting of every word,
//! live lines, exit codes, silence, cancel, broken connections.

mod common;

use common::ssh::Lab;
use easylabs_remote::{
    Cancel, CommandEnd, Flow, Lane, OutputLine, RemoteCommand, RemoteError, RemoteLimits,
    RemoteRuntime, SshRuntime,
};
use serde_json::json;
use std::{thread, time::Duration};

fn command(program: &str, args: &[&str]) -> RemoteCommand {
    RemoteCommand {
        program: program.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        lane: Lane::Control,
    }
}

type Outcome = (Result<CommandEnd, RemoteError>, Vec<OutputLine>);

fn run(runtime: &mut SshRuntime, command: &RemoteCommand, cancel: &Cancel) -> Outcome {
    let machine = runtime.machine_id().clone();
    let mut lines = Vec::new();
    let result = runtime.execute(
        &machine,
        command,
        &mut |line| {
            lines.push(line);
            Flow::Continue
        },
        cancel,
    );
    (result, lines)
}

fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|index| u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).expect("hex"))
        .collect()
}

const HOSTILE: &[&str] = &[
    "plain",
    "with space",
    "it's",
    "\"double\"",
    "a;b",
    "$HOME",
    "${x}",
    "`id`",
    "$(id)",
    "line1\nline2",
    "-rf",
    "--option=value",
    "a|b&c>d<e",
    "back\\slash",
    "*?[x]",
    "~",
    "#comment",
    "ends with '",
    "''",
    "ü ß 日本",
    "",
    "/a b/it's \"x\"; $y\n-z",
];

/// Words that every shell (POSIX, `cmd.exe`, PowerShell) passes on unchanged.
const PLAIN: &[&str] = &["plain", "-rf", "--option=value", "a,b:c+d@e", "/a/b.c_d"];

#[test]
fn plain_words_arrive_unchanged_and_hostile_words_are_refused_before_any_call() {
    let lab = Lab::new("hostile");
    let mut runtime = lab.runtime();
    let (end, lines) = run(&mut runtime, &command("show-args", PLAIN), &Cancel::new());
    assert_eq!(end.expect("ended"), CommandEnd::Exited { code: Some(0) });
    let received: Vec<Vec<u8>> = lines
        .iter()
        .map(|line| match line {
            OutputLine::Stdout(text) => {
                from_hex(text.untrusted().split_once('=').expect("arg line").1)
            }
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    let sent: Vec<Vec<u8>> = PLAIN.iter().map(|word| word.as_bytes().to_vec()).collect();
    assert_eq!(received, sent);
    let calls = lab.calls().len();
    for word in HOSTILE.iter().filter(|word| !PLAIN.contains(word)) {
        let (end, lines) = run(&mut runtime, &command("show-args", &[word]), &Cancel::new());
        assert_eq!(
            end.expect_err("refused").code(),
            "EL-REMOTE-040",
            "{word:?}"
        );
        assert!(lines.is_empty());
    }
    assert_eq!(lab.calls().len(), calls, "nothing hostile was sent");
    assert_eq!(
        lab.violations(),
        "",
        "the double would have caught an unquoted character"
    );
}

#[test]
fn a_hostile_program_name_is_refused_before_any_call_and_an_unknown_one_is_not_found() {
    let lab = Lab::new("hostile-program");
    let mut runtime = lab.runtime();
    for program in ["echo; id", "$(id)", "a b", "it's", "x\ny"] {
        let (end, lines) = run(&mut runtime, &command(program, &[]), &Cancel::new());
        assert_eq!(
            end.expect_err("refused").code(),
            "EL-REMOTE-040",
            "{program:?}"
        );
        assert!(lines.is_empty());
    }
    assert!(lab.calls().is_empty());
    let (end, lines) = run(
        &mut runtime,
        &command("no-such-program", &[]),
        &Cancel::new(),
    );
    assert_eq!(end.expect("ended"), CommandEnd::Exited { code: Some(127) });
    assert!(
        matches!(lines.last(), Some(OutputLine::Stderr(text)) if text.untrusted().contains("not found")),
        "{lines:?}"
    );
    assert_eq!(lab.violations(), "");
}

#[test]
fn programs_that_look_like_options_and_nul_bytes_are_refused_before_any_call() {
    let lab = Lab::new("refused-words");
    let mut runtime = lab.runtime();
    for bad in [
        command("-rf", &[]),
        command("", &[]),
        command("echo", &["a\0b"]),
    ] {
        let (end, _) = run(&mut runtime, &bad, &Cancel::new());
        assert_eq!(end.expect_err("refused").code(), "EL-REMOTE-040", "{bad:?}");
    }
    assert!(lab.calls().is_empty());
}

#[test]
fn lines_come_one_by_one_with_their_stream_and_the_exit_code() {
    let lab = Lab::new("lines");
    let mut runtime = lab.runtime();
    let (end, lines) = run(&mut runtime, &command("count", &["6"]), &Cancel::new());
    assert_eq!(end.expect("ended"), CommandEnd::Exited { code: Some(0) });
    let stdout: Vec<&str> = lines
        .iter()
        .filter_map(|line| match line {
            OutputLine::Stdout(text) => Some(text.untrusted()),
            OutputLine::Stderr(_) => None,
        })
        .collect();
    assert_eq!(stdout, ["line 1", "line 2", "line 3", "line 5", "line 6"]);
    assert!(lines.contains(&OutputLine::stderr("note 4")));
    let (end, _) = run(&mut runtime, &command("exit", &["7"]), &Cancel::new());
    assert_eq!(end.expect("ended"), CommandEnd::Exited { code: Some(7) });
    let (end, lines) = run(&mut runtime, &command("partial", &[]), &Cancel::new());
    assert_eq!(end.expect("ended"), CommandEnd::Exited { code: Some(0) });
    assert_eq!(lines, [OutputLine::stdout("no line break at the end")]);
    assert_eq!(lab.violations(), "");
}

#[test]
fn the_reader_can_stop_a_command() {
    let lab = Lab::new("stop");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let mut seen = 0;
    let end = runtime
        .execute(
            &machine,
            &command("count", &["500"]),
            &mut |_| {
                seen += 1;
                if seen == 2 {
                    Flow::Stop
                } else {
                    Flow::Continue
                }
            },
            &Cancel::new(),
        )
        .expect("stopped");
    assert_eq!(end, CommandEnd::Stopped);
    assert_eq!(seen, 2);
}

fn quick_limits() -> RemoteLimits {
    RemoteLimits {
        output_idle_timeout: Duration::from_millis(400),
        ..common::limits()
    }
}

#[test]
fn a_silent_command_counts_as_a_broken_connection() {
    let lab = Lab::new("silent");
    let limits = quick_limits();
    let mut runtime = lab.runtime_with(limits);
    // The clock of the lab stands; it goes on by the silence limit exactly when the
    // machine falls silent.
    let keeper = lab.keep_silence(limits.output_idle_timeout);
    let (end, _) = run(&mut runtime, &command("hang", &[]), &Cancel::new());
    assert_eq!(keeper.stop(), 1, "the machine fell silent once");
    let error = end.expect_err("silent");
    assert!(
        matches!(error, RemoteError::Disconnected { .. }),
        "{error:?}"
    );
    assert!(error.is_connection_problem());
    assert_eq!(
        lab.clock.moved(),
        limits.output_idle_timeout,
        "the limit ran out once, at the silence"
    );
}

#[test]
fn a_cancel_ends_a_running_command_at_once() {
    let lab = Lab::new("cancel-command");
    let mut runtime = lab.runtime();
    let cancel = Cancel::new();
    let signal = cancel.clone();
    let (end, _) = thread::scope(|scope| {
        // The cancel comes once the command runs and the machine has fallen silent.
        scope.spawn(|| {
            lab.wait_for_silences(1);
            signal.cancel();
        });
        run(&mut runtime, &command("hang", &[]), &cancel)
    });
    assert_eq!(end.expect_err("cancelled"), RemoteError::Cancelled);
    // The clock of the lab stood the whole time, so no time limit can have ended the
    // command: only the cancel did.
    assert_eq!(lab.clock.moved(), Duration::ZERO);
}

#[test]
fn a_broken_connection_in_the_middle_of_a_line_loses_the_half_line_only() {
    let lab = Lab::new("cut-command");
    let mut runtime = lab.runtime();
    let (end, lines) = run(&mut runtime, &command("cut-after", &["3"]), &Cancel::new());
    let error = end.expect_err("broken");
    assert!(error.is_connection_problem(), "{error:?}");
    let stdout: Vec<&OutputLine> = lines
        .iter()
        .filter(|line| matches!(line, OutputLine::Stdout(_)))
        .collect();
    assert_eq!(
        stdout,
        [
            &OutputLine::stdout("line 1"),
            &OutputLine::stdout("line 2"),
            &OutputLine::stdout("line 3"),
        ],
        "the half line is not delivered as a line"
    );
}

#[test]
fn login_and_machine_key_errors_also_come_from_a_running_command() {
    for (patch, code) in [
        (json!({"auth": "rejected"}), "EL-REMOTE-104"),
        (json!({"auth": "password_only"}), "EL-REMOTE-105"),
        (json!({"host_key": "unknown"}), "EL-REMOTE-102"),
        (json!({"host_key": "changed"}), "EL-REMOTE-103"),
        (json!({"unreachable": true}), "EL-REMOTE-020"),
    ] {
        let lab = Lab::with("command-refusal", patch.clone());
        let mut runtime = lab.runtime();
        let (end, lines) = run(&mut runtime, &command("count", &["2"]), &Cancel::new());
        assert_eq!(end.expect_err("refused").code(), code, "{patch}");
        assert!(
            lines
                .iter()
                .all(|line| matches!(line, OutputLine::Stderr(_)))
        );
        assert_eq!(lab.violations(), "");
    }
}

#[test]
fn an_overlong_line_is_a_protocol_error() {
    let lab = Lab::new("long-line");
    let mut limits = common::limits();
    limits.max_line_bytes = 20;
    let mut runtime = lab.runtime_with(limits);
    let long = "x".repeat(40);
    let (end, _) = run(
        &mut runtime,
        &command("show-args", &[&long]),
        &Cancel::new(),
    );
    assert_eq!(end.expect_err("too long").code(), "EL-REMOTE-043");
}

#[test]
fn a_machine_that_is_not_this_one_is_gone() {
    let lab = Lab::new("other-machine");
    let mut runtime = lab.runtime();
    let other = easylabs_remote::MachineId::new("ssh:bob@elsewhere:22");
    let error = runtime
        .execute(
            &other,
            &command("count", &["1"]),
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect_err("gone");
    assert_eq!(error.code(), "EL-REMOTE-016");
    assert!(lab.calls().is_empty());
}
