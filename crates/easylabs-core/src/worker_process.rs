//! The worker as a child process: started, capped, written to and read from without ever
//! waiting on it, and ended on every way out.
//!
//! Three threads per worker do the waiting: one writes the lines of the core to the
//! worker's input, one reads its output line by line, one keeps the end of its error
//! output. None of them is ever joined: a worker that neither reads nor writes blocks only
//! its own threads, and they end with its process. The thread that drives a job waits only
//! on its [`Inbox`], always with a deadline.
//!
//! The lines of a worker wait in a short queue: while it is full, the thread that reads the
//! worker waits, and so does the worker, so nothing a worker writes piles up in the memory
//! of the core. A request to cancel does not queue behind the lines: it is a flag beside
//! the queue that the thread of the job looks at before every line.
//!
//! A worker gets only the variables of the environment it needs and runs in the folder for
//! temporary files, so it learns neither the secrets nor the working folder of the program
//! that uses the core.

use crate::{
    CoreError, WorkerProgram,
    protocol::{LineRead, read_line_bounded},
    text::{SHORTENED, clean_text},
};
use easylabs_caps::{CapError, CapLimits, Caps, Ended, SpawnError};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    io::{BufReader, Read, Write},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

/// What reaches the thread that drives a job: lines of the worker, the end of its output,
/// and requests to cancel.
#[derive(Debug)]
pub(crate) enum Input {
    /// A complete line of the worker's output.
    Line(Vec<u8>),
    /// A line longer than a line of the protocol may be.
    TooLong,
    /// The worker's output ended; `partial` if it ended in the middle of a line.
    Closed {
        /// Whether bytes without a line break came last.
        partial: bool,
    },
    /// The worker's output could not be read.
    ReadFailed(String),
    /// Someone asked to cancel the job.
    Cancel,
}

/// How many lines of a worker wait at most for the thread that drives its job.
const INPUT_QUEUE: usize = 16;

/// What the thread that drives a job waits on: the queue of lines of its worker, and
/// beside it the request to cancel, which never waits behind the lines.
#[derive(Debug)]
pub(crate) struct Inbox {
    inputs: Receiver<Input>,
    /// The next input of the queue, once [`Inbox::line_waits`] has looked at it.
    looked_at: RefCell<Option<Input>>,
    cancel: Arc<AtomicBool>,
}

impl Inbox {
    /// Whether a request to cancel waits to be taken, without taking it.
    pub(crate) fn cancel_waiting(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Whether the next input is there already and is a line of the worker, without taking it.
    pub(crate) fn line_waits(&self) -> bool {
        let mut next = self.looked_at.borrow_mut();
        if next.is_none() {
            *next = self.inputs.try_recv().ok();
        }
        matches!(*next, Some(Input::Line(_)))
    }

    /// The next input, if it is there or comes within `time`.
    fn take_within(&self, time: Duration) -> Result<Input, mpsc::RecvTimeoutError> {
        match self.looked_at.take() {
            Some(input) => Ok(input),
            None => self.inputs.recv_timeout(time),
        }
    }

    /// The next input, if it is there.
    fn take_waiting(&self) -> Result<Input, mpsc::TryRecvError> {
        match self.looked_at.take() {
            Some(input) => Ok(input),
            None => self.inputs.try_recv(),
        }
    }

    /// The next input within `slice`, for a caller that looks at something else between two
    /// tries; none if nothing came in that time. A queue without senders counts as the end
    /// of the worker's output.
    pub(crate) fn receive_within(&self, slice: Duration) -> Option<Input> {
        match self.take_within(slice) {
            Ok(input) => Some(input),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => Some(Input::Closed { partial: false }),
        }
    }
}

/// The sending end of a request to cancel a job.
#[derive(Debug, Clone)]
pub(crate) struct CancelSwitch {
    flag: Arc<AtomicBool>,
    wake: SyncSender<Input>,
}

impl CancelSwitch {
    /// Asks the job to cancel; the thread of the job sees it before the next line of its
    /// worker. Returns at once.
    pub(crate) fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        // Wakes a job that waits on an empty queue; a full queue wakes it anyway.
        let _ = self.wake.try_send(Input::Cancel);
    }
}

