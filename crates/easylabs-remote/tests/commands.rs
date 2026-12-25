//! Commands on a machine: live output line by line, exit codes, stopping, interrupting,
//! and arguments that must never reach a shell or IPython.

mod common;

use common::{
    Browser, BrowserMode, colab_with,
    fake::{Fake, ProgramCancel},
    limits,
    time::ClockMover,
};
use easylabs_remote::{
    Accelerator, Cancel, ColabRuntime, CommandEnd, Flow, Lane, Machine, MachineRequest,
    ManualClock, MemoryTokenStore, OutputLine, RemoteCommand, RemoteError, RemoteRuntime, Shape,
};
use std::{sync::Arc, time::Duration};

fn machine_with(fake: &Fake, idle: Duration) -> (ColabRuntime, Machine) {
    machine_on(fake, idle, None)
}

/// A machine whose runtime measures its limits on `clock`, if one is given.
fn machine_on(
    fake: &Fake,
    idle: Duration,
    clock: Option<&Arc<ManualClock>>,
) -> (ColabRuntime, Machine) {
    let mut bounds = limits();
    bounds.output_idle_timeout = idle;
    let store = MemoryTokenStore::new();
    let mut runtime = colab_with(fake, &store, bounds);
    if let Some(clock) = clock {
        runtime = runtime.with_clock(clock.clone());
    }
    let cancel = Cancel::new();
    runtime
        .sign_in(&mut Browser::new(fake, BrowserMode::Visit), &cancel)
        .expect("sign-in");
    let machine = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &cancel,
        )
        .expect("machine");
    (runtime, machine)
}

fn command(program: &str, args: &[&str]) -> RemoteCommand {
    RemoteCommand {
        program: program.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        lane: Lane::Main,
    }
}

fn interrupts(fake: &Fake) -> u32 {
    let id = fake.runtime_ids()[0].clone();
    fake.state().runtimes[&id]
        .kernels
        .values()
        .map(|kernel| kernel.interrupts)
        .sum()
}

#[test]
fn output_arrives_line_by_line_even_when_the_kernel_splits_it() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine_with(&fake, Duration::from_secs(2));
    let mut lines = Vec::new();
    let end = runtime
        .execute(
            &machine.id,
            &command("count", &["9"]),
            &mut |line| {
                lines.push(line);
                Flow::Continue
            },
            &Cancel::new(),
        )
        .expect("count");
    assert_eq!(end, CommandEnd::Exited { code: Some(0) });
    let expected: Vec<OutputLine> = (1..=9)
        .map(|n| {
            if n % 4 == 0 {
                OutputLine::stderr(format!("note {n}"))
            } else {
                OutputLine::stdout(format!("line {n}"))
            }
        })
        .collect();
    assert_eq!(lines, expected);
}

