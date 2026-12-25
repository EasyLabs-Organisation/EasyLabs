//! Reading the event log of a run line by line, with the rules the core writes it by.
//!
//! [`EventLog::parse`](easylabs_ir::EventLog::parse) holds a whole log in memory and checks
//! the order of start and final events. The scanner reads the file piece by piece, keeps
//! only a summary, and adds the rules of one run (module `log_rules`): a log that breaks
//! one is damaged and reported with a code, never as a result.

use crate::{
    log_rules::LogRules,
    protocol::{LineRead, read_line_bounded},
    text::{clean_text, shown, shown_failure, shown_lines},
};
use easylabs_ir::{
    Event, EventError, MAX_JSON_BYTES, Measure, ReadError, RunFileRecord, RunStatus, SCHEMA_VERSION,
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

/// A checkpoint the log records.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckpointRecord {
    /// The number of steps it holds.
    pub step: u64,
    /// Its path inside the run folder.
    pub file: String,
    /// Its SHA-256 checksum.
    pub sha256: String,
    /// The loss of the step it was written after, if the log records that step.
    pub loss: Option<f64>,
}

/// What the event log says about a run.
#[derive(Debug, Clone, PartialEq)]
pub struct LogSummary {
    /// The state of the run.
    pub status: RunStatus,
    /// The number of starts: the segments the run was computed in.
    pub segments: u64,
    /// The number of complete lines.
    pub lines: u64,
    /// The number of bytes of the complete lines; what follows is a torn tail.
    pub valid_bytes: u64,
    /// Whether the log ends in the rest of a line that was being written.
    pub torn_tail: bool,
    /// The steps done according to the last event.
    pub last_step: Option<u64>,
    /// The step and loss of the last step event.
    pub last_loss: Option<(u64, f64)>,
    /// The last checkpoint.
    pub last_checkpoint: Option<CheckpointRecord>,
    /// The file of the trained adapter, once the last segment has written it.
    pub adapter: Option<RunFileRecord>,
    /// The file of the reference a run on preference pairs is measured against.
    pub reference: Option<RunFileRecord>,
    /// Code and message of the last failure.
    pub last_failure: Option<(String, String)>,
}

/// Reads the event log at `path` of the run `run_id`, at most `max_bytes` bytes, and calls
/// `visit` for every event in order. `planned` are the steps the recipe of the run plans;
/// with none, steps are not compared with the plan, and a finish the log states is not
/// proven by it.
///
/// A missing file is a log without events. A torn tail is reported in the summary and not
/// read. After events it is the rest of an event the worker did not finish only if it begins
/// like one (with `{`) or holds nothing but zeros, which a power cut can leave of lines that
/// were not on the disk yet; otherwise the log is damaged. A log of nothing but a torn tail
/// records no event, which a run with a manifest never has. A complete line that is not an
/// event or breaks a rule of a run is an [`EventError`] with the number of the line: such a
/// log is damaged. The rules: every start names the run and continues from the last checkpoint
/// before it (from step 0 without one); steps follow each other one by one and stay within
/// the plan; a checkpoint holds the steps done, more than the one before it, in the folder
/// `checkpoints/part<k>/` of its segment that no other segment uses; a final event states
/// the steps done, and after a stop or a failure only a start may follow it; a run
/// finishes only at the planned steps with a checkpoint of them, and nothing follows the
/// end of a finished run, not even a new start.
///
/// Every text an event, the summary or an error holds is passed on cleaned of control
/// characters and shortened, to at most 8192 bytes: a log is a file, and a file may hold
/// anything.
pub fn scan_log(
    path: &Path,
    run_id: &str,
    planned: Option<u64>,
    max_bytes: u64,
    visit: &mut dyn FnMut(&Event),
) -> Result<LogSummary, EventError> {
    read_log(path, run_id, planned, max_bytes, &mut |event| {
        visit(&shown_event(event));
    })
    .map(shown_log)
    .map_err(shown_event_error)
}

