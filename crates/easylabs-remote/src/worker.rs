//! The contract with the EasyLabs worker on the machine: its `remote` commands and the
//! lines they print.
//!
//! `easylabs-worker` has these subcommands (it is not built in this crate):
//!
//! - `remote start --job <file> --events <file> --run-dir <folder>`: starts the run in a
//!   process group of its own (so that it survives the end of this command and of the
//!   kernel line that started it), sends its events to the event file, keeps its process
//!   id in the run folder, prints `started <pid>` and ends at once. The event file lies
//!   directly in the run folder. A run that was cancelled before is refused.
//! - `remote follow --events <file> --from <byte> --heartbeat-ms <n> --resources-ms <n>`:
//!   prints every complete line of the event file from byte `<byte>` on as `event`, before
//!   the first of them the `engine`, a `beat` when nothing else was printed for the heartbeat
//!   time, a `resources` sample at the given rhythm, and ends with `end` once the run has
//!   written its final event and its process is gone (`final`), or once the process is gone
//!   without one (`gone`). After a power cut the last complete line of the file can end before
//!   `<byte>`: that is `gone` as well, at `<byte>`. A run that fails or is stopped before it
//!   begins has that end as its only event, and then there is no `engine` if it did not come
//!   that far.
//! - `remote cancel --run-dir <folder>`: asks the run to stop (it writes `Cancelled`
//!   after its next step), prints `cancel-sent`, or `not-running` if it has ended. It leaves a
//!   mark in the run folder first, whether a run is there or not, and a later `remote start`
//!   for that folder finds the mark and starts nothing. So `not-running` is final: also a
//!   start that is still on its way when the cancel comes brings no run to life.
//!
//! Every line meant for EasyLabs starts with [`FRAME_PREFIX`]; other lines (warnings of
//! the system, of Python) are passed on as plain output. The frames are:
//!
//! | Frame | Meaning |
//! |---|---|
//! | `started <pid>` | the run was started |
//! | `event <end> <line>` | one line of the event file, exactly as written; `<end>` is the byte position just after its line break |
//! | `engine <json>` | the engine the run computes with, as `easylabs-ir` writes it ([`EngineInfo`]) |
//! | `beat <offset> alive\|exited` | still there; `<offset>` is the position read so far; whether the run process lives |
//! | `resources <json>` | a [`ResourceSample`] |
//! | `end <offset> final\|gone` | the follow ends; why |
//! | `cancel-sent`, `not-running` | the answer of `cancel`; after `not-running` nothing runs and nothing will |
//! | `error <code> <message>` | the worker refused, with its own stable code |
//!
//! Why so: the prefix keeps the frames apart from anything else the machine prints; the
//! version in it lets a later worker change the format without being misread; byte
//! positions let a broken connection continue at exactly the right place and let the
//! receiver check that it got every byte (the end of a line minus its length has to be
//! where the previous line ended); the event line is passed on unchanged, so the local
//! copy of the event file is the same as the one on the machine, byte for byte.

use crate::{
    Lane, PlainCode, RemoteCommand, RemoteError, RemotePath, RemoteText, ResourceSample,
    limits::MAX_REMOTE_NAME_BYTES, remote_text,
};
use easylabs_ir::EngineInfo;
use serde::Deserialize;
use std::{fmt, time::Duration};

/// The start of every line the worker prints for EasyLabs: name and version of the format.
pub const FRAME_PREFIX: &str = "@easylabs/1 ";

/// One line of the worker for EasyLabs. Its debug output leaves the event line out.
#[derive(Clone, PartialEq, Eq)]
pub enum Frame {
    /// The run was started.
    Started {
        /// Its process id.
        pid: u64,
    },
    /// A line of the event file.
    Event {
        /// The byte position just after the line break of this line.
        end: u64,
        /// The line, without its line break.
        line: String,
    },
    /// The engine the run computes with. Name and version are text of the machine, one line
    /// each.
    Engine(EngineInfo),
    /// The worker is still there.
    Beat {
        /// The byte position read so far.
        offset: u64,
        /// Whether the run process lives.
        alive: bool,
    },
    /// A measurement of the machine.
    Resources(ResourceSample),
    /// The follow command ends.
    End {
        /// The byte position read so far.
        offset: u64,
        /// Why.
        reason: EndReason,
    },
    /// The run was asked to stop.
    CancelSent,
    /// There was no run to stop, and none can start in this run folder any more.
    NotRunning,
    /// The worker refused.
    Error {
        /// Its stable code.
        code: PlainCode,
        /// Its message: text of the machine, never part of an error.
        message: RemoteText,
    },
}

impl fmt::Debug for Frame {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Started { pid } => formatter.debug_struct("Started").field("pid", pid).finish(),
            Self::Event { end, line } => formatter
                .debug_struct("Event")
                .field("end", end)
                .field("line_bytes", &line.len())
                .finish(),
            // Text of the machine, like the message of an error.
            Self::Engine(engine) => formatter
                .debug_struct("Engine")
                .field("name_bytes", &engine.name.len())
                .field("version_bytes", &engine.version.len())
                .finish(),
            Self::Beat { offset, alive } => formatter
                .debug_struct("Beat")
                .field("offset", offset)
                .field("alive", alive)
                .finish(),
            Self::Resources(sample) => formatter.debug_tuple("Resources").field(sample).finish(),
            Self::End { offset, reason } => formatter
                .debug_struct("End")
                .field("offset", offset)
                .field("reason", reason)
                .finish(),
            Self::CancelSent => formatter.write_str("CancelSent"),
            Self::NotRunning => formatter.write_str("NotRunning"),
            Self::Error { code, message } => formatter
                .debug_struct("Error")
                .field("code", code)
                .field("message", message)
                .finish(),
        }
    }
}

