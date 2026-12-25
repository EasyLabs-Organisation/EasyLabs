//! A machine reached over SSH, as a [`RemoteRuntime`].
//!
//! The runtime runs the `ssh` client of the system as a child process: one process per
//! command and one per transfer, every argument handed over as an argument of its own,
//! everything that reaches the shell of the machine quoted (see `quote.rs`). The client
//! runs in batch mode with strict checking of the machine key: it never asks a question,
//! so a password can neither be typed nor stored nor passed; a machine that needs one, a
//! machine key that is unknown or has changed, and a refused key each have an error of
//! their own that tells what to do. The client reads no configuration file, so nothing
//! but the values given to EasyLabs decides which machine is reached, how its key is
//! checked and whether the client starts a program; this is decided in one place,
//! `config.rs`.
//!
//! What the client says when it fails never becomes part of an error; its last lines are
//! kept apart as untrusted text ([`SshRuntime::last_client_message`]). It writes them to a
//! file of its own, so that nothing the server or a program of the machine prints is read as
//! a message of the client (`client_log.rs`).
//!
//! There is no account at a provider and nothing to start or stop: the machine is the
//! [`SshTarget`]. [`RemoteRuntime::release`] therefore does nothing, and
//! [`SshRuntime::cleanup_run_dir`] removes what a run left behind.
//!
//! Runs survive a broken connection the way they do on Colab: the worker on the machine
//! runs in a process group of its own (`remote start`), and [`follow_run`](crate::follow_run)
//! connects again with `remote follow --from <byte>`, continuing at the byte after the last
//! complete line of the local event file.

mod byte_lines;
mod client_log;
mod config;
mod debug;
mod diagnose;
mod download;
mod exec;
mod files;
mod machine;
mod probe;
mod process;
mod quote;
mod target;

pub use machine::ConnectionReport;
#[cfg(feature = "fake-ssh-for-tests")]
pub use process::ssh_reader_threads;
pub use target::{SshSettings, SshTarget, system_ssh_client};

use crate::{
    Accelerator, AccountStatus, Cancel, Clock, CommandEnd, Flow, Machine, MachineId, MachineOffer,
    MachineRequest, MachineStatus, OutputLine, PlainCode, ProviderInfo, RemoteCommand, RemoteError,
    RemoteLimits, RemotePath, RemoteRuntime, RemoteText, Shape, SignInStep, SignInUi, SystemClock,
    Transfer,
};
use client_log::ClientLog;
use diagnose::{SSH_FAILURE, diagnose, summary};
use process::{Captured, Idle, Input, Moves, Running, Said, Watch};
use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

/// A machine reached over SSH.
pub struct SshRuntime {
    target: SshTarget,
    settings: SshSettings,
    limits: RemoteLimits,
    id: MachineId,
    base: Vec<OsString>,
    created: Instant,
    clock: Arc<dyn Clock>,
    /// The login shell of the account was found to be a POSIX shell.
    posix: Cell<bool>,
    /// What that shell prints before the answer to every command, as a line of greeting in the
    /// files it reads at each login; usually nothing.
    greeting: RefCell<String>,
    /// The client showed that it is an OpenSSH client that reads no file for `-F none`.
    client_proven: Cell<bool>,
    /// The last lines the client said when it last failed.
    last_message: RefCell<Option<RemoteText>>,
    /// The largest file that is fetched now ([`RemoteRuntime::limit_downloads`]).
    largest_download: u64,
}

impl SshRuntime {
    /// A runtime for `target`. Nothing is run and no connection is made yet. The key file,
    /// if one is named, has to exist. A configuration file of the person is refused
    /// without being opened (see [`SshSettings::user_config`]).
    pub fn new(
        target: SshTarget,
        settings: SshSettings,
        limits: RemoteLimits,
    ) -> Result<Self, RemoteError> {
        limits.check()?;
        settings.check()?;
        target.check()?;
        target.check_key_file()?;
        Ok(Self {
            id: target.machine_id(),
            base: target::base_args(&target, &settings, &limits),
            target,
            settings,
            limits,
            created: Instant::now(),
            clock: Arc::new(SystemClock),
            posix: Cell::new(false),
            greeting: RefCell::new(String::new()),
            client_proven: Cell::new(false),
            last_message: RefCell::new(None),
            largest_download: u64::MAX,
        })
    }

