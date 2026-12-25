//! Every time limit is measured on the clock of the runtime, so a test sets the time
//! instead of waiting for it, and a limit cannot run out only because the computer is
//! slow; a command that ends without its end is stopped on the machine at once.

mod common;

use common::{
    Browser, BrowserMode, TempDir, colab_with,
    fake::Fake,
    plan,
    scripted::{Scripted, follow_frames, line},
    time::ClockMover,
};
use easylabs_ir::Event;
use easylabs_remote::{
    Accelerator, Cancel, ColabRuntime, Flow, Lane, Machine, MachineRequest, ManualClock,
    MemoryTokenStore, RemoteCommand, RemoteError, RemoteLimits, RemoteRuntime, RunObserver, Shape,
    cancel_run, follow_run, start_run,
};
use std::{sync::Arc, thread, time::Duration};

/// A limit no test reaches on the clock of the wall.
const LONG: Duration = Duration::from_secs(3600);

struct Quiet;

impl RunObserver for Quiet {}

/// Moves `clock` on by `by` once whoever waits has read it `reads` more times: the wait
/// has begun then.
fn advance_once_waiting(
    clock: &Arc<ManualClock>,
    reads: u64,
    by: Duration,
) -> thread::JoinHandle<()> {
    let clock = Arc::clone(clock);
    let start = clock.reads();
    thread::spawn(move || {
        let patience = std::time::Instant::now();
        while clock.reads() < start + reads {
            assert!(
                patience.elapsed() < Duration::from_secs(60),
                "nobody waited"
            );
            thread::sleep(Duration::from_millis(1));
        }
        clock.advance(by);
    })
}

fn long_limits() -> RemoteLimits {
    RemoteLimits {
        sign_in_timeout: LONG,
        create_timeout: LONG,
        output_idle_timeout: LONG,
        ..common::limits()
    }
}

fn colab_on(fake: &Fake, clock: &Arc<ManualClock>) -> ColabRuntime {
    colab_with(fake, &MemoryTokenStore::new(), long_limits()).with_clock(clock.clone())
}

fn signed_in_on(fake: &Fake, clock: &Arc<ManualClock>) -> ColabRuntime {
    let mut runtime = colab_on(fake, clock);
    runtime
        .sign_in(&mut Browser::new(fake, BrowserMode::Visit), &Cancel::new())
        .expect("sign-in");
    runtime
}

fn machine(runtime: &mut ColabRuntime) -> Machine {
    runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &Cancel::new(),
        )
        .expect("machine")
}

fn interrupts(fake: &Fake) -> u32 {
    let id = fake.runtime_ids()[0].clone();
    fake.state().runtimes[&id]
        .kernels
        .values()
        .map(|kernel| kernel.interrupts)
        .sum()
}

fn hang() -> RemoteCommand {
    RemoteCommand {
        program: "hang".to_owned(),
        args: Vec::new(),
        lane: Lane::Main,
    }
}

#[test]
fn the_sign_in_ends_when_the_clock_of_the_runtime_says_so() {
    let fake = Fake::start();
    let clock = Arc::new(ManualClock::new());
    let mut runtime = colab_on(&fake, &clock);
    let helper = advance_once_waiting(&clock, 3, LONG);
    let error = runtime
        .sign_in(
            &mut Browser::new(&fake, BrowserMode::Nothing),
            &Cancel::new(),
        )
        .expect_err("nobody signs in");
    helper.join().expect("helper");
    assert_eq!(error, RemoteError::SignInTimedOut);
    assert_eq!(clock.moved(), LONG);
}

#[test]
fn a_machine_request_gives_up_when_the_clock_of_the_runtime_says_so() {
    let fake = Fake::start();
    let clock = Arc::new(ManualClock::new());
    let mut runtime = signed_in_on(&fake, &clock);
    fake.state().polls_before_done = u32::MAX;
    let helper = advance_once_waiting(&clock, 4, LONG);
    let error = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &Cancel::new(),
        )
        .expect_err("never ready");
    helper.join().expect("helper");
    let RemoteError::MachineRequestWithdrawn { cause, .. } = &error else {
        panic!("{error:?}");
    };
    assert!(matches!(**cause, RemoteError::TimedOut { .. }), "{cause:?}");
    assert_eq!(
        fake.state().deletes.len(),
        1,
        "the machine asked for is released"
    );
}

