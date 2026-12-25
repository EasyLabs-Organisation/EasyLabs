//! The summary of one run: what its event log and its manifest say.

use crate::CurvePoint;
use easylabs_ir::EngineInfo;
use serde::{Deserialize, Serialize};

/// How a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// The run reached its last step.
    Finished,
    /// The run stopped with an error.
    Failed,
    /// The run was stopped on request.
    Cancelled,
    /// The log does not end with an end event: the run is going, or its worker died, or the
    /// last line is torn. Such a run can be resumed from its last checkpoint.
    Incomplete,
}

/// Why and where a run stopped with an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    /// The number of steps done before the error.
    pub step: u64,
    /// The stable code of the error, as the worker wrote it. Untrusted text.
    pub code: String,
    /// The message of the error, as the worker wrote it. Untrusted text.
    pub message: String,
}

/// A checkpoint the run wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointInfo {
    /// The number of steps the checkpoint holds.
    pub step: u64,
    /// The path inside the run folder, as the worker wrote it.
    pub file: String,
    /// The SHA-256 checksum of the file, as the worker wrote it.
    pub sha256: String,
}

/// How one stretch of a log ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SegmentEnd {
    /// With the last step of the run.
    Finished,
    /// With an error.
    Failed,
    /// On request.
    Cancelled,
    /// Without a word: another start follows, but no end event came before it. The worker
    /// died, or its machine did.
    Interrupted,
    /// It is the last stretch and has no end event yet.
    Open,
}

/// One stretch of a log, from a start event to the next start or to the end of the file.
/// A run that was resumed has several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    /// The step the stretch started at: 0 for a new run, the step of the checkpoint for a
    /// resumed one.
    pub started_at_step: u64,
    /// The device the stretch computed on, as the worker wrote it.
    pub device: String,
    /// The last step the stretch reached.
    pub last_step: u64,
    /// How the stretch ended.
    pub end: SegmentEnd,
}

/// What the event log and the manifest of one run say.
///
/// If a run was resumed from a checkpoint, the steps after the checkpoint that were done
/// before the interruption are done again. Only the values of the last pass count: the
/// first, last and best loss and the number of points are those of the curve as it stands
/// after the last resume. `redone_steps` and `discarded_points` tell what was thrown away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunSummary {
    /// The version of this format.
    pub schema_version: u32,
    /// The name of the run.
    pub run_id: String,
    /// The device of the run, as the manifest names it.
    pub device: String,
    /// The engine of the run, from the manifest.
    pub engine: EngineInfo,
    /// How the run stands.
    pub state: RunState,
    /// Whether the log ends in a line that was cut off. The line is not read.
    pub torn_tail: bool,
    /// Why the run failed, if it did.
    pub failure: Option<Failure>,
    /// The number of steps the recipe plans, if the caller knew the recipe.
    pub planned_steps: Option<u64>,
    /// The number of steps the run reached.
    pub steps_done: u64,
    /// The first point of the loss curve.
    pub first_loss: Option<CurvePoint>,
    /// The last point of the loss curve.
    pub last_loss: Option<CurvePoint>,
    /// The lowest point of the loss curve, the first one if several are equal.
    pub best_loss: Option<CurvePoint>,
    /// The learning rate of the last step.
    pub last_learning_rate: Option<f64>,
    /// The number of points of the loss curve.
    pub loss_points: u64,
    /// The checkpoints the run wrote, in the order of the log.
    pub checkpoints: Vec<CheckpointInfo>,
    /// The stretches of the log, one per start event.
    pub segments: Vec<Segment>,
    /// How often the run was resumed: the number of start events beyond the first. Every
    /// resume follows an interruption, a stretch in `segments` that ended as `Failed`,
    /// `Cancelled` or `Interrupted`.
    pub resumes: u64,
    /// The steps that were done a second time because a resume went back to a checkpoint.
    pub redone_steps: u64,
    /// The points of the curve that a resume made obsolete.
    pub discarded_points: u64,
}
