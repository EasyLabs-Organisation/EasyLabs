//! The weights a run starts from, put into a session that has just been compiled.
//!
//! The core names a file inside the project and its checksum; the file is opened only if it
//! is that file, and its tensors go into the session one at a time. Either every trainable
//! tensor of the model is filled, or the session is refused and nothing was changed: there
//! is no start that is half loaded and half random.

use crate::{
    checkpoint::{ADAPTER_PREFIX, STATE_PREFIX, same_names, tensors},
    codes,
    failure::{coded, engine_call, failure},
};
use easylabs_api::{Session, WeightPlan, WeightSource};
use easylabs_core::{
    Failure,
    protocol::{self, StartJob},
};
use easylabs_engine::LlamaShape;
use easylabs_ir::{
    Graph, JsonLimits, Limits, ParamValue, Recipe, StartWeights, VerifiedFile, parse_limited,
    read_verified, resolve_in_project, verify_file,
};
use easylabs_weights::WeightFile;
use std::{fs::File, path::Path};

/// The block whose parameter says how long the sequences of a model are.
const TOKEN_INPUT: &str = "std.input_ids";
/// That parameter.
const CONTEXT: &str = "context";

/// A weight file of the project and what it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StartFile<'a> {
    /// The file inside the project, written with `/`.
    pub(crate) file: &'a str,
    /// The SHA-256 checksum the core recorded for it.
    pub(crate) sha256: &'a str,
    /// What the file holds.
    pub(crate) kind: StartKind<'a>,
}

/// What a weight file holds, and so how its tensors are named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartKind<'a> {
    /// A checkpoint of a run with the same graph: its tensors have the names of the model.
    Checkpoint,
    /// A published model built like Llama, with the names of the transformers library.
    LlamaModel {
        /// The configuration of the model (`config.json`), inside the project.
        config: &'a str,
        /// The SHA-256 checksum the core recorded for it.
        config_sha256: &'a str,
    },
}

impl<'a> From<&'a StartJob> for StartFile<'a> {
    fn from(job: &'a StartJob) -> Self {
        Self {
            file: &job.file,
            sha256: &job.sha256,
            kind: match &job.kind {
                protocol::StartKind::Checkpoint => StartKind::Checkpoint,
                protocol::StartKind::LlamaModel {
                    config,
                    config_sha256,
                } => StartKind::LlamaModel {
                    config,
                    config_sha256,
                },
            },
        }
    }
}

/// Gives `session`, compiled from `graph` for `recipe` and before its first step, the
/// weights the recipe starts from, which `start` names; none for a recipe that starts from
/// random numbers. See [`load`].
///
/// The order has to name what the recipe asks for. An order without the weights of the
/// recipe, or with weights the recipe does not name, is refused: the run would compute
/// something else than its recipe says.
pub(crate) fn begin(
    session: &mut dyn Session,
    graph: &Graph,
    project: &Path,
    recipe: &Recipe,
    start: Option<&StartJob>,
    limits: &Limits,
) -> Result<(), Failure> {
    let start = start.map(StartFile::from);
    match (&recipe.start, &start) {
        (None, None) => Ok(()),
        (
            Some(StartWeights::Run { .. }),
            Some(
                start @ StartFile {
                    kind: StartKind::Checkpoint,
                    ..
                },
            ),
        )
        | (
            Some(StartWeights::Model { .. }),
            Some(
                start @ StartFile {
                    kind: StartKind::LlamaModel { .. },
                    ..
                },
            ),
        ) => load(session, graph, project, start, limits),
        _ => Err(failure(
            codes::PROTOCOL,
            "the order does not name the weights the recipe starts from",
        )),
    }
}

/// Fills every trainable tensor of `session`, compiled from `graph` and before its first
/// step, from `start`, a file inside the project folder `project`.
///
/// Refused are, before a number is read: a file that is not the recorded one, a checkpoint
/// of a run with an adapter, a model whose graph is not the graph of the run, and tensors
/// that do not fit the model in name, number, type or shape. The seed of the run no longer
/// decides its starting weights, but still the order of its data.
pub(crate) fn load(
    session: &mut dyn Session,
    graph: &Graph,
    project: &Path,
    start: &StartFile<'_>,
    limits: &Limits,
) -> Result<(), Failure> {
    match start.kind {
        StartKind::Checkpoint => {
            let mut source = weights(open(project, start, limits)?, limits)?;
            let plan = checkpoint_plan(&source.names())?;
            fill(session, &mut source, &plan)
        }
        StartKind::LlamaModel {
            config,
            config_sha256,
        } => {
            let shape = shape(project, config, config_sha256, limits)?;
            check_graph(graph, &shape)?;
            let mut source = weights(open(project, start, limits)?, limits)?;
            fill(session, &mut source, &shape.weight_plan())
        }
    }
}

