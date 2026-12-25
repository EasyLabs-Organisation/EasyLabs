//! The `ssh` child process: started with a prepared argument list, read live from two
//! threads, watched for cancel and silence, killed when it is no longer wanted.

use super::{
    client_log::{ClientLog, whole_lines},
    diagnose::SSH_FAILURE,
};
use crate::{Cancel, Clock, Flow, RemoteError, limits::Budget};
use std::{
    ffi::OsString,
    io::Read,
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// The reader threads that still run, in the whole program.
static READERS: AtomicUsize = AtomicUsize::new(0);

/// How long a stopped process may take to let go of its pipes before its reader threads
/// are left to end by themselves: they end when the pipe closes.
const READER_GRACE: Duration = Duration::from_secs(2);

/// How long a killed process may take to be gone.
const KILL_GRACE: Duration = Duration::from_secs(10);

/// The longest pause between two looks at whether a stopped process or its reader threads
/// are gone.
const LONGEST_PAUSE: Duration = Duration::from_millis(5);

/// The pauses of a wait for an end that is usually there at once, such as that of a program
/// whose pipes are closed: a millisecond first, then each twice as long as the one before, up
/// to `longest`. Every call of the client ends with such waits, so a long first pause would be
/// added to each of them.
struct Pauses {
    next: Duration,
    longest: Duration,
}

impl Pauses {
    fn up_to(longest: Duration) -> Self {
        Self {
            next: Duration::from_millis(1).min(longest),
            longest,
        }
    }

    /// Sleeps for the next pause and returns how long it is.
    fn rest(&mut self) -> Duration {
        let pause = self.next;
        thread::sleep(pause);
        self.next = pause.saturating_mul(2).min(self.longest);
        pause
    }
}

/// The result of `thread` if it ends within [`READER_GRACE`]. A thread that still waits on
/// a pipe after that is left to end by itself.
pub(crate) fn join_soon<T>(thread: JoinHandle<T>) -> Option<T> {
    let mut pauses = Pauses::up_to(LONGEST_PAUSE);
    let mut waited = Duration::ZERO;
    while !thread.is_finished() {
        if waited >= READER_GRACE {
            return None;
        }
        waited += pauses.rest();
    }
    thread.join().ok()
}

/// For the tests of this crate: how many reader threads of `ssh` processes still run.
#[cfg(feature = "fake-ssh-for-tests")]
pub fn ssh_reader_threads() -> usize {
    READERS.load(Ordering::SeqCst)
}

/// Counts a reader thread while it lives, also if it panics.
struct Counted;

impl Counted {
    fn new() -> Self {
        READERS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        READERS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Pieces waiting between the reader threads and the watcher; a full queue makes the
/// reader wait, which stops the pipe from being emptied, which slows the remote side.
const QUEUE_PIECES: usize = 64;

/// What `ssh` wrote, in the order it arrived.
#[derive(Debug)]
pub(crate) enum Piece {
    /// Standard output of the remote command.
    Out(Vec<u8>),
    /// Standard error: the remote command's and the greeting of the server. The messages of
    /// `ssh` itself go to a file of their own (see `client_log.rs`).
    Err(Vec<u8>),
}

/// What the watcher does when nothing happens for the idle time.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Idle {
    /// The connection counts as broken ([`RemoteError::Disconnected`]).
    Broken,
    /// A time limit was reached ([`RemoteError::TimedOut`]), for this operation.
    TimedOut(&'static str),
}

/// What counts as something happening, after which the time limit starts again. A machine
/// that sends a byte now and then must not be able to hold a call for ever, so only what
/// moves the operation on counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moves {
    /// Nothing: the limit is the whole time of a short command.
    Nothing,
    /// Standard output: the bytes of a file that is fetched.
    Output,
    /// Only what `tick` reports: bytes of a file that is sent, whole lines of a command.
    Ticks,
}

/// What the watcher needs.
pub(crate) struct Watch<'a> {
    /// The signal to stop.
    pub(crate) cancel: &'a Cancel,
    /// The clock silence is measured on.
    pub(crate) clock: &'a dyn Clock,
    /// How often cancel and silence are looked at.
    pub(crate) poll: Duration,
    /// The longest time without anything of `moves`.
    pub(crate) idle: Duration,
    /// What starts that time again.
    pub(crate) moves: Moves,
    /// What silence means.
    pub(crate) on_idle: Idle,
}

/// What was said during a session, each voice for itself.
#[derive(Debug, Default)]
pub(crate) struct Said {
    /// The last lines the client itself wrote.
    pub(crate) client: String,
    /// The last lines of standard error: programs of the machine and the greeting of the
    /// server. Never read for the reason of a failure.
    pub(crate) machine: String,
    /// Whether anything came on standard output. Only the remote command writes there, so
    /// the machine key was checked and the login accepted.
    pub(crate) answered: bool,
}

/// How a process ended.
#[derive(Debug)]
pub(crate) enum Ended {
    /// It ended. If it was ended from outside, `code` is [`SSH_FAILURE`].
    Exited {
        /// The exit code.
        code: i32,
        /// What was said.
        said: Said,
    },
    /// The reader asked to stop; the process was killed.
    Stopped,
}

/// What a short command printed.
#[derive(Debug)]
pub(crate) struct Captured {
    pub(crate) code: i32,
    pub(crate) stdout: String,
    pub(crate) said: Said,
}

/// A started `ssh`. Dropping it kills the process if it still runs.
pub(crate) struct Running {
    child: Child,
    queue: Receiver<Piece>,
    /// The standard input of the remote command, for a program started with
    /// [`Input::Pipe`]. Take it to hand it to a writer; closing it ends the input.
    pub(crate) stdin: Option<ChildStdin>,
    stderr_tail: Vec<u8>,
    tail_limit: usize,
    /// Whether the start of standard error was cut off to keep the tail short.
    tail_cut: bool,
    /// Where the client writes its own messages; none for a question about itself.
    log: Option<ClientLog>,
    answered: bool,
    readers: Vec<JoinHandle<()>>,
}

/// Where the remote command reads its input from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    /// Nothing (end of input at once).
    Nothing,
    /// A pipe the caller writes to.
    Pipe,
}

