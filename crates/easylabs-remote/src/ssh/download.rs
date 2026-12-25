//! Downloads of an [`SshRuntime`]: `tail -c +N` through the output of `ssh`, appended to a
//! `.part` file here, renamed only when its size and checksum are right.

use super::{
    SshRuntime,
    diagnose::SSH_FAILURE,
    files::too_large,
    process::{Ended, Idle, Input, Moves, Piece, Watch},
    quote,
};
use crate::{
    Cancel, Flow, MachineId, RemoteError, RemotePath, Transfer,
    cancel::pause,
    checksum,
    error_code::{DOWNLOAD_BROKE_TOO_OFTEN, DOWNLOAD_TOO_LARGE, DOWNLOAD_WITHOUT_PROGRESS},
    limits::{Budget, MAX_TRANSFER_RESUMES},
    partial::Partial,
};
use std::{fs::OpenOptions, io::Write, path::Path};

/// Why the partial copy here failed.
const PART_FILE: &str = "the partial copy of the fetched file could not be written";

/// Leaves out what the shell of the account prints before the bytes of a file.
struct Greeting {
    /// The greeting as it came before the answer to an earlier command.
    known: Vec<u8>,
    /// How much of it has come again.
    seen: usize,
}

impl Greeting {
    fn new(known: String) -> Self {
        Self {
            known: known.into_bytes(),
            seen: 0,
        }
    }

    /// The bytes of the file in `bytes`, the next ones that arrived. If the shell says something
    /// else this time, everything counts as the file, whose checksum then tells.
    fn after(&mut self, bytes: Vec<u8>) -> Vec<u8> {
        let missing = &self.known[self.seen..];
        if missing.is_empty() {
            return bytes;
        }
        let common = missing.len().min(bytes.len());
        if missing[..common] == bytes[..common] {
            self.seen += common;
            return bytes[common..].to_vec();
        }
        let mut all = self.known[..self.seen].to_vec();
        all.extend_from_slice(&bytes);
        self.known.clear();
        self.seen = 0;
        all
    }
}

impl SshRuntime {
    pub(super) fn download_file(
        &mut self,
        machine: &MachineId,
        from: &RemotePath,
        to: &Path,
        expected: Option<&str>,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        self.check_machine(machine)?;
        if expected.is_some_and(|sha| !checksum::is_valid(sha)) {
            return Err(RemoteError::protocol(
                "the expected checksum is not 64 lower-case hex digits",
            ));
        }
        if to.exists() {
            return Err(RemoteError::LocalFile {
                reason: "a file of the target name exists and is not replaced",
                kind: None,
            });
        }
        let size = self
            .remote_size(from, cancel)?
            .ok_or(RemoteError::RemoteFileMissing)?;
        if size > self.transfer_limit() {
            return Err(too_large());
        }
        if size > self.largest_download {
            return Err(RemoteError::Transfer {
                reason: DOWNLOAD_TOO_LARGE,
            });
        }
        // The version of the file is fixed before the first byte moves, so that a partial
        // copy is continued only for exactly this version (see `partial.rs`).
        let wanted = match expected {
            Some(sha) => sha.to_owned(),
            None => self.remote_hash(from, cancel)?,
        };
        let partial = Partial::new(to);
        let record_bytes = u64::try_from(self.limits.max_line_bytes).unwrap_or(u64::MAX);
        partial.prepare(machine, from, &wanted, record_bytes)?;
        let mut attempts = 1;
        loop {
            self.fetch_all(from, &partial, size, progress, cancel)?;
            let actual = checksum::of_file(partial.part(), cancel)?;
            if actual == wanted {
                // The last moment a cancel keeps the copy under its partial name.
                cancel.check()?;
                partial.finish()?;
                return Ok(actual);
            }
            // Kept bytes of an earlier attempt may be what is wrong: from the start again,
            // as often as the retry policy allows.
            if attempts < self.limits.retry.attempts {
                attempts += 1;
                partial.restart()?;
                continue;
            }
            partial.discard()?;
            return Err(RemoteError::ChecksumMismatch);
        }
    }

