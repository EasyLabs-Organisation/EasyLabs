//! The protocol between the core and the worker process: one JSON object per line.
//!
//! The core starts the worker, puts it under its cap and only then writes one [`Request`]
//! line to its input. The worker first writes [`WorkerMessage::Hello`], then the answer to
//! the request. A training order is answered with [`WorkerMessage::Event`] lines and, if
//! it cannot go on, one [`WorkerMessage::Failure`]. While it trains, the core may write one
//! [`Control::Cancel`] line; a closed input means the same. An order to evaluate or
//! to merge an adapter is answered with [`WorkerMessage::Progress`] lines while it lasts and
//! then with its one answer. An order to try a model out is answered with
//! [`WorkerMessage::Tried`] lines and one [`WorkerMessage::TriedOut`], and is cancelled in the
//! same way as a training.
//!
//! Every line of the worker is untrusted: the core reads at most [`MAX_JSON_BYTES`] bytes
//! per line with the strict reader of `easylabs-ir`, and checks every value before it
//! writes anything to a run folder.

use crate::{CoreError, Failure, text::clean_text};
pub use crate::{
    evaluate::{EvaluateCheckpoint, EvaluateJob, EvaluationAnswer, PairsAnswer},
    export::{MergeJob, MergedFiles, StagedFile},
    try_out::{
        BEST_CLASSES, BEST_TOKENS, IdChance, TryOutJob, TryOutPiece, TryOutSettings, TryOutStop,
    },
};
use easylabs_api::PortTypes;
use easylabs_ir::{
    BlockId, DatasetManifest, DeviceChoice, EngineInfo, Event, Graph, Limits, MAX_JSON_BYTES,
    NodeId, ParamValue, Recipe, RunFileRecord, SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
    path::PathBuf,
};

/// A block of the project the worker is to read, compile and check: a formula in one file, or
/// the description of `easylabs-blocks`, whose source lies beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockRef {
    /// The block.
    pub id: BlockId,
    /// The path of the file inside the project folder, written with `/`: in the folder
    /// `blocks` of the project or of a run.
    pub file: String,
    /// The SHA-256 checksum the file has to have. A description states the checksum of its
    /// source, so this one pins both files.
    pub sha256: String,
}

/// The weights a run starts from. The core found the files and checked them; the worker
/// checks their checksums again before it reads them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartJob {
    /// The weight file inside the project folder, written with `/`.
    pub file: String,
    /// The SHA-256 checksum the file has to have.
    pub sha256: String,
    /// What the file holds.
    pub kind: StartKind,
}

/// What the weight file of a [`StartJob`] holds, and so how its tensors are named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StartKind {
    /// A checkpoint of a run with the same graph: its tensors have the names of the model.
    Checkpoint,
    /// A published model built like Llama, with the names of the transformers library.
    LlamaModel {
        /// The configuration of the model (`config.json`) inside the project folder,
        /// written with `/`.
        config: String,
        /// The SHA-256 checksum the configuration has to have.
        config_sha256: String,
    },
}

/// An order to check a graph, and with a recipe also its data and the blocks of the recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckRequest {
    /// The project folder.
    pub project: PathBuf,
    /// The limits to check against.
    pub limits: Limits,
    /// The block files of the project the graph or recipe uses.
    pub blocks: Vec<BlockRef>,
    /// The graph.
    pub graph: Graph,
    /// The recipe, if the whole run is to be checked.
    pub recipe: Option<Recipe>,
    /// The dataset of the recipe.
    pub dataset: Option<DatasetManifest>,
    /// The weights the recipe starts from; the check loads them the way a run does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<StartJob>,
}

/// The checkpoint a training order continues from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeFrom {
    /// The file of the reference the run is measured against, for a run on preference pairs:
    /// it is read, never computed again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<RunFileRecord>,
    /// The number of steps the checkpoint holds.
    pub step: u64,
    /// The path of the checkpoint inside the run folder, written with `/`.
    pub file: String,
    /// The SHA-256 checksum the event log recorded for it.
    pub sha256: String,
    /// The loss of the step the checkpoint was written after, as the log recorded it.
    pub loss: Option<f64>,
}

