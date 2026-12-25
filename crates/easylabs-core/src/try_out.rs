//! Trying a trained model out: an input goes in, and the model of a run answers with the
//! tokens that follow or with the classes it finds.
//!
//! Nothing is trained and nothing of the run changes: the core only reads the run folder (no
//! lock is taken, since taking one could create the lock file), and the worker gets an order
//! without a folder to write to. Only a state the run proves is tried out: a checkpoint its
//! event log records, with the checksum the log records, read from a run whose copies match
//! its manifest.
//!
//! The input is checked before a worker starts: that it is not empty, that the model knows
//! everything in it, that it is not longer than the model reads, that the checkpoint exists
//! and belongs to the graph of the run, and that the settings are in their ranges. What
//! the tokens stand for comes from the run's own copy of its dataset ([`TryOutInput`]).
//!
//! The answer comes piece by piece as [`JobMessage::Output`](crate::JobMessage::Output). The
//! worker sends numbers only; the core checks each piece and puts the texts in. With the
//! settings of [`TryOutSettings::default`] the most likely token is always taken, so the
//! same input and the same checkpoint give the same answer; so does any other setting with
//! the same seed.

use crate::{
    CoreError, JobHandle, Project, RunDetail,
    evaluate::{
        checkpoints_of, evaluation_limits, open_checkpoint, refuse_gpu_when_read_only, run_blocks,
    },
    job::JobRun,
    protocol::{BlockRef, EvaluateCheckpoint, LineRead, read_line_bounded},
    run_folder::run_folder,
    service::Core,
    text::{clean_text, shown},
    tokens::{AnswerText, Tokens},
    try_job::{self, TryPlan},
};
use easylabs_decode::ParamRange;
use easylabs_ir::{
    ClassName, DatasetFormat, DatasetManifest, DatasetSplit, Graph, JsonFile, Limits,
    MAX_JSON_BYTES, ParamValue, printable, read_in_project,
};
use easylabs_weights::{WeightLimits, WeightsError, WeightsReader};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io::BufReader, path::PathBuf};

/// The most tokens one answer may have.
pub const MAX_TRY_OUT_LENGTH: u32 = 2_048;
/// How many of the most likely tokens of a position the worker names.
pub const BEST_TOKENS: usize = 8;
/// How many of the most likely classes the worker names.
pub const BEST_CLASSES: usize = 32;
/// The most examples an input can be chosen from.
const MAX_EXAMPLES: usize = 8;
/// How many entries of the split are looked at for them.
const EXAMPLES_READ: usize = 64;
/// The split the examples come from: data the run was not trained on.
const EXAMPLE_SPLIT: &str = "validation";
/// The block the data is fed into, and its parameters.
const TOKEN_INPUT: &str = "std.input_ids";
const VOCAB: &str = "vocab";
const CONTEXT: &str = "context";
/// The copies in a run folder.
const GRAPH_COPY: &str = "graph.json";
const DATASET_COPY: &str = "dataset.json";
/// How many names an error lists.
const MAX_LISTED: usize = 16;

/// How the tokens of an answer are chosen, and how many there are. The names are those of
/// the parameters of the sampler blocks (`easylabs-decode`). An answer with classes uses
/// none of them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TryOutSettings {
    /// How evenly the next token is drawn; 0 always takes the most likely one.
    pub temperature: f64,
    /// How many of the most likely tokens are left to draw from; 0 leaves all.
    pub top_k: u64,
    /// The share the most likely tokens left to draw from reach together; 1 leaves all.
    pub top_p: f64,
    /// By how much a token already in view becomes less likely; 1 is off.
    pub penalty: f64,
    /// The number of tokens the answer has, 1 to [`MAX_TRY_OUT_LENGTH`].
    pub length: u32,
    /// The seed of the random numbers; with a temperature of 0 none is drawn.
    pub seed: u64,
}

impl Default for TryOutSettings {
    /// The most likely token every time, 64 of them.
    fn default() -> Self {
        Self {
            temperature: 0.0,
            top_k: 0,
            top_p: 1.0,
            penalty: 1.0,
            length: 64,
            seed: 0,
        }
    }
}

impl TryOutSettings {
    /// Refuses a setting outside its range, with the range.
    pub fn check(&self) -> Result<(), TryOutError> {
        for (range, value) in [
            (ParamRange::TEMPERATURE, self.temperature),
            (ParamRange::TOP_K, self.top_k as f64),
            (ParamRange::TOP_P, self.top_p),
            (ParamRange::REPETITION_PENALTY, self.penalty),
        ] {
            if !range.contains(value) {
                return Err(TryOutError::Setting {
                    name: range.name,
                    value: value.to_string(),
                    range: range.describe(),
                });
            }
        }
        if self.length == 0 || self.length > MAX_TRY_OUT_LENGTH {
            return Err(TryOutError::Setting {
                name: "length",
                value: self.length.to_string(),
                range: format!("from 1 up to {MAX_TRY_OUT_LENGTH}, whole numbers only"),
            });
        }
        Ok(())
    }
}

/// An order to try a checkpoint of a run out on one input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TryOutJob {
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
    /// The copies of the project blocks the run uses.
    pub blocks: Vec<BlockRef>,
    /// The limits of the order.
    pub limits: Limits,
    /// The checkpoint to try out.
    pub checkpoint: EvaluateCheckpoint,
    /// The input as token ids: at least one, at most as many as the model reads.
    pub ids: Vec<u32>,
    /// Whether the dataset of the run names classes: then the answer is the classes of the
    /// last position, also if there are as many of them as tokens.
    pub classes: bool,
    /// How the answer is chosen.
    pub settings: TryOutSettings,
}

/// A token or a class and how likely the model finds it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdChance {
    /// The token id or the number of the class.
    pub id: u32,
    /// The probability under the model, between 0 and 1.
    pub probability: f64,
}

