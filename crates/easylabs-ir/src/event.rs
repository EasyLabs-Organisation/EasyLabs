//! The events of a run: one JSON line per event.
//!
//! The worker writes the lines, everything else reads them. A line counts once its line
//! break is written, so a crash in the middle of a line leaves a tail without a line break,
//! which [`EventLog::parse`] reports instead of guessing at its content.

use crate::{
    GraphLimits, ReadError, RunFileKind, SCHEMA_VERSION, check_file_identifier, check_identifier,
    check_relative_path,
    checks::is_sha256,
    graph_error::{preview, short_message},
    strict,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The longest name of a run or a measure and the longest path an event may hold.
#[derive(Debug, Clone, Copy)]
struct NameBounds {
    identifier: usize,
    path: usize,
}

/// The bounds of a reader without limits: the length of the line bounds the names.
const UNBOUNDED: NameBounds = NameBounds {
    identifier: usize::MAX,
    path: usize::MAX,
};

impl From<&GraphLimits> for NameBounds {
    fn from(limits: &GraphLimits) -> Self {
        Self {
            identifier: limits.max_identifier_bytes,
            path: limits.max_text_bytes,
        }
    }
}

/// One number a run reports beside its loss.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    /// The name of the number, an identifier such as `chosen_share`.
    pub name: String,
    /// The number, always finite.
    pub value: f64,
}

/// One event of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    /// The worker started or resumed the run. Always the first event of a log.
    Started {
        /// The version of the format the log is written in.
        schema_version: u32,
        /// The name of the run.
        run_id: String,
        /// The number of steps already done: 0 for a new run, the step of the checkpoint
        /// for a resumed one.
        step: u64,
        /// The device the run computes on, as the engine names it.
        device: String,
        /// The fingerprint of the record of the run
        /// ([`RunManifest::record_fingerprint`](crate::RunManifest::record_fingerprint)), as 64
        /// lower-case hex digits. The core writes it into every start of a log; a worker does
        /// not know it and leaves it out. A log written before the core recorded it has none:
        /// such a log does not bind its run to the record and the copies it was computed from.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        inputs_sha256: Option<String>,
    },
    /// How many numbers of the model train and how many stay as they are. Follows a start.
    Parameters {
        /// The number of steps already done, the same as in the start before it.
        step: u64,
        /// The number of numbers that train.
        trainable: u64,
        /// The number of numbers that stay as they are.
        frozen: u64,
    },
    /// One training step is done.
    Step {
        /// The number of steps done, counted from 1.
        step: u64,
        /// The loss of this step.
        loss: f64,
        /// The learning rate of this step.
        learning_rate: f64,
    },
    /// What the run measured at a step beside its loss. Follows the step.
    Measures {
        /// The number of steps done.
        step: u64,
        /// The numbers, at least one, each name once.
        values: Vec<Measure>,
    },
    /// A checkpoint is written in full.
    Checkpoint {
        /// The number of steps the checkpoint holds.
        step: u64,
        /// The path of the checkpoint inside the run folder, written with `/`.
        file: String,
        /// The SHA-256 checksum of the checkpoint as 64 lower-case hex digits.
        sha256: String,
    },
    /// A file beside the checkpoints is written in full, for example a trained adapter.
    File {
        /// The number of steps done.
        step: u64,
        /// What the file holds.
        kind: RunFileKind,
        /// The path of the file inside the run folder, written with `/`.
        file: String,
        /// The SHA-256 checksum of the file as 64 lower-case hex digits.
        sha256: String,
        /// The size of the file in bytes.
        bytes: u64,
    },
    /// The run reached its last step.
    Finished {
        /// The number of steps done.
        step: u64,
        /// The loss of the last step.
        loss: f64,
    },
    /// The run stopped with an error.
    Failed {
        /// The number of steps done before the error.
        step: u64,
        /// The stable code of the error.
        code: String,
        /// The message of the error.
        message: String,
    },
    /// The run was stopped on request.
    Cancelled {
        /// The number of steps done.
        step: u64,
    },
}