/// An order to train one segment of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainJob {
    /// The project folder.
    pub project: PathBuf,
    /// The folder of the run inside the project, written with `/`: `runs/<run_id>`.
    pub run_folder: String,
    /// The name of the run.
    pub run_id: String,
    /// The fingerprint the copy `recipe.json` of the run has to have.
    pub recipe_sha256: String,
    /// The fingerprint the copy `graph.json` of the run has to have.
    pub graph_sha256: String,
    /// The fingerprint the copy `dataset.json` of the run has to have.
    pub dataset_sha256: String,
    /// The copies of the project blocks the run uses.
    pub blocks: Vec<BlockRef>,
    /// The limits of the run.
    pub limits: Limits,
    /// The folder inside the run folder the worker writes the checkpoints of this segment
    /// to, written with `/`; it exists and is empty. The worker reports each checkpoint by
    /// its file there, `<staging_folder>/step<n>.safetensors`, and a trained adapter as
    /// `<staging_folder>/adapter.safetensors`; only the core gives them their names among the
    /// files of the run.
    pub staging_folder: String,
    /// The checkpoint to continue from; none for a new run.
    pub resume: Option<ResumeFrom>,
    /// The weights the run starts from; none for a run that starts from random numbers and
    /// for a segment that continues from a checkpoint, which holds every number itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<StartJob>,
    /// Stop as if cancelled once this many steps of the run are done; none to train to the
    /// end.
    pub stop_after: Option<u64>,
}

/// What the core asks of a worker: the first line of its input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// The devices of this machine.
    Devices {
        /// The version of the protocol.
        schema_version: u32,
    },
    /// Every block a project can use, with the result of the acceptance check of its own.
    Blocks {
        /// The version of the protocol.
        schema_version: u32,
        /// The project folder; none for the blocks of the engine alone, in which case
        /// `blocks` is empty.
        project: Option<PathBuf>,
        /// The limits to read and check the blocks with.
        limits: Limits,
        /// The formulas in one file of the project. The worker finds the blocks with a
        /// description (`<id>.block.json`) itself.
        blocks: Vec<BlockRef>,
        /// Whether the user allowed the project to run on this machine: only then its
        /// blocks are compiled and checked.
        allowed: bool,
    },
    /// Check a graph or a whole run without training.
    Check {
        /// The version of the protocol.
        schema_version: u32,
        /// What to check.
        check: Box<CheckRequest>,
    },
    /// Train one segment of a run.
    Train {
        /// The version of the protocol.
        schema_version: u32,
        /// The order.
        job: TrainJob,
    },
    /// Evaluate a checkpoint of a run on a split of a dataset, without training.
    Evaluate {
        /// The version of the protocol.
        schema_version: u32,
        /// The order.
        job: EvaluateJob,
    },
    /// Let a checkpoint of a run answer an input, without training.
    TryOut {
        /// The version of the protocol.
        schema_version: u32,
        /// The order.
        job: TryOutJob,
    },
    /// Compute the adapter of a checkpoint into the weights of its model, for an export.
    Merge {
        /// The version of the protocol.
        schema_version: u32,
        /// The order.
        job: MergeJob,
    },
}

/// A line the core may write to a worker that trains or tries a model out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "control", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    /// Stop after the current step, write a checkpoint and report the stop; a worker that
    /// tries a model out stops after the current token.
    Cancel {
        /// The version of the protocol.
        schema_version: u32,
    },
}

/// A device, as the worker reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceSummary {
    /// The kind of device, as a recipe asks for it.
    pub kind: DeviceChoice,
    /// The name of the device for people.
    pub name: String,
    /// Whether two runs with the same seed give the same bits on it.
    pub repeats_exactly: bool,
}

/// One parameter of a block, as the worker reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamSummary {
    /// The name.
    pub name: String,
    /// The kind of value: `int`, `float`, `bool` or `text`.
    pub kind: String,
    /// The value for uses that state none.
    pub default: Option<ParamValue>,
    /// One sentence about it.
    pub summary: String,
}

/// An input or output of a layer, as the worker reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortSummary {
    /// The name.
    pub name: String,
    /// One sentence about it.
    pub summary: String,
    /// Whether an input is fed from the batch field of its name, not wired by the graph.
    pub from_batch: bool,
}

/// What the check of a block showed of its gradient.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientVerdict {
    /// It agrees with a slope that was measured.
    Passed {
        /// At how many random points.
        points: u64,
    },
    /// The kind of block has none.
    NotApplicable,
}