/// A piece of an answer, as the worker reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TryOutPiece {
    /// An earlier revision of the built-in blocks wrote the checkpoint, so the answer may
    /// differ from that of the model then. It comes before the answer, and only then.
    EarlierBlocks {
        /// The revision that wrote the checkpoint, from 1 on.
        written: u32,
        /// The revision the worker computes with, a later one.
        current: u32,
    },
    /// Which revision of the built-in blocks wrote the checkpoint cannot be told. It comes
    /// before the answer, and never together with [`EarlierBlocks`](Self::EarlierBlocks).
    UnknownBlocks {
        /// The revision the worker computes with, from 1 on.
        current: u32,
    },
    /// The next token of the answer.
    Token {
        /// Its place in the answer, counted from 0.
        index: u32,
        /// The token id.
        id: u32,
        /// The probability of the token under the model, before a setting changed it.
        probability: f64,
        /// The most likely tokens of the position, the likeliest first, at most
        /// [`BEST_TOKENS`].
        best: Vec<IdChance>,
    },
    /// The classes the model finds, the whole answer.
    Classes {
        /// How many classes the model tells apart.
        count: u32,
        /// The most likely ones, the likeliest first, at most [`BEST_CLASSES`].
        best: Vec<IdChance>,
    },
}

/// Why the worker ended an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TryOutStop {
    /// The answer has as many tokens as it was to have.
    Length,
    /// The model answered with classes; there is nothing after them.
    Answered,
    /// The core asked it to stop.
    Cancelled,
}

/// Which checkpoint of a run answers which input, and how.
#[derive(Debug, Clone, PartialEq)]
pub struct TryOutOptions {
    /// The checkpoint, by its file as the log records it
    /// (`checkpoints/part1/step30.safetensors`) or by the number of its steps (`30`); the
    /// last checkpoint of the run if none.
    pub checkpoint: Option<String>,
    /// The input, written as [`TryOutModel::input`] says.
    pub input: String,
    /// How the answer is chosen.
    pub settings: TryOutSettings,
}

impl TryOutOptions {
    /// `input` for the last checkpoint, with the settings of [`TryOutSettings::default`].
    pub fn input(input: &str) -> Self {
        Self {
            checkpoint: None,
            input: input.to_owned(),
            settings: TryOutSettings::default(),
        }
    }
}

/// How an input for a model is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TryOutInput {
    /// Any text; the model reads it byte by byte.
    Text,
    /// These characters, one token each, in the order of their ids.
    Characters {
        /// The characters.
        known: Vec<String>,
    },
    /// These names, with spaces between them, in the order of their ids.
    Names {
        /// The names.
        known: Vec<String>,
    },
    /// Whole numbers from 0 up to, but not with, `count`, with spaces or commas between
    /// them: the dataset does not say what its token ids stand for.
    Numbers {
        /// The number of ids the model knows.
        count: u32,
    },
}

/// A checkpoint of a run that can be tried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryOutCheckpoint {
    /// Its name: the file inside the run folder, as the log records it.
    pub name: String,
    /// The number of steps it holds.
    pub step: u64,
}

/// An input to choose, taken from data the run was not trained on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryOutExample {
    /// The input.
    pub input: String,
    /// The right answer: the class, or the token that follows; none for plain text.
    pub answer: Option<ClassName>,
}

/// What the model of a run takes as an input and what it answers with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryOutModel {
    /// The run.
    pub run_id: String,
    /// The checkpoints the log of the run records, the last one last. Without one there is
    /// nothing to try out yet.
    pub checkpoints: Vec<TryOutCheckpoint>,
    /// How an input is written.
    pub input: TryOutInput,
    /// The most tokens an input may have.
    pub context: usize,
    /// The names of the classes the model tells apart; empty if it answers with tokens, or
    /// if the dataset does not name them.
    pub classes: Vec<ClassName>,
    /// Inputs to choose from. Empty if the dataset has no part `validation`, or if that
    /// part is no longer the file the run recorded.
    pub examples: Vec<TryOutExample>,
}

/// A token or a class of an answer, with its name.
#[derive(Debug, Clone, PartialEq)]
pub struct TryOutChance {
    /// The token id or the number of the class.
    pub id: u32,
    /// The name, ready to be shown: of a class as the dataset gives it, of a token the same
    /// in every language. An id without a name shows as its number.
    pub name: ClassName,
    /// The probability under the model, between 0 and 1.
    pub probability: f64,
}

/// Why an answer ended by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TryOutReason {
    /// It has as many tokens as the settings ask for.
    Length,
    /// The model answered with classes; there is nothing after them.
    Answered,
}

/// A piece of the answer of a model.
#[derive(Debug, Clone, PartialEq)]
pub enum TryOutOutput {
    /// An earlier revision of the built-in blocks wrote the checkpoint. Some of them compute
    /// differently now, so the answer may differ from the one the model gave then. If it
    /// comes, it comes before the answer.
    EarlierBlocks {
        /// The revision that wrote the checkpoint.
        written: u32,
        /// The revision that computes the answer.
        current: u32,
    },
    /// Which revision of the built-in blocks wrote the checkpoint cannot be told, for example
    /// because a later version of EasyLabs did. So the answer may differ from the one the
    /// model gave then. If it comes, it comes before the answer and instead of
    /// [`EarlierBlocks`](Self::EarlierBlocks).
    UnknownBlocks {
        /// The revision that computes the answer.
        current: u32,
    },
    /// The next token.
    Token {
        /// Its place in the answer, counted from 0.
        index: u32,
        /// The text that became complete with it; the texts of all tokens put together are
        /// the answer. Empty while a character spread over several tokens is not complete.
        text: String,
        /// The token that was chosen.
        chosen: TryOutChance,
        /// The most likely tokens of the position, the likeliest first.
        best: Vec<TryOutChance>,
    },
    /// The classes the model finds for the input: the whole answer.
    Classes {
        /// How many classes the model tells apart; `best` may name fewer.
        count: u32,
        /// The most likely ones, the likeliest first.
        best: Vec<TryOutChance>,
    },
    /// The answer is complete. Nothing but the end of the job follows. A job that was
    /// cancelled or failed has no such piece; its end says why.
    End {
        /// Why it ended.
        reason: TryOutReason,
    },
}