fn read_pipe(
    mut pipe: impl Read,
    step: usize,
    queue: &SyncSender<Piece>,
    wrap: fn(Vec<u8>) -> Piece,
) {
    let mut buffer = vec![0u8; step.max(1)];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(count) => {
                if queue.send(wrap(buffer[..count].to_vec())).is_err() {
                    return;
                }
            }
        }
    }
}

/// Starts `client` with `args`, in `folder`, with only the variables of the environment
/// that `config.rs` lets through (see there). For a session `log` is the file its own messages
/// go to: the arguments for it are put in front.
pub(crate) fn spawn(
    client: &Path,
    args: &[OsString],
    folder: &Path,
    input: Input,
    step: usize,
    tail_limit: usize,
    log: Option<ClientLog>,
) -> Result<Running, RemoteError> {
    let mut process = Command::new(client);
    if let Some(log) = &log {
        process.args(log.args());
    }
    process
        .args(args)
        .env_clear()
        .envs(super::config::client_environment(std::env::vars_os()))
        .current_dir(folder)
        .stdin(match input {
            Input::Nothing => Stdio::null(),
            Input::Pipe => Stdio::piped(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console window flashes up next to a program with a window.
        process.creation_flags(0x0800_0000);
    }
    let mut child = process
        .spawn()
        .map_err(|error| RemoteError::SshClientUnavailable {
            kind: Some(error.kind()),
        })?;
    let (sender, queue) = sync_channel(QUEUE_PIECES);
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let sender = sender.clone();
        let counted = Counted::new();
        readers.push(thread::spawn(move || {
            let _counted = counted;
            read_pipe(stdout, step, &sender, Piece::Out);
        }));
    }
    if let Some(stderr) = child.stderr.take() {
        let sender = sender.clone();
        let counted = Counted::new();
        readers.push(thread::spawn(move || {
            let _counted = counted;
            read_pipe(stderr, step, &sender, Piece::Err);
        }));
    }
    let stdin = child.stdin.take();
    Ok(Running {
        child,
        queue,
        stdin,
        stderr_tail: Vec::new(),
        tail_limit,
        tail_cut: false,
        log,
        answered: false,
        readers,
    })
}

impl Running {
    /// Kills the process and waits for it and for its reader threads, neither without a
    /// limit: a process the system does not get rid of is left to the system.
    pub(crate) fn kill(&mut self) {
        let _ = self.child.kill();
        let mut pauses = Pauses::up_to(LONGEST_PAUSE);
        let mut waited = Duration::ZERO;
        while matches!(self.child.try_wait(), Ok(None)) && waited < KILL_GRACE {
            waited += pauses.rest();
        }
        self.join_readers();
    }

    /// Waits up to [`READER_GRACE`] for the reader threads to end (they end when the
    /// pipes close) and joins them. A thread that still waits on a pipe after that (a
    /// program the client started holds it open) is left to end by itself.
    fn join_readers(&mut self) {
        let mut waited = Duration::ZERO;
        let mut pauses = Pauses::up_to(LONGEST_PAUSE);
        while self.readers.iter().any(|reader| !reader.is_finished()) && waited < READER_GRACE {
            // The queue may be full: emptying it lets a waiting reader see the end.
            while self.queue.try_recv().is_ok() {}
            waited += pauses.rest();
        }
        for reader in std::mem::take(&mut self.readers) {
            if reader.is_finished() {
                let _ = reader.join();
            }
        }
    }

    fn remember(&mut self, bytes: &[u8]) {
        self.stderr_tail.extend_from_slice(bytes);
        let excess = self.stderr_tail.len().saturating_sub(self.tail_limit);
        if excess > 0 {
            self.stderr_tail.drain(..excess);
            self.tail_cut = true;
        }
    }

    /// What was said until now.
    fn said(&self) -> Said {
        Said {
            client: self
                .log
                .as_ref()
                .map(|log| log.tail(self.tail_limit))
                .unwrap_or_default(),
            machine: whole_lines(&self.stderr_tail, self.tail_cut),
            answered: self.answered,
        }
    }

    fn silence(watch: &Watch<'_>) -> RemoteError {
        match watch.on_idle {
            Idle::Broken => RemoteError::Disconnected {
                reason: "nothing arrived for longer than the limit output_idle_timeout",
            },
            Idle::TimedOut(what) => RemoteError::TimedOut { what },
        }
    }

    /// The exit code of the client, from 0 to 255. The system can end the client from outside: by
    /// a signal, or on Windows with a code of its own when somebody signs out. That is no answer
    /// of the machine, so it counts as a failure of the client, like a connection that broke.
    fn exit_code(status: std::process::ExitStatus) -> i32 {
        status
            .code()
            .filter(|code| (0..=SSH_FAILURE).contains(code))
            .unwrap_or(SSH_FAILURE)
    }

    /// Hands every piece to `sink` as it arrives until the process ends. `tick` is asked
    /// after every piece and once per poll interval, and says whether the operation moved
    /// on in a way the pieces do not show (bytes sent, a whole line); [`Moves`] says what
    /// else counts.
    pub(crate) fn pump(
        &mut self,
        watch: &Watch<'_>,
        sink: &mut dyn FnMut(Piece) -> Flow,
        tick: &mut dyn FnMut() -> bool,
    ) -> Result<Ended, RemoteError> {
        let mut last = watch.clock.now();
        loop {
            if watch.cancel.is_cancelled() {
                self.kill();
                return Err(RemoteError::Cancelled);
            }
            match self.queue.recv_timeout(watch.poll) {
                Ok(piece) => {
                    match &piece {
                        Piece::Out(_) => {
                            self.answered = true;
                            if watch.moves == Moves::Output {
                                last = watch.clock.now();
                            }
                        }
                        Piece::Err(bytes) => self.remember(bytes),
                    }
                    if sink(piece) == Flow::Stop {
                        self.kill();
                        return Ok(Ended::Stopped);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    // The time of a short command goes on until the program has ended.
                    let since = match watch.moves {
                        Moves::Nothing => last,
                        Moves::Output | Moves::Ticks => watch.clock.now(),
                    };
                    return self.finish(watch, since);
                }
            }
            if tick() {
                last = watch.clock.now();
            }
            if watch.clock.now().saturating_duration_since(last) >= watch.idle {
                self.kill();
                return Err(Self::silence(watch));
            }
        }
    }

    /// Both pipes are closed: waits for the exit, up to the limit counted from `since`.
    fn finish(&mut self, watch: &Watch<'_>, since: Instant) -> Result<Ended, RemoteError> {
        let mut pauses = Pauses::up_to(watch.poll);
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    self.join_readers();
                    return Ok(Ended::Exited {
                        code: Self::exit_code(status),
                        said: self.said(),
                    });
                }
                Ok(None) => {}
                Err(_) => {
                    self.kill();
                    return Err(RemoteError::Disconnected {
                        reason: "the state of the SSH client could not be read",
                    });
                }
            }
            if watch.cancel.is_cancelled() {
                self.kill();
                return Err(RemoteError::Cancelled);
            }
            if watch.clock.now().saturating_duration_since(since) >= watch.idle {
                self.kill();
                return Err(Self::silence(watch));
            }
            pauses.rest();
        }
    }

    /// Runs a short command to its end and returns what it printed. More than
    /// `max_bytes` of output, standard output and standard error together, is a protocol
    /// error: a machine that prints without end is cut off.
    pub(crate) fn capture(
        &mut self,
        watch: &Watch<'_>,
        max_bytes: u64,
    ) -> Result<Captured, RemoteError> {
        let mut stdout: Vec<u8> = Vec::new();
        let mut budget = Budget::with_max(max_bytes);
        let mut failure = None;
        let ended = self.pump(
            watch,
            &mut |piece| {
                let bytes = match &piece {
                    Piece::Out(bytes) | Piece::Err(bytes) => bytes.len(),
                };
                if let Err(error) = budget.take_bytes(bytes) {
                    failure = Some(error);
                    return Flow::Stop;
                }
                if let Piece::Out(bytes) = piece {
                    stdout.extend_from_slice(&bytes);
                }
                Flow::Continue
            },
            &mut || false,
        )?;
        if let Some(error) = failure {
            return Err(error);
        }
        match ended {
            Ended::Exited { code, said } => Ok(Captured {
                code,
                stdout: String::from_utf8_lossy(&stdout).into_owned(),
                said,
            }),
            Ended::Stopped => Err(RemoteError::protocol("the command was stopped")),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.kill();
        } else {
            self.join_readers();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Pauses;
    use std::time::Duration;

    #[test]
    fn a_wait_looks_again_soon_and_then_no_more_often_than_it_should() {
        let mut pauses = Pauses::up_to(Duration::from_millis(5));
        let taken: Vec<Duration> = (0..5).map(|_| pauses.rest()).collect();
        assert_eq!(taken, [1, 2, 4, 5, 5].map(Duration::from_millis));
        // The longest pause holds from the first one on.
        let short = Duration::from_micros(300);
        let mut pauses = Pauses::up_to(short);
        assert_eq!([pauses.rest(), pauses.rest()], [short; 2]);
    }
}
