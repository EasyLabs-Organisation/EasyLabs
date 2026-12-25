//! Running a helper program with a deadline.
//!
//! On Windows a helper runs in a Job Object of its own (through `easylabs-caps`). When the
//! helper ends, is stopped at its deadline, or this program ends, the job is closed and
//! Windows ends every process still in it: also the programs the helper started. The job
//! is put in place right after the helper starts, before it can have started anything
//! itself; a program the helper started in that instant would escape it.
//!
//! On other systems only the helper itself is stopped, and nothing ends it with this
//! program but its input: it stays open, and empty, until the helper is done, and ends when
//! this program does. A helper that may hang there has to watch it (see the module
//! `isolated`).
//!
//! The end of a helper is an event, not a pause: a thread of its own waits for the process
//! to end, and one for each output pipe to be closed by every process that holds it. Once
//! all three are done, the helper is gone. A helper that runs for a detection is entered
//! in its ledger before it starts and leaves it only then (see the module `watch`), so
//! that the detection does not return while it may still run.
//!
//! No step waits without a limit: neither for the helper, nor for its output, nor for its
//! end after it was stopped.

use crate::ProbeError;
use crate::error::clean;
use crate::watch::{Helper, LOOK, Watch};
use std::ffi::OsString;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// How often a running helper is checked on systems without a Job Object.
#[cfg(not(windows))]
const POLL: Duration = Duration::from_millis(20);
/// The most output of a helper that is kept, in bytes. The answers of the helpers this
/// crate runs are a few kilobytes. What comes after it is read and dropped, so that the
/// helper never waits for a full pipe.
const MAX_OUTPUT: usize = 1 << 20;
/// How long `run` waits for a stopped helper to be confirmed gone before it returns. A
/// detection waits on until it is confirmed (see the module `watch`).
const GONE: Duration = Duration::from_secs(1);
/// How long the output of a helper that ended is waited for past its deadline.
const LATE_OUTPUT: Duration = Duration::from_millis(100);

/// The bounds of the job a helper runs in: the whole processor share, because the job is
/// there to end the helper and not to slow it, and committed memory far above what Windows
/// PowerShell needs (about a hundred MiB), with room for the graphics drivers that a helper
/// loads.
#[cfg(windows)]
const HELPER_LIMITS: easylabs_caps::CapLimits = easylabs_caps::CapLimits {
    cpu_percent: 100,
    memory_mib: 2048,
};

/// The job a helper runs in. Dropping it ends every process still in it.
#[cfg(windows)]
type Job = easylabs_caps::Caps;
/// There is no job on other systems.
#[cfg(not(windows))]
struct Job;

/// The three ends a helper must reach to be gone: its process, its standard output and
/// its error output. Each is held by the thread that waits for it; when the last one is
/// dropped, the helper is gone, the ledger of its detection is told (by dropping its
/// [`Helper`]) and so is [`run`].
struct Ends {
    helper: Option<Helper>,
    gone: Sender<()>,
}

impl Drop for Ends {
    fn drop(&mut self) {
        drop(self.helper.take());
        // Nobody waits any more when `run` has returned; that is fine.
        let _ = self.gone.send(());
    }
}