/// Why a model cannot be tried out as asked. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TryOutError {
    /// The input holds nothing the model could read.
    #[error("the input is empty; the model needs at least one entry to continue")]
    Empty,
    /// The input holds something the model does not know.
    #[error("the model does not know \"{found}\" at place {place} of the input; it knows: {known}")]
    Unknown {
        /// What it holds there.
        found: String,
        /// The place, counted from 1: characters, names or numbers.
        place: usize,
        /// What the model knows.
        known: String,
    },
    /// The input has more tokens than the model reads.
    #[error("the input has {tokens} tokens, the model reads at most {limit}")]
    TooLong {
        /// The tokens it has; plain text has one per byte.
        tokens: usize,
        /// The most the model reads.
        limit: usize,
    },
    /// The run has no checkpoint, or none of the name asked for.
    #[error("{}", no_checkpoint_text(.run, .asked, .known))]
    NoCheckpoint {
        /// The run.
        run: String,
        /// The checkpoint asked for; none for the last one.
        asked: Option<String>,
        /// The checkpoints it has.
        known: String,
    },
    /// The checkpoint holds weights for a node the graph of the run does not have.
    #[error(
        "the checkpoint \"{checkpoint}\" does not belong to the graph of the run: it holds \
         \"{tensor}\", and the graph has no such node"
    )]
    OtherGraph {
        /// The checkpoint.
        checkpoint: String,
        /// The name of the tensor.
        tensor: String,
    },
    /// A setting is outside its range.
    #[error("the setting \"{name}\" is {value}; it takes a number {range}")]
    Setting {
        /// The setting, by the name of its field.
        name: &'static str,
        /// The value.
        value: String,
        /// The range in words.
        range: String,
    },
    /// The graph of the run has no input for tokens that the core can fill.
    #[error("the graph of the run cannot be given an input: {detail}")]
    NoTokenInput {
        /// What is missing.
        detail: String,
    },
    /// The checkpoint is no weight file under the limits in effect. The code is the one of
    /// the [`WeightsError`].
    #[error(transparent)]
    Weights(#[from] WeightsError),
}

fn no_checkpoint_text(run: &str, asked: &Option<String>, known: &str) -> String {
    match asked {
        Some(asked) => format!(
            "the log of the run \"{run}\" records no checkpoint \"{asked}\"; it records: {known}"
        ),
        None => format!(
            "the run \"{run}\" has no checkpoint yet; it writes one every few steps and at \
             its end"
        ),
    }
}

impl TryOutError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Empty => "EL-CORE-141",
            Self::Unknown { .. } => "EL-CORE-142",
            Self::TooLong { .. } => "EL-CORE-143",
            Self::NoCheckpoint { .. } => "EL-CORE-144",
            Self::OtherGraph { .. } => "EL-CORE-145",
            Self::Setting { .. } => "EL-CORE-146",
            Self::NoTokenInput { .. } => "EL-CORE-147",
            Self::Weights(error) => error.code(),
        }
    }

    /// Every text of the error that may hold what a user, a file or a request says.
    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::Unknown { found, known, .. } => vec![found, known],
            Self::NoCheckpoint { run, asked, known } => {
                let mut texts = vec![run, known];
                texts.extend(asked);
                texts
            }
            Self::OtherGraph { checkpoint, tensor } => vec![checkpoint, tensor],
            Self::Setting { value, range, .. } => vec![value, range],
            Self::NoTokenInput { detail } => vec![detail],
            Self::Empty | Self::TooLong { .. } | Self::Weights(_) => Vec::new(),
        }
    }
}

impl Core {
    /// What the model of the run `run_id` of `project` takes as an input and answers with,
    /// with its checkpoints and inputs to choose from. No worker starts.
    ///
    /// The part of the dataset the examples come from is read to its end once to check its
    /// checksum, so this belongs in a background task.
    pub fn try_out_model(&self, project: &Project, run_id: &str) -> Result<TryOutModel, CoreError> {
        let model = self
            .model_of(project, run_id)
            .map_err(self.within(project))?;
        Ok(TryOutModel {
            run_id: run_id.to_owned(),
            checkpoints: model
                .checkpoints
                .iter()
                .map(|checkpoint| TryOutCheckpoint {
                    name: checkpoint.file.clone(),
                    step: checkpoint.step,
                })
                .collect(),
            examples: examples(&model),
            input: shown_input(model.tokens.input),
            context: model.context,
            classes: model.dataset.classes,
        })
    }

    /// Lets a checkpoint of the run `run_id` of `project` answer an input, as the module
    /// text describes. Everything that can be said about the input is checked before this
    /// returns; the worker starts on the thread of the job.
    ///
    /// The job reports the answer as [`JobMessage::Output`](crate::JobMessage::Output) and
    /// ends as finished once it is complete. [`JobHandle::cancel`] stops it at any time.
    pub fn try_out(
        &self,
        project: &Project,
        run_id: &str,
        options: &TryOutOptions,
    ) -> Result<JobHandle, CoreError> {
        self.try_out_in(project, run_id, options)
            .map_err(self.within(project))
    }

