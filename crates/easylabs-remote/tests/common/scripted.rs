//! A remote runtime written in the test: every command is answered from a script, so a
//! test can send exactly the lines a broken or hostile machine would send, as many and as
//! fast as it likes, and count what the crate took from it.

use easylabs_ir::Event;
use easylabs_remote::{
    AccountStatus, Cancel, Clock, CommandEnd, Flow, Machine, MachineId, MachineOffer,
    MachineRequest, MachineStatus, ManualClock, OutputLine, ProviderInfo, RemoteCommand,
    RemoteError, RemoteLimits, RemotePath, RemoteRuntime, SignInUi, Transfer,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The follow frames for `events`, from byte 0, with `end <offset> <reason>` behind them.
pub fn follow_frames(events: &[String], reason: &str) -> Vec<String> {
    let mut offset = 0u64;
    let mut frames = Vec::new();
    for line in events {
        offset += line.len() as u64 + 1;
        frames.push(format!("@easylabs/1 event {offset} {line}"));
    }
    frames.push(format!("@easylabs/1 end {offset} {reason}"));
    frames
}

pub fn line(event: &Event) -> String {
    event.to_line().expect("line").trim_end().to_owned()
}

pub struct Scripted {
    pub limits: RemoteLimits,
    pub clock: Arc<ManualClock>,
    pub machine: MachineId,
    /// The lines `remote follow` prints.
    pub follow: Vec<String>,
    /// A line that `remote start` (and with `flood_all` every command) prints again and
    /// again, at most `flood_max` times.
    pub flood: Option<String>,
    pub flood_all: bool,
    pub flood_max: u64,
    /// Every command prints a line and moves the clock on by this much, again and again,
    /// until it is cancelled or was held for `trickle_max` of these times.
    pub trickle: Option<std::time::Duration>,
    pub trickle_max: u32,
    /// How many lines the crate took before it said stop.
    pub consumed: u64,
    /// The files of the machine.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The downloads asked for: the path on the machine and the local file.
    pub downloads: Vec<(String, PathBuf)>,
    /// How the next follows end instead of printing their frames, in this order.
    pub follow_errors: VecDeque<RemoteError>,
    /// How the next downloads end instead of writing the file, in this order.
    pub download_errors: VecDeque<RemoteError>,
    /// The commands of the system that were run, each with its arguments.
    pub programs: Vec<Vec<String>>,
    /// How the next `rm` end although they did their work, in this order.
    pub remove_errors: VecDeque<RemoteError>,
    /// `rm` fails, as if the machine did not answer.
    pub remove_fails: bool,
    /// How often the run was asked to stop.
    pub cancels: u32,
    /// The cancel command fails, as if the machine did not answer.
    pub cancel_fails: bool,
    /// How many cancels the run outlives: they are answered `cancel-sent`, the next ones
    /// `not-running`.
    pub stays_running: u32,
    /// Moved on by this much each time `remote cancel` is asked, to stand for the time a
    /// machine takes to answer.
    pub cancel_takes: std::time::Duration,
}

impl Scripted {
    pub fn new(limits: RemoteLimits) -> Self {
        Self {
            limits,
            clock: Arc::new(ManualClock::new()),
            machine: MachineId::new("scripted"),
            follow: Vec::new(),
            flood: None,
            flood_all: false,
            flood_max: 0,
            trickle: None,
            trickle_max: 0,
            consumed: 0,
            files: BTreeMap::new(),
            downloads: Vec::new(),
            follow_errors: VecDeque::new(),
            download_errors: VecDeque::new(),
            programs: Vec::new(),
            remove_errors: VecDeque::new(),
            remove_fails: false,
            cancels: 0,
            cancel_fails: false,
            stays_running: 1,
            cancel_takes: std::time::Duration::ZERO,
        }
    }

    fn flood_out(
        &mut self,
        line: &str,
        output: &mut dyn FnMut(OutputLine) -> Flow,
    ) -> Result<CommandEnd, RemoteError> {
        for count in 1..=self.flood_max {
            if output(OutputLine::stdout(line)) == Flow::Stop {
                self.consumed = count;
                return Ok(CommandEnd::Stopped);
            }
        }
        self.consumed = self.flood_max;
        Ok(CommandEnd::Exited { code: Some(0) })
    }
}

impl RemoteRuntime for Scripted {
    fn provider(&self) -> ProviderInfo {
        ProviderInfo {
            id: "scripted",
            name: "Scripted",
            help_url: "https://example.invalid",
        }
    }

    fn limits(&self) -> &RemoteLimits {
        &self.limits
    }

    fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
    }

    fn account(&mut self, _cancel: &Cancel) -> Result<AccountStatus, RemoteError> {
        Ok(AccountStatus {
            signed_in: true,
            tier: None,
        })
    }

    fn sign_in(
        &mut self,
        _ui: &mut dyn SignInUi,
        cancel: &Cancel,
    ) -> Result<AccountStatus, RemoteError> {
        self.account(cancel)
    }

    fn sign_out(&mut self, _cancel: &Cancel) -> Result<(), RemoteError> {
        Ok(())
    }

    fn offers(&mut self, _cancel: &Cancel) -> Result<Vec<MachineOffer>, RemoteError> {
        Ok(Vec::new())
    }

    fn acquire(
        &mut self,
        _request: &MachineRequest,
        _cancel: &Cancel,
    ) -> Result<Machine, RemoteError> {
        Err(RemoteError::NotEligible)
    }

    fn machines(&mut self, _cancel: &Cancel) -> Result<Vec<Machine>, RemoteError> {
        Ok(Vec::new())
    }

    fn status(
        &mut self,
        _machine: &MachineId,
        _cancel: &Cancel,
    ) -> Result<MachineStatus, RemoteError> {
        Ok(MachineStatus::Gone)
    }

    fn release(&mut self, _machine: &MachineId, _cancel: &Cancel) -> Result<(), RemoteError> {
        Ok(())
    }

    fn upload(
        &mut self,
        _machine: &MachineId,
        from: &Path,
        to: &RemotePath,
        _progress: &mut dyn FnMut(&Transfer),
        _cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        let bytes = std::fs::read(from).expect("local file of the test");
        let sha = sha256(&bytes);
        self.files.insert(to.as_str().to_owned(), bytes);
        Ok(sha)
    }

    fn download(
        &mut self,
        _machine: &MachineId,
        from: &RemotePath,
        to: &Path,
        expected_sha256: Option<&str>,
        _progress: &mut dyn FnMut(&Transfer),
        _cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        self.downloads
            .push((from.as_str().to_owned(), to.to_path_buf()));
        if let Some(error) = self.download_errors.pop_front() {
            return Err(error);
        }
        let bytes = self
            .files
            .get(from.as_str())
            .cloned()
            .ok_or(RemoteError::RemoteFileMissing)?;
        let sha = sha256(&bytes);
        if expected_sha256.is_some_and(|expected| expected != sha) {
            return Err(RemoteError::ChecksumMismatch);
        }
        std::fs::write(to, bytes).expect("written by the test runtime");
        Ok(sha)
    }

    fn checksum(
        &mut self,
        _machine: &MachineId,
        path: &RemotePath,
        _cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        self.files
            .get(path.as_str())
            .map(|bytes| sha256(bytes))
            .ok_or(RemoteError::RemoteFileMissing)
    }

    fn execute(
        &mut self,
        _machine: &MachineId,
        command: &RemoteCommand,
        output: &mut dyn FnMut(OutputLine) -> Flow,
        cancel: &Cancel,
    ) -> Result<CommandEnd, RemoteError> {
        cancel.check_public()?;
        let what = if command.args.first().map(String::as_str) == Some("remote") {
            command.args.get(1).cloned().unwrap_or_default()
        } else {
            let mut words = vec![command.program.clone()];
            words.extend(command.args.iter().cloned());
            self.programs.push(words);
            String::new()
        };
        if self.remove_fails && command.program == "rm" {
            return Err(RemoteError::Disconnected {
                reason: "the machine did not answer",
            });
        }
        if command.program == "rm"
            && let Some(error) = self.remove_errors.pop_front()
        {
            return Err(error);
        }
        if let Some(step) = self.trickle {
            for _ in 0..self.trickle_max {
                cancel.check_public()?;
                self.clock.advance(step);
                if output(OutputLine::stdout("a line now and then")) == Flow::Stop {
                    return Ok(CommandEnd::Stopped);
                }
            }
            return Ok(CommandEnd::Exited { code: Some(0) });
        }
        if let Some(flood) = self.flood.clone()
            && (what == "start" || self.flood_all)
        {
            return self.flood_out(&flood, output);
        }
        let lines: Vec<String> = match what.as_str() {
            "start" => vec!["@easylabs/1 started 42".to_owned()],
            "follow" => {
                if let Some(error) = self.follow_errors.pop_front() {
                    return Err(error);
                }
                // From the byte the crate asks for: event frames that end at or before it
                // were sent already.
                let from: u64 = command
                    .args
                    .iter()
                    .position(|arg| arg == "--from")
                    .and_then(|at| command.args.get(at + 1))
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
                self.follow
                    .iter()
                    .filter(|frame| {
                        frame
                            .strip_prefix("@easylabs/1 event ")
                            .and_then(|rest| rest.split_once(' '))
                            .and_then(|(end, _)| end.parse::<u64>().ok())
                            .is_none_or(|end| end > from)
                    })
                    .cloned()
                    .collect()
            }
            "cancel" => {
                self.cancels += 1;
                self.clock.advance(self.cancel_takes);
                // The answer comes only after that time; a deadline may have passed.
                cancel.check_public()?;
                if self.cancel_fails {
                    return Err(RemoteError::Disconnected {
                        reason: "the machine did not answer",
                    });
                }
                if self.cancels > self.stays_running {
                    vec!["@easylabs/1 not-running".to_owned()]
                } else {
                    vec!["@easylabs/1 cancel-sent".to_owned()]
                }
            }
            _ => Vec::new(),
        };
        for line in lines {
            if output(OutputLine::stdout(line)) == Flow::Stop {
                return Ok(CommandEnd::Stopped);
            }
        }
        // The rule of every runtime: once the signal is given, a command ends as cancelled,
        // whatever it did meanwhile.
        cancel.check_public()?;
        Ok(CommandEnd::Exited { code: Some(0) })
    }
}

/// `Cancel::check` is not public; this does the same for the test runtime.
pub trait CheckPublic {
    fn check_public(&self) -> Result<(), RemoteError>;
}

impl CheckPublic for Cancel {
    fn check_public(&self) -> Result<(), RemoteError> {
        if self.is_cancelled() {
            Err(RemoteError::Cancelled)
        } else {
            Ok(())
        }
    }
}