/// What the values of a block were held to in its check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueVerdict {
    /// A second calculation the block states on its own: it computes what it claims.
    Reference,
    /// Its own source computed once more: it computes what its source says. Whether that is
    /// what its title says was not compared.
    Recomputed,
    /// Nothing: it is only consistent.
    ConsistentOnly,
}

/// The state of a block, as the worker reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum BlockVerdict {
    /// It ships with the engine, which was tested with it.
    BuiltIn,
    /// It passed its acceptance check: graphs, recipes and runs can use it.
    Accepted {
        /// What the check showed of its gradient.
        gradient: GradientVerdict,
        /// What its values were held to.
        values: ValueVerdict,
    },
    /// It compiles and its values pass, but nothing could derive it, so its gradient is not
    /// known to be right. It cannot be used.
    GradientUnchecked,
    /// It was read and not run: the user has not allowed the project on this machine.
    NotAllowed,
    /// It is refused; [`BlockSummary::problem`] says why.
    Rejected {
        /// The file the fault is in, inside the project, if it is known.
        file: Option<String>,
        /// The line of the fault, counted from 1.
        line: Option<u32>,
        /// The column of the fault, counted from 1.
        column: Option<u32>,
    },
}

/// What is wrong in the source of a block, as data. The message of a failure is one English
/// sentence; a user interface explains the code instead, in the language of the person and
/// with the values the explanation names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceFault {
    /// The code of whoever found it: the reader of formulas, that of scripts or the
    /// acceptance check.
    pub code: String,
    /// The values by the name they have in the explanation of the code.
    pub values: BTreeMap<String, String>,
}

impl From<easylabs_api::SourceFault> for SourceFault {
    fn from(fault: easylabs_api::SourceFault) -> Self {
        Self {
            code: fault.code,
            values: fault.values,
        }
    }
}

impl From<SourceFault> for easylabs_api::SourceFault {
    fn from(fault: SourceFault) -> Self {
        Self {
            code: fault.code,
            values: fault.values,
        }
    }
}

/// A block, as the worker reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockSummary {
    /// The id of the block.
    pub id: BlockId,
    /// The kind of block, for example `layer`.
    pub kind: String,
    /// A short name.
    pub title: String,
    /// One sentence about it.
    pub summary: String,
    /// What it is written in: `native` for the blocks of the engine, `formula` for the
    /// formula language, `script` for a script.
    pub source: String,
    /// The file of the project that holds its source, or that describes it if the source
    /// was not found; none for a block of the engine.
    pub file: Option<String>,
    /// The block it was copied from as a variant, as its description says.
    pub origin: Option<BlockId>,
    /// The inputs of a layer.
    pub inputs: Vec<PortSummary>,
    /// The outputs of a layer.
    pub outputs: Vec<PortSummary>,
    /// Its state.
    pub verdict: BlockVerdict,
    /// The parameters.
    pub params: Vec<ParamSummary>,
    /// Whether it is a loss that can be used and does not take the right answers every
    /// dataset gives, the numbers of tokens: no run can train with it. `false` also where
    /// only a run can tell.
    #[serde(default)]
    pub refuses_tokens: bool,
    /// Why the block cannot be used; none for one that can.
    pub problem: Option<Failure>,
    /// What is wrong in its source, as data, if the reader of the source or the acceptance
    /// check found it there. The message of the problem says the same.
    pub fault: Option<SourceFault>,
}

/// A matrix of the model an adapter is added to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterMatrix {
    /// Its name in the model, `<node>/<name>`.
    pub parameter: String,
    /// Its inputs.
    pub rows: u64,
    /// Its outputs.
    pub cols: u64,
}

/// What a check worked out about one node of the graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSummary {
    /// The node.
    pub node: NodeId,
    /// The type of every output, by its name.
    pub outputs: PortTypes,
    /// The number of numbers the node holds, those that stay as they are under an adapter
    /// included. A table two nodes use counts at the node that holds it alone, so the numbers
    /// of all nodes together are those of the model.
    pub parameter_count: u64,
}

/// Something that is wrong with a graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphProblem {
    /// Its code, its message and the node it concerns.
    pub failure: Failure,
    /// What it states beside them, by name, as [`PlanError::values`] gives it. With it whoever
    /// shows the problem knows which input or parameter it is about, and can say it in another
    /// language.
    ///
    /// [`PlanError::values`]: easylabs_api::PlanError::values
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
}