    fn try_out_in(
        &self,
        project: &Project,
        run_id: &str,
        options: &TryOutOptions,
    ) -> Result<JobHandle, CoreError> {
        options.settings.check()?;
        let model = self.model_of(project, run_id)?;
        let ids = model.tokens.read(&options.input, model.context)?;
        let checkpoint = chosen(&model.checkpoints, run_id, options.checkpoint.as_deref())?;
        refuse_gpu_when_read_only(&model.project, &model.detail.recipe)?;
        let root = &model.project.folder;
        let folder = run_folder(run_id);
        check_belongs(&model, &folder, checkpoint)?;
        let manifest = &model.detail.manifest;
        let job = TryOutJob {
            project: root.clone(),
            run_folder: folder.clone(),
            run_id: run_id.to_owned(),
            recipe_sha256: manifest.recipe_sha256.clone(),
            graph_sha256: manifest.graph_sha256.clone(),
            blocks: run_blocks(&model.project, manifest, &folder)?,
            limits: model.limits,
            checkpoint: checkpoint.clone(),
            ids,
            classes: !model.dataset.classes.is_empty(),
            settings: options.settings,
        };
        let run = JobRun {
            run_id: run_id.to_owned(),
            steps: model.detail.recipe.steps,
            recorded_device: None,
            log: root.join(&folder).join("events.jsonl"),
            machine: None,
        };
        let plan = TryPlan {
            job,
            tokens: model.tokens,
            classes: model.dataset.classes,
        };
        let settings = self.worker_settings().clone();
        Ok(self.run_job(run, move |inputs, readers, feed| {
            try_job::run(plan, &settings, &inputs, readers, feed)
        }))
    }

    /// Reads what the run `run_id` of `project` says about its model.
    fn model_of(&self, project: &Project, run_id: &str) -> Result<ModelOfRun, CoreError> {
        let project = self.open_project(&project.folder)?;
        let detail = self.run_detail(&project, run_id)?;
        let checkpoints = checkpoints_of(self, &project, run_id)?;
        let limits = evaluation_limits(self, &project);
        let folder = run_folder(run_id);
        let read = |name: &str| {
            read_in_project(
                &project.folder,
                &format!("{folder}/{name}"),
                limits.graph.max_text_bytes,
                limits.files.max_file_bytes,
            )
        };
        let graph = Graph::from_json(&read(GRAPH_COPY)?)?;
        let mut dataset = DatasetManifest::from_json(&read(DATASET_COPY)?)?;
        dataset.check(&limits)?;
        for class in &mut dataset.classes {
            class.en = shown(&class.en);
            class.de = shown(&class.de);
        }
        let (count, context) = token_input(&graph)?;
        // Preference pairs are text in JSON Lines: they reached the model byte by byte.
        let read = DatasetManifest {
            format: match detail.recipe.preference {
                Some(_) => DatasetFormat::Text,
                None => dataset.format,
            },
            ..dataset.clone()
        };
        Ok(ModelOfRun {
            tokens: Tokens::of(&read, count),
            project,
            detail,
            checkpoints,
            limits,
            graph,
            dataset,
            context,
        })
    }
}

/// What a run says about its model.
#[derive(Debug)]
struct ModelOfRun {
    project: Project,
    detail: RunDetail,
    checkpoints: Vec<EvaluateCheckpoint>,
    limits: Limits,
    graph: Graph,
    dataset: DatasetManifest,
    tokens: Tokens,
    /// The most tokens the model reads.
    context: usize,
}

/// The number of token ids and the longest input the one token input of `graph` states.
fn token_input(graph: &Graph) -> Result<(u32, usize), TryOutError> {
    let refused = |detail: String| TryOutError::NoTokenInput { detail };
    let inputs: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| node.block.as_str() == TOKEN_INPUT)
        .collect();
    let [node] = inputs.as_slice() else {
        return Err(refused(format!(
            "it has {} nodes of the block {TOKEN_INPUT}, exactly one is needed",
            inputs.len()
        )));
    };
    let whole = |name: &str| match node.params.get(name) {
        Some(ParamValue::Int(value)) if *value > 0 => Ok(*value),
        _ => Err(refused(format!(
            "the parameter \"{name}\" of the node \"{}\" has to be a whole number above 0",
            node.id
        ))),
    };
    let too_large = |name: &str| refused(format!("the parameter \"{name}\" is too large"));
    Ok((
        u32::try_from(whole(VOCAB)?).map_err(|_| too_large(VOCAB))?,
        usize::try_from(whole(CONTEXT)?).map_err(|_| too_large(CONTEXT))?,
    ))
}

/// The checkpoint called `asked` among `checkpoints` of the run `run`, or the last one.
fn chosen<'a>(
    checkpoints: &'a [EvaluateCheckpoint],
    run: &str,
    asked: Option<&str>,
) -> Result<&'a EvaluateCheckpoint, TryOutError> {
    let step = asked.and_then(|asked| asked.parse::<u64>().ok());
    let found = match asked {
        None => checkpoints.last(),
        Some(asked) => checkpoints
            .iter()
            .rev()
            .find(|checkpoint| checkpoint.file == asked || Some(checkpoint.step) == step),
    };
    found.ok_or_else(|| {
        let mut known: Vec<&str> = checkpoints
            .iter()
            .rev()
            .take(MAX_LISTED)
            .map(|checkpoint| checkpoint.file.as_str())
            .collect();
        if checkpoints.len() > known.len() {
            known.push("...");
        }
        TryOutError::NoCheckpoint {
            run: run.to_owned(),
            // Without any checkpoint it makes no difference which one was asked for.
            asked: asked
                .filter(|_| !checkpoints.is_empty())
                .map(|asked| clean_text(asked, false, 256)),
            known: known.join(", "),
        }
    })
}

/// Checks that `checkpoint` is the file the log records, that every weight in it belongs to
/// a node of the graph of the run, those of the adapter it trained included. Only the header of
/// the weights is looked at; whether they fill the whole model is checked by the worker.
fn check_belongs(
    model: &ModelOfRun,
    folder: &str,
    checkpoint: &EvaluateCheckpoint,
) -> Result<(), CoreError> {
    let limits = &model.limits;
    let Some(file) = open_checkpoint(&model.project.folder, folder, checkpoint, limits)? else {
        return Ok(());
    };
    let reader = WeightsReader::new(file.into_file(), &WeightLimits::for_profile(limits))
        .map_err(TryOutError::from)?;
    let nodes: BTreeSet<&str> = model
        .graph
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    for tensor in reader.header().tensors() {
        let name = tensor.name();
        // What a block keeps between steps, such as a moment of the optimizer.
        if name.starts_with("state:") {
            continue;
        }
        // `lora:<node>/<name>:a` belongs to the matrix it adapts, in a run that trained one.
        let of_model = match name.strip_prefix("lora:") {
            Some(adapted) if model.detail.recipe.adapter.is_some() => adapted,
            _ => name,
        };
        let node = of_model.split_once('/').map_or(name, |(node, _)| node);
        if !nodes.contains(node) {
            return Err(TryOutError::OtherGraph {
                checkpoint: checkpoint.file.clone(),
                tensor: clean_text(name, false, 256),
            }
            .into());
        }
    }
    Ok(())
}