#[test]
fn a_quiet_command_ends_on_the_clock_of_the_runtime_and_is_stopped_at_once() {
    let fake = Fake::start();
    let clock = Arc::new(ManualClock::new());
    let mut runtime = signed_in_on(&fake, &clock);
    let machine = machine(&mut runtime);
    let helper = advance_once_waiting(&clock, 3, LONG);
    let error = runtime
        .execute(
            &machine.id,
            &hang(),
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect_err("quiet");
    helper.join().expect("helper");
    assert!(
        matches!(error, RemoteError::Disconnected { .. }),
        "{error:?}"
    );
    assert_eq!(
        interrupts(&fake),
        1,
        "interrupted before anything else is asked"
    );
}

/// `output_idle_timeout` is the longest time without a message of the command. Bytes of a
/// line that never ends and the pings of the server are none.
#[test]
fn a_command_that_sends_bytes_but_no_line_counts_as_quiet() {
    let fake = Fake::start();
    let clock = Arc::new(ManualClock::new());
    let mut runtime = signed_in_on(&fake, &clock);
    let machine = machine(&mut runtime);
    let trickle = RemoteCommand {
        program: "trickle".to_owned(),
        args: Vec::new(),
        lane: Lane::Main,
    };
    let mover = ClockMover::start(&clock, LONG / 8);
    let error = runtime
        .execute(
            &machine.id,
            &trickle,
            &mut |_| Flow::Continue,
            &Cancel::with_deadline(std::time::Instant::now() + Duration::from_secs(120)),
        )
        .expect_err("no line came");
    mover.stop();
    assert!(
        matches!(error, RemoteError::Disconnected { .. }),
        "{error:?}"
    );
}

/// The short commands of a run have a time of their own on every runtime: whole lines now
/// and then keep a follow going, but not the start and not the stop.
#[test]
fn a_short_command_of_a_run_ends_although_the_machine_keeps_talking() {
    let dir = TempDir::new("short-commands");
    let plan = plan(&dir);
    let limit = common::limits().request_timeout;
    let slow = || {
        let mut runtime = Scripted::new(common::limits());
        runtime.trickle = Some(limit / 2);
        runtime.trickle_max = 40;
        runtime
    };
    let mut runtime = slow();
    let machine = runtime.machine.clone();
    let started = start_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new());
    assert!(
        matches!(started, Err(RemoteError::TimedOut { .. })),
        "{started:?}"
    );
    assert_eq!(runtime.clock.moved(), limit * 3);
    let mut runtime = slow();
    let stopped = cancel_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new());
    assert!(
        matches!(stopped, Err(RemoteError::TimedOut { .. })),
        "{stopped:?}"
    );
    assert_eq!(runtime.clock.moved(), limit * 3);
    // A cancel of the person stays a cancel.
    let given = Cancel::new();
    given.cancel();
    let stopped = cancel_run(&mut slow(), &machine, &plan, &mut Quiet, &given);
    assert_eq!(stopped, Err(RemoteError::Cancelled));
}

#[test]
fn a_cancelled_or_stopped_command_is_stopped_on_the_machine_at_once() {
    let fake = Fake::start();
    let clock = Arc::new(ManualClock::new());
    let mut runtime = signed_in_on(&fake, &clock);
    let machine = machine(&mut runtime);
    let cancel = Cancel::new();
    let trigger = cancel.clone();
    let watcher = Arc::clone(&clock);
    let start = clock.reads();
    let helper = thread::spawn(move || {
        while watcher.reads() < start + 3 {
            thread::sleep(Duration::from_millis(1));
        }
        trigger.cancel();
    });
    let error = runtime
        .execute(&machine.id, &hang(), &mut |_| Flow::Continue, &cancel)
        .expect_err("cancelled");
    helper.join().expect("helper");
    assert_eq!(error, RemoteError::Cancelled);
    assert_eq!(interrupts(&fake), 1);
    let count = RemoteCommand {
        program: "count".to_owned(),
        args: vec!["50".to_owned()],
        lane: Lane::Main,
    };
    runtime
        .execute(&machine.id, &count, &mut |_| Flow::Stop, &Cancel::new())
        .expect("stopped");
    assert_eq!(interrupts(&fake), 2);
    assert_eq!(clock.moved(), Duration::ZERO, "no limit ran out");
}