/// Runs `program` with `arguments` and returns what it wrote to its standard output.
///
/// The program finds nothing to read in its input and gets exactly the variables of
/// `environment`: nothing of the environment of this program is passed on by itself. It is
/// stopped at `deadline`, and so is everything it started. A program is not started past
/// `deadline`, nor for a detection that has already returned. A detection that is given up
/// ends it as its deadline does.
pub(crate) fn run(
    program: &Path,
    arguments: &[&str],
    environment: &[(&str, OsString)],
    deadline: Instant,
) -> Result<String, ProbeError> {
    let name = program
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let too_late = || ProbeError::Deadline {
        program: name.clone(),
    };
    // Entered before it starts, so that a detection never misses it.
    let watch = Watch::current();
    let helper = match &watch {
        Some(watch) => Some(watch.start().ok_or_else(too_late)?),
        None => None,
    };
    if Instant::now() >= deadline {
        return Err(too_late());
    }
    let (gone_sender, gone) = mpsc::channel();
    let ends = Arc::new(Ends {
        helper,
        gone: gone_sender,
    });
    let mut command = Command::new(program);
    // A program with a window has no console; without this, Windows would open one for the
    // helper, a black window in front of the person at every detection.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        /// `CREATE_NO_WINDOW`.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // Without a job, the end of its input tells a helper that this program is gone.
    let input = if cfg!(windows) {
        Stdio::null()
    } else {
        Stdio::piped()
    };
    let mut child = command
        .args(arguments)
        .current_dir(neutral_folder(program))
        .env_clear()
        .envs(environment.iter().map(|(name, value)| (*name, value)))
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| ProbeError::Start {
            program: name.clone(),
            detail: clean(&error.to_string()),
        })?;
    // Held open until this returns: waiting for the end of the helper would close it.
    let _input = child.stdin.take();
    let job = match contain(&child) {
        Ok(job) => job,
        Err(detail) => {
            // Stopping fails only when the program has just ended by itself.
            let _ = child.kill();
            let _ = wait_in_background(child, ends);
            let _ = gone.recv_timeout(GONE);
            return Err(ProbeError::Start {
                program: name,
                detail: clean(&detail),
            });
        }
    };
    let stdout = child
        .stdout
        .take()
        .and_then(|pipe| read_in_background(pipe, Arc::clone(&ends)));
    let stderr = child
        .stderr
        .take()
        .and_then(|pipe| read_in_background(pipe, Arc::clone(&ends)));
    let Some((exit, stop)) = wait_in_background(child, ends) else {
        release(job);
        let _ = gone.recv_timeout(GONE);
        return Err(ProbeError::Start {
            program: name,
            detail: "no thread could be started to wait for the program".to_owned(),
        });
    };

    let status = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match exit.recv_timeout(left.min(LOOK)) {
            Ok(status) => break Some(status),
            Err(RecvTimeoutError::Timeout)
                if !left.is_zero() && !watch.as_ref().is_some_and(Watch::given_up) => {}
            Err(_) => break None,
        }
    };
    // Whatever the helper left running ends here, and with it every hold on its output.
    release(job);
    if status.is_none() {
        // Without a job, the helper is stopped on its own.
        let _ = stop.send(());
    }
    // The helper is gone once its process and both output pipes have ended.
    let _ = gone.recv_timeout(GONE);
    let Some(status) = status else {
        return Err(too_late());
    };
    let until = deadline.max(Instant::now() + LATE_OUTPUT);
    let Some(output) = collect(stdout, until) else {
        return Err(too_late());
    };
    if !status.success() {
        let errors = collect(stderr, until).unwrap_or_default();
        return Err(ProbeError::Exit {
            program: name,
            status: status.to_string(),
            detail: clean(&errors),
        });
    }
    Ok(output)
}

/// The folder a helper program runs in: its own folder, which exists and holds nothing of
/// the user, never the current folder of this program. A program given without a folder
/// runs in the root folder.
fn neutral_folder(program: &Path) -> &Path {
    program
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new(std::path::MAIN_SEPARATOR_STR))
}

/// Puts `child` in a job of its own.
#[cfg(windows)]
fn contain(child: &Child) -> Result<Job, String> {
    easylabs_caps::Caps::attach(child, HELPER_LIMITS).map_err(|error| {
        format!(
            "the program could not be placed in a job object ({}): {error}",
            error.code()
        )
    })
}

/// There is no job on other systems.
#[cfg(not(windows))]
fn contain(_child: &Child) -> Result<Job, String> {
    Ok(Job)
}

/// Ends every process still in `job`.
#[cfg(windows)]
fn release(job: Job) {
    drop(job);
}

/// There is no job on other systems.
#[cfg(not(windows))]
fn release(_job: Job) {}

/// Waits for `child` to end on a thread of its own, holding `ends` until it has. Gives
/// the receiver of its exit status and a sender that stops it; `None` if no thread could
/// be started.
///
/// On Windows the thread waits for the end of the process itself; the helper is stopped by
/// closing its job. Elsewhere it checks the process every few milliseconds and stops it
/// when told to.
fn wait_in_background(
    mut child: Child,
    ends: Arc<Ends>,
) -> Option<(Receiver<ExitStatus>, Sender<()>)> {
    let (exit_sender, exit) = mpsc::channel();
    let (stop, stop_receiver) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("easylabs-probe-helper".to_owned())
        .spawn(move || {
            let status = wait_for(&mut child, &stop_receiver);
            if let Some(status) = status {
                // Nobody waits any more when the helper ran out of time; that is fine.
                let _ = exit_sender.send(status);
            }
            drop(ends);
        })
        .ok()?;
    Some((exit, stop))
}

