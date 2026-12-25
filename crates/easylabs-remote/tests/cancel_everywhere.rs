//! After a cancel, every operation of both runtimes ends as a cancel, wherever the cancel
//! comes: before the call, together with any request or call on the way (whose answer then
//! arrives anyway, or whose connection breaks at the same moment), or when a program of
//! the machine starts. An operation that left something behind undoes it and says what
//! is left; nothing else may come out.
//!
//! The fakes give the cancel at the point (the fake server when the request arrives, the
//! fake client while the test holds the call); no test waits for the clock of the wall.
//! The number of points is measured for each operation with a run that is not cancelled.

mod common;

use common::{
    Browser, BrowserMode, TempDir, colab, colab_with,
    fake::{CancelAt, Fake, ProgramCancel},
    pattern, remote,
    ssh::{Lab, WORK_DIR},
};
use easylabs_remote::{
    Accelerator, Cancel, Clock, ColabRuntime, Flow, Lane, Machine, MachineId, MachineRequest,
    ManualClock, MemoryTokenStore, RemoteCommand, RemoteError, RemoteLimits, RemoteRuntime, Shape,
    SignInStep, SignInUi, SshRuntime,
};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

/// Every operation of a runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Account,
    SignIn,
    SignOut,
    Offers,
    Acquire,
    Machines,
    Status,
    Release,
    Upload,
    Download,
    Checksum,
    Execute,
    // Only on SSH.
    CheckConnection,
    SampleResources,
    CleanupRunDir,
}

const TRAIT_OPS: [Op; 12] = [
    Op::Account,
    Op::SignIn,
    Op::SignOut,
    Op::Offers,
    Op::Acquire,
    Op::Machines,
    Op::Status,
    Op::Release,
    Op::Upload,
    Op::Download,
    Op::Checksum,
    Op::Execute,
];

fn request() -> MachineRequest {
    MachineRequest {
        accelerator: Accelerator::Cpu,
        shape: Shape::Standard,
        image_version: None,
    }
}

fn command() -> RemoteCommand {
    RemoteCommand {
        program: "count".to_owned(),
        args: vec!["3".to_owned()],
        lane: Lane::Main,
    }
}

const REMOTE_FILE: &str = "/content/data/present.bin";
const UPLOADED: &str = "/content/data/sent.bin";

/// One operation of a trait runtime with what it needs. Ok values are dropped.
fn run_trait_op(
    runtime: &mut dyn RemoteRuntime,
    op: Op,
    machine: &MachineId,
    files: &Files,
    browser: &mut dyn SignInUi,
    cancel: &Cancel,
) -> Result<(), RemoteError> {
    match op {
        Op::Account => runtime.account(cancel).map(drop),
        Op::SignIn => runtime.sign_in(browser, cancel).map(drop),
        Op::SignOut => runtime.sign_out(cancel),
        Op::Offers => runtime.offers(cancel).map(drop),
        Op::Acquire => runtime.acquire(&request(), cancel).map(drop),
        Op::Machines => runtime.machines(cancel).map(drop),
        Op::Status => runtime.status(machine, cancel).map(drop),
        Op::Release => runtime.release(machine, cancel),
        Op::Upload => runtime
            .upload(machine, &files.local, &files.uploaded, &mut |_| {}, cancel)
            .map(drop),
        Op::Download => runtime
            .download(
                machine,
                &files.present,
                &files.copy,
                None,
                &mut |_| {},
                cancel,
            )
            .map(drop),
        Op::Checksum => runtime.checksum(machine, &files.present, cancel).map(drop),
        Op::Execute => runtime
            .execute(machine, &command(), &mut |_| Flow::Continue, cancel)
            .map(drop),
        Op::CheckConnection | Op::SampleResources | Op::CleanupRunDir => {
            unreachable!("not an operation of every runtime")
        }
    }
}

/// An interface where nobody signs in.
struct NoBrowser;

impl SignInUi for NoBrowser {
    fn show(&mut self, _step: &SignInStep) {}

    fn pasted_address(&mut self) -> Option<String> {
        None
    }
}