/// A new inbox, the sending end for the thread that reads the worker, and the switch that
/// cancels the job.
pub(crate) fn inbox() -> (Inbox, SyncSender<Input>, CancelSwitch) {
    let (sender, inputs) = mpsc::sync_channel(INPUT_QUEUE);
    let flag = Arc::new(AtomicBool::new(false));
    let switch = CancelSwitch {
        flag: Arc::clone(&flag),
        wake: sender.clone(),
    };
    let inbox = Inbox {
        inputs,
        looked_at: RefCell::new(None),
        cancel: flag,
    };
    (inbox, sender, switch)
}

/// How long the loop that waits for a process to end sleeps between two looks.
const EXIT_POLL: Duration = Duration::from_millis(10);
/// How long a wait for the error output of a worker goes on before it looks again whether
/// its order was cancelled.
const LOOK_AGAIN: Duration = Duration::from_millis(50);
/// How long the core waits for a worker it ended to be gone. A process that the system
/// cannot end in that time (one stuck in a driver) is left behind rather than waited for.
const KILL_WAIT: Duration = Duration::from_secs(10);

/// The longest any wait for a worker lasts, whatever time the caller chose.
const LONGEST_WAIT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The moment `wait` from now; a wait longer than 30 days ends then. Every wait has an end,
/// and no duration, not even [`Duration::MAX`], makes the computation of the moment panic.
pub fn deadline_after(wait: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(wait.min(LONGEST_WAIT)).unwrap_or(now)
}

/// What is left from now on of a wait of `wait`, held to [`LONGEST_WAIT`] like every wait.
pub(crate) fn left_of(wait: Duration) -> Duration {
    deadline_after(wait).saturating_duration_since(Instant::now())
}

/// `wait` for a message: whole seconds as `3 s`, anything else with one decimal.
pub(crate) fn seconds(wait: Duration) -> String {
    if wait.subsec_nanos() == 0 {
        format!("{} s", wait.as_secs())
    } else {
        format!("{:.1} s", wait.as_secs_f64())
    }
}

/// A wait for a worker: until when, and what the worker failed to do if the time passes.
#[derive(Debug, Clone)]
pub(crate) struct Wait {
    /// The end of the wait.
    pub(crate) deadline: Instant,
    /// What the worker did not do, for [`CoreError::WorkerTimeout`].
    pub(crate) detail: String,
    /// Whether the one look into the queue after the deadline was taken.
    looked_late: Cell<bool>,
}

impl Wait {
    /// A wait of `wait` for something the worker has to do; `missed` says what it did not
    /// do, for example `did not greet`. The message names the wait as it lasts: at most
    /// [`LONGEST_WAIT`].
    pub(crate) fn within(wait: Duration, missed: &str) -> Self {
        Self {
            deadline: deadline_after(wait),
            detail: format!("{missed} within {}", seconds(wait.min(LONGEST_WAIT))),
            looked_late: Cell::new(false),
        }
    }

    /// The wait of a worker that trains for its next line.
    pub(crate) fn silence(wait: Duration) -> Self {
        Self::silence_while(wait, "trains")
    }

    /// The wait for the next line of a worker that reports as it goes; `work` says what it
    /// does meanwhile, for example `trains`.
    pub(crate) fn silence_while(wait: Duration, work: &str) -> Self {
        Self {
            deadline: deadline_after(wait),
            detail: format!(
                "reported nothing for {} while it {work}",
                seconds(wait.min(LONGEST_WAIT))
            ),
            looked_late: Cell::new(false),
        }
    }

    /// The next input from `inbox` before the deadline; none once it has passed. Once after
    /// the deadline it still takes an input that waits in the queue, so that even a wait of
    /// zero takes what the worker has already written, but a worker that keeps writing does
    /// not hold it open. A request to cancel comes before every line that waits. A queue
    /// without senders counts as the end of the worker's output.
    pub(crate) fn receive(&self, inbox: &Inbox) -> Option<Input> {
        if inbox.cancel.swap(false, Ordering::SeqCst) {
            return Some(Input::Cancel);
        }
        let closed = Input::Closed { partial: false };
        match self.deadline.checked_duration_since(Instant::now()) {
            Some(left) => match inbox.take_within(left) {
                Ok(input) => Some(input),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => Some(closed),
            },
            None if self.looked_late.replace(true) => None,
            None => match inbox.take_waiting() {
                Ok(input) => Some(input),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(closed),
            },
        }
    }

    /// The error for a worker that let this wait pass.
    pub(crate) fn timeout(&self) -> CoreError {
        CoreError::WorkerTimeout {
            detail: self.detail.clone(),
        }
    }
}