/// The most bytes of the detail of an error about a log: with the words around it, the
/// message stays far within what the core passes on.
const DETAIL_BYTES: usize = 4_096;

/// `event` as the core passes it on: every text cleaned and shortened, a failure so that
/// `code: message` fits what the core passes on.
pub(crate) fn shown_event(event: &Event) -> Event {
    match event {
        Event::Started {
            schema_version,
            run_id,
            step,
            device,
            inputs_sha256,
        } => Event::Started {
            schema_version: *schema_version,
            run_id: shown(run_id),
            step: *step,
            device: shown(device),
            inputs_sha256: inputs_sha256.clone(),
        },
        Event::Checkpoint { step, file, sha256 } => Event::Checkpoint {
            step: *step,
            file: shown(file),
            sha256: shown(sha256),
        },
        Event::Failed {
            step,
            code,
            message,
        } => {
            let (code, message) = shown_failure(code, message);
            Event::Failed {
                step: *step,
                code,
                message,
            }
        }
        Event::Measures { step, values } => Event::Measures {
            step: *step,
            values: values
                .iter()
                .map(|measure| Measure {
                    name: shown(&measure.name),
                    value: measure.value,
                })
                .collect(),
        },
        Event::File {
            step,
            kind,
            file,
            sha256,
            bytes,
        } => Event::File {
            step: *step,
            kind: *kind,
            file: shown(file),
            sha256: shown(sha256),
            bytes: *bytes,
        },
        other => other.clone(),
    }
}

/// `record` as the core passes it on.
fn shown_file(record: RunFileRecord) -> RunFileRecord {
    RunFileRecord {
        file: shown(&record.file),
        sha256: shown(&record.sha256),
        ..record
    }
}

/// `log` as the core passes it on: the files of its last checkpoint and its adapter and its
/// last failure cleaned and shortened.
pub(crate) fn shown_log(log: LogSummary) -> LogSummary {
    LogSummary {
        last_checkpoint: log.last_checkpoint.map(|record| CheckpointRecord {
            file: shown(&record.file),
            sha256: shown(&record.sha256),
            ..record
        }),
        adapter: log.adapter.map(shown_file),
        reference: log.reference.map(shown_file),
        last_failure: log
            .last_failure
            .map(|(code, message)| shown_failure(&code, &message)),
        ..log
    }
}

/// `error` with every text it took from the log cleaned and shortened.
fn shown_event_error(error: EventError) -> EventError {
    let short = |text: &str| shown_lines(text, DETAIL_BYTES);
    match error {
        EventError::Line { line, detail } => EventError::Line {
            line,
            detail: short(&detail),
        },
        EventError::Invalid {
            line,
            field,
            reason,
        } => EventError::Invalid {
            line,
            field,
            reason: short(&reason),
        },
        EventError::Read(ReadError::Syntax { detail }) => EventError::Read(ReadError::Syntax {
            detail: short(&detail),
        }),
        EventError::Read(ReadError::File { detail }) => EventError::Read(ReadError::File {
            detail: short(&detail),
        }),
        EventError::Read(ReadError::DuplicateKey { key }) => {
            EventError::Read(ReadError::DuplicateKey {
                key: clean_text(&key, false, DETAIL_BYTES),
            })
        }
        other => other,
    }
}

