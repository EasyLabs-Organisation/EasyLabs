//! The local copy of the event file of a run, appended to line by line.
//!
//! The copy holds exactly the bytes of the file on the machine, so its length up to its
//! last line break is the position to continue from after any break: of the connection,
//! of EasyLabs, of the computer. A tail without a line break (EasyLabs stopped in the
//! middle of writing) is cut off when the copy is opened and read again from the machine,
//! but only once the file has shown that it is the copy of this run.
//!
//! Every line of the copy, when it is opened, and every line from the machine goes through
//! the same checks: [`event_of_line`] and the [`Course`] of the run. The copy grows to at
//! most [`RemoteLimits::max_transfer_bytes`], like any other file that comes from a
//! machine.

use crate::{RemoteError, RemoteLimits, checksum, course::Course, remote_text};
use easylabs_ir::{Event, EventError};
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};

/// The bytes read per step when looking for a line break from the end.
const STEP_BYTES: u64 = 64 * 1024;

/// How the first line of every event file begins: with the start of the run, or with the end
/// of one that never began.
const FIRST_LINES: [&[u8]; 3] = [
    br#"{"event":"started","#,
    br#"{"event":"failed","#,
    br#"{"event":"cancelled","#,
];

/// The local event file, open for appending.
pub(crate) struct LocalEvents {
    file: File,
    /// The length of the complete lines: where the next line starts.
    pub(crate) offset: u64,
    /// The longest the file may grow.
    max_bytes: u64,
    /// The run as the file tells it.
    course: Course,
}

pub(crate) fn events_error(error: &EventError) -> RemoteError {
    RemoteError::Events {
        code: error.code(),
        line: None,
    }
}

/// The event of one line of an event file, from the machine or from the local copy. Its
/// strings may hold no character that changes the direction or the lines of the text
/// around it (see `remote_text.rs`); the rest is checked by `easylabs-ir`.
pub(crate) fn event_of_line(line: &str) -> Result<Event, RemoteError> {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(line)
        && remote_text::layout_change_in(&value).is_some()
    {
        // A string of the event holds a character that changes the direction or the
        // lines of text.
        return Err(RemoteError::Events {
            code: "EL-IR-235",
            line: None,
        });
    }
    Event::from_line(line).map_err(|error| events_error(&error))
}

impl LocalEvents {
    /// Opens (or creates) the file of the run `run_id`, checks every line and then cuts off
    /// a torn tail. A file that does not pass is left as it is. A line may be at most
    /// [`RemoteLimits::max_line_bytes`] long, the file at most
    /// [`RemoteLimits::max_transfer_bytes`].
    pub(crate) fn open(
        path: &Path,
        limits: &RemoteLimits,
        run_id: &str,
    ) -> Result<Self, RemoteError> {
        let max_line_bytes = limits.max_line_bytes;
        let local = |error: std::io::Error| {
            RemoteError::local("the local event file could not be used", &error)
        };
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(local)?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(local)?;
        let length = file.metadata().map_err(local)?.len();
        // A file the limit would not let grow is not read, and left as it is.
        if length > limits.max_transfer_bytes {
            return Err(RemoteError::Transfer {
                reason: "the local event file is already larger than the limit max_transfer_bytes",
            });
        }
        let offset = match last_line_break(&mut file, length, None).map_err(local)? {
            Some(position) => position + 1,
            None => 0,
        };
        file.seek(SeekFrom::Start(0)).map_err(local)?;
        let course =
            read_course(&mut file, offset, max_line_bytes, run_id).map_err(
                |error| match error {
                    Failure::Io(error) => local(error),
                    Failure::Refused(error) => error,
                },
            )?;
        if offset < length {
            // Without a whole line only the beginning can tell what the file is.
            if offset == 0 && !begins_an_event_file(&mut file).map_err(local)? {
                return Err(RemoteError::Events {
                    code: "EL-IR-231",
                    line: Some(1),
                });
            }
            file.set_len(offset).map_err(local)?;
        }
        file.seek(SeekFrom::Start(offset)).map_err(local)?;
        Ok(Self {
            file,
            offset,
            max_bytes: limits.max_transfer_bytes,
            course,
        })
    }