/// A running worker under its cap.
#[derive(Debug)]
pub(crate) struct WorkerProcess {
    child: Child,
    caps: Option<Caps>,
    writer: Option<Sender<String>>,
    stderr: Arc<Mutex<ErrorTail>>,
    /// Signals the end of the error output, once.
    stderr_done: Option<mpsc::Receiver<()>>,
    exit: Option<ExitStatus>,
}

impl WorkerProcess {
    /// Starts `program` under a cap with `limits`, which is in place before the first
    /// instruction of the worker, and starts the threads that write to it and read it.
    ///
    /// Every line of its output goes to `inputs`, each at most `max_line` bytes; of its
    /// error output the last `tail_bytes` bytes are kept.
    pub(crate) fn start(
        program: &WorkerProgram,
        limits: CapLimits,
        max_line: usize,
        tail_bytes: usize,
        inputs: SyncSender<Input>,
    ) -> Result<Self, CoreError> {
        let start_error = |detail: String| CoreError::WorkerStart {
            program: program.program.display().to_string(),
            detail,
        };
        // The worker runs in the folder for temporary files: a program path relative to the
        // folder of the core is made whole first.
        let path = if program.program.components().count() > 1 {
            std::path::absolute(&program.program).map_err(|error| start_error(error.to_string()))?
        } else {
            program.program.clone()
        };
        let mut command = Command::new(path);
        command
            .args(&program.arguments)
            .env_clear()
            .envs(std::env::vars_os().filter(|(name, _)| passed_on(name)))
            .current_dir(std::env::temp_dir());
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // The worker is held at its start until it is under its cap: it runs no instruction
        // outside of it, and nothing it starts escapes it. (On macOS the cap looks at it from its
        // first instruction on instead.)
        let (child, caps) = Caps::spawn(&mut command, limits).map_err(|error| match error {
            SpawnError::Start(error) => start_error(error.to_string()),
            SpawnError::Cap(source) => CoreError::Cap { source },
        })?;
        let mut worker = Self {
            caps: Some(caps),
            writer: None,
            stderr: Arc::new(Mutex::new(ErrorTail::default())),
            stderr_done: None,
            exit: None,
            child,
        };
        // Until every thread runs, a failure ends the worker (when `worker` is dropped).
        if let Some(stdin) = worker.child.stdin.take() {
            let (writer, lines) = mpsc::channel();
            spawn("worker-input", move || write_lines(stdin, &lines))?;
            worker.writer = Some(writer);
        }
        if let Some(stdout) = worker.child.stdout.take() {
            spawn("worker-output", move || {
                read_output(stdout, max_line, &inputs)
            })?;
        }
        if let Some(error_output) = worker.child.stderr.take() {
            let tail = Arc::clone(&worker.stderr);
            let (done, ended) = mpsc::channel();
            spawn("worker-errors", move || {
                read_tail(error_output, &tail, tail_bytes);
                let _ = done.send(());
            })?;
            worker.stderr_done = Some(ended);
        }
        Ok(worker)
    }

    /// Hands `line` (with its line break) to the thread that writes the worker's input; it
    /// never waits for the worker to read it.
    pub(crate) fn send(&mut self, line: &str) -> Result<(), CoreError> {
        let sent = self
            .writer
            .as_ref()
            .is_some_and(|writer| writer.send(line.to_owned()).is_ok());
        if sent {
            return Ok(());
        }
        Err(self
            .ended_by_cap()
            .unwrap_or_else(|| CoreError::WorkerProtocol {
                detail: "the worker does not read its input any more".to_owned(),
            }))
    }

    /// The error for a worker that its cap ended, if it did; to be asked before
    /// [`Self::kill`], which takes the cap away.
    pub(crate) fn ended_by_cap(&self) -> Option<CoreError> {
        Some(match self.caps.as_ref()?.ended()? {
            Ended::OverMemory {
                held_mib,
                allowed_mib,
            } => CoreError::WorkerOverMemory {
                held_mib,
                allowed_mib,
            },
            Ended::Unmeasured => CoreError::Cap {
                source: CapError::NotConfirmed {
                    what: "how much memory the worker holds",
                },
            },
        })
    }

    /// Closes the worker's input once the lines handed over before are written; a worker
    /// that trains takes that as a request to stop.
    pub(crate) fn close_input(&mut self) {
        self.writer = None;
    }

    /// The number the system gave the process of the worker.
    pub(crate) fn id(&self) -> u32 {
        self.child.id()
    }