/// Why an event or an event log was refused. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EventError {
    /// A line is not one event.
    #[error("line {line} of the event log is not an event: {detail}")]
    Line {
        /// The number of the line, counted from 1.
        line: usize,
        /// What was found.
        detail: String,
    },
    /// An event stands where it cannot stand.
    #[error("line {line} of the event log is out of order: {detail}")]
    OutOfOrder {
        /// The number of the line, counted from 1.
        line: usize,
        /// The rule that is broken.
        detail: &'static str,
    },
    /// An event holds a number that is not finite and cannot be written.
    #[error("the event cannot be written: its field \"{field}\" is not a finite number")]
    NotFinite {
        /// The field.
        field: &'static str,
    },
    /// The log was written in another version of the format.
    #[error(
        "line {line} of the event log states schema version {found}, this build reads version {supported}"
    )]
    UnsupportedSchemaVersion {
        /// The number of the line, counted from 1.
        line: usize,
        /// The version the line states.
        found: u32,
        /// The version this build reads.
        supported: u32,
    },
    /// An event has the right form, but a value in it is not allowed.
    #[error("line {line} of the event log is not valid: {field}: {reason}")]
    Invalid {
        /// The number of the line, counted from 1.
        line: usize,
        /// The field that holds the value.
        field: &'static str,
        /// What is wrong with the value.
        reason: String,
    },
    /// The log could not be read. The code is the code of the [`ReadError`].
    #[error(transparent)]
    Read(#[from] ReadError),
}

impl EventError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Line { .. } => "EL-IR-231",
            Self::OutOfOrder { .. } => "EL-IR-232",
            Self::NotFinite { .. } => "EL-IR-233",
            Self::UnsupportedSchemaVersion { .. } => "EL-IR-234",
            Self::Invalid { .. } => "EL-IR-235",
            Self::Read(error) => error.code(),
        }
    }
}

impl Event {
    /// The number of steps done when the event was written.
    pub fn step(&self) -> u64 {
        match self {
            Self::Started { step, .. }
            | Self::Parameters { step, .. }
            | Self::Step { step, .. }
            | Self::Measures { step, .. }
            | Self::Checkpoint { step, .. }
            | Self::File { step, .. }
            | Self::Finished { step, .. }
            | Self::Failed { step, .. }
            | Self::Cancelled { step } => *step,
        }
    }

    /// Whether the event ends a run: finished, failed or cancelled.
    pub fn is_final(&self) -> bool {
        matches!(
            self,
            Self::Finished { .. } | Self::Failed { .. } | Self::Cancelled { .. }
        )
    }