/// The files of the transfers.
struct Files {
    /// A local file to send.
    local: PathBuf,
    /// Where it goes.
    uploaded: easylabs_remote::RemotePath,
    /// A file that is on the machine.
    present: easylabs_remote::RemotePath,
    /// Where a download of it goes.
    copy: PathBuf,
}

impl Files {
    fn new(dir: &TempDir, uploaded: &str, present: &str) -> Self {
        Self {
            local: dir.file("local.bin", &pattern(30_000, 4)),
            uploaded: remote(uploaded),
            present: remote(present),
            copy: dir.path().join("copy.bin"),
        }
    }
}

/// The one rule: the error says that the operation was cancelled. Only an error that names
/// what the cancel left behind may keep its kind; every other is the plain cancel.
fn ends_as_a_cancel(op: Op, error: &RemoteError, point: &str) {
    assert!(error.is_cancelled(), "{op:?}, {point}: {error:?}");
    let left_behind = match op {
        Op::Acquire => matches!(
            error,
            RemoteError::MachineRequestWithdrawn { .. } | RemoteError::MachineMayExist { .. }
        ),
        Op::SignOut => matches!(error, RemoteError::SignedOutLocallyOnly { .. }),
        _ => false,
    };
    if !left_behind {
        assert_eq!(error, &RemoteError::Cancelled, "{op:?}, {point}");
    }
}

// Colab.

/// A Colab runtime ready for `op`: signed in (except for a sign-in), with a machine and a
/// file on it where the operation needs them.
struct ColabCase {
    fake: Fake,
    store: MemoryTokenStore,
    runtime: ColabRuntime,
    machine: MachineId,
    files: Files,
    _dir: TempDir,
}

impl ColabCase {
    fn new(op: Op, limits: RemoteLimits) -> Self {
        let fake = Fake::start();
        let dir = TempDir::new("cancel-colab");
        let files = Files::new(&dir, UPLOADED, REMOTE_FILE);
        let store = MemoryTokenStore::new();
        let mut runtime = colab_with(&fake, &store, limits);
        if op != Op::SignIn {
            runtime
                .sign_in(&mut Browser::new(&fake, BrowserMode::Visit), &Cancel::new())
                .expect("sign-in");
        }
        let needs_machine = matches!(
            op,
            Op::Status | Op::Release | Op::Upload | Op::Download | Op::Checksum | Op::Execute
        );
        let machine = if needs_machine {
            let machine: Machine = runtime
                .acquire(&request(), &Cancel::new())
                .expect("machine");
            let id = fake.runtime_ids()[0].clone();
            fake.state()
                .runtimes
                .get_mut(&id)
                .expect("runtime")
                .files
                .insert(
                    REMOTE_FILE.trim_start_matches('/').to_owned(),
                    pattern(20_000, 7),
                );
            machine.id
        } else {
            MachineId::new("easylabs-none")
        };
        Self {
            fake,
            store,
            runtime,
            machine,
            files,
            _dir: dir,
        }
    }

    fn requests(&self) -> u32 {
        self.fake.state().requests
    }

    /// The requests after request number `at`, as `METHOD /path`.
    fn requests_after(&self, at: u32) -> Vec<String> {
        let state = self.fake.state();
        let requests: Vec<String> = state
            .log
            .iter()
            // The log also holds notes of the fake; a request is `METHOD /path`.
            .filter(|entry| {
                entry.split_once(' ').is_some_and(|(method, path)| {
                    method.chars().all(|c| c.is_ascii_uppercase()) && path.starts_with('/')
                })
            })
            .cloned()
            .collect();
        assert_eq!(
            requests.len(),
            state.requests as usize,
            "the log of requests"
        );
        requests[(at as usize).min(requests.len())..].to_vec()
    }

    fn run(&mut self, op: Op, cancel: &Cancel) -> Result<(), RemoteError> {
        let mut browser = Browser::new(&self.fake, BrowserMode::Visit);
        run_trait_op(
            &mut self.runtime,
            op,
            &self.machine,
            &self.files,
            &mut browser,
            cancel,
        )
    }