/// The exit status of `child` once it has ended.
#[cfg(windows)]
fn wait_for(child: &mut Child, _stop: &Receiver<()>) -> Option<ExitStatus> {
    child.wait().ok()
}

/// The exit status of `child` once it has ended; stopped when `stop` says so.
#[cfg(not(windows))]
fn wait_for(child: &mut Child, stop: &Receiver<()>) -> Option<ExitStatus> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(_) => return None,
        }
        match stop.recv_timeout(POLL) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                // Stopping fails only when the program has just ended by itself.
                let _ = child.kill();
                return child.wait().ok();
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Reads `source` to its end on a thread of its own, so that a full pipe cannot block the
/// program while this side waits for it, holding `ends` until the pipe is closed by every
/// process that holds it. The first [`MAX_OUTPUT`] bytes are kept; the rest is read and
/// dropped. `None` if no thread could be started; the output is then lost and the answer
/// reads as empty.
fn read_in_background<R: Read + Send + 'static>(
    mut source: R,
    ends: Arc<Ends>,
) -> Option<Receiver<String>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("easylabs-probe-output".to_owned())
        .spawn(move || {
            let mut kept = Vec::new();
            let mut buffer = [0_u8; 8192];
            loop {
                match source.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        let room = MAX_OUTPUT.saturating_sub(kept.len());
                        kept.extend_from_slice(&buffer[..read.min(room)]);
                    }
                }
            }
            drop(source);
            // The receiver is gone when the helper ran out of time; that is fine.
            let _ = sender.send(String::from_utf8_lossy(&kept).into_owned());
            drop(ends);
        })
        .ok()?;
    Some(receiver)
}