/// Inputs from the part `validation` of the dataset of the run. They are an offer: without
/// that part, or if its file is not the one the run recorded, there are none.
fn examples(model: &ModelOfRun) -> Vec<TryOutExample> {
    let limits = &model.limits;
    let split =
        model.dataset.splits.iter().find(|split| {
            split.name == EXAMPLE_SPLIT && split.bytes <= limits.files.max_file_bytes
        });
    let Some(split) = split else {
        return Vec::new();
    };
    let lines = first_lines(split, model);
    let found = lines
        .iter()
        .filter_map(|line| match model.dataset.format {
            _ if model.detail.recipe.preference.is_some() => pair_example(line, model.context),
            DatasetFormat::Text => text_example(line, model.context),
            DatasetFormat::JsonLines => row_example(line, model),
        })
        .collect();
    spread(found)
}

/// `input` as it is passed on to be shown: what a user could not see is written as an
/// escape.
fn shown_input(input: TryOutInput) -> TryOutInput {
    let entries = |known: Vec<String>| {
        known
            .into_iter()
            .map(|entry| match entry.as_str() {
                "\n" | "\t" => entry,
                _ => printable(&entry),
            })
            .collect()
    };
    match input {
        TryOutInput::Characters { known } => TryOutInput::Characters {
            known: entries(known),
        },
        TryOutInput::Names { known } => TryOutInput::Names {
            known: entries(known),
        },
        other => other,
    }
}

/// The first lines of the file of `split`, none if it is not the file the run recorded.
fn first_lines(split: &DatasetSplit, model: &ModelOfRun) -> Vec<Vec<u8>> {
    let Ok(file) = split.open_verified(&model.project.folder, &model.limits) else {
        return Vec::new();
    };
    let mut reader = BufReader::new(file);
    let mut lines = Vec::new();
    while lines.len() < EXAMPLES_READ {
        match read_line_bounded(&mut reader, MAX_JSON_BYTES) {
            Ok(LineRead::Line(line)) => lines.push(line),
            _ => break,
        }
    }
    lines
}

/// The beginning of a line of plain text, at most half as long as the model reads, so that
/// it goes on from there. It ends within a word only if there is no whole one before. None
/// for a blank line or one with characters that hide text.
fn text_example(line: &[u8], context: usize) -> Option<TryOutExample> {
    let line = std::str::from_utf8(line).ok()?.trim();
    let mut end = (context / 2).max(1).min(line.len());
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    let (mut input, rest) = line.split_at_checked(end)?;
    let within_a_word = !rest.is_empty()
        && !rest.starts_with(char::is_whitespace)
        && !input.ends_with(char::is_whitespace);
    if within_a_word && let Some((words, _)) = input.rsplit_once(char::is_whitespace) {
        input = words.trim_end();
    }
    let plain = clean_text(input, false, usize::MAX) == input;
    (plain && !input.is_empty()).then(|| TryOutExample {
        input: input.to_owned(),
        answer: None,
    })
}

/// The beginning of the prompt of a preference pair, as [`text_example`] cuts it.
fn pair_example(line: &[u8], context: usize) -> Option<TryOutExample> {
    let pair = easylabs_ir::parse(line).ok()?;
    let prompt = pair.get("prompt")?.as_str()?;
    text_example(prompt.lines().next()?.as_bytes(), context)
}

/// The ids of an example as an input, with the target of its last position as the answer.
fn row_example(line: &[u8], model: &ModelOfRun) -> Option<TryOutExample> {
    let row = easylabs_ir::parse(line).ok()?;
    let numbers = |field: &str| {
        row.get(field)?
            .as_array()?
            .iter()
            .map(|value| u32::try_from(value.as_u64()?).ok())
            .collect::<Option<Vec<u32>>>()
    };
    let ids = numbers("ids")?;
    if ids.is_empty() || ids.len() > model.context {
        return None;
    }
    let input = model.tokens.write(&ids)?;
    if clean_text(&input, true, usize::MAX) != input {
        return None;
    }
    let answer = numbers("target").and_then(|target| target.last().copied());
    Some(TryOutExample {
        input,
        answer: answer.map(|answer| {
            if model.dataset.classes.is_empty() {
                same(model.tokens.name(answer))
            } else {
                class_name(&model.dataset.classes, answer)
            }
        }),
    })
}

/// At most [`MAX_EXAMPLES`] of `found`, in their order: first one for every answer there
/// is, then the others.
fn spread(found: Vec<TryOutExample>) -> Vec<TryOutExample> {
    let mut taken: Vec<usize> = Vec::new();
    for fresh in [true, false] {
        for (index, example) in found.iter().enumerate() {
            if taken.len() >= MAX_EXAMPLES {
                break;
            }
            let known = taken
                .iter()
                .filter_map(|taken| found.get(*taken))
                .any(|taken| taken.answer == example.answer);
            if !taken.contains(&index) && !(fresh && known) {
                taken.push(index);
            }
        }
    }
    found
        .into_iter()
        .enumerate()
        .filter(|(index, _)| taken.contains(index))
        .map(|(_, example)| example)
        .collect()
}

/// A name that is the same in every language.
fn same(name: String) -> ClassName {
    ClassName {
        en: name.clone(),
        de: name,
    }
}