    /// Waits up to `grace` for the worker to end by itself and returns how it ended.
    pub(crate) fn wait_for_exit(&mut self, grace: Duration) -> Option<ExitStatus> {
        self.wait_for_exit_unless(grace, &|| false)
    }

    /// The error for a worker whose output ended, `partial` if in the middle of a line: that its
    /// cap ended it, or how it exited and what it wrote last. It gets `grace` to end by itself.
    pub(crate) fn exited(&mut self, grace: Duration, partial: bool) -> CoreError {
        if let Some(ended) = self.ended_by_cap() {
            self.kill();
            return ended;
        }
        let status = self.wait_for_exit(grace).or_else(|| self.kill());
        let mut status = describe_exit(status);
        let tail = self.error_tail(grace);
        if partial {
            status.push_str(", in the middle of a line");
        }
        CoreError::WorkerExited {
            status,
            tail: if tail.is_empty() {
                String::new()
            } else {
                format!(": {tail}")
            },
        }
    }

    /// Waits up to `grace` for the worker to end by itself and returns how it ended; the
    /// wait ends without an answer as soon as `cancelled` says yes.
    pub(crate) fn wait_for_exit_unless(
        &mut self,
        grace: Duration,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<ExitStatus> {
        let deadline = deadline_after(grace);
        loop {
            if let Some(status) = self.exit {
                return Some(status);
            }
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    self.exit = Some(status);
                    return Some(status);
                }
                Ok(None) => {}
                // The state of the process cannot be asked: waiting longer tells nothing
                // more, as for `wait_gone`.
                Err(_) => return None,
            }
            if Instant::now() >= deadline || cancelled() {
                return None;
            }
            thread::sleep(EXIT_POLL);
        }
    }

    /// Ends the worker and everything it started, and returns how it ended, if that is
    /// known.
    pub(crate) fn kill(&mut self) -> Option<ExitStatus> {
        self.close_input();
        // Closing the cap ends every process under it at once: the worker and every
        // process it started. The wait for the worker afterwards has a limit all the same.
        self.caps = None;
        if self.exit.is_none() {
            self.exit = end_process(&mut self.child);
        }
        self.exit
    }

    /// The end of what the worker wrote to its error output, cleaned for a message. Waits
    /// up to `wait` for the error output to end, so that the last words of a worker that
    /// stopped are not missed.
    pub(crate) fn error_tail(&mut self, wait: Duration) -> String {
        self.error_tail_unless(wait, &|| false)
    }

    /// The end of what the worker wrote to its error output, as [`Self::error_tail`]; the
    /// wait for the error output to end stops as soon as `cancelled` says yes.
    pub(crate) fn error_tail_unless(
        &mut self,
        wait: Duration,
        cancelled: &dyn Fn() -> bool,
    ) -> String {
        if let Some(ended) = self.stderr_done.take() {
            let started = Instant::now();
            while !cancelled() {
                let left = left_of(wait.saturating_sub(started.elapsed()));
                if left.is_zero() {
                    break;
                }
                match ended.recv_timeout(left.min(LOOK_AGAIN)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        }
        let text = match self.stderr.lock() {
            Ok(tail) => tail.text(),
            Err(poisoned) => poisoned.into_inner().text(),
        };
        clean_text(&text, true, text.len())
    }
}

impl Drop for WorkerProcess {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Ends `child` and waits up to [`KILL_WAIT`] for it to be gone; returns how it ended, or
/// none if it is not gone by then.
fn end_process(child: &mut Child) -> Option<ExitStatus> {
    let _ = child.kill();
    let deadline = deadline_after(KILL_WAIT);
    wait_gone(child, || Instant::now() >= deadline)
}

/// Waits for `child` to be gone until `passed` says the time is over; returns how it ended,
/// or none if it is not gone by then. It never waits on the process itself, so a process
/// that does not end cannot hold it.
fn wait_gone(child: &mut Child, mut passed: impl FnMut() -> bool) -> Option<ExitStatus> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if !passed() => thread::sleep(EXIT_POLL),
            Ok(None) | Err(_) => return None,
        }
    }
}