    /// What the cancel may leave: a sign-in that was stored is forgotten again, a machine
    /// that was made is released unless the error says it may exist, and a download leaves
    /// no file of the target name.
    fn nothing_left_behind(&self, op: Op, error: &RemoteError, point: &str) {
        match op {
            Op::SignIn => assert!(self.store.is_empty(), "{point}: a sign-in was kept"),
            Op::Acquire if !matches!(error, RemoteError::MachineMayExist { .. }) => assert!(
                self.fake.runtime_ids().is_empty(),
                "{point}: a machine was left"
            ),
            Op::Download => assert!(!self.files.copy.exists(), "{point}: a file was left"),
            _ => {}
        }
        assert!(
            self.fake.state().violations.is_empty(),
            "{point}: {:?}",
            self.fake.state().violations
        );
    }
}

/// After the cancel, nothing new starts: the only requests that may follow undo what was
/// started before it. A machine request that was sent is released, and a command that
/// was started is interrupted; a machine that was never asked for is not released.
///
/// `all` are the requests of the operation, `after` those that came after the cancel.
fn only_undoing_after_the_cancel(
    op: Op,
    error: &RemoteError,
    all: &[String],
    after: &[String],
    point: &str,
) {
    let undo = |request: &String| match op {
        Op::Acquire => request.starts_with("DELETE /v1beta/runtimes/"),
        Op::Execute | Op::Checksum | Op::Download => {
            request.starts_with("POST /rt/") && request.ends_with("/interrupt")
        }
        _ => false,
    };
    assert!(
        after.iter().all(undo),
        "{op:?}, {point}: after the cancel came {after:?}"
    );
    if op == Op::Acquire {
        let asked = all
            .iter()
            .any(|request| request.starts_with("POST /v1beta/runtimes"));
        assert!(
            asked || after.is_empty(),
            "{op:?}, {point}: released a machine it never asked for: {all:?}"
        );
        assert_eq!(
            after.is_empty(),
            error == &RemoteError::Cancelled,
            "{op:?}, {point}: {error:?} after {after:?}"
        );
    }
}

/// The limits of the tests, but every request is tried once: each one is the last.
fn one_attempt() -> RemoteLimits {
    let mut limits = common::limits();
    limits.retry.attempts = 1;
    limits
}

fn colab_matrix(op: Op) {
    colab_matrix_with(op, common::limits(), "with retries");
    colab_matrix_with(op, one_attempt(), "each request the last");
}

fn colab_matrix_with(op: Op, limits: RemoteLimits, attempts: &str) {
    // How many requests the operation makes when nothing stops it.
    let mut reference = ColabCase::new(op, limits);
    let first = reference.requests();
    reference
        .run(op, &Cancel::new())
        .unwrap_or_else(|error| panic!("{op:?} without a cancel: {error:?}"));
    let count = reference.requests() - first;

    // Before the call: no request at all.
    let mut case = ColabCase::new(op, limits);
    let before = case.requests();
    let cancel = Cancel::new();
    cancel.cancel();
    let error = case.run(op, &cancel).expect_err("cancelled before");
    ends_as_a_cancel(op, &error, "before the call");
    assert_eq!(
        case.requests(),
        before,
        "{op:?}: a request after the cancel"
    );
    case.nothing_left_behind(op, &error, "before the call");

    // With each request: its answer arrives after the cancel, or its connection breaks.
    for number in 1..=count {
        for cut in [false, true] {
            let point = format!("request {number} of {count}, cut: {cut}, {attempts}");
            let mut case = ColabCase::new(op, limits);
            let cancel = Cancel::new();
            let start = case.requests();
            let at = start + number;
            case.fake.state().cancel_at = Some(CancelAt {
                at,
                cancel: cancel.clone(),
                cut,
            });
            let result = case.run(op, &cancel);
            assert!(cancel.is_cancelled(), "{op:?}, {point}: never reached");
            let error = result.expect_err(&format!("{op:?}, {point}: no error"));
            ends_as_a_cancel(op, &error, &point);
            case.nothing_left_behind(op, &error, &point);
            only_undoing_after_the_cancel(
                op,
                &error,
                &case.requests_after(start),
                &case.requests_after(at),
                &point,
            );
        }
    }

    // When a program of the machine starts, if the operation runs one: it then runs on to
    // its end, or its connection breaks.
    for cut in [false, true] {
        let point = format!("start of a program, cut: {cut}, {attempts}");
        let mut case = ColabCase::new(op, limits);
        let cancel = Cancel::new();
        case.fake.state().program_cancel = Some(ProgramCancel {
            cancel: cancel.clone(),
            cut,
        });
        let result = case.run(op, &cancel);
        if cancel.is_cancelled() {
            let error = result.expect_err(&format!("{op:?}, {point}: no error"));
            ends_as_a_cancel(op, &error, &point);
            case.nothing_left_behind(op, &error, &point);
        } else {
            assert!(result.is_ok(), "{op:?}: {result:?}");
        }
    }
}