    /// The same runtime, measuring its time limits on `clock` instead of the clock of the
    /// system.
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// The target.
    pub fn target(&self) -> &SshTarget {
        &self.target
    }

    /// The name of the one machine of this runtime.
    pub fn machine_id(&self) -> &MachineId {
        &self.id
    }

    /// The last lines the SSH client (or a command of this crate on the machine) wrote on
    /// standard error when it last failed, for a person who wants the detail behind an
    /// error. It is untrusted text: it can name the machine, the account, the key file and
    /// folders of this computer, and it is never part of an error, a record or a log line.
    /// Show it only through [`RemoteText::shown`].
    pub fn last_client_message(&self) -> Option<RemoteText> {
        self.last_message.borrow().clone()
    }

    /// Keeps the last lines of `text` as [`SshRuntime::last_client_message`].
    pub(super) fn remember_client(&self, text: &str) {
        if let Some(text) = summary(text) {
            *self.last_message.borrow_mut() = Some(text);
        }
    }

    /// The error a failure of the client (exit code 255) means, or `otherwise` if its
    /// message is not one this crate knows. Only what the client itself wrote is read for it:
    /// the greeting of the server and the programs of the machine may say "permission denied"
    /// or "offending" about anything. And a session in which the machine answered had its
    /// machine key checked and its login accepted: it can only have broken. The words are
    /// kept apart (see [`SshRuntime::last_client_message`]).
    pub(super) fn client_failure(&self, said: &Said, otherwise: RemoteError) -> RemoteError {
        self.remember_client(if said.client.trim().is_empty() {
            &said.machine
        } else {
            &said.client
        });
        match diagnose(&said.client) {
            Some(error) if !said.answered || error.is_connection_problem() => error,
            _ => otherwise,
        }
    }

    /// The largest file sent or fetched: the smaller of
    /// [`RemoteLimits::max_transfer_bytes`], the limit of every runtime, and
    /// [`SshSettings::max_transfer_bytes`], which can only lower it.
    fn transfer_limit(&self) -> u64 {
        self.limits
            .max_transfer_bytes
            .min(self.settings.max_transfer_bytes)
    }

    fn check_machine(&self, machine: &MachineId) -> Result<(), RemoteError> {
        if machine == &self.id {
            Ok(())
        } else {
            Err(RemoteError::MachineGone)
        }
    }

    /// Starts the client with the arguments made once in [`SshRuntime::new`] and `line`
    /// as the command, in its own folder; it reads no configuration file (see
    /// `config.rs`). Before the first session the client has to show what it is
    /// ([`SshRuntime::ensure_client`]).
    ///
    /// The key file is looked for before every session: when it is gone (a stick pulled out,
    /// a file renamed), the client would only warn and offer the default keys of the account
    /// instead, so the person would log in as somebody else than chosen.
    fn start(&self, line: &str, input: Input, cancel: &Cancel) -> Result<Running, RemoteError> {
        self.target.check_key_file()?;
        self.ensure_client(cancel)?;
        let log = ClientLog::new()?;
        let mut args = self.base.clone();
        args.push(OsString::from(line));
        process::spawn(
            &self.settings.client,
            &args,
            config::client_folder(&self.settings.client),
            input,
            self.settings.io_step_bytes,
            self.settings.diagnostic_bytes,
            Some(log),
        )
    }