/// The variables of the environment a worker gets: those the system, its libraries and the
/// drivers of a graphics card need, nothing that holds a secret or belongs to the program
/// that uses the core, and none that only names the account or its home folder
/// (`USERNAME`, `USERPROFILE`, `HOME`, `APPDATA`, ...).
///
/// Some that are needed hold a path that may name the account: the folders for temporary
/// files and for local program data (`TEMP`, `TMP`, `TMPDIR`, `LOCALAPPDATA`,
/// `XDG_RUNTIME_DIR`), where libraries and drivers keep their caches, and the search path
/// `PATH`. The worker runs as the same account and could learn its name from the system
/// anyway; what it says is untrusted and passed on only cleaned and shortened.
const PASSED_ON: &[&str] = &[
    // Windows
    "SYSTEMROOT",
    "WINDIR",
    "SYSTEMDRIVE",
    "TEMP",
    "TMP",
    "PATH",
    "PATHEXT",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "COMMONPROGRAMFILES",
    "COMMONPROGRAMFILES(X86)",
    "COMMONPROGRAMW6432",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
    // Unix
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "LD_LIBRARY_PATH",
    "XDG_RUNTIME_DIR",
    "XDG_DATA_DIRS",
    "XDG_CONFIG_DIRS",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    // Both
    "RUST_BACKTRACE",
    // The Vulkan loader: which driver files it loads, on a machine with several drivers
    // or a driver outside the usual places.
    "VK_DRIVER_FILES",
    "VK_ADD_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_LOADER_DRIVERS_SELECT",
    "VK_LOADER_DRIVERS_DISABLE",
    // wgpu: the interface and the graphics card it chooses.
    "WGPU_BACKEND",
    "WGPU_ADAPTER_NAME",
    "WGPU_POWER_PREF",
    "WGPU_DX12_COMPILER",
    // Mesa: the driver and the device it chooses.
    "MESA_LOADER_DRIVER_OVERRIDE",
    "MESA_VK_DEVICE_SELECT",
];

/// Whether the variable `name` is passed on to a worker: only names listed one by one in
/// [`PASSED_ON`], compared without regard to case, as Windows does. A name that merely
/// begins like one of them may hold anything, a secret too, and is not passed on.
fn passed_on(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    PASSED_ON.contains(&name.to_ascii_uppercase().as_str())
}

/// Starts `body` on a thread of its own that is never joined.
fn spawn(name: &str, body: impl FnOnce() + Send + 'static) -> Result<(), CoreError> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(body)
        .map(drop)
        .map_err(|error| CoreError::WorkerStart {
            program: name.to_owned(),
            detail: format!("a thread to talk to the worker could not be started: {error}"),
        })
}

/// Describes how a process ended, for a message.
pub(crate) fn describe_exit(status: Option<ExitStatus>) -> String {
    match status {
        Some(status) => match status.code() {
            Some(code) => format!("exit code {code}"),
            None => "ended by a signal".to_owned(),
        },
        None => "still running".to_owned(),
    }
}

/// Writes every line handed over to the worker's input, and closes the input when no more
/// lines can come or the worker no longer reads.
fn write_lines(mut stdin: ChildStdin, lines: &mpsc::Receiver<String>) {
    for line in lines {
        if stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .is_err()
        {
            return;
        }
    }
}

/// Reads the worker's output line by line into `inputs` until it ends or breaks the
/// protocol. While the queue is full it waits, and the worker waits for it.
fn read_output(stdout: impl Read, max_line: usize, inputs: &SyncSender<Input>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let input = match read_line_bounded(&mut reader, max_line) {
            Ok(LineRead::Line(line)) => Input::Line(line),
            Ok(LineRead::TooLong) => Input::TooLong,
            Ok(LineRead::End { partial }) => Input::Closed { partial },
            Err(error) => Input::ReadFailed(error.to_string()),
        };
        let last = !matches!(input, Input::Line(_));
        if inputs.send(input).is_err() || last {
            return;
        }
    }
}

/// The end of the error output of a worker: its last bytes, and whether bytes before them
/// were dropped.
#[derive(Debug, Default)]
struct ErrorTail {
    bytes: VecDeque<u8>,
    cut: bool,
}

impl ErrorTail {
    /// The kept bytes as text without the white space around it. A front that was cut off
    /// starts with the mark of a cut, so that the rest of a folder there is named all the
    /// same; a character the cut split is left out.
    fn text(&self) -> String {
        let bytes: Vec<u8> = self.bytes.iter().copied().collect();
        if !self.cut {
            return String::from_utf8_lossy(&bytes).trim().to_owned();
        }
        let split = bytes
            .iter()
            .take(3)
            .take_while(|byte| (0x80..0xc0).contains(*byte))
            .count();
        let text = String::from_utf8_lossy(&bytes[split..]);
        format!("{SHORTENED}{}", text.trim_end())
    }
}