macro_rules! colab_tests {
    ($($name:ident: $op:expr;)*) => {
        $(
            #[test]
            fn $name() {
                colab_matrix($op);
            }
        )*
    };
}

colab_tests! {
    colab_account_ends_as_a_cancel_wherever_it_comes: Op::Account;
    colab_sign_in_ends_as_a_cancel_and_keeps_no_sign_in: Op::SignIn;
    colab_sign_out_ends_as_a_cancel_wherever_it_comes: Op::SignOut;
    colab_offers_end_as_a_cancel_wherever_it_comes: Op::Offers;
    colab_acquire_ends_as_a_cancel_and_releases_what_it_made: Op::Acquire;
    colab_machines_end_as_a_cancel_wherever_it_comes: Op::Machines;
    colab_status_ends_as_a_cancel_wherever_it_comes: Op::Status;
    colab_release_ends_as_a_cancel_wherever_it_comes: Op::Release;
    colab_upload_ends_as_a_cancel_wherever_it_comes: Op::Upload;
    colab_download_ends_as_a_cancel_and_leaves_no_file: Op::Download;
    colab_checksum_ends_as_a_cancel_wherever_it_comes: Op::Checksum;
    colab_execute_ends_as_a_cancel_wherever_it_comes: Op::Execute;
}

/// Without a sign-in nothing is asked of Google, and a cancel still wins over the answer
/// "not signed in".
#[test]
fn a_signed_out_colab_runtime_answers_a_cancel_with_a_cancel() {
    let fake = Fake::start();
    let dir = TempDir::new("cancel-signed-out");
    let files = Files::new(&dir, UPLOADED, REMOTE_FILE);
    let store = MemoryTokenStore::new();
    let mut runtime = colab(&fake, &store);
    let machine = MachineId::new("easylabs-none");
    for op in TRAIT_OPS {
        let mut browser = NoBrowser;
        if !matches!(op, Op::Account | Op::SignIn | Op::SignOut) {
            let open = run_trait_op(
                &mut runtime,
                op,
                &machine,
                &files,
                &mut browser,
                &Cancel::new(),
            );
            assert_eq!(open, Err(RemoteError::NotSignedIn), "{op:?}");
        }
        let cancel = Cancel::new();
        cancel.cancel();
        let before = fake.state().requests;
        let error = run_trait_op(&mut runtime, op, &machine, &files, &mut browser, &cancel)
            .expect_err("cancelled");
        assert_eq!(error, RemoteError::Cancelled, "{op:?}");
        assert_eq!(fake.state().requests, before, "{op:?}");
    }
    assert!(store.is_empty());
}

// SSH.