    /// The event as one line of the log, with its line break.
    ///
    /// Fails with [`EventError::NotFinite`] if a number of the event is not finite; such a
    /// run is reported with [`Event::Failed`]. A start of another version of the format than
    /// [`SCHEMA_VERSION`] is [`EventError::UnsupportedSchemaVersion`].
    pub fn to_line(&self) -> Result<String, EventError> {
        let numbers: &[(&'static str, f64)] = match self {
            Self::Step {
                loss,
                learning_rate,
                ..
            } => &[("loss", *loss), ("learning_rate", *learning_rate)],
            Self::Finished { loss, .. } => &[("loss", *loss)],
            _ => &[],
        };
        if let Some((field, _)) = numbers.iter().find(|(_, number)| !number.is_finite()) {
            return Err(EventError::NotFinite { field });
        }
        if let Self::Measures { values, .. } = self
            && values.iter().any(|measure| !measure.value.is_finite())
        {
            return Err(EventError::NotFinite { field: "values" });
        }
        self.check_version()?;
        self.check_values(UNBOUNDED)?;
        let mut line = serde_json::to_string(self).map_err(|error| EventError::Line {
            line: 1,
            detail: error.to_string(),
        })?;
        line.push('\n');
        Ok(line)
    }

    /// Reads one event from one line of the log, with or without its line break.
    ///
    /// The log is written by a worker but read from a folder that can come from anywhere,
    /// so the values are checked too ([`EventError::Invalid`]): the path of a file follows
    /// the rules of [`check_relative_path`] (it is relative to the run folder), its checksum
    /// is 64 lower-case hex digits, the name of a run follows [`check_file_identifier`],
    /// measures are at least one and have names that follow [`check_identifier`], each used
    /// once, and no text holds a control character (a message may hold line breaks and tabs). A start of another version of the format than
    /// [`SCHEMA_VERSION`] is [`EventError::UnsupportedSchemaVersion`]. [`Event::to_line`]
    /// refuses the same values.
    ///
    /// Errors name line 1; [`EventLog::parse`] names the line of the log. The name of a run
    /// or a measure and the path of a file are bounded only by the length of the line;
    /// [`Event::from_line_limited`] bounds them.
    pub fn from_line(line: &str) -> Result<Self, EventError> {
        Self::from_line_bounded(line, UNBOUNDED)
    }

    /// Reads one event as [`Event::from_line`] does, and refuses a name of a run or a
    /// measure longer than `limits.max_identifier_bytes` and a path longer than
    /// `limits.max_text_bytes`.
    pub fn from_line_limited(line: &str, limits: &GraphLimits) -> Result<Self, EventError> {
        Self::from_line_bounded(line, NameBounds::from(limits))
    }

    fn from_line_bounded(line: &str, bounds: NameBounds) -> Result<Self, EventError> {
        let refused = |detail: String| EventError::Line {
            line: 1,
            detail: short_message(&detail),
        };
        let value = strict::parse(line.as_bytes()).map_err(|error| refused(error.to_string()))?;
        if !value.is_object() {
            return Err(refused("expected an object with named fields".to_owned()));
        }
        let event = Self::deserialize(&value).map_err(|error| refused(error.to_string()))?;
        if let Self::Measures { .. } = event
            && let Some(values) = value.get("values").and_then(serde_json::Value::as_array)
            && !values.iter().all(serde_json::Value::is_object)
        {
            // Derived decoding would also take a measure written as a list of its fields.
            return Err(refused("expected measures with named fields".to_owned()));
        }
        event.check_version()?;
        event.check_values(bounds)?;
        Ok(event)
    }

    /// Refuses a start of another version of the format than this build reads and writes.
    /// Errors name line 1.
    fn check_version(&self) -> Result<(), EventError> {
        match self {
            Self::Started { schema_version, .. } if *schema_version != SCHEMA_VERSION => {
                Err(EventError::UnsupportedSchemaVersion {
                    line: 1,
                    found: *schema_version,
                    supported: SCHEMA_VERSION,
                })
            }
            _ => Ok(()),
        }
    }

    /// Checks the values of the event; see [`Event::from_line`]. Errors name line 1.
    fn check_values(&self, bounds: NameBounds) -> Result<(), EventError> {
        let invalid = |field: &'static str, reason: String| EventError::Invalid {
            line: 1,
            field,
            reason,
        };
        let text = |field: &'static str, value: &str, allowed: &[char]| {
            if value.is_empty() && field != "message" {
                Err(invalid(field, "it is empty".to_owned()))
            } else if value
                .chars()
                .any(|character| character.is_control() && !allowed.contains(&character))
            {
                Err(invalid(field, "it contains a control character".to_owned()))
            } else {
                Ok(())
            }
        };
        match self {
            Self::Started {
                run_id,
                device,
                inputs_sha256,
                ..
            } => {
                check_file_identifier(run_id, bounds.identifier).map_err(|fault| {
                    invalid("run_id", format!("it cannot be the name of a run: {fault}"))
                })?;
                if inputs_sha256
                    .as_deref()
                    .is_some_and(|found| !is_sha256(found))
                {
                    let reason = "it is not a SHA-256 checksum of 64 lower-case hex digits";
                    return Err(invalid("inputs_sha256", reason.to_owned()));
                }
                text("device", device, &[])
            }
            Self::Checkpoint { file, sha256, .. } | Self::File { file, sha256, .. } => {
                check_relative_path(file, bounds.path)
                    .map_err(|error| invalid("file", error.to_string()))?;
                if is_sha256(sha256) {
                    Ok(())
                } else {
                    let reason = "it is not a SHA-256 checksum of 64 lower-case hex digits";
                    Err(invalid("sha256", reason.to_owned()))
                }
            }
            Self::Failed { code, message, .. } => {
                text("code", code, &[])?;
                text("message", message, &['\n', '\t'])
            }
            Self::Measures { values, .. } => check_measures(values, bounds.identifier)
                .map_err(|reason| invalid("values", reason)),
            Self::Parameters { .. }
            | Self::Step { .. }
            | Self::Finished { .. }
            | Self::Cancelled { .. } => Ok(()),
        }
    }
}

/// Checks the numbers of a [`Event::Measures`]: at least one, each name an identifier of at
/// most `max_bytes` bytes and used once.
fn check_measures(values: &[Measure], max_bytes: usize) -> Result<(), String> {
    if values.is_empty() {
        return Err("it is empty".to_owned());
    }
    let mut seen = BTreeSet::new();
    for Measure { name, .. } in values {
        check_identifier(name, max_bytes)
            .map_err(|fault| format!("\"{}\" is not an identifier: {fault}", preview(name)))?;
        if !seen.insert(name.as_str()) {
            return Err(format!("\"{}\" is given more than once", preview(name)));
        }
    }
    Ok(())
}

