//! Downloads of a [`ColabRuntime`] through `/files/` with `Range`, as Colab documents them.
//!
//! A download is complete only when its bytes have the checksum the caller gave, or else
//! the checksum the machine computes for the file before the first byte moves. Its length
//! alone never makes it complete, and the end of a connection never does: a stream that
//! broke off (also one without a length) is continued or fetched again. A partial copy
//! is continued only for the same machine, path and checksum (see `partial.rs`); one
//! that does not end in the expected checksum after it was continued is fetched once
//! more from the start.

use super::{ColabRuntime, api::machine_request};
use crate::{
    Cancel, CommandEnd, Flow, Lane, MachineId, OutputLine, RemoteCommand, RemoteError, RemotePath,
    Transfer,
    cancel::pause,
    checksum,
    error_code::{DOWNLOAD_BROKE_TOO_OFTEN, DOWNLOAD_WITHOUT_PROGRESS},
    http::{Answer, Method, read_piece},
    limits::{Budget, MAX_TRANSFER_RESUMES},
    partial::Partial,
};
use std::{fs::OpenOptions, io::Write, sync::Arc, time::Duration};

/// The bytes moved per step of a download.
const STEP_BYTES: usize = 64 * 1024;

/// How one request of a download ended.
enum Fetched {
    /// The answer ended where the file ends.
    Complete,
    /// The answer broke off; whether bytes arrived before.
    Cut { progressed: bool },
}

/// The error for a file larger than the limit.
pub(super) fn too_large() -> RemoteError {
    RemoteError::Transfer {
        reason: "the file is larger than the limit max_transfer_bytes",
    }
}

impl ColabRuntime {
    pub(super) fn download_file(
        &mut self,
        machine: &MachineId,
        from: &RemotePath,
        to: &std::path::Path,
        expected: Option<&str>,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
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
        let wanted = match expected {
            Some(sha) => sha.to_owned(),
            None => self.remote_checksum(machine, from, cancel)?,
        };
        let partial = Partial::new(to);
        partial.prepare(machine, from, &wanted, self.record_bytes())?;
        let mut attempts = 1;
        loop {
            self.fetch_all(machine, from, &partial, progress, cancel)?;
            let actual = checksum::of_file(partial.part(), cancel)?;
            if actual == wanted {
                // Giving the copy its name cannot be taken back: a cancel stops before.
                cancel.check()?;
                partial.finish()?;
                return Ok(actual);
            }
            // Bytes kept from an earlier attempt, or an answer without a length that ended
            // early, look like this: the file is fetched again from the start, as often as
            // the retry policy allows.
            if attempts < self.limits.retry.attempts {
                attempts += 1;
                partial.restart()?;
                continue;
            }
            partial.discard()?;
            return Err(RemoteError::ChecksumMismatch);
        }
    }

    /// The most bytes the record of a partial copy may have.
    fn record_bytes(&self) -> u64 {
        u64::try_from(self.limits.max_line_bytes).unwrap_or(u64::MAX)
    }

    /// The SHA-256 of `path` as the machine computes it, within
    /// [`RemoteLimits::checksum_timeout`](crate::RemoteLimits::checksum_timeout) in all: the
    /// tool says nothing until it is done, so its silence is no sign of a broken connection.
    pub(super) fn remote_checksum(
        &mut self,
        machine: &MachineId,
        path: &RemotePath,
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        let command = RemoteCommand {
            program: "sha256sum".to_owned(),
            args: vec![path.as_str().to_owned()],
            lane: Lane::Control,
        };
        let mut first = None;
        let mut missing = false;
        // A short command: a machine that prints without end is cut off.
        let mut budget = Budget::new(&self.limits);
        let mut failure = None;
        let limited = cancel.within(Arc::clone(&self.clock), self.limits.checksum_timeout);
        let end = self.execute_quiet(
            machine,
            &command,
            Duration::MAX,
            &mut |line| {
                if let Err(error) = budget.take(&line) {
                    failure = Some(error);
                    return Flow::Stop;
                }
                match line {
                    OutputLine::Stdout(text) if first.is_none() => {
                        first = Some(text.untrusted().to_owned());
                    }
                    OutputLine::Stderr(text) if text.untrusted().contains("No such file") => {
                        missing = true;
                    }
                    _ => {}
                }
                Flow::Continue
            },
            &limited,
        );
        let end = match end {
            Err(RemoteError::Cancelled) if !cancel.is_cancelled() => {
                return Err(RemoteError::TimedOut {
                    what: "computing a checksum on the machine",
                });
            }
            end => end?,
        };
        if let Some(error) = failure {
            return Err(error);
        }
        if missing {
            return Err(RemoteError::RemoteFileMissing);
        }
        let digest = first
            .as_deref()
            .and_then(|line| line.split_whitespace().next())
            .unwrap_or("")
            .to_owned();
        match end {
            CommandEnd::Exited { code: Some(0) } if checksum::is_valid(&digest) => Ok(digest),
            other => Err(RemoteError::CommandFailed {
                reason: "the checksum of the file could not be computed on the machine",
                exit_code: match other {
                    CommandEnd::Exited { code } => code,
                    CommandEnd::Stopped => None,
                },
            }),
        }
    }