/// Whether every `ssh` the lab started has ended: each holds a lock on its file while it
/// lives.
fn clients_alive(lab: &Lab) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(lab.home.join("alive")) else {
        return Vec::new();
    };
    let mut alive = Vec::new();
    for entry in entries.flatten() {
        let file = std::fs::File::open(entry.path()).expect("lock file");
        if file.try_lock().is_err() {
            alive.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    alive
}

const SSH_RUN_DIR: &str = "/home/anna/easylabs/runs/run-1";

/// An SSH runtime ready for `op`, with a file on the machine and a folder of a run.
struct SshCase {
    runtime: SshRuntime,
    machine: MachineId,
    files: Files,
    // Last: its folder is removed after the runtime has ended its clients, which run from it.
    lab: Lab,
}

impl SshCase {
    fn new(limits: RemoteLimits) -> Self {
        let lab = Lab::new("cancel-ssh");
        let present = format!("{WORK_DIR}/present.bin");
        for (path, bytes) in [
            (present.clone(), pattern(20_000, 7)),
            (format!("{SSH_RUN_DIR}/events.jsonl"), b"{}\n".to_vec()),
        ] {
            let file = lab.file(&path);
            std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
            std::fs::write(file, bytes).expect("file on the machine");
        }
        let files = Files::new(&lab.dir, &format!("{WORK_DIR}/sent.bin"), &present);
        let runtime = lab.runtime_with(limits);
        let machine = runtime.machine_id().clone();
        Self {
            lab,
            runtime,
            machine,
            files,
        }
    }

    fn calls(&self) -> u64 {
        self.lab.calls().len() as u64
    }

    fn run(&mut self, op: Op, cancel: &Cancel) -> Result<(), RemoteError> {
        match op {
            Op::CheckConnection => self.runtime.check_connection(cancel).map(drop),
            Op::SampleResources => self.runtime.sample_resources(cancel).map(drop),
            Op::CleanupRunDir => self.runtime.cleanup_run_dir(&remote(SSH_RUN_DIR), cancel),
            _ => run_trait_op(
                &mut self.runtime,
                op,
                &self.machine,
                &self.files,
                &mut NoBrowser,
                cancel,
            ),
        }
    }

    fn nothing_left_behind(&self, op: Op, point: &str) {
        if op == Op::Download {
            assert!(!self.files.copy.exists(), "{point}: a file was left");
        }
        assert_eq!(
            clients_alive(&self.lab),
            Vec::<String>::new(),
            "{op:?}, {point}"
        );
        assert_eq!(self.lab.violations(), "", "{op:?}, {point}");
    }
}

fn ssh_matrix(op: Op) {
    ssh_matrix_with(op, common::limits(), "with retries");
    // On SSH only the transfers repeat a call.
    if matches!(op, Op::Upload | Op::Download) {
        ssh_matrix_with(op, one_attempt(), "each call the last");
    }
}

fn ssh_matrix_with(op: Op, limits: RemoteLimits, attempts: &str) {
    // How many calls of the client the operation makes when nothing stops it.
    let mut reference = SshCase::new(limits);
    reference
        .run(op, &Cancel::new())
        .unwrap_or_else(|error| panic!("{op:?} without a cancel: {error:?}"));
    let count = reference.calls();

    // Before the call: no call at all.
    let mut case = SshCase::new(limits);
    let cancel = Cancel::new();
    cancel.cancel();
    let error = case.run(op, &cancel).expect_err("cancelled before");
    ends_as_a_cancel(op, &error, "before the call");
    assert_eq!(case.calls(), 0, "{op:?}: a call after the cancel");
    case.nothing_left_behind(op, "before the call");

    // While each call is held: it then goes on with its answer, or its connection breaks.
    // The runtime may also end the call itself when it sees the cancel.
    for number in 1..=count {
        for cut in [false, true] {
            let point = format!("call {number} of {count}, cut: {cut}, {attempts}");
            let mut case = SshCase::new(limits);
            let cancel = Cancel::new();
            let helper = case.lab.cancel_at_call(number, cut, &cancel);
            let result = case.run(op, &cancel);
            assert!(helper.gave(), "{op:?}, {point}: never reached");
            let error = result.expect_err(&format!("{op:?}, {point}: no error"));
            ends_as_a_cancel(op, &error, &point);
            case.nothing_left_behind(op, &point);
            // After the cancel, no new call starts.
            let calls = case.lab.calls();
            assert_eq!(
                calls.len() as u64,
                number,
                "{op:?}, {point}: after the cancel came {:?}",
                calls.get(number as usize..)
            );
        }
    }
}

macro_rules! ssh_tests {
    ($($name:ident: $op:expr;)*) => {
        $(
            #[test]
            fn $name() {
                ssh_matrix($op);
            }
        )*
    };
}

ssh_tests! {
    ssh_account_ends_as_a_cancel: Op::Account;
    ssh_sign_in_ends_as_a_cancel: Op::SignIn;
    ssh_sign_out_ends_as_a_cancel: Op::SignOut;
    ssh_offers_end_as_a_cancel_wherever_it_comes: Op::Offers;
    ssh_acquire_ends_as_a_cancel_wherever_it_comes: Op::Acquire;
    ssh_machines_end_as_a_cancel_wherever_it_comes: Op::Machines;
    ssh_status_ends_as_a_cancel_wherever_it_comes: Op::Status;
    ssh_release_ends_as_a_cancel: Op::Release;
    ssh_upload_ends_as_a_cancel_wherever_it_comes: Op::Upload;
    ssh_download_ends_as_a_cancel_and_leaves_no_file: Op::Download;
    ssh_checksum_ends_as_a_cancel_wherever_it_comes: Op::Checksum;
    ssh_execute_ends_as_a_cancel_wherever_it_comes: Op::Execute;
    ssh_connection_check_ends_as_a_cancel_wherever_it_comes: Op::CheckConnection;
    ssh_measurement_ends_as_a_cancel_wherever_it_comes: Op::SampleResources;
    ssh_cleanup_ends_as_a_cancel_wherever_it_comes: Op::CleanupRunDir;
}

/// A clock that gives the cancel when it is read for the `at`-th time, and otherwise
/// tells the time of the clock of the lab. Every reading of the clock is a point where
/// the code goes on, so this reaches the moments no held call can: after a call ended,
/// before its end is looked at.
#[derive(Debug)]
struct CancelAtReading {
    clock: Arc<ManualClock>,
    readings: AtomicU64,
    at: u64,
    cancel: Cancel,
}

impl Clock for CancelAtReading {
    fn now(&self) -> Instant {
        let reading = self.readings.fetch_add(1, Ordering::SeqCst) + 1;
        if reading == self.at {
            self.cancel.cancel();
        }
        self.clock.now()
    }
}

/// An SSH transfer whose call breaks, with one attempt only, so that the break is the
/// last word: a cancel at each of the last readings of the clock, around the break,
/// still ends it as a cancel, and leaves no file and no client.
///
/// The calls of the transfer are walked in `parts` parts, which the test harness runs side by
/// side: this one takes the calls whose number leaves `part` when divided by `parts`. Together
/// they take every call.
fn ssh_transfer_breaks_and_is_cancelled_at_every_reading(op: Op, part: u64, parts: u64) {
    let run = |call: u64, at: u64, cancel: &Cancel| {
        let mut case = SshCase::new(one_attempt());
        case.lab
            .set(json!({ "hold_call": call, "hold_then": "break" }));
        std::fs::write(case.lab.home.join("release.txt"), "go").expect("release");
        let clock = Arc::new(CancelAtReading {
            clock: Arc::clone(&case.lab.clock),
            readings: AtomicU64::new(0),
            at,
            cancel: cancel.clone(),
        });
        case.runtime = case
            .lab
            .runtime_with(one_attempt())
            .with_clock(clock.clone());
        let result = case.run(op, cancel);
        (case, result, clock.readings.load(Ordering::SeqCst))
    };
    let (reference, _, _) = run(0, 0, &Cancel::new());
    let calls = reference.calls();
    assert!(calls >= 2.max(parts), "{op:?}: {calls} calls");
    let mut points = 0;
    for call in (1..=calls).filter(|call| call % parts == part) {
        // Without a cancel the break ends the transfer; how often the clock is read on
        // the way.
        let (_, result, readings) = run(call, 0, &Cancel::new());
        if result.is_ok() {
            // A call whose break the operation does not notice (it repeats it).
            continue;
        }
        // A cancel before the call broke is a point of the matrix above (a cancel with
        // each call); here come the last readings of the run: the end of the broken call,
        // the look at its end, and the end of the operation. How often the clock is read
        // depends a little on how the output of the client arrives: a run may read it a
        // few times more or less.
        for at in readings.saturating_sub(8).max(1)..=readings + 4 {
            let point = format!("call {call} breaks, cancel at reading {at} of {readings}");
            let cancel = Cancel::new();
            let (case, result, read) = run(call, at, &cancel);
            if !cancel.is_cancelled() {
                assert!(
                    read < at,
                    "{op:?}, {point}: read {read} times, never cancelled"
                );
                continue;
            }
            let error = result.expect_err(&format!("{op:?}, {point}: no error"));
            ends_as_a_cancel(op, &error, &point);
            case.nothing_left_behind(op, &point);
            points += 1;
        }
    }
    assert!(points > 0, "{op:?}: no point was tried");
}

#[test]
fn an_ssh_download_whose_last_call_breaks_ends_as_a_cancel_at_every_reading_of_the_clock() {
    ssh_transfer_breaks_and_is_cancelled_at_every_reading(Op::Download, 0, 1);
}

#[test]
fn an_ssh_upload_whose_last_call_breaks_ends_as_a_cancel_at_every_reading_of_the_clock_part_1_of_3()
{
    ssh_transfer_breaks_and_is_cancelled_at_every_reading(Op::Upload, 0, 3);
}

#[test]
fn an_ssh_upload_whose_last_call_breaks_ends_as_a_cancel_at_every_reading_of_the_clock_part_2_of_3()
{
    ssh_transfer_breaks_and_is_cancelled_at_every_reading(Op::Upload, 1, 3);
}

#[test]
fn an_ssh_upload_whose_last_call_breaks_ends_as_a_cancel_at_every_reading_of_the_clock_part_3_of_3()
{
    ssh_transfer_breaks_and_is_cancelled_at_every_reading(Op::Upload, 2, 3);
}

/// The name of the method behind `op`: `SignIn` is `sign_in`.
fn method(op: Op) -> String {
    let mut name = String::new();
    for character in format!("{op:?}").chars() {
        if character.is_ascii_uppercase() && !name.is_empty() {
            name.push('_');
        }
        name.push(character.to_ascii_lowercase());
    }
    name
}

/// The functions in `source` that take a cancel: the names after each `prefix` whose
/// parameters hold `cancel: &Cancel`.
fn cancellable(source: &str, prefix: &str) -> Vec<String> {
    let mut found = Vec::new();
    for piece in source.split(prefix).skip(1) {
        let name: String = piece
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let signature = piece.split(['{', ';']).next().unwrap_or("");
        if signature.contains("cancel: &Cancel") {
            found.push(name);
        }
    }
    found.sort();
    found
}

/// Every operation that takes a cancel has a matrix above: each one of the trait for both
/// runtimes, and each public one of the SSH runtime for it. A new operation fails here
/// until it gets its matrix.
#[test]
fn every_operation_that_takes_a_cancel_has_its_matrix() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let runtime = std::fs::read_to_string(root.join("runtime.rs")).expect("runtime.rs");
    let start = runtime.find("pub trait RemoteRuntime").expect("the trait");
    let end = start + runtime[start..].find("\n}\n").expect("end of the trait");
    let mut expected: Vec<String> = TRAIT_OPS.iter().map(|op| method(*op)).collect();
    expected.sort();
    assert_eq!(cancellable(&runtime[start..end], "fn "), expected);

    let public = |folder: &str| {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(root.join(folder))
            .expect("folder")
            .flatten()
        {
            let text = std::fs::read_to_string(entry.path()).expect("source");
            found.extend(cancellable(&text, "pub fn "));
        }
        found.sort();
        found
    };
    assert_eq!(public("colab"), Vec::<String>::new());
    let ssh_public = public("ssh");
    let mut own: Vec<String> = [Op::CheckConnection, Op::SampleResources, Op::CleanupRunDir]
        .iter()
        .map(|op| method(*op))
        .collect();
    own.sort();
    assert_eq!(ssh_public, own);

    let source = include_str!("cancel_everywhere.rs");
    for op in TRAIT_OPS {
        let entry = format!("Op::{op:?};");
        assert_eq!(source.matches(&entry).count(), 2, "{op:?}: both runtimes");
    }
    for op in [Op::CheckConnection, Op::SampleResources, Op::CleanupRunDir] {
        assert_eq!(source.matches(&format!("Op::{op:?};")).count(), 1, "{op:?}");
    }
}