/// [`scan_log`] with the texts as the log holds them, for the decisions of the core.
pub(crate) fn read_log(
    path: &Path,
    run_id: &str,
    planned: Option<u64>,
    max_bytes: u64,
    visit: &mut dyn FnMut(&Event),
) -> Result<LogSummary, EventError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if easylabs_ir::nothing_at(path, &error) => {
            return summary(LogRules::new(run_id, planned), false);
        }
        Err(error) => return Err(file_error(&error)),
    };
    let size = file.metadata().map_err(|error| file_error(&error))?.len();
    let too_large = || {
        EventError::Read(ReadError::TooLarge {
            limit: usize::try_from(max_bytes).unwrap_or(usize::MAX),
        })
    };
    if size > max_bytes {
        return Err(too_large());
    }
    let mut reader = BufReader::new(file.take(max_bytes.saturating_add(1)));
    let mut rules = LogRules::new(run_id, planned);
    loop {
        // The first byte of the line, so that a tail without a line break after the events can
        // be told apart from the rest of an event the worker did not finish: every event
        // begins with `{`. A tail with no line before it is a log that records no start; the
        // reader of a run decides on that (`runs::checked_log`).
        let first = reader
            .fill_buf()
            .map_err(|e| file_error(&e))?
            .first()
            .copied();
        let read = read_line_bounded(&mut reader, MAX_JSON_BYTES).map_err(|e| file_error(&e))?;
        match read {
            LineRead::Line(line) => {
                let event = read_event(&line, rules.next_line())?;
                rules.take(&event, line.len())?;
                visit(&event);
                if rules.valid_bytes > max_bytes {
                    return Err(too_large());
                }
            }
            LineRead::TooLong => {
                return Err(EventError::Line {
                    line: rules.next_line(),
                    detail: format!("the line is longer than {MAX_JSON_BYTES} bytes"),
                });
            }
            LineRead::End { partial } => {
                let other = partial && first != Some(b'{') && rules.lines > 0;
                if other
                    && !only_zeros_after(path, rules.valid_bytes).map_err(|e| file_error(&e))?
                {
                    return Err(EventError::Line {
                        line: rules.next_line(),
                        detail: "the last line has no line break and does not begin like an event"
                            .to_owned(),
                    });
                }
                return summary(rules, partial);
            }
        }
    }
}

/// Whether the file at `path` holds nothing but zeros after its first `start` bytes. When the
/// power fails, a file system can keep the new length of a file without what was written last,
/// and reads zeros there.
fn only_zeros_after(path: &Path, start: u64) -> io::Result<bool> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut reader = BufReader::new(file);
    loop {
        let piece = reader.fill_buf()?;
        if piece.is_empty() {
            return Ok(true);
        }
        if piece.iter().any(|byte| *byte != 0) {
            return Ok(false);
        }
        let read = piece.len();
        reader.consume(read);
    }
}

fn file_error(error: &io::Error) -> EventError {
    EventError::Read(ReadError::File {
        detail: error.to_string(),
    })
}

/// What a scan that read the whole log found.
fn summary(rules: LogRules<'_>, torn_tail: bool) -> Result<LogSummary, EventError> {
    Ok(LogSummary {
        status: rules.status(torn_tail)?,
        segments: rules.segments,
        lines: rules.lines,
        valid_bytes: rules.valid_bytes,
        torn_tail,
        last_step: rules.last_event.as_ref().map(Event::step),
        last_loss: rules.last_loss,
        last_checkpoint: rules.last_checkpoint,
        adapter: rules.adapter,
        reference: rules.reference,
        last_failure: rules.last_failure,
    })
}

/// Reads line `number` as an event, with the errors of [`EventLog::parse`](easylabs_ir::EventLog::parse).
fn read_event(bytes: &[u8], number: usize) -> Result<Event, EventError> {
    let text = std::str::from_utf8(bytes).map_err(|error| EventError::Line {
        line: number,
        detail: error.to_string(),
    })?;
    let event = Event::from_line(text).map_err(|error| match error {
        EventError::Line { detail, .. } => EventError::Line {
            line: number,
            detail,
        },
        EventError::Invalid { field, reason, .. } => EventError::Invalid {
            line: number,
            field,
            reason,
        },
        other => other,
    })?;
    match event {
        Event::Started { schema_version, .. } if schema_version != SCHEMA_VERSION => {
            Err(EventError::UnsupportedSchemaVersion {
                line: number,
                found: schema_version,
                supported: SCHEMA_VERSION,
            })
        }
        event => Ok(event),
    }
}