/// The result of a check, as the worker reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckSummary {
    /// The number of numbers that train: all of the model, or those of the adapter alone if
    /// the recipe that was checked trains one.
    pub parameter_count: u64,
    /// The number of numbers that stay as they are, if a recipe was checked: the whole model
    /// under an adapter, none otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen_parameter_count: Option<u64>,
    /// The matrices the adapter of the recipe is added to, in the order of the model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adapter_matrices: Vec<AdapterMatrix>,
    /// The type of every output of the graph, for people.
    pub outputs: Vec<String>,
    /// The preference pairs the recipe that was checked trains on, if it trains on pairs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairs: Option<u64>,
    /// The length of a sequence of the data, if a recipe was checked.
    pub sequence_length: Option<u64>,
    /// The size of the training data in bytes, if a recipe was checked.
    pub data_bytes: Option<u64>,
    /// The device the run would compute on, if a recipe was checked.
    pub device: Option<String>,
    /// What is known of the nodes, in the order they are computed. A node is missing if a
    /// problem keeps its types from being known, and at the end of a graph so large that one
    /// line cannot hold all of it ([`CheckSummary::in_one_line`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<NodeSummary>,
    /// Everything that is wrong with the graph, the first problem first, if a graph alone was
    /// checked. A graph with problems cannot run, and its numbers and outputs are those known
    /// so far.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<GraphProblem>,
}

/// What a line with a [`CheckSummary`] holds beside the summary: the name of the message and
/// those of the two lists that are measured one by one.
const AROUND_A_CHECK: usize = 256;

impl CheckSummary {
    /// The summary with as many of its problems and nodes as fit into one line of the protocol
    /// ([`MAX_JSON_BYTES`]): of a graph so large that they do not all fit, the first ones. The
    /// first problem always stays, so that no graph with problems reads as a sound one.
    #[must_use]
    pub fn in_one_line(mut self) -> Self {
        let nodes = std::mem::take(&mut self.nodes);
        let others = self.problems.split_off(self.problems.len().min(1));
        let mut room = MAX_JSON_BYTES.saturating_sub(written_bytes(&self) + AROUND_A_CHECK);
        self.problems.extend(first_ones(others, &mut room));
        self.nodes = first_ones(nodes, &mut room);
        self
    }
}

/// How many bytes `value` takes in a line.
fn written_bytes(value: &impl Serialize) -> usize {
    serde_json::to_string(value).map_or(MAX_JSON_BYTES, |text| text.len())
}

/// The first ones of `items` that fit together into `room` bytes of a line, which then holds
/// what is left of it.
fn first_ones<T: Serialize>(items: Vec<T>, room: &mut usize) -> Vec<T> {
    items
        .into_iter()
        .take_while(|item| {
            // A comma stands between two of them.
            let left = room.checked_sub(written_bytes(item) + 1);
            if let Some(left) = left {
                *room = left;
            }
            left.is_some()
        })
        .collect()
}

/// A line the worker writes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "message", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkerMessage {
    /// The first line of every worker.
    Hello {
        /// The version of the protocol.
        schema_version: u32,
        /// The engine the worker computes with.
        engine: EngineInfo,
    },
    /// An event of the run being trained.
    Event {
        /// The event.
        event: Event,
    },
    /// The worker cannot do what it was asked.
    Failure {
        /// Why.
        failure: Failure,
    },
    /// A temporary file the worker could not remove after it wrote a file of the run being
    /// trained. The file is complete; the core removes the temporary file or reports it.
    LeftOver {
        /// The file that was written, inside the run folder, written with `/`.
        target: String,
        /// The name of the temporary file.
        file: String,
        /// Why it could not be removed.
        reason: String,
    },
    /// The answer to [`Request::Devices`].
    Devices {
        /// The devices.
        devices: Vec<DeviceSummary>,
    },
    /// The answer to [`Request::Blocks`].
    Blocks {
        /// The blocks.
        blocks: Vec<BlockSummary>,
    },
    /// The answer to [`Request::Check`].
    Checked {
        /// The result.
        report: CheckSummary,
    },
    /// How far the worker is with an order that may take long: a sign of life, and the progress
    /// for the user. For a [`Request::Evaluate`] it counts batches, from the moment the model
    /// and the data are ready; for a [`Request::Merge`] the parts of the work.
    Progress {
        /// The parts done.
        done: u64,
        /// The parts there are.
        total: u64,
    },
    /// The answer to [`Request::Evaluate`].
    Evaluated {
        /// The result.
        report: EvaluationAnswer,
    },
    /// A piece of the answer to [`Request::TryOut`].
    Tried {
        /// The piece.
        piece: TryOutPiece,
    },
    /// The answer to [`Request::TryOut`] is over.
    TriedOut {
        /// Why.
        end: TryOutStop,
    },
    /// The answer to [`Request::Merge`].
    Merged {
        /// What the worker wrote.
        files: MergedFiles,
    },
}

