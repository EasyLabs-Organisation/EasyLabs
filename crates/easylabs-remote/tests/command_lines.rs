//! No value that reaches a command line of the machine can start a command of its own,
//! whether a POSIX shell, `cmd.exe` or PowerShell reads the line: a value that cannot be
//! written safely for all three is refused before anything is sent, and every line that
//! is sent is one command with exactly the expected words.

mod common;

use common::{
    TempDir,
    fake::Fake,
    shells::{cmd_commands, posix_words, ps_only_literals},
    signed_in,
    ssh::{Lab, WORK_DIR},
};
use easylabs_remote::{
    Accelerator, Cancel, Flow, Lane, MachineRequest, OutputLine, RemoteCommand, RemotePath,
    RemoteRuntime, Shape, SshRuntime,
};

/// Values from files or from the person that a shell would read as more than text.
fn hostile() -> Vec<String> {
    let mut values: Vec<String> = [
        "with space",
        "it's",
        "\"double\"",
        "a;b",
        "a&b",
        "a&&b",
        "a|b",
        "a||b",
        "a>b",
        "a<b",
        "a>>b",
        "$HOME",
        "${x}",
        "$(id)",
        "`id`",
        "a\nb",
        "a\rb",
        "a\0b",
        "a\tb",
        "%PATH%",
        "%",
        "!x!",
        "a^b",
        "a(b)",
        "{a}",
        "*",
        "?",
        "[x]",
        "~",
        "#comment",
        "\\",
        "\u{2018}single\u{2019}",
        "\u{201A}low\u{201B}",
        "\u{201C}double\u{201D}",
        "\u{201E}low",
        "\u{2028}",
        "\u{85}",
        "\u{7f}",
        "ü",
        "日本",
        "",
    ]
    .iter()
    .map(|value| (*value).to_owned())
    .collect();
    values.push("a".repeat(4097));
    values
}

/// Values that are plain on every shell and still look odd.
fn plain() -> Vec<String> {
    [
        "-rf",
        "--option=value",
        "a,b",
        "a+b@c:d",
        "/x/y.z",
        "-",
        "--",
        "@",
        "=",
        ":",
    ]
    .iter()
    .map(|value| (*value).to_owned())
    .collect()
}

fn command(program: &str, args: &[String]) -> RemoteCommand {
    RemoteCommand {
        program: program.to_owned(),
        args: args.to_vec(),
        lane: Lane::Control,
    }
}

fn run(
    runtime: &mut dyn RemoteRuntime,
    machine: &easylabs_remote::MachineId,
    command: &RemoteCommand,
) -> Result<Vec<OutputLine>, easylabs_remote::RemoteError> {
    let mut lines = Vec::new();
    runtime
        .execute(
            machine,
            command,
            &mut |line| {
                lines.push(line);
                Flow::Continue
            },
            &Cancel::new(),
        )
        .map(|_| lines)
}

#[test]
fn a_hostile_value_is_refused_on_ssh_before_anything_is_sent() {
    let lab = Lab::new("hostile-lines");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    for value in hostile() {
        let as_argument = run(
            &mut runtime,
            &machine,
            &command("show-args", std::slice::from_ref(&value)),
        )
        .expect_err("refused");
        assert_eq!(as_argument.code(), "EL-REMOTE-040", "{value:?}");
        let as_program = run(&mut runtime, &machine, &command(&value, &[])).expect_err("refused");
        assert_eq!(as_program.code(), "EL-REMOTE-040", "{value:?}");
        let message = as_argument.to_string();
        assert!(
            message.len() < 600,
            "the message stays short: {}",
            message.len()
        );
    }
    for program in ["-rf", "--help", "a/b", "/a/../b", "/a//b", "/a b"] {
        let error = run(&mut runtime, &machine, &command(program, &[])).expect_err(program);
        assert_eq!(error.code(), "EL-REMOTE-040", "{program:?}");
    }
    assert!(lab.calls().is_empty(), "{:?}", lab.calls());
}