/// What `reader` read, if it finished by `until`. A reader that could not be started or
/// that failed reads as empty.
fn collect(reader: Option<Receiver<String>>, until: Instant) -> Option<String> {
    let Some(reader) = reader else {
        return Some(String::new());
    };
    match reader.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(text) => Some(text),
        Err(RecvTimeoutError::Disconnected) => Some(String::new()),
        Err(RecvTimeoutError::Timeout) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::MAX_DETAIL;
    use crate::probes::windows;
    use std::path::PathBuf;

    /// A program that runs for half a minute unless stopped, and the environment it gets.
    fn slow_program() -> (PathBuf, Vec<&'static str>, Vec<(&'static str, OsString)>) {
        if cfg!(windows) {
            let folder = windows::folder().unwrap();
            let cmd = folder.join("System32").join("cmd.exe");
            let arguments = vec!["/d", "/c", "ping -n 30 127.0.0.1"];
            (cmd, arguments, windows::environment(&folder))
        } else {
            (PathBuf::from("/bin/sleep"), vec!["30"], Vec::new())
        }
    }

    #[test]
    fn a_program_is_stopped_at_the_deadline() {
        let (program, arguments, environment) = slow_program();
        let started = Instant::now();
        let deadline = started + Duration::from_millis(300);
        let error = run(&program, &arguments, &environment, deadline).unwrap_err();
        assert_eq!(error.code(), "EL-DEVICES-108");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_missing_program_cannot_be_started() {
        let missing = std::path::Path::new("no-such-program-for-easylabs");
        let error = run(missing, &[], &[], Instant::now() + Duration::from_secs(5)).unwrap_err();
        assert_eq!(error.code(), "EL-DEVICES-103");
    }

    /// cmd.exe in the Windows folder and the environment it gets.
    #[cfg(windows)]
    fn cmd() -> (PathBuf, Vec<(&'static str, OsString)>) {
        let folder = windows::folder().unwrap();
        let environment = windows::environment(&folder);
        (folder.join("System32").join("cmd.exe"), environment)
    }

    /// How long the program of a [`HeldFile`] keeps its file open unless it is stopped.
    #[cfg(windows)]
    const HELD_FOR: Duration = Duration::from_secs(120);

    /// How long a test waits for a [`HeldFile`] to be released after its program should
    /// have been stopped. It is far below [`HELD_FOR`]: a release within it shows that the
    /// program was stopped and did not just run out, however slow the machine is.
    #[cfg(windows)]
    const RELEASE_WAIT: Duration = Duration::from_secs(60);

    /// A batch file whose program keeps a file open for [`HELD_FOR`], so that the file
    /// cannot be removed while that program runs. cmd.exe runs the batch file and starts
    /// the program (ping) as a child of its own.
    #[cfg(windows)]
    struct HeldFile {
        folder: PathBuf,
    }

    #[cfg(windows)]
    impl HeldFile {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir()
                .join(format!("easylabs-devices-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            // ping waits about one second between its echoes.
            let echoes = HELD_FOR.as_secs() + 1;
            std::fs::write(
                folder.join("hold.cmd"),
                format!("@ping -n {echoes} 127.0.0.1 > \"%~dp0held.txt\"\r\n"),
            )
            .unwrap();
            Self { folder }
        }

        /// The batch file, for `cmd.exe /d /c`.
        fn script(&self) -> String {
            self.folder.join("hold.cmd").display().to_string()
        }

        /// Whether the held file can be removed within `limit`: then nothing holds it any
        /// more.
        fn released_within(&self, limit: Duration) -> bool {
            let file = self.folder.join("held.txt");
            let until = Instant::now() + limit;
            loop {
                match std::fs::remove_file(&file) {
                    Ok(()) => return true,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
                    Err(_) if Instant::now() < until => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => return false,
                }
            }
        }
    }

    #[cfg(windows)]
    impl Drop for HeldFile {
        fn drop(&mut self) {
            let _ = self.released_within(Duration::from_secs(10));
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_program_started_by_the_helper_is_stopped_with_it() {
        let (cmd, environment) = cmd();
        let held = HeldFile::new("grandchild");
        let started = Instant::now();
        let deadline = started + Duration::from_millis(1500);
        let script = held.script();
        let error = run(&cmd, &["/d", "/c", &script], &environment, deadline).unwrap_err();
        assert_eq!(error.code(), "EL-DEVICES-108", "{error}");
        assert!(
            held.released_within(RELEASE_WAIT),
            "the program started by the helper still runs"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_helper_that_leaves_a_program_holding_its_output_is_not_waited_for() {
        let (cmd, environment) = cmd();
        // cmd.exe ends at once; the ping it leaves behind holds the output pipe for about
        // fourteen seconds.
        let started = Instant::now();
        let deadline = started + Duration::from_secs(3);
        let line = "start /b ping -n 15 127.0.0.1";
        let _ = run(&cmd, &["/d", "/c", line], &environment, deadline);
        let took = started.elapsed();
        assert!(took < Duration::from_secs(6), "waited {took:?}");
    }

    /// A probe that hands on the deadline the detection gives it and answers at once.
    struct NotesItsDeadline(mpsc::Sender<Instant>);

    impl crate::Probe for NotesItsDeadline {
        fn kind(&self) -> crate::ProbeKind {
            crate::ProbeKind::System
        }
        fn run(&self, deadline: Instant) -> Result<crate::Findings, ProbeError> {
            let _ = self.0.send(deadline);
            Ok(crate::Findings::default())
        }
    }

    /// The first half of what a probe with a helper relies on: the detection asks every
    /// probe to be done a head start before it stops waiting itself. Only the order of
    /// instants is checked, no time a step takes.
    #[test]
    fn a_probe_is_asked_to_be_done_a_head_start_before_the_detection_stops_waiting() {
        for limit in [
            Duration::from_millis(4),
            Duration::from_millis(500),
            Duration::from_millis(2000),
            Duration::from_secs(4),
            Duration::from_secs(20),
        ] {
            let ahead = crate::probe::head_start(limit);
            assert!(!ahead.is_zero(), "no head start for {limit:?}");
            assert!(ahead < limit, "the head start for {limit:?} is {ahead:?}");
            let start = Instant::now();
            let (probe, detection) = crate::probe::deadlines(start, limit);
            assert_eq!(detection, start + limit, "{limit:?}");
            assert_eq!(detection - probe, ahead, "{limit:?}");

            // The detection hands exactly that deadline to its probes: its start lies
            // between `before` and `after`. Whether the probe answered in time does not
            // matter here, so its deadline is taken whenever it ran.
            let (sender, noted) = mpsc::channel();
            let before = Instant::now();
            let _ = crate::detect(
                vec![Box::new(NotesItsDeadline(sender))],
                &crate::DetectOptions {
                    probe_timeout: limit,
                },
            );
            let after = Instant::now();
            // A guard against hanging only: the probe runs as soon as its thread does.
            let given = noted
                .recv_timeout(Duration::from_secs(600))
                .expect("the probe ran");
            assert!(
                crate::probe::deadlines(before, limit).0 <= given
                    && given <= crate::probe::deadlines(after, limit).0,
                "{limit:?}: the probe was given another deadline"
            );
        }
    }

    /// A probe whose helper runs far longer than any time limit of the tests and starts a
    /// program of its own. It stops its helper at the deadline of the detection, or at
    /// `own_deadline` after it began, whichever comes first.
    #[cfg(windows)]
    struct SlowHelper {
        script: String,
        own_deadline: Duration,
    }

    #[cfg(windows)]
    impl crate::Probe for SlowHelper {
        fn kind(&self) -> crate::ProbeKind {
            crate::ProbeKind::System
        }
        fn run(&self, deadline: Instant) -> Result<crate::Findings, ProbeError> {
            let (cmd, environment) = cmd();
            let deadline = deadline.min(Instant::now() + self.own_deadline);
            run(&cmd, &["/d", "/c", &self.script], &environment, deadline)?;
            Ok(crate::Findings::default())
        }
    }

    /// The second half: a probe whose helper reaches its deadline stops the helper and
    /// everything it started itself, and the detection reports that failure of the probe.
    /// The detection here waits far longer than the probe, so that how long stopping takes
    /// on a busy machine decides nothing; that the probe's deadline comes first in every
    /// detection is the test above.
    #[cfg(windows)]
    #[test]
    fn a_probe_stops_its_helper_before_the_detection_stops_waiting() {
        let held = HeldFile::new("detect");
        let inventory = crate::detect(
            vec![Box::new(SlowHelper {
                script: held.script(),
                own_deadline: Duration::from_millis(1500),
            })],
            &crate::DetectOptions {
                probe_timeout: Duration::from_secs(600),
            },
        );
        match &inventory.probes[0].outcome {
            crate::ProbeOutcome::Failed { error } => {
                assert_eq!(error.code(), "EL-DEVICES-108", "{error}");
            }
            other => panic!("the detection did not hear the probe: {other:?}"),
        }
        assert!(
            held.released_within(RELEASE_WAIT),
            "the helper or its program still runs"
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_error_output_of_a_helper_is_one_line_without_control_characters() {
        let (cmd, environment) = cmd();
        let line = "(echo one& echo two& echo three) 1>&2 & exit /b 3";
        let deadline = Instant::now() + Duration::from_secs(30);
        let error = run(&cmd, &["/d", "/c", line], &environment, deadline).unwrap_err();
        let ProbeError::Exit { detail, .. } = &error else {
            panic!("expected an exit error: {error:?}");
        };
        assert_eq!(detail, "one two three");
    }

    #[test]
    fn error_text_loses_control_characters_and_is_cut() {
        assert_eq!(clean("  a\x1b[31mb\r\n\tc\u{7f}  "), "a [31mb c");
        let long = "x".repeat(MAX_DETAIL + 50);
        assert_eq!(clean(&long).chars().count(), MAX_DETAIL);
    }

    #[cfg(windows)]
    #[test]
    fn a_program_runs_in_its_own_folder_and_not_in_the_folder_of_the_caller() {
        let (cmd, environment) = cmd();
        let deadline = Instant::now() + Duration::from_secs(30);
        let answer = run(&cmd, &["/d", "/c", "cd"], &environment, deadline).unwrap();
        let shown = std::path::PathBuf::from(answer.trim());
        assert_ne!(shown, std::env::current_dir().unwrap());
        assert_eq!(
            shown.to_string_lossy().to_lowercase(),
            cmd.parent().unwrap().to_string_lossy().to_lowercase()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_program_gets_only_the_environment_it_is_given() {
        let folder = windows::folder().unwrap();
        let cmd = folder.join("System32").join("cmd.exe");
        let environment = windows::environment(&folder);
        let deadline = Instant::now() + Duration::from_secs(30);
        let answer = run(&cmd, &["/d", "/c", "set"], &environment, deadline).unwrap();
        let names: Vec<&str> = answer
            .lines()
            .filter_map(|line| line.split_once('=').map(|(name, _)| name))
            .collect();
        for (name, _) in &environment {
            assert!(names.contains(name), "{name} is missing: {names:?}");
        }
        for name in ["USERPROFILE", "USERNAME", "TEMP", "COMPUTERNAME"] {
            assert!(!names.contains(&name), "{name} was passed on: {names:?}");
        }
    }
}

/// The end of a helper as the detection sees it, checked by events alone: no test here
/// depends on how fast this computer is.
#[cfg(test)]
mod ledger_tests {
    use super::run;
    use crate::watch::Watch;
    use crate::{DetectOptions, Findings, Probe, ProbeError, ProbeKind, ProbeOutcome, detect};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    /// A probe that answers at once and leaves a helper behind that ends only once the
    /// detection waits for it.
    struct Lingering(Arc<AtomicBool>);

    impl Probe for Lingering {
        fn kind(&self) -> ProbeKind {
            ProbeKind::System
        }
        fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
            let watch = Watch::current().expect("a probe runs in its detection");
            let helper = watch.start().expect("the detection still runs");
            let ledger = Arc::clone(watch.ledger());
            let gone = Arc::clone(&self.0);
            std::thread::spawn(move || {
                // A detection that returned without waiting never lets the helper end.
                if ledger.until_the_detection_waits() {
                    gone.store(true, Ordering::SeqCst);
                    drop(helper);
                }
            });
            Ok(Findings::default())
        }
    }

    #[test]
    fn a_detection_returns_only_once_every_helper_of_its_probes_is_gone() {
        let gone = Arc::new(AtomicBool::new(false));
        // A time limit no test reaches: the detection may only return on the events.
        let inventory = detect(
            vec![Box::new(Lingering(Arc::clone(&gone)))],
            &DetectOptions {
                probe_timeout: Duration::from_secs(3600),
            },
        );
        assert!(
            gone.load(Ordering::SeqCst),
            "the detection returned while a helper of its probe still ran"
        );
        assert!(matches!(
            inventory.probes[0].outcome,
            ProbeOutcome::Completed { .. }
        ));
    }

    /// A probe that tries to start a helper only after its detection has returned.
    struct Late {
        go: mpsc::Receiver<()>,
        result: mpsc::Sender<(bool, Result<String, ProbeError>)>,
    }

    impl Probe for Late {
        fn kind(&self) -> ProbeKind {
            ProbeKind::System
        }
        fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
            let _ = self.go.recv();
            let entered = Watch::current().and_then(|watch| watch.start()).is_some();
            // A program that does not exist: had it been started, the error would say so.
            let missing = std::path::Path::new("no-such-program-for-easylabs");
            let ran = run(
                missing,
                &[],
                &[],
                Instant::now() + Duration::from_secs(3600),
            );
            let _ = self.result.send((entered, ran));
            Ok(Findings::default())
        }
    }

    #[test]
    fn a_probe_cannot_start_a_helper_once_its_detection_has_returned() {
        let (go, go_receiver) = mpsc::channel();
        let (result_sender, result) = mpsc::channel();
        // No time at all: the detection returns at once and leaves the probe behind.
        let inventory = detect(
            vec![Box::new(Late {
                go: go_receiver,
                result: result_sender,
            })],
            &DetectOptions {
                probe_timeout: Duration::ZERO,
            },
        );
        assert!(matches!(
            inventory.probes[0].outcome,
            ProbeOutcome::TimedOut { .. }
        ));
        go.send(()).unwrap();
        let (entered, ran) = result.recv().unwrap();
        assert!(
            !entered,
            "a helper was entered after the detection returned"
        );
        assert_eq!(
            ran.unwrap_err().code(),
            "EL-DEVICES-108",
            "the program was started, or tried, after the detection returned"
        );
    }
}