/// The cancel line, ready to be written.
pub fn cancel_line() -> String {
    let control = Control::Cancel {
        schema_version: SCHEMA_VERSION,
    };
    let mut line = serde_json::to_string(&control).unwrap_or_default();
    line.push('\n');
    line
}

/// `value` as one line of the protocol, with its line break.
///
/// Refused with [`CoreError::RequestTooLarge`] if the line would be longer than
/// [`MAX_JSON_BYTES`], which the other side reads at most.
pub fn encode_line<T: Serialize>(value: &T) -> Result<String, CoreError> {
    let mut line = serde_json::to_string(value).map_err(|error| CoreError::Invalid {
        what: "the order for the worker".to_owned(),
        reason: error.to_string(),
    })?;
    if line.len() > MAX_JSON_BYTES {
        return Err(CoreError::RequestTooLarge {
            bytes: line.len(),
            limit: MAX_JSON_BYTES,
        });
    }
    line.push('\n');
    Ok(line)
}

/// Reads one line of the protocol with the strict reader: no repeated key, no unknown
/// field, no value of the wrong kind. The error is a sentence for a message, cleaned of
/// control characters and shortened: the reader names what it found in the line.
pub fn decode_line<T: DeserializeOwned>(line: &[u8]) -> Result<T, String> {
    let shown = |error: &dyn std::fmt::Display| clean_text(&error.to_string(), false, 4_096);
    let value = easylabs_ir::parse(line).map_err(|error| shown(&error))?;
    if !value.is_object() {
        return Err("expected an object with named fields".to_owned());
    }
    T::deserialize(&value).map_err(|error| shown(&error))
}

/// What [`read_line_bounded`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineRead {
    /// A line, without its line break.
    Line(Vec<u8>),
    /// A line longer than the limit; the bytes read of it are dropped.
    TooLong,
    /// The end of the input. `partial` says whether bytes without a line break came last.
    End {
        /// Whether the input ended in the middle of a line.
        partial: bool,
    },
}

