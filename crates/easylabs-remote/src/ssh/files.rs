//! Files of an [`SshRuntime`]: through the standard input and output of `ssh`, in steps,
//! with a checksum.
//!
//! Why not `scp` or `sftp`: through a pipe this crate sees every byte that moves (exact
//! progress, a stall is noticed at once, cancel kills the one process), continues at any
//! byte position, quotes every remote path itself, and does not depend on which protocol
//! the installed `scp` speaks.
//!
//! A sent file first goes to `<path>.part` on the machine and is renamed when its size and
//! its checksum are right; a fetched file goes to `<path>.part` here under the same
//! rule. A file is complete when its size equals the size the machine reported, never
//! because a connection ended.

use super::{
    SshRuntime,
    diagnose::SSH_FAILURE,
    last_line,
    process::{Ended, Idle, Input, Moves, Piece, Watch, join_soon},
    quote::{self, Script},
};
use crate::{
    Cancel, Flow, MachineId, RemoteError, RemotePath, Transfer, cancel::pause, checksum,
    limits::Budget,
};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    process::ChildStdin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
};

/// Why a partial file on the machine is in the way.
const NOT_REMOVED: &str = "a partial file on the machine could not be removed";

fn part_remote(to: &RemotePath) -> Result<RemotePath, RemoteError> {
    RemotePath::new(&format!("{to}.part"))
}

pub(super) fn too_large() -> RemoteError {
    RemoteError::Transfer {
        reason: "the file is larger than the limit max_transfer_bytes",
    }
}

/// How the sending of one attempt ended.
enum Sent {
    Done,
    /// The bytes continued from an earlier attempt were wrong; start again from zero.
    Restart,
}

/// Why the writer thread stopped early.
enum FeedError {
    /// The local file could not be read.
    Local(std::io::Error),
    /// The pipe to `ssh` broke: the process ended or was killed.
    Pipe,
}

fn feed(
    mut stdin: ChildStdin,
    mut file: File,
    start: u64,
    step: usize,
    sent: &AtomicU64,
) -> Result<(), FeedError> {
    file.seek(SeekFrom::Start(start))
        .map_err(FeedError::Local)?;
    let mut buffer = vec![0u8; step];
    loop {
        let count = match file.read(&mut buffer) {
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(FeedError::Local(error)),
        };
        if count == 0 {
            return Ok(());
        }
        stdin
            .write_all(&buffer[..count])
            .map_err(|_| FeedError::Pipe)?;
        sent.fetch_add(u64::try_from(count).unwrap_or(u64::MAX), Ordering::SeqCst);
    }
}

impl SshRuntime {
    pub(super) fn remote_size(
        &self,
        path: &RemotePath,
        cancel: &Cancel,
    ) -> Result<Option<u64>, RemoteError> {
        let line = quote::script(Script::Size, &[path.as_str()])?;
        let answer = self.short(
            &line,
            self.limits.request_timeout,
            "asking for the size of a file",
            cancel,
        )?;
        if answer.code != 0 {
            self.remember_client(&answer.said.machine);
            return Err(RemoteError::CommandFailed {
                reason: "the size of a file on the machine could not be read",
                exit_code: Some(answer.code),
            });
        }
        let text = last_line(&answer.stdout).trim();
        if text == "missing" {
            return Ok(None);
        }
        // `wc -c -- <file>` prints the size and then the name.
        let size = text.split_whitespace().next().unwrap_or("");
        size.parse::<u64>()
            .map(Some)
            .map_err(|_| RemoteError::protocol("the machine did not answer with a size"))
    }

    pub(super) fn remote_hash(
        &self,
        path: &RemotePath,
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        let line = quote::script(Script::Hash, &[path.as_str()])?;
        let answer = self.short(
            &line,
            self.limits.checksum_timeout,
            "computing a checksum on the machine",
            cancel,
        )?;
        if answer.code == 127 {
            return Err(RemoteError::CommandFailed {
                reason: "the machine has neither sha256sum nor shasum",
                exit_code: Some(answer.code),
            });
        }
        if answer.code != 0 {
            self.remember_client(&answer.said.machine);
            return Err(RemoteError::CommandFailed {
                reason: "the checksum of a file on the machine could not be computed",
                exit_code: Some(answer.code),
            });
        }
        // `command -v` names the tool first; the checksum is on the last line.
        let digest = answer
            .stdout
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .and_then(|line| line.split_whitespace().next())
            .unwrap_or("")
            .to_lowercase();
        if checksum::is_valid(&digest) {
            Ok(digest)
        } else {
            Err(RemoteError::protocol(
                "the machine did not answer with a SHA-256 checksum",
            ))
        }
    }