/// The name of the class `id`, or its number if the dataset gives it none.
fn class_name(classes: &[ClassName], id: u32) -> ClassName {
    usize::try_from(id)
        .ok()
        .and_then(|index| classes.get(index))
        .cloned()
        .unwrap_or_else(|| same(id.to_string()))
}

/// The answer of a worker, checked piece by piece: its lines are untrusted.
#[derive(Debug)]
pub(crate) struct Answer {
    tokens: Tokens,
    classes: Vec<ClassName>,
    /// The tokens the answer is to have.
    length: u32,
    /// The tokens it has so far.
    written: u32,
    /// Whether it was said which revision of the blocks wrote the checkpoint, or that it
    /// cannot be told.
    revision_told: bool,
    /// Whether the classes came.
    classified: bool,
    text: AnswerText,
}

impl Answer {
    /// The answer of a model with `tokens` and `classes` that is to have `length` tokens.
    pub(crate) fn new(tokens: Tokens, classes: Vec<ClassName>, length: u32) -> Self {
        Self {
            tokens,
            classes,
            length,
            written: 0,
            revision_told: false,
            classified: false,
            text: AnswerText::default(),
        }
    }

    /// `piece`, the next one of the worker, with its texts.
    pub(crate) fn piece(&mut self, piece: TryOutPiece) -> Result<TryOutOutput, CoreError> {
        if self.classified {
            return Err(broken("it sent a piece after the classes"));
        }
        match piece {
            TryOutPiece::EarlierBlocks { written, current } => {
                self.tell_revision()?;
                if written == 0 || written >= current {
                    return Err(broken(&format!(
                        "it named the revision {written} of the blocks as earlier than {current}"
                    )));
                }
                Ok(TryOutOutput::EarlierBlocks { written, current })
            }
            TryOutPiece::UnknownBlocks { current } => {
                self.tell_revision()?;
                if current == 0 {
                    return Err(broken("it computes with the revision 0 of the blocks"));
                }
                Ok(TryOutOutput::UnknownBlocks { current })
            }
            TryOutPiece::Token {
                index,
                id,
                probability,
                best,
            } => {
                if index != self.written || index >= self.length {
                    return Err(broken(&format!(
                        "it sent the token {index} of an answer with {} of {} tokens",
                        self.written, self.length
                    )));
                }
                let chosen = IdChance { id, probability };
                check_chances(&[chosen], 1, self.tokens.count)?;
                check_chances(&best, BEST_TOKENS, self.tokens.count)?;
                self.written = self.written.saturating_add(1);
                let named = |chance: &IdChance| TryOutChance {
                    id: chance.id,
                    name: same(self.tokens.name(chance.id)),
                    probability: chance.probability,
                };
                Ok(TryOutOutput::Token {
                    index,
                    chosen: named(&chosen),
                    best: best.iter().map(named).collect(),
                    text: self.text.push(&self.tokens, id),
                })
            }
            TryOutPiece::Classes { count, best } => {
                if self.written > 0 {
                    return Err(broken("it sent classes after tokens"));
                }
                check_chances(&best, BEST_CLASSES, count)?;
                self.classified = true;
                Ok(TryOutOutput::Classes {
                    count,
                    best: best
                        .iter()
                        .map(|chance| TryOutChance {
                            id: chance.id,
                            name: class_name(&self.classes, chance.id),
                            probability: chance.probability,
                        })
                        .collect(),
                })
            }
        }
    }

    /// Takes note that a piece speaks about the revision of the blocks: one piece does, and
    /// none after the answer began.
    fn tell_revision(&mut self) -> Result<(), CoreError> {
        if self.revision_told || self.written > 0 {
            return Err(broken("it named the revision of the blocks out of place"));
        }
        self.revision_told = true;
        Ok(())
    }

    /// Why the answer ended, if `stop` agrees with what came.
    pub(crate) fn end(&self, stop: TryOutStop) -> Result<TryOutReason, CoreError> {
        match stop {
            TryOutStop::Length if !self.classified && self.written == self.length => {
                Ok(TryOutReason::Length)
            }
            TryOutStop::Answered if self.classified => Ok(TryOutReason::Answered),
            TryOutStop::Length | TryOutStop::Answered => Err(broken(&format!(
                "it ended the answer after {} of {} tokens",
                self.written, self.length
            ))),
            TryOutStop::Cancelled => Err(broken("it stopped although nobody asked it to")),
        }
    }
}

fn broken(detail: &str) -> CoreError {
    CoreError::WorkerProtocol {
        detail: detail.to_owned(),
    }
}