/// Reads one line of at most `max_bytes` bytes from `reader`, never holding more than that
/// in memory.
pub fn read_line_bounded(reader: &mut impl BufRead, max_bytes: usize) -> io::Result<LineRead> {
    let mut line = Vec::new();
    // Interruptions in a row, without anything read in between; at most
    // `MAX_INTERRUPTIONS` are tried again.
    let mut interrupted = 0_u32;
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error)
                if error.kind() == io::ErrorKind::Interrupted
                    && interrupted < easylabs_ir::MAX_INTERRUPTIONS =>
            {
                interrupted += 1;
                continue;
            }
            Err(error) => return Err(error),
        };
        interrupted = 0;
        if available.is_empty() {
            return Ok(LineRead::End {
                partial: !line.is_empty(),
            });
        }
        let (piece, used, complete) = match available.iter().position(|byte| *byte == b'\n') {
            Some(end) => (&available[..end], end + 1, true),
            None => (available, available.len(), false),
        };
        if line.len() + piece.len() > max_bytes {
            reader.consume(used);
            return Ok(LineRead::TooLong);
        }
        line.extend_from_slice(piece);
        reader.consume(used);
        if complete {
            return Ok(LineRead::Line(line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CheckSummary, GraphProblem, NodeSummary, WorkerMessage, decode_line, encode_line};
    use crate::Failure;
    use easylabs_ir::{DType, Dim, MAX_JSON_BYTES, NodeId, TensorType};
    use std::collections::BTreeMap;

    /// The summary of a check that knows `nodes` nodes with `outputs` outputs each and found
    /// `problems` problems whose messages have `bytes` bytes.
    fn summary(nodes: usize, outputs: usize, problems: usize, bytes: usize) -> CheckSummary {
        let kind = TensorType {
            dtype: DType::F32,
            shape: vec![
                Dim::Symbol("batch".to_owned()),
                Dim::Fixed(16),
                Dim::Fixed(32),
            ],
        };
        let known = |index: usize| NodeSummary {
            node: NodeId::new(format!("node{index}")),
            outputs: (0..outputs)
                .map(|output| (format!("out{output}"), kind.clone()))
                .collect(),
            parameter_count: 8_192,
        };
        let problem = |index: usize| GraphProblem {
            failure: Failure {
                node: Some(NodeId::new(format!("broken{index}"))),
                // Line breaks take two bytes in a line, so a message can double.
                ..Failure::new("EL-API-232", "\n".repeat(bytes))
            },
            values: BTreeMap::from([("input".to_owned(), "x".to_owned())]),
        };
        CheckSummary {
            parameter_count: 8_192,
            frozen_parameter_count: None,
            adapter_matrices: Vec::new(),
            pairs: None,
            outputs: vec![kind.to_string()],
            sequence_length: None,
            data_bytes: None,
            device: None,
            nodes: (0..nodes).map(known).collect(),
            problems: (0..problems).map(problem).collect(),
        }
    }

    #[test]
    fn what_a_check_knows_of_a_node_crosses_as_it_is() {
        let report = summary(1, 1, 1, 0);
        let message = WorkerMessage::Checked {
            report: report.clone(),
        };
        let line = encode_line(&message).unwrap();
        for part in [
            r#""nodes":[{"node":"node0","outputs":{"out0":{"dtype":"f32","shape":["batch",16,32]}},"parameter_count":8192}]"#,
            r#""values":{"input":"x"}"#,
        ] {
            assert!(line.contains(part), "{line}");
        }
        let read: WorkerMessage = decode_line(line.trim_end().as_bytes()).unwrap();
        assert_eq!(read, message);
        assert_eq!(report.clone().in_one_line(), report);
    }

    #[test]
    fn a_node_or_a_problem_with_a_field_nobody_knows_is_refused() {
        let message = WorkerMessage::Checked {
            report: summary(1, 1, 1, 0),
        };
        let line = encode_line(&message).unwrap();
        for (before, after) in [
            (r#""node":"node0""#, r#""node":"node0","more":1"#),
            (r#""values":{"#, r#""more":1,"values":{"#),
            (r#""dtype":"f32""#, r#""dtype":"f32","more":1"#),
        ] {
            let changed = line.replace(before, after);
            assert_ne!(changed, line, "{before}");
            let read = decode_line::<WorkerMessage>(changed.trim_end().as_bytes());
            assert!(read.unwrap_err().contains("more"), "{after}");
        }
    }

    #[test]
    fn a_check_of_a_graph_of_any_size_fits_into_one_line() {
        for (nodes, outputs, problems, bytes) in [
            (20_000, 1, 0, 0),
            (3, 6_000, 0, 0),
            (0, 0, 20_000, 0),
            (20_000, 1, 20_000, 10),
            (20_000, 1, 200, 8_192),
        ] {
            let what = format!("{nodes} nodes, {outputs} outputs, {problems} problems of {bytes}");
            let whole = summary(nodes, outputs, problems, bytes);
            let cut = whole.clone().in_one_line();
            let line = encode_line(&WorkerMessage::Checked {
                report: cut.clone(),
            });
            assert!(line.is_ok(), "{what}: {line:?}");
            // What is left is the beginning of each list, and nothing else is lost.
            assert!(whole.nodes.starts_with(&cut.nodes), "{what}");
            assert!(whole.problems.starts_with(&cut.problems), "{what}");
            assert_eq!(cut.problems.is_empty(), problems == 0, "{what}");
            let shorter = CheckSummary {
                nodes: whole.nodes.clone(),
                problems: whole.problems.clone(),
                ..cut.clone()
            };
            assert_eq!(shorter, whole, "{what}");
            assert!(
                line.unwrap().len() > MAX_JSON_BYTES / 2,
                "{what}: more would have fitted"
            );
        }
    }

    #[test]
    fn a_graph_with_a_problem_never_reads_as_a_sound_one() {
        // Outputs that fill the line on their own: the first problem stays all the same, and
        // whoever writes the line learns that it is too long.
        let mut full = summary(1, 1, 2, 0);
        full.outputs = vec!["f32[1]".to_owned(); MAX_JSON_BYTES / 8];
        let cut = full.clone().in_one_line();
        assert_eq!(cut.problems, full.problems[..1]);
        assert!(cut.nodes.is_empty());
    }
}