    /// The last event in the file.
    pub(crate) fn last(&self) -> Option<&Event> {
        self.course.last()
    }

    /// Whether `event` may come next; see [`Course::check`].
    pub(crate) fn check(&self, event: &Event) -> Result<(), RemoteError> {
        self.course.check(event)
    }

    /// The error for something that does not fit the run, with the last secured state.
    pub(crate) fn contradiction(&self, reason: &'static str) -> RemoteError {
        self.course.contradiction(reason)
    }

    /// Appends one line (without its line break) and its event, which
    /// [`LocalEvents::check`] accepted.
    pub(crate) fn append(&mut self, line: &str, event: Event) -> Result<(), RemoteError> {
        let local = |error: std::io::Error| {
            RemoteError::local("the local event file could not be written", &error)
        };
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        let end = self
            .offset
            .saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        if end > self.max_bytes {
            return Err(RemoteError::Transfer {
                reason: "the local event file would grow past the limit max_transfer_bytes",
            });
        }
        self.file
            .seek(SeekFrom::Start(self.offset))
            .map_err(local)?;
        self.file.write_all(&bytes).map_err(local)?;
        self.file.flush().map_err(local)?;
        self.offset += u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.course.accept(event);
        Ok(())
    }
}

/// Why the lines of the file could not be read.
enum Failure {
    Io(std::io::Error),
    Refused(RemoteError),
}

/// Reads the first `length` bytes of `file`, complete lines of at most `max_line_bytes`,
/// through the check of the course of the run `run_id`.
fn read_course(
    file: &mut File,
    length: u64,
    max_line_bytes: usize,
    run_id: &str,
) -> Result<Course, Failure> {
    let mut course = Course::new(run_id);
    let limit = u64::try_from(max_line_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut reader = BufReader::new(file.take(length));
    let mut line = Vec::new();
    for number in 1usize.. {
        line.clear();
        let read = (&mut reader)
            .take(limit)
            .read_until(b'\n', &mut line)
            .map_err(Failure::Io)?;
        if read == 0 {
            break;
        }
        let line_number = u64::try_from(number).unwrap_or(u64::MAX);
        let refused = |code: &'static str| {
            Failure::Refused(RemoteError::Events {
                code,
                line: Some(line_number),
            })
        };
        // A line longer than the limit, or one that is not UTF-8.
        if line.pop() != Some(b'\n') {
            return Err(refused("EL-IR-231"));
        }
        let text = std::str::from_utf8(&line).map_err(|_| refused("EL-IR-231"))?;
        let event = event_of_line(text).map_err(|error| match error {
            RemoteError::Events { code, .. } => refused(code),
            other => Failure::Refused(other),
        })?;
        course.check(&event).map_err(Failure::Refused)?;
        course.accept(event);
    }
    Ok(course)
}

/// Whether `file`, which holds no whole line, may be the torn first line of an event file.
fn begins_an_event_file(file: &mut File) -> std::io::Result<bool> {
    let longest = FIRST_LINES
        .iter()
        .map(|first| first.len())
        .max()
        .unwrap_or(0);
    let mut start = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.take(u64::try_from(longest).unwrap_or(u64::MAX))
        .read_to_end(&mut start)?;
    Ok(FIRST_LINES
        .iter()
        .any(|first| first.starts_with(&start) || start.starts_with(first)))
}