    /// Fetches until the partial copy holds the whole answer, continuing after breaks.
    fn fetch_all(
        &mut self,
        machine: &MachineId,
        from: &RemotePath,
        partial: &Partial,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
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
            let offset = partial.len();
            let progressed = match self.fetch_from(machine, from, partial, offset, progress, cancel)
            {
                Ok(Fetched::Complete) => return Ok(()),
                Ok(Fetched::Cut { progressed }) => progressed,
                Err(error) if error.is_connection_problem() => false,
                Err(error) => return Err(error),
            };
            failures = if progressed { 0 } else { failures + 1 };
            if failures >= retry.attempts {
                // The partial copy and its record stay for a later attempt.
                return Err(RemoteError::Transfer {
                    reason: DOWNLOAD_WITHOUT_PROGRESS,
                });
            }
            pause(
                retry.delay(failures.max(1)),
                self.limits.poll_interval,
                cancel,
            )?;
        }
    }

    /// Asks for the file from byte `offset` on and appends what arrives to the partial
    /// copy.
    fn fetch_from(
        &mut self,
        machine: &MachineId,
        from: &RemotePath,
        partial: &Partial,
        offset: u64,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<Fetched, RemoteError> {
        let path = format!("files/{}", from.relative());
        let range = format!("bytes={offset}-");
        let mut stream = self.on_machine(
            machine,
            cancel,
            |http, url, token| {
                let mut request = machine_request(Method::Get, url.join(&path), token);
                if offset > 0 {
                    request = request.header("range", &range);
                }
                http.open(request)
            },
            |stream| stream.status,
        )?;
        let header = |name: &str| {
            stream
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let (start, total) = match stream.status {
            200 => (
                0,
                header("content-length").and_then(|length| length.trim().parse().ok()),
            ),
            206 => {
                let (start, total) = header("content-range")
                    .as_deref()
                    .and_then(content_range)
                    .ok_or_else(|| {
                        RemoteError::protocol("a partial answer without a valid Content-Range")
                    })?;
                if start != offset {
                    return Err(RemoteError::protocol(
                        "the machine sent another part than asked for",
                    ));
                }
                (start, total)
            }
            416 => {
                let total = header("content-range").and_then(|range| {
                    range
                        .strip_prefix("bytes */")
                        .and_then(|total| total.trim().parse::<u64>().ok())
                });
                // As long as the file: the checksum decides whether it is the right one.
                if total == Some(offset) {
                    return Ok(Fetched::Complete);
                }
                partial.restart()?;
                return Ok(Fetched::Cut { progressed: false });
            }
            404 => {
                return Err(RemoteError::RemoteFileMissing);
            }
            status => {
                return Err(super::files::refused(&Answer {
                    status,
                    body: Vec::new(),
                    retry_after: None,
                }));
            }
        };
        let max = self.limits.max_transfer_bytes;
        if let Some(total) = total
            && total > max
        {
            partial.discard()?;
            return Err(too_large());
        }
        let part = partial.part();
        if start == 0 {
            // From the start: a new, empty file, never one cut in place.
            partial.restart()?;
        }
        let mut file = OpenOptions::new()
            .append(true)
            .open(part)
            .map_err(|error| RemoteError::local("the partial copy could not be opened", &error))?;
        let mut buffer = vec![0u8; STEP_BYTES];
        let mut done = start;
        loop {
            cancel.check()?;
            let count = match read_piece(&mut stream.body, &mut buffer) {
                Ok(count) => count,
                // A broken connection is never the end of the file.
                Err(error) if error.is_connection_problem() => {
                    return Ok(Fetched::Cut {
                        progressed: done > start,
                    });
                }
                Err(error) => return Err(error),
            };
            if count == 0 {
                break;
            }
            let count = u64::try_from(count).unwrap_or(u64::MAX);
            if done.saturating_add(count) > max {
                drop(file);
                partial.discard()?;
                return Err(too_large());
            }
            let piece = usize::try_from(count).unwrap_or(buffer.len());
            file.write_all(&buffer[..piece]).map_err(|error| {
                RemoteError::local("the partial copy could not be written", &error)
            })?;
            done += count;
            progress(&Transfer { done, total });
        }
        // The bytes reach the disk before the copy can be named; `flush` does nothing for a
        // file.
        easylabs_ir::flush_file(&file)
            .map_err(|error| RemoteError::local("the partial copy could not be written", &error))?;
        match total {
            Some(total) if done > total => {
                drop(file);
                partial.discard()?;
                Err(RemoteError::protocol(
                    "the machine sent more bytes than it announced",
                ))
            }
            Some(total) if done < total => Ok(Fetched::Cut {
                progressed: done > start,
            }),
            // The answer ended; whether it is the whole file, the checksum decides.
            _ => Ok(Fetched::Complete),
        }
    }
}

/// Reads `bytes <start>-<end>/<total>`; the total may be `*`.
fn content_range(text: &str) -> Option<(u64, Option<u64>)> {
    let rest = text.trim().strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (start, _) = range.split_once('-')?;
    let total = match total {
        "*" => None,
        number => Some(number.parse().ok()?),
    };
    Some((start.parse().ok()?, total))
}

#[cfg(test)]
mod tests {
    use super::content_range;

    #[test]
    fn content_ranges_are_read() {
        assert_eq!(content_range("bytes 100-199/200"), Some((100, Some(200))));
        assert_eq!(content_range("bytes 0-9/*"), Some((0, None)));
        assert_eq!(content_range("bytes */200"), None);
        assert_eq!(content_range("items 0-1/2"), None);
    }
}