/// Keeps the last `limit` bytes of `stream` in `tail` until the stream ends.
fn read_tail(mut stream: impl Read, tail: &Mutex<ErrorTail>, limit: usize) {
    let mut chunk = [0_u8; 4096];
    loop {
        let count = match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(count) => count,
        };
        let mut kept = match tail.lock() {
            Ok(kept) => kept,
            Err(poisoned) => poisoned.into_inner(),
        };
        kept.bytes.extend(chunk.iter().take(count));
        let excess = kept.bytes.len().saturating_sub(limit);
        if excess > 0 {
            kept.cut = true;
            kept.bytes.drain(..excess);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_too_long_for_the_clock_still_ends() {
        // The deadline of every wait is an instant, also for a time the clock cannot add.
        let longest = Duration::from_secs(366 * 24 * 60 * 60);
        for wait in [
            Duration::MAX,
            Duration::from_secs(u64::MAX / 2),
            longest * 2,
        ] {
            let end: Option<Instant> = deadline_after(wait).into();
            assert!(
                end.is_some_and(|end| end <= Instant::now() + longest),
                "{wait:?}"
            );
            let end: Option<Instant> = Wait::within(wait, "did not greet").deadline.into();
            assert!(end.is_some(), "{wait:?}");
        }
    }

    /// A message names the time a wait really lasted, not a longer one the caller chose.
    #[test]
    fn a_timeout_names_the_wait_that_was_held_to() {
        let longest = seconds(LONGEST_WAIT);
        for wait in [Duration::MAX, LONGEST_WAIT * 2, LONGEST_WAIT] {
            let within = Wait::within(wait, "did not greet").timeout().to_string();
            assert!(within.contains(&longest), "{wait:?}: {within}");
            let silence = Wait::silence(wait).timeout().to_string();
            assert!(silence.contains(&longest), "{wait:?}: {silence}");
        }
        let short = Wait::within(Duration::from_millis(1_500), "did not stop");
        assert!(short.timeout().to_string().contains("1.5 s"));
    }

    /// Set in the helper process of the test below.
    const IDLE_HELPER: &str = "EASYLABS_CORE_TEST_IDLE_HELPER";

    /// A process that does not end while its input is open: the test program, started a
    /// second time.
    #[test]
    fn idle_helper() {
        if std::env::var_os(IDLE_HELPER).is_none() {
            return;
        }
        let mut rest = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut rest);
        std::process::exit(0);
    }

    #[test]
    fn the_wait_for_a_process_that_does_not_end_ends_when_its_time_is_over() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "worker_process::tests::idle_helper",
                "--nocapture",
            ])
            .env(IDLE_HELPER, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // The test keeps the input of the helper: while it is open, the helper does not end,
        // as a process that the system cannot end. Closing it ends the helper.
        let input = child.stdin.take().unwrap();
        let (done, waited) = mpsc::channel();
        let waiter = thread::spawn(move || {
            // The time is over after the third look, whatever the clock says.
            let mut looks = 0;
            let gone = wait_gone(&mut child, || {
                looks += 1;
                looks > 3
            });
            let still_running = child.try_wait().unwrap().is_none();
            let _ = done.send((gone, looks, still_running));
            child
        });
        // Only a guard against a wait without end, which would hang the test for good.
        let result = waited.recv_timeout(Duration::from_secs(120));
        drop(input);
        let mut child = waiter.join().unwrap();
        let _ = child.kill();
        let _ = child.wait();
        let (gone, looks, still_running) =
            result.expect("the wait for a process that does not end did not end");
        assert_eq!(gone, None);
        assert_eq!(looks, 4);
        assert!(still_running, "the helper ended on its own");
    }

    #[test]
    fn a_worker_gets_only_variables_named_one_by_one() {
        use std::ffi::OsStr;
        // What a driver of a graphics card needs to be found and chosen passes.
        for name in [
            "VK_DRIVER_FILES",
            "vk_icd_filenames",
            "WGPU_BACKEND",
            "MESA_VK_DEVICE_SELECT",
        ] {
            assert!(passed_on(OsStr::new(name)), "{name}");
        }
        // A name that only begins like one of them may hold anything, a secret too.
        for name in [
            "VK_TOKEN",
            "WGPU_API_KEY",
            "MESA_PASSWORD",
            "VK_LAYER_PATH",
            "VK_INSTANCE_LAYERS",
            "PATHS",
            "USERNAME",
            "USER",
            "LOGNAME",
            "USERPROFILE",
            "USERDOMAIN",
            "HOME",
            "HOMEDRIVE",
            "HOMEPATH",
            "APPDATA",
        ] {
            assert!(!passed_on(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn a_wait_for_the_error_output_ends_within_the_longest_wait() {
        for wait in [
            Duration::MAX,
            Duration::from_secs(u64::MAX / 2),
            LONGEST_WAIT * 2,
        ] {
            assert!(left_of(wait) <= LONGEST_WAIT, "{wait:?}");
        }
        let short = left_of(Duration::from_secs(3));
        assert!(
            short <= Duration::from_secs(3) && short > Duration::from_secs(2),
            "{short:?}"
        );
    }

    #[test]
    fn a_wait_that_has_passed_still_takes_a_line_that_is_there() {
        let (inbox, sender, _switch) = inbox();
        sender.send(Input::Line(b"first".to_vec())).unwrap();
        sender.send(Input::Line(b"second".to_vec())).unwrap();
        let wait = Wait::within(Duration::ZERO, "did not greet");
        thread::sleep(Duration::from_millis(20));
        assert!(matches!(wait.receive(&inbox), Some(Input::Line(line)) if line == b"first"));
        // Only once: a worker that keeps writing does not hold a passed wait open.
        assert!(wait.receive(&inbox).is_none());
        // A request to cancel still comes through.
        let (inbox, _sender, switch) = super::inbox();
        switch.cancel();
        assert!(matches!(wait.receive(&inbox), Some(Input::Cancel)));
    }

    #[test]
    fn a_look_whether_a_line_waits_takes_nothing() {
        let (inbox, sender, switch) = inbox();
        assert!(!inbox.line_waits());
        sender.send(Input::Line(b"first".to_vec())).unwrap();
        sender.send(Input::Line(b"second".to_vec())).unwrap();
        assert!(inbox.line_waits());
        assert!(inbox.line_waits());
        // A request to cancel still comes before the line that was looked at.
        switch.cancel();
        let wait = Wait::within(Duration::from_secs(60), "did not greet");
        assert!(matches!(wait.receive(&inbox), Some(Input::Cancel)));
        assert!(matches!(wait.receive(&inbox), Some(Input::Line(line)) if line == b"first"));
        assert!(inbox.line_waits());
        let second = inbox.receive_within(Duration::from_secs(60));
        assert!(matches!(second, Some(Input::Line(line)) if line == b"second"));
        // The mark of that request, which woke the queue, is no line; it is taken as before.
        assert!(!inbox.line_waits());
        assert!(matches!(wait.receive(&inbox), Some(Input::Cancel)));
        // Nor is the end of the output, which a passed wait takes too.
        sender.send(Input::Closed { partial: true }).unwrap();
        assert!(!inbox.line_waits());
        let passed = Wait::within(Duration::ZERO, "did not greet");
        thread::sleep(Duration::from_millis(20));
        let end = passed.receive(&inbox);
        assert!(matches!(end, Some(Input::Closed { partial: true })));
        assert!(!inbox.line_waits());
    }

    /// The end of a long error output starts with the mark of a cut, so that the rest of a
    /// folder there is named; a character the cut split is left out.
    #[test]
    fn the_cut_front_of_the_error_output_is_marked() {
        let rest = r"meone\lab\x failed";
        let output = format!("{}{}", r"panicked at C:\Users\so".repeat(300), rest);
        let tail = Mutex::new(ErrorTail::default());
        read_tail(output.as_bytes(), &tail, rest.len());
        let text = tail.lock().unwrap().text();
        assert_eq!(text, format!("...{rest}"));
        let known =
            crate::KnownFolders::default().with(std::path::Path::new(r"C:\Users\someone"), "~");
        assert_eq!(known.name(&text), r"...~\lab\x failed");

        let tail = Mutex::new(ErrorTail::default());
        read_tail("üabc".as_bytes(), &tail, 4);
        assert_eq!(tail.lock().unwrap().text(), "...abc");

        let tail = Mutex::new(ErrorTail::default());
        read_tail(" whole \n".as_bytes(), &tail, 64);
        assert_eq!(tail.lock().unwrap().text(), "whole");
    }
}