/// The position of the last line break before `end`, looking at most `limit` bytes back.
fn last_line_break(file: &mut File, end: u64, limit: Option<u64>) -> std::io::Result<Option<u64>> {
    let lowest = limit.map_or(0, |limit| end.saturating_sub(limit));
    let mut buffer = vec![0u8; usize::try_from(STEP_BYTES).unwrap_or(usize::MAX)];
    let mut upper = end;
    while upper > lowest {
        let lower = upper.saturating_sub(STEP_BYTES).max(lowest);
        let size = usize::try_from(upper - lower).unwrap_or(usize::MAX);
        file.seek(SeekFrom::Start(lower))?;
        file.read_exact(&mut buffer[..size])?;
        if let Some(index) = buffer[..size].iter().rposition(|byte| *byte == b'\n') {
            return Ok(Some(lower + u64::try_from(index).unwrap_or(u64::MAX)));
        }
        upper = lower;
    }
    Ok(None)
}

/// Whether a local checkpoint is already there with the expected checksum: `Ok(true)` if
/// so, `Ok(false)` if there is none, an error if one with other content is in the way.
pub(crate) fn checkpoint_present(
    path: &Path,
    sha256: &str,
    cancel: &crate::Cancel,
) -> Result<bool, RemoteError> {
    if !path.exists() {
        return Ok(false);
    }
    let actual = checksum::of_file(path, cancel)?;
    if actual == sha256 {
        return Ok(true);
    }
    Err(RemoteError::LocalFile {
        reason: "a checkpoint file with other content is in the way; it is not replaced",
        kind: None,
    })
}

#[cfg(test)]
mod tests {
    use super::{FIRST_LINES, LocalEvents};
    use easylabs_ir::Event;

    #[test]
    fn a_torn_first_line_is_cut_and_any_other_text_stays() {
        let path = std::env::temp_dir().join(format!(
            "easylabs-remote-first-line-{}.jsonl",
            std::process::id()
        ));
        let limits = crate::RemoteLimits::for_unit_tests();
        let started = Event::Started {
            schema_version: 1,
            run_id: "r".into(),
            step: 0,
            device: "cpu".into(),
            inputs_sha256: None,
        };
        let failed = Event::Failed {
            step: 0,
            code: "EL-WORKER-004".into(),
            message: "no".into(),
        };
        let firsts = [started, failed, Event::Cancelled { step: 0 }];
        for (event, first) in firsts.iter().zip(FIRST_LINES) {
            let line = event.to_line().expect("line");
            assert!(line.as_bytes().starts_with(first), "{line}");
            for length in [1, 5, first.len(), line.len() - 1] {
                std::fs::write(&path, &line[..length]).expect("torn line");
                let events = LocalEvents::open(&path, &limits, "r").expect("torn");
                assert_eq!(events.offset, 0);
                drop(events);
                assert_eq!(std::fs::read(&path).expect("read"), b"", "{length}");
            }
        }
        for text in ["x", "{\"event\": 1}", "{}", " {\"event\""] {
            std::fs::write(&path, text).expect("other text");
            assert!(LocalEvents::open(&path, &limits, "r").is_err(), "{text}");
            assert_eq!(std::fs::read(&path).expect("read"), text.as_bytes());
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_torn_tail_is_cut_and_the_last_event_read() {
        let dir = std::env::temp_dir().join(format!(
            "easylabs-remote-local-events-{}",
            std::process::id()
        ));
        let path = dir.join("events.jsonl");
        let started = Event::Started {
            schema_version: 1,
            run_id: "r".into(),
            step: 0,
            device: "cpu".into(),
            inputs_sha256: None,
        }
        .to_line()
        .expect("line");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(&path, format!("{started}{{\"event\":\"st")).expect("write");
        let limits = |max_line_bytes| crate::RemoteLimits {
            max_line_bytes,
            ..crate::RemoteLimits::for_unit_tests()
        };
        let mut events = LocalEvents::open(&path, &limits(1000), "r").expect("open");
        assert_eq!(events.offset, started.len() as u64);
        assert!(matches!(events.last(), Some(Event::Started { .. })));
        let cancelled = Event::Cancelled { step: 0 };
        let line = cancelled.to_line().expect("line");
        events.append(line.trim_end(), cancelled).expect("append");
        drop(events);
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            format!("{started}{line}")
        );
        assert!(
            LocalEvents::open(&path, &limits(5), "r").is_err(),
            "the last line is longer than 5 bytes"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