#[test]
fn exit_codes_are_reported() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine_with(&fake, Duration::from_secs(2));
    let end = runtime
        .execute(
            &machine.id,
            &command("exit", &["3"]),
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect("exit");
    assert_eq!(end, CommandEnd::Exited { code: Some(3) });
    let end = runtime
        .execute(
            &machine.id,
            &command("no-such-program", &[]),
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect("not found");
    assert_eq!(end, CommandEnd::Exited { code: Some(127) });
}

#[test]
fn a_quiet_command_ends_at_the_idle_limit_and_the_kernel_is_interrupted_before_reuse() {
    let fake = Fake::start();
    let idle = Duration::from_millis(300);
    let clock = Arc::new(ManualClock::new());
    let (mut runtime, machine) = machine_on(&fake, idle, Some(&clock));
    // The silence passes on the clock of the runtime, not on the wall.
    let mover = ClockMover::start(&clock, idle);
    let error = runtime
        .execute(
            &machine.id,
            &command("hang", &[]),
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect_err("silent");
    assert!(mover.stop() >= 1);
    assert!(
        matches!(error, RemoteError::Disconnected { .. }),
        "{error:?}"
    );
    let mut lines = Vec::new();
    let end = runtime
        .execute(
            &machine.id,
            &command("echo", &["again"]),
            &mut |line| {
                lines.push(line);
                Flow::Continue
            },
            &Cancel::new(),
        )
        .expect("the kernel is free again");
    assert_eq!(end, CommandEnd::Exited { code: Some(0) });
    assert_eq!(lines, vec![OutputLine::stdout("again")]);
    assert_eq!(interrupts(&fake), 1);
}

#[test]
fn cancelled_or_stopped_commands_are_interrupted_before_reuse() {
    let fake = Fake::start();
    // No limit of the silence can end the hanging command first: only the cancel does.
    let (mut runtime, machine) = machine_with(&fake, Duration::from_secs(600));
    let cancel = Cancel::new();
    // The program gives the signal when it starts, and then hangs until it is interrupted.
    fake.state().program_cancel = Some(ProgramCancel {
        cancel: cancel.clone(),
        cut: false,
    });
    let error = runtime
        .execute(
            &machine.id,
            &command("hang", &[]),
            &mut |_| Flow::Continue,
            &cancel,
        )
        .expect_err("cancelled");
    assert_eq!(error, RemoteError::Cancelled);
    let end = runtime
        .execute(
            &machine.id,
            &command("count", &["5"]),
            &mut |_| Flow::Stop,
            &Cancel::new(),
        )
        .expect("stopped");
    assert_eq!(end, CommandEnd::Stopped);
    let end = runtime
        .execute(
            &machine.id,
            &command("echo", &["free"]),
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect("free again");
    assert_eq!(end, CommandEnd::Exited { code: Some(0) });
    // The kernel was interrupted before each reuse: after the cancel and after the stop.
    assert_eq!(interrupts(&fake), 2);
}

#[test]
fn a_cancel_given_while_the_connection_breaks_is_reported_as_a_cancel() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine_with(&fake, Duration::from_secs(2));
    for _ in 0..5 {
        let cancel = Cancel::new();
        // The machine gives the signal and breaks the connection right after it.
        fake.state().vanish_cancel = Some(cancel.clone());
        let error = runtime
            .execute(
                &machine.id,
                &command("vanish", &[]),
                &mut |_| Flow::Continue,
                &cancel,
            )
            .expect_err("cancelled");
        assert_eq!(error, RemoteError::Cancelled);
    }
    let end = runtime
        .execute(
            &machine.id,
            &command("echo", &["free"]),
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect("free again");
    assert_eq!(end, CommandEnd::Exited { code: Some(0) });
}

#[test]
fn a_kernel_start_that_meets_a_broken_connection_is_tried_again() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine_with(&fake, Duration::from_secs(2));
    // Fewer breaks than the retry policy allows attempts.
    fake.state().reset_kernel_starts = common::limits().retry.attempts - 1;
    let mut lines = Vec::new();
    let end = runtime
        .execute(
            &machine.id,
            &command("echo", &["after", "a", "reset"]),
            &mut |line| {
                lines.push(line);
                Flow::Continue
            },
            &Cancel::new(),
        )
        .expect("started on a later attempt");
    assert_eq!(end, CommandEnd::Exited { code: Some(0) });
    assert_eq!(lines, vec![OutputLine::stdout("after a reset")]);
}

#[test]
fn lanes_run_in_kernels_of_their_own() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine_with(&fake, Duration::from_secs(2));
    let mut control = command("echo", &["control"]);
    control.lane = Lane::Control;
    for command in [command("echo", &["main"]), control] {
        runtime
            .execute(
                &machine.id,
                &command,
                &mut |_| Flow::Continue,
                &Cancel::new(),
            )
            .expect("echo");
    }
    let id = fake.runtime_ids()[0].clone();
    assert_eq!(fake.state().runtimes[&id].kernels.len(), 2);
}

#[test]
fn arguments_a_shell_or_ipython_would_expand_are_refused_before_sending() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine_with(&fake, Duration::from_secs(2));
    for bad in [
        "$HOME", "{x}", "a b", "a;b", "`x`", "'", "\"", "a|b", "a&b", "a>b", "*", "~", "!x", "",
    ] {
        let error = runtime
            .execute(
                &machine.id,
                &command("echo", &[bad]),
                &mut |_| Flow::Continue,
                &Cancel::new(),
            )
            .expect_err(bad);
        assert_eq!(error.code(), "EL-REMOTE-040", "{bad:?}");
    }
    let error = runtime
        .execute(
            &machine.id,
            &command("rm -rf", &[]),
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect_err("program with a space");
    assert_eq!(error.code(), "EL-REMOTE-040");
    let id = fake.runtime_ids()[0].clone();
    assert!(
        fake.state().runtimes[&id].kernels.is_empty(),
        "nothing was sent"
    );
}