    pub(super) fn upload_file(
        &mut self,
        machine: &MachineId,
        from: &std::path::Path,
        to: &RemotePath,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        self.check_machine(machine)?;
        let total = std::fs::metadata(from)
            .map_err(|error| RemoteError::local("the file to send could not be read", &error))?
            .len();
        if total > self.transfer_limit() {
            return Err(too_large());
        }
        let sha = checksum::of_file(from, cancel)?;
        let part = part_remote(to)?;
        if let Some(parent) = to.parent() {
            self.run_ok(
                "mkdir",
                &["-p", "--", parent.as_str()],
                "a folder on the machine could not be made",
                cancel,
            )?;
        }
        // Broken connections are repeated as the retry policy allows; wrong bytes kept
        // from an earlier attempt start the file again from zero once. A machine that
        // spoils the file again after that (or does not remove the partial copy) ends the
        // upload with the checksum it reported.
        let retry = self.limits.retry;
        let mut attempt = 1;
        let mut restarted = false;
        loop {
            match self.send_once(from, to, &part, total, &sha, progress, cancel) {
                Ok(Sent::Done) => return Ok(sha),
                Ok(Sent::Restart) if restarted => return Err(RemoteError::ChecksumMismatch),
                Ok(Sent::Restart) => restarted = true,
                Err(error) if error.is_connection_problem() && attempt < retry.attempts => {
                    pause(retry.delay(attempt), self.limits.poll_interval, cancel)?;
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send_once(
        &self,
        from: &Path,
        to: &RemotePath,
        part: &RemotePath,
        total: u64,
        sha: &str,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<Sent, RemoteError> {
        let found = self.remote_size(part, cancel)?;
        let start = match found {
            Some(have) if have <= total => have,
            Some(_) => {
                self.run_ok("rm", &["-f", "--", part.as_str()], NOT_REMOVED, cancel)?;
                0
            }
            None => 0,
        };
        let report = |done| Transfer {
            done,
            total: Some(total),
        };
        progress(&report(start));
        // An empty file has no bytes to send, but the machine still has to create it.
        let kept = matches!(found, Some(have) if have <= total);
        if start < total || !kept {
            self.stream_up(from, part, start, &report, progress, cancel)?;
        }
        let arrived = self.remote_size(part, cancel)?;
        if arrived != Some(total) {
            return Err(RemoteError::Disconnected {
                reason: "not every byte sent arrived on the machine",
            });
        }
        let found = self.remote_hash(part, cancel)?;
        if found != sha {
            self.run_ok("rm", &["-f", "--", part.as_str()], NOT_REMOVED, cancel)?;
            if start > 0 {
                return Ok(Sent::Restart);
            }
            return Err(RemoteError::ChecksumMismatch);
        }
        self.run_ok(
            "mv",
            &["-f", "--", part.as_str(), to.as_str()],
            "the sent file could not be given its name on the machine",
            cancel,
        )?;
        progress(&report(total));
        Ok(Sent::Done)
    }

    /// Sends the bytes of `from` from `start` on, appending to `part`.
    fn stream_up(
        &self,
        from: &Path,
        part: &RemotePath,
        start: u64,
        report: &dyn Fn(u64) -> Transfer,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
        let file = File::open(from)
            .map_err(|error| RemoteError::local("the file to send could not be read", &error))?;
        let line = quote::script(Script::Put, &[part.as_str()])?;
        self.ensure_posix(cancel)?;
        let mut running = self.start(&line, Input::Pipe, cancel)?;
        let stdin = running
            .stdin
            .take()
            .ok_or_else(|| RemoteError::protocol("ssh gave no input pipe"))?;
        let sent = Arc::new(AtomicU64::new(start));
        let writer = {
            let sent = Arc::clone(&sent);
            let step = self.settings.io_step_bytes;
            thread::spawn(move || feed(stdin, file, start, step, &sent))
        };
        let watch = Watch {
            cancel,
            clock: &*self.clock,
            poll: self.limits.poll_interval,
            idle: self.limits.transfer_stall_timeout,
            // What the machine prints meanwhile moves no byte of the file.
            moves: Moves::Ticks,
            on_idle: Idle::TimedOut("the upload"),
        };
        let mut shown = start;
        // The machine has nothing to say while it receives: what it prints anyway counts
        // against the budget of a short answer.
        let mut budget = Budget::new(&self.limits);
        let mut failure = None;
        let result = running.pump(
            &watch,
            &mut |piece| {
                let bytes = match &piece {
                    Piece::Out(bytes) | Piece::Err(bytes) => bytes.len(),
                };
                match budget.take_bytes(bytes) {
                    Ok(()) => Flow::Continue,
                    Err(error) => {
                        failure = Some(error);
                        Flow::Stop
                    }
                }
            },
            &mut || {
                let now = sent.load(Ordering::SeqCst);
                if now == shown {
                    return false;
                }
                shown = now;
                progress(&report(now));
                true
            },
        );
        // The client has ended, so the pipe is broken and the writer ends too; if something
        // still holds the pipe open, the bytes count as not sent.
        let fed = join_soon(writer).unwrap_or(Err(FeedError::Pipe));
        if let Some(error) = failure {
            return Err(error);
        }
        match result? {
            Ended::Stopped => Err(RemoteError::protocol("the upload was stopped")),
            Ended::Exited { code, said } => {
                if let Err(FeedError::Local(error)) = &fed {
                    return Err(RemoteError::local(
                        "the file to send could not be read",
                        error,
                    ));
                }
                if code == SSH_FAILURE {
                    return Err(self.client_failure(
                        &said,
                        RemoteError::Disconnected {
                            reason: "the SSH client ended the connection while sending",
                        },
                    ));
                }
                if code != 0 {
                    self.remember_client(&said.machine);
                    return Err(RemoteError::Transfer {
                        reason: "the machine could not write the sent file",
                    });
                }
                if fed.is_err() {
                    return Err(RemoteError::Disconnected {
                        reason: "the pipe to ssh broke while sending",
                    });
                }
                Ok(())
            }
        }
    }
}