    /// Asks the client once, without a connection, what it is: `-V` has to name an
    /// OpenSSH client, and `-G -F none`, run in a folder of its own that holds a file
    /// named `none`, has to show that the client read no file (see `config.rs`). Anything
    /// else is [`RemoteError::SshClientUnproven`]; what the client printed stays out of
    /// the error.
    fn ensure_client(&self, cancel: &Cancel) -> Result<(), RemoteError> {
        if self.client_proven.get() {
            return Ok(());
        }
        let unproven = |reason| RemoteError::SshClientUnproven { reason };
        let version = self.ask_client(
            &[OsString::from("-V")],
            config::client_folder(&self.settings.client),
            cancel,
        )?;
        if !config::is_openssh(&format!("{}\n{}", version.said.machine, version.stdout)) {
            return Err(unproven(
                "the program does not answer to -V as an OpenSSH client",
            ));
        }
        let mut folder = probe::Folder::new()
            .map_err(|_| unproven("the folder for the check of the client could not be made"))?;
        folder
            .plant(config::probe_trap_file().as_bytes())
            .map_err(|_| unproven("the folder for the check of the client could not be made"))?;
        let args: Vec<OsString> = config::PROBE_ARGS.iter().map(OsString::from).collect();
        let printed = self.ask_client(&args, folder.path(), cancel)?;
        drop(folder);
        if !config::reads_no_file(printed.code, &printed.stdout) {
            return Err(unproven(
                "the client did not show that it reads no file for -F none (it read the file named none, does not know -G, or failed)",
            ));
        }
        self.client_proven.set(true);
        Ok(())
    }

    /// Runs the client with `args` in `folder` to its end, for a short answer about itself.
    fn ask_client(
        &self,
        args: &[OsString],
        folder: &Path,
        cancel: &Cancel,
    ) -> Result<Captured, RemoteError> {
        cancel.check()?;
        let mut running = process::spawn(
            &self.settings.client,
            args,
            folder,
            Input::Nothing,
            self.settings.io_step_bytes,
            self.settings.diagnostic_bytes,
            None,
        )?;
        let watch = Watch {
            cancel,
            clock: &*self.clock,
            poll: self.limits.poll_interval,
            idle: self.limits.request_timeout,
            moves: Moves::Nothing,
            on_idle: Idle::TimedOut("asking the SSH client what it is"),
        };
        running.capture(&watch, self.limits.max_response_bytes)
    }

    /// Runs a short command to its end, after the shell of the account was found to be a
    /// POSIX shell. `limit` is its whole time, whatever it prints meanwhile. An `ssh`
    /// failure (exit code 255) becomes the error it means.
    fn short(
        &self,
        line: &str,
        limit: Duration,
        what: &'static str,
        cancel: &Cancel,
    ) -> Result<Captured, RemoteError> {
        self.ensure_posix(cancel)?;
        self.short_raw(line, limit, what, cancel)
    }

    /// The system and the processor of the machine (`uname -sm`), which proves that the
    /// login shell of the account reads the lines of this crate as a POSIX shell does:
    /// `cmd.exe` finds no program `'uname'` and PowerShell refuses two strings in a row.
    /// The answer is the last line of the output (a greeting of the shell may come
    /// before it, and is kept: it also comes before the bytes of every file that is
    /// fetched); the system has to be `Linux` or `Darwin` (macOS): a POSIX shell on Windows
    /// (`MINGW64_NT-...`, `CYGWIN_NT-...`) is neither. Anything else is
    /// [`RemoteError::UnsupportedSystem`]. The worker runs on Linux only; the check of a machine
    /// refuses a Mac by the name it gave here.
    pub(super) fn posix_system(
        &self,
        cancel: &Cancel,
    ) -> Result<(PlainCode, PlainCode), RemoteError> {
        const SYSTEMS: [&str; 2] = ["Linux", "Darwin"];
        let line = quote::command("uname", &["-sm".to_owned()])?;
        let answer = self.short_raw(
            &line,
            self.limits.request_timeout,
            "asking the machine for its system",
            cancel,
        )?;
        let last = last_line(&answer.stdout);
        let mut words = last.split_whitespace();
        if let (0, Some(system), Some(architecture), None) =
            (answer.code, words.next(), words.next(), words.next())
            && SYSTEMS.contains(&system)
            && let (Some(system), Some(architecture)) =
                (PlainCode::new(system), PlainCode::new(architecture))
        {
            self.posix.set(true);
            let before = answer.stdout.rfind(last).unwrap_or(0);
            *self.greeting.borrow_mut() = answer.stdout[..before].to_owned();
            return Ok((system, architecture));
        }
        let system = if answer.code == 0 {
            self.remember_client(last);
            "a system other than Linux"
        } else {
            self.remember_client(&answer.said.machine);
            "a login shell that is not a POSIX shell (for example cmd.exe or PowerShell)"
        };
        Err(RemoteError::UnsupportedSystem { system })
    }