fn fill(
    session: &mut dyn Session,
    source: &mut dyn WeightSource,
    plan: &WeightPlan,
) -> Result<(), Failure> {
    engine_call("loading the weights the run starts from", || {
        session.load_weights(source, plan)
    })
}

/// Opens the weight file of `start` once its checksum is the recorded one.
fn open(project: &Path, start: &StartFile<'_>, limits: &Limits) -> Result<VerifiedFile, Failure> {
    let path = resolve_in_project(project, start.file, limits.graph.max_text_bytes)
        .map_err(|error| coded(error.code(), &error))?;
    verify_file(&path, start.sha256, None, limits.files.max_streamed_bytes).map_err(|error| {
        let error = error.with_shown(start.file);
        coded(error.code(), &error)
    })
}

/// The tensors of `file` that belong to a model.
fn weights(file: VerifiedFile, limits: &Limits) -> Result<WeightFile<File>, Failure> {
    tensors(file, limits, |name| !name.starts_with(STATE_PREFIX))
}

/// Every tensor of a checkpoint goes where its name says, as it is.
fn checkpoint_plan(names: &[String]) -> Result<WeightPlan, Failure> {
    // Without its adapter such a checkpoint is the model before the training, not after it.
    if names.iter().any(|name| name.starts_with(ADAPTER_PREFIX)) {
        return Err(failure(
            codes::START_CHECKPOINT,
            "the checkpoint to start from belongs to a run with an adapter; without the \
             adapter it is the model that run started from, not the one it trained",
        ));
    }
    Ok(same_names(names))
}

/// The shape the configuration of a model describes.
fn shape(
    project: &Path,
    config: &str,
    sha256: &str,
    limits: &Limits,
) -> Result<LlamaShape, Failure> {
    let path = resolve_in_project(project, config, limits.graph.max_text_bytes)
        .map_err(|error| coded(error.code(), &error))?;
    let bytes =
        read_verified(&path, sha256, None, limits.files.max_file_bytes).map_err(|error| {
            let error = error.with_shown(config);
            coded(error.code(), &error)
        })?;
    let json = JsonLimits {
        max_bytes: usize::try_from(limits.files.max_file_bytes).unwrap_or(usize::MAX),
    };
    let value = parse_limited(&bytes, &json).map_err(|error| coded(error.code(), &error))?;
    LlamaShape::from_config(&value).map_err(|error| failure(codes::START_CONFIG, error.to_string()))
}

/// Requires `graph` to be the graph of the model `shape`.
///
/// Two things may differ, because no weight depends on them: the name of the graph, and the
/// length of the sequences, which may be shorter than the longest the model takes.
fn check_graph(graph: &Graph, shape: &LlamaShape) -> Result<(), Failure> {
    let mut own = shape.clone();
    if let Some(context) = context_of(graph).filter(|context| *context <= shape.context) {
        own.context = context;
    }
    let mut expected = own
        .graph()
        .map_err(|error| failure(codes::START_CONFIG, error.to_string()))?;
    expected.name.clone_from(&graph.name);
    let fingerprint = |graph: &Graph| {
        graph
            .fingerprint()
            .map_err(|error| coded(error.code(), &error))
    };
    if fingerprint(graph)? == fingerprint(&expected)? {
        return Ok(());
    }
    Err(failure(
        codes::START_GRAPH,
        format!(
            "the graph \"{}\" is not the graph of the model to start from: the model has {} \
             layers of width {} with {} heads ({} for keys and values), a feed-forward part of \
             width {}, a vocabulary of {}, sequences of at most {}, rotary positions with the \
             base {} and an epsilon of {}",
            graph.name,
            shape.layers,
            shape.width,
            shape.heads,
            shape.kv_heads,
            shape.hidden,
            shape.vocab,
            shape.context,
            shape.theta,
            shape.epsilon
        ),
    ))
}

/// The length of the sequences `graph` reads, if it has exactly one token input.
fn context_of(graph: &Graph) -> Option<usize> {
    let mut inputs = graph
        .nodes
        .iter()
        .filter(|node| node.block.as_str() == TOKEN_INPUT);
    let input = inputs.next()?;
    if inputs.next().is_some() {
        return None;
    }
    match input.params.get(CONTEXT) {
        Some(ParamValue::Int(context)) => usize::try_from(*context).ok().filter(|found| *found > 0),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