#[test]
fn a_hostile_value_is_refused_on_colab_before_anything_is_sent() {
    let fake = Fake::start();
    let (mut runtime, _store) = signed_in(&fake);
    let machine = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &Cancel::new(),
        )
        .expect("machine");
    let sent = |fake: &Fake| {
        let state = fake.state();
        let codes: usize = state
            .runtimes
            .values()
            .flat_map(|runtime| runtime.kernels.values())
            .map(|kernel| kernel.codes.len())
            .sum();
        let kernels: usize = state
            .runtimes
            .values()
            .map(|runtime| runtime.kernels.len())
            .sum();
        (state.runtime_gets, state.runtime_requests, kernels, codes)
    };
    let before = sent(&fake);
    for value in hostile() {
        let error = run(
            &mut runtime,
            &machine.id,
            &command("echo", std::slice::from_ref(&value)),
        )
        .expect_err("refused");
        assert_eq!(error.code(), "EL-REMOTE-040", "{value:?}");
        let error = run(&mut runtime, &machine.id, &command(&value, &[])).expect_err("refused");
        assert_eq!(error.code(), "EL-REMOTE-040", "{value:?}");
    }
    assert_eq!(sent(&fake), before);
}

/// Every operation of an SSH runtime once, with values that are plain but look odd.
fn every_operation(runtime: &mut SshRuntime, dir: &TempDir) {
    let cancel = Cancel::new();
    let machine = runtime.machine_id().clone();
    runtime.check_connection(&cancel).expect("check");
    let lines = run(runtime, &machine, &command("show-args", &plain())).expect("show-args");
    assert_eq!(lines.len(), plain().len());
    let local = dir.file("data.bin", b"0123456789");
    let remote = RemotePath::new(&format!("{WORK_DIR}/-run/--x.bin")).expect("path");
    runtime
        .upload(&machine, &local, &remote, &mut |_| {}, &cancel)
        .expect("upload");
    runtime
        .download(
            &machine,
            &remote,
            &dir.path().join("back.bin"),
            None,
            &mut |_| {},
            &cancel,
        )
        .expect("download");
    runtime
        .checksum(&machine, &remote, &cancel)
        .expect("checksum");
    runtime.sample_resources(&cancel).expect("sample");
    let run_dir = RemotePath::new(&format!("{WORK_DIR}/-run")).expect("path");
    runtime.cleanup_run_dir(&run_dir, &cancel).expect("cleanup");
}

#[test]
fn every_line_sent_over_ssh_is_one_command_for_a_posix_shell_cmd_and_powershell() {
    let lab = Lab::new("one-command");
    let mut runtime = lab.runtime();
    every_operation(&mut runtime, &lab.dir);
    let calls = lab.calls();
    assert!(calls.len() >= 12, "{}", calls.len());
    let mut saw_show_args = false;
    for call in &calls {
        let line = call.last().expect("a command line");
        let words = posix_words(line).unwrap_or_else(|why| panic!("{why}: {line}"));
        if words.first().map(String::as_str) == Some("show-args") {
            let mut expected = vec!["show-args".to_owned()];
            expected.extend(plain());
            assert_eq!(words, expected);
            saw_show_args = true;
        }
        if words.first().map(String::as_str) == Some("sh") {
            assert_eq!(words[1], "-c", "{line}");
            assert_eq!(words[3], "sh", "{line}");
        }
        let commands = cmd_commands(line).unwrap_or_else(|why| panic!("{why}: {line}"));
        assert_eq!(
            commands.len(),
            1,
            "cmd.exe would run {commands:?} for {line}"
        );
        for word in &words[1..] {
            if word.starts_with(": easylabs-") {
                continue;
            }
            for target in &commands[0].redirected_to {
                assert!(
                    !target.contains(word.as_str()),
                    "{word} is a file for cmd: {line}"
                );
            }
        }
        ps_only_literals(line, &words).unwrap_or_else(|why| panic!("{why}: {line}"));
    }
    assert!(saw_show_args);
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_command_line_that_is_too_long_is_refused_before_anything_is_sent() {
    let lab = Lab::new("long-line");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let longest = "a".repeat(4096);
    run(
        &mut runtime,
        &machine,
        &command("show-args", std::slice::from_ref(&longest)),
    )
    .expect("one argument at its limit");
    let calls = lab.calls().len();
    let many = vec![longest; 8];
    let error = run(&mut runtime, &machine, &command("show-args", &many)).expect_err("too long");
    assert_eq!(error.code(), "EL-REMOTE-040");
    assert_eq!(lab.calls().len(), calls);
    let long_path = format!("/{}", vec!["a".repeat(200); 21].join("/"));
    assert_eq!(
        RemotePath::new(&long_path).expect_err("too long").code(),
        "EL-REMOTE-034"
    );
    assert_eq!(
        RemotePath::new(&format!("/{}", "a".repeat(256)))
            .expect_err("segment too long")
            .code(),
        "EL-REMOTE-034"
    );
}