    /// Checks the shell of the account once, before the first command that is not the
    /// check itself.
    pub(super) fn ensure_posix(&self, cancel: &Cancel) -> Result<(), RemoteError> {
        if self.posix.get() {
            return Ok(());
        }
        self.posix_system(cancel).map(|_| ())
    }

    fn short_raw(
        &self,
        line: &str,
        limit: Duration,
        what: &'static str,
        cancel: &Cancel,
    ) -> Result<Captured, RemoteError> {
        cancel.check()?;
        let mut running = self.start(line, Input::Nothing, cancel)?;
        let watch = Watch {
            cancel,
            clock: &*self.clock,
            poll: self.limits.poll_interval,
            idle: limit,
            moves: Moves::Nothing,
            on_idle: Idle::TimedOut(what),
        };
        let answer = running.capture(&watch, self.limits.max_response_bytes)?;
        if answer.code == SSH_FAILURE {
            return Err(self.client_failure(
                &answer.said,
                RemoteError::Network {
                    reason: "the SSH client failed with a message this crate does not know",
                    kind: None,
                },
            ));
        }
        Ok(answer)
    }

    /// Runs a program of the machine that has to end with exit code 0.
    fn run_ok(
        &self,
        program: &str,
        args: &[&str],
        failed: &'static str,
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
        let words: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let line = quote::command(program, &words)?;
        let answer = self.short(&line, self.limits.request_timeout, "a command", cancel)?;
        if answer.code == 0 {
            Ok(())
        } else {
            self.remember_client(&answer.said.machine);
            Err(RemoteError::CommandFailed {
                reason: failed,
                exit_code: Some(answer.code),
            })
        }
    }

    fn machine(&self, report: &ConnectionReport) -> Machine {
        let accelerator = match report.gpus.first() {
            Some(gpu) => Accelerator::Gpu(card(&gpu.name)),
            None => Accelerator::Cpu,
        };
        Machine {
            id: self.id.clone(),
            accelerator,
            shape: Shape::Standard,
            image_version: None,
            created_by_easylabs: false,
        }
    }

    fn list_offers(&mut self, cancel: &Cancel) -> Result<Vec<MachineOffer>, RemoteError> {
        let report = self.connection_report(cancel)?;
        let mut offers = vec![MachineOffer {
            accelerator: Accelerator::Cpu,
            shape: Shape::Standard,
            eligible: true,
        }];
        if let Some(gpu) = report.gpus.first() {
            offers.push(MachineOffer {
                accelerator: Accelerator::Gpu(card(&gpu.name)),
                shape: Shape::Standard,
                eligible: true,
            });
        }
        Ok(offers)
    }

    fn matching_machine(
        &mut self,
        request: &MachineRequest,
        cancel: &Cancel,
    ) -> Result<Machine, RemoteError> {
        let report = self.connection_report(cancel)?;
        let fits = match &request.accelerator {
            Accelerator::Cpu => true,
            Accelerator::Gpu(name) => report.gpus.iter().any(|gpu| {
                card(&gpu.name)
                    .to_lowercase()
                    .contains(&name.to_lowercase())
            }),
            Accelerator::Tpu(_) => false,
        };
        if !fits {
            return Err(RemoteError::NotEligible);
        }
        Ok(self.machine(&report))
    }

    fn machine_status(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
    ) -> Result<MachineStatus, RemoteError> {
        self.check_machine(machine)?;
        let report = self.connection_report(cancel)?;
        Ok(MachineStatus::Running(self.machine(&report)))
    }

    fn remote_checksum(
        &mut self,
        machine: &MachineId,
        path: &RemotePath,
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        self.check_machine(machine)?;
        match self.remote_size(path, cancel)? {
            None => Err(RemoteError::RemoteFileMissing),
            Some(_) => self.remote_hash(path, cancel),
        }
    }
}

/// The last line of `output` that says something, where the answer to a short command is: a
/// greeting of the shell may come before it.
fn last_line(output: &str) -> &str {
    let mut lines = output.lines().rev();
    lines.find(|line| !line.trim().is_empty()).unwrap_or("")
}