/// What the event log says about a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    /// The log does not end with a final event: the run is still going, or its worker
    /// stopped without saying why. Such a run can be resumed from its last checkpoint.
    Incomplete,
    /// The run reached its last step.
    Finished,
    /// The run stopped with an error.
    Failed,
    /// The run was stopped on request.
    Cancelled,
}

/// The event log of a run, read as a whole.
#[derive(Debug, Clone, PartialEq)]
pub struct EventLog {
    /// The events of every complete line, in order.
    pub events: Vec<Event>,
    /// Whether bytes follow the last line break. They are the rest of a line that was being
    /// written when the worker stopped, and are not read.
    pub torn_tail: bool,
}

impl EventLog {
    /// Reads the bytes of an event log.
    ///
    /// A tail without a line break is reported in [`EventLog::torn_tail`]. Every complete
    /// line has to be an event, the first has to be [`Event::Started`], and after a final
    /// event only a new start may follow; anything else means the file is damaged and is
    /// an error with the number of the line.
    pub fn parse(bytes: &[u8]) -> Result<Self, EventError> {
        Self::parse_bounded(bytes, UNBOUNDED)
    }

    /// Reads the bytes of an event log as [`EventLog::parse`] does, with the bounds of
    /// [`Event::from_line_limited`] on every line.
    pub fn parse_limited(bytes: &[u8], limits: &GraphLimits) -> Result<Self, EventError> {
        Self::parse_bounded(bytes, NameBounds::from(limits))
    }

    fn parse_bounded(bytes: &[u8], bounds: NameBounds) -> Result<Self, EventError> {
        let mut events: Vec<Event> = Vec::new();
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let number = events.len() + 1;
            let event = read_line(&rest[..end], number, bounds)?;
            check_place(&event, events.last(), number)?;
            events.push(event);
            rest = &rest[end + 1..];
        }
        Ok(Self {
            events,
            torn_tail: !rest.is_empty(),
        })
    }

    /// What the log says about the run.
    pub fn status(&self) -> RunStatus {
        match self.events.last() {
            _ if self.torn_tail => RunStatus::Incomplete,
            Some(Event::Finished { .. }) => RunStatus::Finished,
            Some(Event::Failed { .. }) => RunStatus::Failed,
            Some(Event::Cancelled { .. }) => RunStatus::Cancelled,
            _ => RunStatus::Incomplete,
        }
    }

    /// The step of the last event, if there is one.
    pub fn last_step(&self) -> Option<u64> {
        self.events.last().map(Event::step)
    }

    /// The last [`Event::Checkpoint`] of the log, if there is one.
    pub fn last_checkpoint(&self) -> Option<&Event> {
        self.events
            .iter()
            .rev()
            .find(|event| matches!(event, Event::Checkpoint { .. }))
    }
}

/// Reads line `number` of a log.
fn read_line(line: &[u8], number: usize, bounds: NameBounds) -> Result<Event, EventError> {
    let refused = |detail: String| EventError::Line {
        line: number,
        detail,
    };
    let text = std::str::from_utf8(line).map_err(|error| refused(error.to_string()))?;
    Event::from_line_bounded(text, bounds).map_err(|error| match error {
        EventError::Line { detail, .. } => refused(detail),
        EventError::Invalid { field, reason, .. } => EventError::Invalid {
            line: number,
            field,
            reason,
        },
        EventError::UnsupportedSchemaVersion {
            found, supported, ..
        } => EventError::UnsupportedSchemaVersion {
            line: number,
            found,
            supported,
        },
        other => other,
    })
}

/// Checks that `event` may follow `previous` on line `number`.
fn check_place(event: &Event, previous: Option<&Event>, number: usize) -> Result<(), EventError> {
    let is_start = matches!(event, Event::Started { .. });
    let detail = match previous {
        None if !is_start => "a log has to begin with a start",
        Some(previous) if previous.is_final() && !is_start => {
            "after a final event only a new start may follow"
        }
        _ => return Ok(()),
    };
    Err(EventError::OutOfOrder {
        line: number,
        detail,
    })
}