/// Checks that `chances` are 1 to `most` ids below `count`, the likeliest first, each with
/// a probability.
fn check_chances(chances: &[IdChance], most: usize, count: u32) -> Result<(), CoreError> {
    if chances.is_empty() || chances.len() > most {
        return Err(broken(&format!(
            "it named {} possibilities, 1 to {most} are allowed",
            chances.len()
        )));
    }
    let mut above = 1.0;
    let mut seen = BTreeSet::new();
    for chance in chances {
        if chance.id >= count || !seen.insert(chance.id) {
            return Err(broken(&format!(
                "it named the possibility {} of {count} out of place",
                chance.id
            )));
        }
        // A number that is none is in no range.
        if !(0.0..=above).contains(&chance.probability) {
            return Err(broken(&format!(
                "it gave the possibility {} the probability {}",
                chance.id, chance.probability
            )));
        }
        above = chance.probability;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Answer, IdChance, MAX_EXAMPLES, MAX_TRY_OUT_LENGTH, TryOutError, TryOutExample,
        TryOutOutput, TryOutPiece, TryOutReason, TryOutSettings, TryOutStop, chosen, same, spread,
        text_example,
    };
    use crate::{CoreError, protocol::EvaluateCheckpoint, tokens::Tokens, try_out::TryOutInput};
    use easylabs_ir::ClassName;

    /// The tokens of plain text.
    fn bytes() -> Tokens {
        Tokens {
            input: TryOutInput::Text,
            count: 256,
        }
    }

    fn chance(id: u32, probability: f64) -> IdChance {
        IdChance { id, probability }
    }

    fn token(index: u32, id: u32) -> TryOutPiece {
        TryOutPiece::Token {
            index,
            id,
            probability: 0.25,
            best: vec![chance(id, 0.25), chance(u32::from(b' '), 0.125)],
        }
    }

    fn refused(result: Result<impl std::fmt::Debug, CoreError>, detail: &str) {
        let error = result.unwrap_err();
        assert_eq!(error.code(), "EL-CORE-011", "{error}");
        assert!(error.to_string().contains(detail), "{error}");
    }

    #[test]
    fn the_default_settings_take_the_likeliest_token_and_are_in_their_ranges() {
        let settings = TryOutSettings::default();
        assert_eq!(settings.temperature.to_bits(), 0.0_f64.to_bits());
        assert!(settings.check().is_ok());
    }

    #[test]
    fn a_setting_outside_its_range_is_refused_with_its_name_and_range() {
        let base = TryOutSettings::default();
        let wrong = [
            (
                "temperature",
                TryOutSettings {
                    temperature: -0.5,
                    ..base
                },
            ),
            (
                "temperature",
                TryOutSettings {
                    temperature: f64::NAN,
                    ..base
                },
            ),
            ("top_p", TryOutSettings { top_p: 1.5, ..base }),
            (
                "penalty",
                TryOutSettings {
                    penalty: 0.0,
                    ..base
                },
            ),
            ("length", TryOutSettings { length: 0, ..base }),
            (
                "length",
                TryOutSettings {
                    length: MAX_TRY_OUT_LENGTH + 1,
                    ..base
                },
            ),
        ];
        for (expected, settings) in wrong {
            let error = settings.check().unwrap_err();
            assert_eq!(error.code(), "EL-CORE-146", "{error}");
            assert!(
                matches!(&error, TryOutError::Setting { name, range, .. }
                    if *name == expected && range.starts_with("from ")),
                "{error:?}"
            );
        }
        let longest = TryOutSettings {
            length: MAX_TRY_OUT_LENGTH,
            ..base
        };
        assert!(longest.check().is_ok());
    }

    #[test]
    fn a_checkpoint_is_found_by_its_file_or_its_step_and_is_the_last_one_unasked() {
        let checkpoint = |part: u32, step: u64| EvaluateCheckpoint {
            step,
            file: format!("checkpoints/part{part}/step{step}.safetensors"),
            sha256: "0".repeat(64),
            reference: None,
        };
        let all = [checkpoint(1, 10), checkpoint(1, 20), checkpoint(2, 20)];
        assert_eq!(chosen(&all, "r", None).unwrap(), &all[2]);
        assert_eq!(chosen(&all, "r", Some("10")).unwrap(), &all[0]);
        // Of two checkpoints of one step the later one counts, the other one has its file.
        assert_eq!(chosen(&all, "r", Some("20")).unwrap(), &all[2]);
        assert_eq!(chosen(&all, "r", Some(&all[1].file)).unwrap(), &all[1]);
        let unknown = chosen(&all, "r", Some("30")).unwrap_err();
        assert_eq!(unknown.code(), "EL-CORE-144");
        let text = unknown.to_string();
        assert!(
            text.contains("\"30\"") && text.contains("part1/step10"),
            "{text}"
        );
        // Without a checkpoint the text does not speak of the one asked for.
        for asked in [None, Some("30")] {
            let none = chosen(&[], "r", asked).unwrap_err().to_string();
            assert!(none.contains("no checkpoint yet"), "{none}");
        }
    }

    #[test]
    fn an_answer_of_tokens_comes_with_its_texts_and_ends_at_its_length() {
        let mut answer = Answer::new(bytes(), Vec::new(), 2);
        let TryOutOutput::Token {
            index,
            text,
            chosen,
            best,
        } = answer.piece(token(0, 97)).unwrap()
        else {
            panic!("the piece is no token");
        };
        assert_eq!((index, text.as_str(), chosen.id), (0, "a", 97));
        let names: Vec<&str> = best.iter().map(|chance| chance.name.en.as_str()).collect();
        assert_eq!(names, ["a", "' '"]);
        refused(answer.end(TryOutStop::Length), "after 1 of 2 tokens");
        assert!(answer.piece(token(1, 98)).is_ok());
        refused(answer.piece(token(2, 98)), "the token 2");
        assert_eq!(
            answer.end(TryOutStop::Length).unwrap(),
            TryOutReason::Length
        );
        refused(answer.end(TryOutStop::Answered), "it ended the answer");
        refused(answer.end(TryOutStop::Cancelled), "nobody asked");
    }

    #[test]
    fn an_answer_of_classes_comes_with_their_names_or_their_numbers() {
        let names = vec![ClassName {
            en: "calm".to_owned(),
            de: "ruhig".to_owned(),
        }];
        let mut answer = Answer::new(bytes(), names, 64);
        let piece = TryOutPiece::Classes {
            count: 2,
            best: vec![chance(1, 0.75), chance(0, 0.25)],
        };
        let TryOutOutput::Classes { count, best } = answer.piece(piece.clone()).unwrap() else {
            panic!("the piece holds no classes");
        };
        assert_eq!(count, 2);
        // The class 1 has no name in the dataset.
        assert_eq!(best[0].name, same("1".to_owned()));
        assert_eq!(best[1].name.de, "ruhig");
        assert_eq!(
            answer.end(TryOutStop::Answered).unwrap(),
            TryOutReason::Answered
        );
        refused(answer.piece(piece.clone()), "after the classes");
        // Classes are the whole answer, never a part of one.
        let mut mixed = Answer::new(bytes(), Vec::new(), 64);
        assert!(mixed.piece(token(0, 97)).is_ok());
        refused(mixed.piece(piece), "after tokens");
    }

    #[test]
    fn an_earlier_revision_of_the_blocks_is_named_once_and_before_the_answer() {
        let earlier = |written: u32, current: u32| TryOutPiece::EarlierBlocks { written, current };
        let mut answer = Answer::new(bytes(), Vec::new(), 1);
        assert_eq!(
            answer.piece(earlier(3, 4)).unwrap(),
            TryOutOutput::EarlierBlocks {
                written: 3,
                current: 4,
            }
        );
        refused(answer.piece(earlier(3, 4)), "out of place");
        // It is no part of the answer, which still has all of its tokens to come.
        refused(answer.end(TryOutStop::Length), "after 0 of 1 tokens");
        assert!(answer.piece(token(0, 97)).is_ok());
        assert_eq!(
            answer.end(TryOutStop::Length).unwrap(),
            TryOutReason::Length
        );
        let mut late = Answer::new(bytes(), Vec::new(), 2);
        assert!(late.piece(token(0, 97)).is_ok());
        refused(late.piece(earlier(3, 4)), "out of place");
        for (written, current) in [(4, 4), (5, 4), (0, 4)] {
            let mut answer = Answer::new(bytes(), Vec::new(), 1);
            refused(answer.piece(earlier(written, current)), "as earlier than 4");
        }
    }

    #[test]
    fn an_unknown_revision_of_the_blocks_is_named_once_and_before_the_answer() {
        let unknown = |current: u32| TryOutPiece::UnknownBlocks { current };
        let earlier = TryOutPiece::EarlierBlocks {
            written: 3,
            current: 4,
        };
        let mut answer = Answer::new(bytes(), Vec::new(), 1);
        assert_eq!(
            answer.piece(unknown(4)).unwrap(),
            TryOutOutput::UnknownBlocks { current: 4 }
        );
        for second in [unknown(4), earlier] {
            refused(answer.piece(second), "out of place");
        }
        assert!(answer.piece(token(0, 97)).is_ok());
        assert_eq!(
            answer.end(TryOutStop::Length).unwrap(),
            TryOutReason::Length
        );
        refused(answer.piece(unknown(4)), "out of place");
        let mut answer = Answer::new(bytes(), Vec::new(), 1);
        refused(answer.piece(unknown(0)), "the revision 0");
    }

    #[test]
    fn a_piece_with_wrong_possibilities_is_refused() {
        let with = |best: Vec<IdChance>| TryOutPiece::Token {
            index: 0,
            id: 97,
            probability: 0.5,
            best,
        };
        for (best, detail) in [
            (Vec::new(), "0 possibilities"),
            (
                (0..9).map(|id| chance(id, 0.0)).collect(),
                "9 possibilities",
            ),
            (vec![chance(256, 0.5)], "256 of 256"),
            (vec![chance(1, 0.5), chance(1, 0.25)], "1 of 256"),
            (vec![chance(1, 0.25), chance(2, 0.5)], "the probability 0.5"),
            (vec![chance(1, 1.5)], "the probability 1.5"),
            (vec![chance(1, f64::NAN)], "the probability NaN"),
            (vec![chance(1, -0.5)], "the probability -0.5"),
        ] {
            refused(
                Answer::new(bytes(), Vec::new(), 4).piece(with(best)),
                detail,
            );
        }
        refused(
            Answer::new(bytes(), Vec::new(), 4).piece(token(1, 97)),
            "the token 1",
        );
        refused(
            Answer::new(bytes(), Vec::new(), 4).piece(TryOutPiece::Classes {
                count: 1,
                best: vec![chance(1, 0.5)],
            }),
            "1 of 1",
        );
    }

    #[test]
    fn an_example_of_plain_text_is_the_beginning_of_a_line_that_goes_on() {
        let input = |line: &str, context| {
            text_example(line.as_bytes(), context).map(|example| example.input)
        };
        assert_eq!(input("  The cat sat.\r", 8).unwrap(), "The ");
        assert_eq!(input("The", 16).unwrap(), "The");
        // Never in the middle of a character: "ä" has two bytes.
        assert_eq!(input("aäb", 4).unwrap(), "a");
        assert_eq!(input("äb", 2), None);
        for blank in ["", "   ", "\u{1b}[2J hidden"] {
            assert_eq!(input(blank, 16), None, "{blank:?}");
        }
        assert_eq!(text_example(&[0xFF, 0xFE], 16), None);
    }

    #[test]
    fn an_example_of_plain_text_ends_with_a_whole_word() {
        let input = |line: &str| text_example(line.as_bytes(), 32).unwrap().input;
        for (line, expected) in [
            // The 16th byte is in the middle of a word: back to the end of the word before.
            ("Der Roboter l\u{e4}uft auf dem Dach.", "Der Roboter"),
            ("The farmer paints a red house.", "The farmer"),
            ("At night, the cat laughs.", "At night, the"),
            ("The robot sleeps.", "The robot"),
            ("The old  clockmaker sleeps.", "The old"),
            // It is the end of a word, or the space behind one: nothing is taken away.
            ("The bird finds a round stone.", "The bird finds a"),
            ("After the rain, the fox rests.", "After the rain, "),
            ("The cat sleeps.", "The cat sleeps."),
            // There is no whole word before.
            ("Internationalization is long.", "Internationaliza"),
        ] {
            assert_eq!(input(line), expected, "{line}");
        }
    }

    #[test]
    fn the_examples_hold_every_answer_before_they_repeat_one() {
        let example = |input: &str, answer: &str| TryOutExample {
            input: input.to_owned(),
            answer: Some(same(answer.to_owned())),
        };
        let mut found: Vec<TryOutExample> = (0..20)
            .map(|number| example(&number.to_string(), "calm"))
            .collect();
        found.push(example("last", "busy"));
        let taken = spread(found);
        assert_eq!(taken.len(), MAX_EXAMPLES);
        assert_eq!(taken[0].input, "0");
        // In the order of the file, so the rare answer is still the last one.
        assert_eq!(taken[MAX_EXAMPLES - 1].input, "last");
        assert!(spread(Vec::new()).is_empty());
    }
}