/// The name of a graphics card as `nvidia-smi` printed it, as a plain code (`Tesla T4` is
/// `Tesla-T4`; a name without a plain character is `GPU`).
fn card(name: &str) -> PlainCode {
    PlainCode::from_name_or(name, "GPU")
}

/// What SSH answers for the account: always signed in, without a plan.
fn signed_in() -> AccountStatus {
    AccountStatus {
        signed_in: true,
        tier: None,
    }
}

// Every method ends through `Cancel::finish`, its one exit: after a cancel it ends as a
// cancel, also a method that does nothing.
impl RemoteRuntime for SshRuntime {
    fn provider(&self) -> ProviderInfo {
        ProviderInfo {
            id: "ssh",
            name: "SSH",
            help_url: "https://www.openssh.com/manual.html",
        }
    }

    fn limits(&self) -> &RemoteLimits {
        &self.limits
    }

    fn limit_downloads(&mut self, bytes: u64) {
        self.largest_download = bytes;
    }

    fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }

    /// SSH has no account at a provider: the answer is always "signed in", without a plan,
    /// and makes no request. The login happens with the key at every connection.
    fn account(&mut self, cancel: &Cancel) -> Result<AccountStatus, RemoteError> {
        cancel.finish(Ok(signed_in()))
    }

    /// Nothing to sign in to: only reports the step as done.
    fn sign_in(
        &mut self,
        ui: &mut dyn SignInUi,
        cancel: &Cancel,
    ) -> Result<AccountStatus, RemoteError> {
        cancel.finish(cancel.check().map(|()| {
            ui.show(&SignInStep::Done);
            signed_in()
        }))
    }

    /// Nothing is stored, so nothing is forgotten.
    fn sign_out(&mut self, cancel: &Cancel) -> Result<(), RemoteError> {
        cancel.finish(Ok(()))
    }

    /// The kinds of work the machine can do: processors, and a graphics card if
    /// `nvidia-smi` lists one. Makes a connection check.
    fn offers(&mut self, cancel: &Cancel) -> Result<Vec<MachineOffer>, RemoteError> {
        cancel.finish(self.list_offers(cancel))
    }

    /// There is nothing to start: checks the connection and that the machine has the
    /// device asked for (a graphics card is matched by a part of its name, ignoring case).
    fn acquire(
        &mut self,
        request: &MachineRequest,
        cancel: &Cancel,
    ) -> Result<Machine, RemoteError> {
        cancel.finish(self.matching_machine(request, cancel))
    }

    fn machines(&mut self, cancel: &Cancel) -> Result<Vec<Machine>, RemoteError> {
        cancel.finish(
            self.connection_report(cancel)
                .map(|report| vec![self.machine(&report)]),
        )
    }

    /// `Running` when the connection check passes; a failed check is an error, never
    /// `Gone`: from far away a machine that is off cannot be told from a broken network.
    fn status(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
    ) -> Result<MachineStatus, RemoteError> {
        cancel.finish(self.machine_status(machine, cancel))
    }

    /// Does nothing: EasyLabs never switches off a computer that is not its own. Use
    /// [`SshRuntime::cleanup_run_dir`] to remove what a run left.
    fn release(&mut self, machine: &MachineId, cancel: &Cancel) -> Result<(), RemoteError> {
        cancel.finish(self.check_machine(machine))
    }

    fn upload(
        &mut self,
        machine: &MachineId,
        from: &Path,
        to: &RemotePath,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        cancel.finish(self.upload_file(machine, from, to, progress, cancel))
    }

    fn download(
        &mut self,
        machine: &MachineId,
        from: &RemotePath,
        to: &Path,
        expected_sha256: Option<&str>,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        cancel.finish(self.download_file(machine, from, to, expected_sha256, progress, cancel))
    }

    fn checksum(
        &mut self,
        machine: &MachineId,
        path: &RemotePath,
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        cancel.finish(self.remote_checksum(machine, path, cancel))
    }

    fn execute(
        &mut self,
        machine: &MachineId,
        command: &RemoteCommand,
        output: &mut dyn FnMut(OutputLine) -> Flow,
        cancel: &Cancel,
    ) -> Result<CommandEnd, RemoteError> {
        cancel.finish(self.execute_command(machine, command, output, cancel))
    }
}