#[test]
fn an_access_token_is_renewed_when_the_clock_of_the_runtime_says_so() {
    let fake = Fake::start();
    let clock = Arc::new(ManualClock::new());
    let mut runtime = signed_in_on(&fake, &clock);
    let before = fake.state().refreshes;
    runtime.offers(&Cancel::new()).expect("offers");
    assert_eq!(fake.state().refreshes, before, "the token is fresh");
    let lifetime = fake.state().access_ttl;
    clock.advance(lifetime);
    runtime.offers(&Cancel::new()).expect("offers");
    assert_eq!(
        fake.state().refreshes,
        before + 1,
        "renewed by the clock of the runtime"
    );
}

#[test]
fn the_stop_after_a_failure_has_its_time_on_the_clock_of_the_runtime() {
    let dir = TempDir::new("stop-on-clock");
    let plan = plan(&dir);
    let started = line(&Event::Started {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        run_id: "run-1".to_owned(),
        step: 0,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    });
    let mut runtime = Scripted::new(common::limits());
    let mut frames = follow_frames(&[started], "gone");
    frames.insert(1, "@easylabs/1 unknown-frame".to_owned());
    runtime.follow = frames;
    // The machine answers the stop only after twice its grace on the clock.
    runtime.cancel_takes = plan.cancel_grace * 2;
    let machine = runtime.machine.clone();
    let error = follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
        .expect_err("a frame nobody knows");
    let RemoteError::RunMayBeActive { stop, .. } = &error else {
        panic!("the late answer was taken as a stop: {error:?}");
    };
    assert_eq!(**stop, RemoteError::Cancelled);
    assert_eq!(runtime.cancels, 1);
}

/// `sha256sum` says nothing while it works. For a large file that lasts much longer than any
/// other command may be silent; only its own limit ends it.
#[test]
fn a_checksum_may_take_longer_than_a_silence_but_has_a_limit_of_its_own() {
    let fake = Fake::start();
    let clock = Arc::new(ManualClock::new());
    let limits = common::limits();
    let mut runtime = colab_with(&fake, &MemoryTokenStore::new(), limits).with_clock(clock.clone());
    runtime
        .sign_in(&mut Browser::new(&fake, BrowserMode::Visit), &Cancel::new())
        .expect("sign-in");
    let machine = machine(&mut runtime);
    let bytes = common::pattern(5_000, 7);
    let id = fake.runtime_ids()[0].clone();
    fake.state()
        .runtimes
        .get_mut(&id)
        .expect("the machine")
        .files
        .insert("content/data.bin".to_owned(), bytes.clone());
    let path = common::remote("/content/data.bin");
    let step = limits.output_idle_timeout;
    let steps = u32::try_from(limits.checksum_timeout.as_secs() / step.as_secs()).expect("steps");
    assert!(steps >= 4, "the limits of the test leave room");

    fake.state().checksum_takes = Some((Arc::clone(&clock), step, steps / 2));
    let found = runtime
        .checksum(&machine.id, &path, &Cancel::new())
        .expect("a slow checksum");
    assert_eq!(found, common::scripted::sha256(&bytes));

    fake.state().checksum_takes = Some((Arc::clone(&clock), step, steps + 1));
    let error = runtime
        .checksum(&machine.id, &path, &Cancel::new())
        .expect_err("longer than its limit");
    assert_eq!(error.code(), "EL-REMOTE-021", "{error}");
    assert!(error.to_string().contains("checksum"), "{error}");
}