/// Why a follow command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// The final event is in the file and the run process has ended.
    Final,
    /// The run process ended without a final event.
    Gone,
}

/// Reads one line of output. Lines without [`FRAME_PREFIX`] are `None`; a line with it
/// that does not follow the format is an error.
pub fn parse_frame(line: &str) -> Result<Option<Frame>, RemoteError> {
    let Some(rest) = line.strip_prefix(FRAME_PREFIX) else {
        if line.starts_with("@easylabs/") {
            return Err(refused(
                "a line of the worker has an unknown format version",
            ));
        }
        return Ok(None);
    };
    let (kind, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let number = |text: &str| {
        text.parse::<u64>()
            .map_err(|_| refused("a line of the worker has no number where one belongs"))
    };
    let frame = match kind {
        "started" => Frame::Started { pid: number(rest)? },
        "event" => {
            let (end, event) = rest
                .split_once(' ')
                .ok_or_else(|| refused("an event line of the worker holds no event"))?;
            Frame::Event {
                end: number(end)?,
                line: event.to_owned(),
            }
        }
        "engine" => Frame::Engine(engine_of(rest)?),
        "beat" => {
            let (offset, state) = rest
                .split_once(' ')
                .ok_or_else(|| refused("a beat of the worker has no state"))?;
            let alive = match state {
                "alive" => true,
                "exited" => false,
                _ => return Err(refused("a beat of the worker has an unknown state")),
            };
            Frame::Beat {
                offset: number(offset)?,
                alive,
            }
        }
        "resources" => Frame::Resources(ResourceSample::from_json(rest)?),
        "end" => {
            let (offset, reason) = rest
                .split_once(' ')
                .ok_or_else(|| refused("the end of the worker has no reason"))?;
            let reason = match reason {
                "final" => EndReason::Final,
                "gone" => EndReason::Gone,
                _ => return Err(refused("the end of the worker has an unknown reason")),
            };
            Frame::End {
                offset: number(offset)?,
                reason,
            }
        }
        "cancel-sent" if rest.is_empty() => Frame::CancelSent,
        "not-running" if rest.is_empty() => Frame::NotRunning,
        "error" => {
            let (code, message) = rest.split_once(' ').unwrap_or((rest, ""));
            let Some(code) = PlainCode::new(code) else {
                return Err(refused("an error of the worker has no plain code"));
            };
            if remote_text::check_line(message, usize::MAX).is_err() {
                return Err(refused(
                    "an error message of the worker holds a control character or one that changes the direction of text",
                ));
            }
            Frame::Error {
                code,
                message: RemoteText::new(message),
            }
        }
        _ => return Err(refused("a line of the worker is of an unknown kind")),
    };
    Ok(Some(frame))
}

/// The engine in the JSON object `text`: two texts of one short line each.
fn engine_of(text: &str) -> Result<EngineInfo, RemoteError> {
    let wrong = || refused("the engine line of the worker names no engine");
    let value = easylabs_ir::parse(text.as_bytes()).map_err(|_| wrong())?;
    // Derived decoding would also take a list of the two.
    if !value.is_object() {
        return Err(wrong());
    }
    let engine = EngineInfo::deserialize(&value).map_err(|_| wrong())?;
    for part in [&engine.name, &engine.version] {
        if part.is_empty() || remote_text::check_line(part, MAX_REMOTE_NAME_BYTES).is_err() {
            return Err(wrong());
        }
    }
    Ok(engine)
}

fn refused(what: &'static str) -> RemoteError {
    RemoteError::protocol(what)
}

/// The rhythm of a follow command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FollowSettings {
    /// A `beat` after this long without other output. Has to be well below
    /// [`RemoteLimits::output_idle_timeout`](crate::RemoteLimits).
    pub heartbeat: Duration,
    /// One resource sample per this long.
    pub resources_every: Duration,
}

fn command(worker: &RemotePath, args: Vec<String>, lane: Lane) -> RemoteCommand {
    RemoteCommand {
        program: worker.as_str().to_owned(),
        args,
        lane,
    }
}

/// `remote start` (lane [`Lane::Control`]).
pub fn start_command(
    worker: &RemotePath,
    job: &RemotePath,
    events: &RemotePath,
    run_dir: &RemotePath,
) -> RemoteCommand {
    let args = [
        "remote",
        "start",
        "--job",
        job.as_str(),
        "--events",
        events.as_str(),
        "--run-dir",
        run_dir.as_str(),
    ];
    command(worker, args.map(str::to_owned).to_vec(), Lane::Control)
}

/// `remote follow` from byte `from` (lane [`Lane::Main`]).
pub fn follow_command(
    worker: &RemotePath,
    events: &RemotePath,
    from: u64,
    settings: &FollowSettings,
) -> RemoteCommand {
    let args = vec![
        "remote".to_owned(),
        "follow".to_owned(),
        "--events".to_owned(),
        events.as_str().to_owned(),
        "--from".to_owned(),
        from.to_string(),
        "--heartbeat-ms".to_owned(),
        settings.heartbeat.as_millis().to_string(),
        "--resources-ms".to_owned(),
        settings.resources_every.as_millis().to_string(),
    ];
    command(worker, args, Lane::Main)
}

/// `remote cancel` (lane [`Lane::Control`]).
pub fn cancel_command(worker: &RemotePath, run_dir: &RemotePath) -> RemoteCommand {
    let args = ["remote", "cancel", "--run-dir", run_dir.as_str()];
    command(worker, args.map(str::to_owned).to_vec(), Lane::Control)
}