    /// Fetches until the partial copy holds `size` bytes, continuing after breaks.
    fn fetch_all(
        &self,
        from: &RemotePath,
        partial: &Partial,
        size: u64,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
        let part = partial.part();
        let retry = self.limits.retry;
        let mut failures = 0;
        let mut resumes = 0;
        loop {
            cancel.check()?;
            if resumes > MAX_TRANSFER_RESUMES {
                // The partial copy and its record stay for a later attempt.
                return Err(RemoteError::Transfer {
                    reason: DOWNLOAD_BROKE_TOO_OFTEN,
                });
            }
            resumes += 1;
            let have = partial.len();
            if have > size {
                partial.restart()?;
                continue;
            }
            if have == size {
                return Ok(());
            }
            match self.fetch(from, part, have, size, progress, cancel) {
                Ok(()) => {}
                Err(error) if error.is_connection_problem() => {}
                Err(error) => return Err(error),
            }
            let now = partial.len();
            failures = if now > have { 0 } else { failures + 1 };
            if failures >= retry.attempts {
                // The partial copy and its record stay for a later attempt.
                return Err(RemoteError::Transfer {
                    reason: DOWNLOAD_WITHOUT_PROGRESS,
                });
            }
            if now < size {
                pause(
                    retry.delay(failures.max(1)),
                    self.limits.poll_interval,
                    cancel,
                )?;
            }
        }
    }

    /// Fetches the bytes of `from` from byte `have` on and appends them to `part`. Ends
    /// `Ok` when `ssh` ended with exit code 0, whether or not every byte came.
    fn fetch(
        &self,
        from: &RemotePath,
        part: &Path,
        have: u64,
        size: u64,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
        let args = vec!["-c".to_owned(), format!("+{}", have + 1), from.to_string()];
        let line = quote::command("tail", &args)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(part)
            .map_err(|error| RemoteError::local(PART_FILE, &error))?;
        self.ensure_posix(cancel)?;
        let mut running = self.start(&line, Input::Nothing, cancel)?;
        let watch = Watch {
            cancel,
            clock: &*self.clock,
            poll: self.limits.poll_interval,
            idle: self.limits.transfer_stall_timeout,
            moves: Moves::Output,
            on_idle: Idle::TimedOut("the download"),
        };
        let mut greeting = Greeting::new(self.greeting.borrow().clone());
        let mut done = have;
        let mut failure = None;
        // The bytes of the file count against its size; what the machine prints on
        // standard error besides counts against the budget of a short answer.
        let mut budget = Budget::new(&self.limits);
        let ended = running.pump(
            &watch,
            &mut |piece| {
                let bytes = match piece {
                    Piece::Out(bytes) => greeting.after(bytes),
                    Piece::Err(bytes) => {
                        return match budget.take_bytes(bytes.len()) {
                            Ok(()) => Flow::Continue,
                            Err(error) => {
                                failure = Some(error);
                                Flow::Stop
                            }
                        };
                    }
                };
                let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                if done.saturating_add(count) > size {
                    failure = Some(RemoteError::Transfer {
                        reason: "the file on the machine grew while it was fetched",
                    });
                    return Flow::Stop;
                }
                if let Err(error) = file.write_all(&bytes) {
                    failure = Some(RemoteError::local(PART_FILE, &error));
                    return Flow::Stop;
                }
                done += count;
                progress(&Transfer {
                    done,
                    total: Some(size),
                });
                Flow::Continue
            },
            &mut || false,
        )?;
        if let Some(error) = failure {
            return Err(error);
        }
        // The bytes reach the disk before the copy can be named; `flush` does nothing for a
        // file.
        easylabs_ir::flush_file(&file).map_err(|error| RemoteError::local(PART_FILE, &error))?;
        match ended {
            Ended::Stopped => Err(RemoteError::protocol("the download was stopped")),
            Ended::Exited { code, said } if code == SSH_FAILURE => Err(self.client_failure(
                &said,
                RemoteError::Disconnected {
                    reason: "the SSH client ended the connection while fetching",
                },
            )),
            Ended::Exited { code: 0, .. } => Ok(()),
            Ended::Exited { said, .. } => {
                self.remember_client(&said.machine);
                Err(RemoteError::Transfer {
                    reason: "the machine could not read the file to fetch",
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Greeting;

    /// What is left of `pieces` after a shell that is known to say `hello\n`.
    fn left(pieces: &[&str]) -> String {
        let mut greeting = Greeting::new("hello\n".to_owned());
        let left: Vec<u8> = pieces
            .iter()
            .flat_map(|piece| greeting.after(piece.as_bytes().to_vec()))
            .collect();
        String::from_utf8(left).expect("text")
    }

    #[test]
    fn only_the_greeting_before_the_file_is_left_out() {
        assert_eq!(left(&["hello\nhello\nfile"]), "hello\nfile");
        assert_eq!(left(&["he", "llo", "\nfi", "le"]), "file");
        // A shell that says something else, or nothing, this time.
        assert_eq!(left(&["file"]), "file");
        assert_eq!(left(&["he", "lp", "hello\n"]), "helphello\n");
    }
}
