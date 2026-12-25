//! The weights a run can start from: a checkpoint of another run of the project, or a model
//! the project holds.
//!
//! The core only finds the file and proves that it is the recorded one; the worker loads
//! it. Nothing here opens a connection: a model gets into a project only from files that
//! are on this machine already ([`Core::take_model`]).
//!
//! | File | Content |
//! |---|---|
//! | `models.lock.toml` | the models of the project ([`ModelsLock`]) |
//! | `models/<name>/` | the files of one of them |
//! | `models/.taking.lock` | locked by the one call that takes a model |

use crate::{
    CoreError, Project, RunState,
    protocol::{StartJob, StartKind},
    run_folder, runs,
    service::{Core, never},
    text::shown,
    worker_rules::verify_recorded,
};
use easylabs_components::{CatalogLimits, InUse};
use easylabs_ir::{
    BlockId, BlockSource, DatasetFormat, DatasetManifest, Event, EventLog, Graph, HeldLock,
    LeftOver, Limits, LockedFile, LockedModel, ModelsLock, OwnFile, PlaceError, Recipe,
    RetryLimits, RunManifest, SCHEMA_VERSION, SafetyProfile, StartRecord, StartWeights, TomlFile,
    VerifyError, WriteError, WriteOptions, file_name_key, link_or_copy, remove_own,
    resolve_in_project, verify_file, write_in_project,
};
use std::{
    fs::{self, TryLockError},
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// The list of the models of a project.
pub const MODELS_LOCK_FILE: &str = "models.lock.toml";
/// The folder of a project that holds the files of its models.
pub const MODELS_FOLDER: &str = "models";
/// The lock file of the models, inside [`MODELS_FOLDER`]. No model can have this name: a name
/// does not start with a dot.
const TAKING_LOCK: &str = ".taking.lock";
/// The configuration of a model.
const CONFIG_FILE: &str = "config.json";
/// The end of the name of a weight file.
const WEIGHTS_SUFFIX: &str = ".safetensors";
/// Files that say how a model cuts text into pieces: a model with one of them was trained on
/// its own pieces, not on bytes.
const TOKENIZER_FILES: [&str; 7] = [
    "tokenizer.json",
    "tokenizer.model",
    "tokenizer_config.json",
    "spiece.model",
    "vocab.json",
    "vocab.txt",
    "merges.txt",
];
/// How many runs that started from each other are followed back to the model the first one
/// started from.
const MAX_ANCESTORS: usize = 1_000;

/// Why a run cannot start from a checkpoint or a model, or a model cannot be taken into a
/// project. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    /// The run has no checkpoint at all.
    #[error("the run \"{run}\" has no checkpoint, so there are no weights to start from")]
    NoCheckpoint {
        /// The run.
        run: String,
    },
    /// The run has no checkpoint of the step.
    #[error("the run \"{run}\" has no checkpoint of step {step}")]
    NoCheckpointAt {
        /// The run.
        run: String,
        /// The step asked for.
        step: u64,
    },
    /// The run computed another model: another graph, or the same one with another version of
    /// a block of the project.
    #[error("the run \"{run}\" was computed with {}", other_model(block.as_ref()))]
    OtherGraph {
        /// The run.
        run: String,
        /// The first block of the graph whose version is another one; none if the graph is.
        block: Option<BlockId>,
    },
    /// The run trained an adapter.
    #[error(
        "the run \"{run}\" trained an adapter; its checkpoint holds the model and the adapter \
         apart, and a run cannot start from the two yet"
    )]
    AdapterRun {
        /// The run.
        run: String,
    },
    /// The project has no model of this name.
    #[error("the project has no model \"{name}\" in models.lock.toml")]
    UnknownModel {
        /// The name asked for.
        name: String,
    },
    /// The files of the model are not the files a run can start from.
    #[error("the model \"{name}\" cannot be used to start a run: {reason}")]
    ModelFiles {
        /// The model.
        name: String,
        /// What is missing or too much.
        reason: String,
    },
    /// The project has another model of this name.
    #[error("the project already has another model called \"{name}\"; this one needs another name")]
    ModelNameTaken {
        /// The name.
        name: String,
    },
    /// A file of another content is in the place of a file of the model.
    #[error(
        "\"{file}\" is in the place of a file of the model \"{name}\" but has another \
         content; it was not replaced"
    )]
    ModelFileTaken {
        /// The model.
        name: String,
        /// The file, inside the project.
        file: String,
    },
    /// The learning profile does not start from models of the library.
    #[error(
        "the learning profile does not start from a model of the library, so \"{name}\" was not \
         used; start from a run of the project, or use the standard profile"
    )]
    LibraryModel {
        /// The model.
        name: String,
    },
    /// The model reads pieces of words of its own, and the data is plain text.
    #[error(
        "the model \"{name}\" reads pieces of words from a tokenizer of its own, but the text of \
         the dataset \"{dataset}\" would reach it byte by byte, as numbers that mean something \
         else to it; a dataset of token ids made for this model works"
    )]
    TextForTokenizer {
        /// The model.
        name: String,
        /// The dataset.
        dataset: String,
    },
    /// Another call takes a model into the project now.
    #[error("another program or window takes a model into the project now")]
    ModelsBusy,
}

/// What a run whose weights fit another model was computed with.
fn other_model(block: Option<&BlockId>) -> String {
    match block {
        None => "another graph; its weights fit only the graph they were trained in".to_owned(),
        Some(block) => format!(
            "another version of the block \"{block}\"; its weights fit only the version they \
             were trained with, whose copy the run keeps"
        ),
    }
}

impl StartError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TextForTokenizer { .. } => "EL-CORE-129",
            Self::NoCheckpoint { .. } => "EL-CORE-130",
            Self::NoCheckpointAt { .. } => "EL-CORE-131",
            Self::OtherGraph { .. } => "EL-CORE-132",
            Self::AdapterRun { .. } => "EL-CORE-133",
            Self::UnknownModel { .. } => "EL-CORE-134",
            Self::ModelFiles { .. } => "EL-CORE-135",
            Self::ModelNameTaken { .. } => "EL-CORE-136",
            Self::ModelFileTaken { .. } => "EL-CORE-137",
            Self::ModelsBusy => "EL-CORE-138",
            Self::LibraryModel { .. } => "EL-CORE-139",
        }
    }

    /// Every text of the error that may hold a path.
    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::NoCheckpoint { run }
            | Self::NoCheckpointAt { run, .. }
            | Self::OtherGraph { run, .. }
            | Self::AdapterRun { run } => vec![run],
            Self::UnknownModel { name }
            | Self::ModelNameTaken { name }
            | Self::LibraryModel { name } => vec![name],
            Self::ModelFiles { name, reason } => vec![name, reason],
            Self::ModelFileTaken { name, file } => vec![name, file],
            Self::TextForTokenizer { name, dataset } => vec![name, dataset],
            Self::ModelsBusy => Vec::new(),
        }
    }
}

/// A weight file of the project a run can start from. Its size and checksum matched the
/// record when it was looked up; whoever reads it checks the checksum again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartFile {
    /// The file inside the project, written with `/`.
    pub file: String,
    /// The SHA-256 checksum of the file, as 64 lower-case hex digits.
    pub sha256: String,
    /// Where the file comes from and what it holds.
    pub kind: StartFileKind,
}

/// Where a [`StartFile`] comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartFileKind {
    /// A checkpoint of a run of the project.
    Checkpoint {
        /// The run.
        run: String,
        /// The step of the checkpoint.
        step: u64,
    },
    /// The weights of a published model.
    Model {
        /// The name of the model in `models.lock.toml`.
        name: String,
        /// Its configuration inside the project, written with `/`.
        config: String,
        /// The SHA-256 checksum of the configuration.
        config_sha256: String,
    },
}

/// A file on this machine that becomes a file of a model of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    /// Its path inside the folder of the model, written with `/`.
    pub path: String,
    /// Where the file is now.
    pub from: PathBuf,
    /// Its recorded SHA-256 checksum, as 64 lower-case hex digits.
    pub sha256: String,
    /// Its recorded size in bytes.
    pub bytes: u64,
}

/// A model on this machine that is to become a model of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelToTake {
    /// The name the project uses for it.
    pub name: String,
    /// Where it came from, as `models.lock.toml` records it.
    pub source: String,
    /// The revision at the source.
    pub revision: String,
    /// Its files: `config.json` and one file that ends in `.safetensors`, and any others.
    pub files: Vec<ModelFile>,
}

/// What [`Core::take_model`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakenModel {
    /// The model as `models.lock.toml` lists it now.
    pub model: LockedModel,
    /// How many of its files share their space with the file they were taken from. The
    /// others are copies, or were in the project already.
    pub linked: usize,
    /// The temporary files that could not be removed, each named by its path inside the
    /// project. The model is complete all the same;
    /// [`easylabs_ir::remove_left_over`] removes them later. Usually empty.
    pub left_over: Vec<LeftOver>,
}

impl Core {
    /// The models of `project`, as its `models.lock.toml` lists them; none without that
    /// file. Their files are not looked at. Where a model came from is text of that file and
    /// is passed on cleaned and shortened.
    pub fn models(&self, project: &Project) -> Result<Vec<LockedModel>, CoreError> {
        let list = read_models(project).map_err(self.within(project))?;
        Ok(list
            .models
            .into_iter()
            .map(|model| LockedModel {
                source: shown(&model.source),
                revision: shown(&model.revision),
                ..model
            })
            .collect())
    }

    /// Takes a model whose files are on this machine into `project`: its files go to
    /// `models/<name>/` and `models.lock.toml` lists it.
    ///
    /// Nothing is downloaded. Every file is checked against its recorded size and checksum
    /// and becomes a second name of the same file where the file system has hard links, a
    /// copy elsewhere (see [`link_or_copy`]). No existing file is replaced: a file that is
    /// in place already and is the recorded one is kept, any other ends the call. If the
    /// call fails, the files it placed are removed again and the list stays as it was; a file
    /// another program put under one of the names meanwhile stays.
    /// Taking the same model again changes nothing. A project folder open for reading only is
    /// refused.
    pub fn take_model(
        &self,
        project: &Project,
        model: &ModelToTake,
    ) -> Result<TakenModel, CoreError> {
        self.writable(project)
            .and_then(|(project, _)| take(&project, model))
            .map_err(self.within(project))
    }

    /// Takes the model the library installed in `folder` into `project`, as
    /// [`Core::take_model`] does: `folder` holds the files of the entry
    /// (`<library>/installed/<id>/files`). The project calls it `name`, or by the id of the
    /// entry if none is given; `models.lock.toml` records the page it came from and its
    /// revision.
    ///
    /// Only an installed entry is taken, whose files are the ones its receipt lists: that is
    /// what the user agreed to when it was loaded. While its files are taken, the entry is
    /// in use and can neither be deleted nor loaded again. Nothing is downloaded.
    pub fn take_installed_model(
        &self,
        project: &Project,
        folder: &Path,
        name: Option<&str>,
    ) -> Result<TakenModel, CoreError> {
        self.writable(project)
            .and_then(|(project, _)| take_installed(&project, folder, name))
            .map_err(self.within(project))
    }

    /// The checkpoint of the run `run_id` after `step` steps (the last one if none is
    /// given), for a run that computes the graph with the fingerprint `graph_sha256`.
    ///
    /// Only a state the run proves is given out: the run may not be running and not be
    /// damaged, and the file has to be the one its log records.
    pub fn run_weights(
        &self,
        project: &Project,
        run_id: &str,
        step: Option<u64>,
        graph_sha256: &str,
    ) -> Result<StartFile, CoreError> {
        let misfit = |manifest: &RunManifest| other_graph(manifest, graph_sha256);
        from_run(project, run_id, step, &misfit, &never).map_err(self.within(project))
    }

    /// The weight file of the model `name` of `project`, once it and the configuration of
    /// the model are the files `models.lock.toml` lists.
    pub fn model_weights(&self, project: &Project, name: &str) -> Result<StartFile, CoreError> {
        from_model(project, name, &never).map_err(self.within(project))
    }
}

impl StartFile {
    /// What the manifest of a run that starts from this file records.
    fn record(&self) -> StartRecord {
        StartRecord {
            source: match &self.kind {
                StartFileKind::Checkpoint { run, step } => StartWeights::Run {
                    run: run.clone(),
                    step: Some(*step),
                },
                StartFileKind::Model { name, .. } => StartWeights::Model { name: name.clone() },
            },
            sha256: self.sha256.clone(),
        }
    }

    /// The order to the worker to start from this file.
    fn job(self) -> StartJob {
        StartJob {
            file: self.file,
            sha256: self.sha256,
            kind: match self.kind {
                StartFileKind::Checkpoint { .. } => StartKind::Checkpoint,
                StartFileKind::Model {
                    config,
                    config_sha256,
                    ..
                } => StartKind::LlamaModel {
                    config,
                    config_sha256,
                },
            },
        }
    }
}

/// The weights a recipe starts from, found and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FoundStart {
    /// What the manifest of the run records.
    pub(crate) record: StartRecord,
    /// What the worker is told.
    pub(crate) job: StartJob,
}

/// Refuses a recipe that starts from a model of the library in `profile` if the profile does
/// not allow it.
pub(crate) fn allow(profile: SafetyProfile, recipe: &Recipe) -> Result<(), StartError> {
    match &recipe.start {
        Some(StartWeights::Model { name }) if !profile.beginner_bounds().library_models_allowed => {
            Err(StartError::LibraryModel { name: name.clone() })
        }
        _ => Ok(()),
    }
}

/// Refuses `model`, as the project lists it, if no run in `profile` can start from it: the
/// profile does not allow it, or it is not made of the files a run needs. Its files are not
/// looked at.
pub(crate) fn usable(profile: SafetyProfile, model: &LockedModel) -> Result<(), StartError> {
    if !profile.beginner_bounds().library_models_allowed {
        return Err(StartError::LibraryModel {
            name: model.name.clone(),
        });
    }
    parts(model).map(drop)
}

/// Refuses data a model that starts from `start` cannot understand: plain text, which the
/// worker feeds byte by byte, for a model with a tokenizer of its own. It would train without
/// an error and learn nothing sensible. A dataset of token ids passes; whether its ids are in
/// the vocabulary of the model is for the worker to say, which reads them.
///
/// `start` may also be a run that started from such a model, directly or over other runs. A
/// run or a model on that way that is no longer in the project says nothing.
pub(crate) fn check_data(
    project: &Project,
    start: Option<&StartWeights>,
    dataset: &DatasetManifest,
) -> Result<(), CoreError> {
    if dataset.format != DatasetFormat::Text {
        return Ok(());
    }
    match ancestry(project, start)?.tokenizer {
        Some(name) => Err(StartError::TextForTokenizer {
            name,
            dataset: dataset.name.clone(),
        }
        .into()),
        None => Ok(()),
    }
}

/// What the runs and the model a start leads to say about what the model reads.
#[derive(Debug, Default)]
pub(crate) struct Ancestry {
    /// The model at the end of the way, if it has a tokenizer of its own.
    pub(crate) tokenizer: Option<String>,
    /// The nearest run that learned token ids, and the name of its dataset.
    pub(crate) token_ids: Option<(String, String)>,
    /// The checksums of the data the runs on the way learned from.
    pub(crate) learned: Vec<String>,
    /// Whether the way ends at a run that is no longer in the project or cannot be read. Nobody
    /// knows then what that one learned from.
    pub(crate) unknown: bool,
}

/// Follows `start` over the runs that started from each other to the model or the random
/// numbers the first one began with. A run or a model on that way that is no longer in the
/// project ends it.
pub(crate) fn ancestry(
    project: &Project,
    start: Option<&StartWeights>,
) -> Result<Ancestry, CoreError> {
    let mut found = Ancestry::default();
    let mut start = start.cloned();
    for _ in 0..MAX_ANCESTORS {
        match start {
            None => break,
            Some(StartWeights::Run { run, .. }) => {
                let Ok(origin) = runs::origin(&project.folder, &run, &project.limits) else {
                    found.unknown = true;
                    break;
                };
                found.learned.extend(origin.learned);
                if found.token_ids.is_none() {
                    found.token_ids = origin.token_ids.map(|dataset| (run, dataset));
                }
                start = origin.start.map(|record| record.source);
            }
            Some(StartWeights::Model { name }) => {
                let list = read_models(project)?;
                let model = list.models.iter().find(|model| model.name == name);
                found.tokenizer = model.is_some_and(has_tokenizer).then_some(name);
                break;
            }
        }
    }
    Ok(found)
}

/// Whether one of the files of `model` says how it cuts text into pieces.
fn has_tokenizer(model: &LockedModel) -> bool {
    model.files.iter().any(|file| {
        let name = file.path.rsplit('/').next().unwrap_or_default();
        TOKENIZER_FILES
            .iter()
            .any(|known| name.eq_ignore_ascii_case(known))
    })
}

/// Finds the weights `recipe` starts from, for a run that computes `graph` with the project
/// blocks `blocks`; none if the recipe starts from random numbers.
///
/// A run of the project has to have computed the same graph with the same formulas and
/// scripts: a checkpoint holds numbers that mean something only in the blocks they were
/// trained with. Whether a model fits the graph is for the worker to say, which can read its
/// configuration.
///
/// The weights are read whole to prove that they are the recorded ones. Once `cancelled` says so,
/// that ends with [`DataError::Cancelled`](easylabs_data::DataError::Cancelled).
pub(crate) fn find(
    project: &Project,
    recipe: &Recipe,
    graph: &Graph,
    blocks: &[BlockSource],
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<FoundStart>, CoreError> {
    let Some(start) = &recipe.start else {
        return Ok(None);
    };
    let graph_sha256 = graph.fingerprint()?;
    let misfit = |manifest: &RunManifest| {
        other_graph(manifest, &graph_sha256).or_else(|| other_block(manifest, graph, blocks))
    };
    let file = locate(project, start, &misfit, cancelled)?;
    Ok(Some(FoundStart {
        record: file.record(),
        job: file.job(),
    }))
}

/// Finds the weights the run `run_id` with `manifest` started from once more: the very file
/// its record names, or an error. None for a run that started from random numbers.
pub(crate) fn find_again(
    project: &Project,
    run_id: &str,
    manifest: &RunManifest,
) -> Result<Option<StartJob>, CoreError> {
    let Some(record) = &manifest.start else {
        return Ok(None);
    };
    let misfit = |other: &RunManifest| other_graph(other, &manifest.graph_sha256);
    let file = locate(project, &record.source, &misfit, &never)?;
    if file.sha256 != record.sha256 {
        return Err(CoreError::RunMismatch {
            run: run_id.to_owned(),
            detail: format!(
                "\"{}\" is no longer the file the run started from, and the run needs it to \
                 go on",
                file.file
            ),
        });
    }
    Ok(Some(file.job()))
}

/// Requires the record of the run `run_id` to name the start its recipe asks for. A run
/// made by a version that passed over the start of a recipe has none in its record: it
/// began with random numbers and is not what its recipe says.
pub(crate) fn check_record(
    run_id: &str,
    recipe: &Recipe,
    manifest: &RunManifest,
) -> Result<(), CoreError> {
    let recorded = manifest.start.as_ref().map(|record| &record.source);
    let fits = match (&recipe.start, recorded) {
        (
            Some(StartWeights::Run { run, step }),
            Some(StartWeights::Run {
                run: from,
                step: at,
            }),
        ) => run == from && (step.is_none() || step == at),
        (asked, recorded) => asked.as_ref() == recorded,
    };
    if fits {
        return Ok(());
    }
    Err(CoreError::RunMismatch {
        run: run_id.to_owned(),
        detail: "its record does not name the weights its recipe starts from; it was not \
                 computed from them, so it is not continued. Start the recipe again"
            .to_owned(),
    })
}

/// Why the weights of the run with `manifest` do not fit a graph with the fingerprint
/// `graph_sha256`; none if that is the graph it computed.
fn other_graph(manifest: &RunManifest, graph_sha256: &str) -> Option<StartError> {
    (manifest.graph_sha256 != graph_sha256).then(|| StartError::OtherGraph {
        run: manifest.run_id.clone(),
        block: None,
    })
}

/// Why the weights of the run with `manifest`, which computed `graph`, do not fit that graph
/// with the project blocks `blocks`; none if its nodes compute with the same versions. The
/// checksum a run records tells versions apart: it is that of the block file, or that of the
/// description, which states the checksum of its source. The blocks of the loss, the
/// optimizer and the schedule do not count: no number of the model depends on them.
fn other_block(
    manifest: &RunManifest,
    graph: &Graph,
    blocks: &[BlockSource],
) -> Option<StartError> {
    let version = |blocks: &[BlockSource], id: &BlockId| {
        blocks
            .iter()
            .find(|block| block.id == *id)
            .map(|block| block.sha256.clone())
    };
    let other = graph
        .nodes
        .iter()
        .map(|node| &node.block)
        .find(|id| version(blocks, id) != version(&manifest.blocks, id))?;
    Some(StartError::OtherGraph {
        run: manifest.run_id.clone(),
        block: Some(other.clone()),
    })
}

/// The file `start` means. `misfit` says why a run with a manifest did not compute the model
/// of the new run, if it did not. Once `cancelled` says so, the file is not read on.
fn locate(
    project: &Project,
    start: &StartWeights,
    misfit: &dyn Fn(&RunManifest) -> Option<StartError>,
    cancelled: &dyn Fn() -> bool,
) -> Result<StartFile, CoreError> {
    match start {
        StartWeights::Run { run, step } => from_run(project, run, *step, misfit, cancelled),
        StartWeights::Model { name } => from_model(project, name, cancelled),
    }
}

/// See [`Core::run_weights`]. `misfit` says why a run with a manifest did not compute the
/// model the weights are for, if it did not.
fn from_run(
    project: &Project,
    run_id: &str,
    step: Option<u64>,
    misfit: &dyn Fn(&RunManifest) -> Option<StartError>,
    cancelled: &dyn Fn() -> bool,
) -> Result<StartFile, CoreError> {
    let limits = &project.limits;
    let run = || run_id.to_owned();
    // One reading of the log proves the state and finds the checkpoint.
    let mut chosen = None;
    let assessed = runs::assess(&project.folder, run_id, limits, &mut |event| {
        if let Event::Checkpoint { step: at, .. } = event
            && step.is_none_or(|step| step == *at)
            && runs::is_there(&project.folder, run_id, limits, event)
        {
            chosen = Some(event.clone());
        }
    })?;
    if assessed.state == RunState::Running {
        return Err(CoreError::RunBusy { run: run() });
    }
    if let Some(error) = misfit(&assessed.manifest) {
        return Err(error.into());
    }
    if assessed.recipe.adapter.is_some() {
        return Err(StartError::AdapterRun { run: run() }.into());
    }
    let missing = || match step {
        None => StartError::NoCheckpoint { run: run() },
        Some(step) => StartError::NoCheckpointAt { run: run(), step },
    };
    let Some(Event::Checkpoint { step, file, .. }) = &chosen else {
        return Err(missing().into());
    };
    let (step, folder) = (*step, run_folder::run_folder(run_id));
    let file = format!("{folder}/{file}");
    let log = EventLog {
        events: chosen.into_iter().collect(),
        torn_tail: false,
    };
    let checkpoint = log
        .resume_point(&project.folder, &folder, limits)?
        .ok_or_else(missing)?;
    let sha256 = checkpoint.sha256().to_owned();
    verify_recorded(&project.folder, &file, &sha256, None, limits, cancelled)?;
    Ok(StartFile {
        file,
        sha256,
        kind: StartFileKind::Checkpoint { run: run(), step },
    })
}

/// See [`Core::model_weights`].
fn from_model(
    project: &Project,
    name: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<StartFile, CoreError> {
    let list = read_models(project)?;
    let model = list
        .models
        .iter()
        .find(|model| model.name == name)
        .ok_or_else(|| StartError::UnknownModel {
            name: crate::text::clean_text(name, false, 120),
        })?;
    let (config, weights) = parts(model)?;
    let folder = model_folder(name);
    for file in [config, weights] {
        verify_recorded(
            &project.folder,
            &format!("{folder}/{}", file.path),
            &file.sha256,
            Some(file.bytes),
            &project.limits,
            cancelled,
        )?;
    }
    Ok(StartFile {
        file: format!("{folder}/{}", weights.path),
        sha256: weights.sha256.clone(),
        kind: StartFileKind::Model {
            name: name.to_owned(),
            config: format!("{folder}/{}", config.path),
            config_sha256: config.sha256.clone(),
        },
    })
}

/// The configuration and the weight file of `model`: a run starts from a model with exactly
/// one of each.
fn parts(model: &LockedModel) -> Result<(&LockedFile, &LockedFile), StartError> {
    let refused = |reason: String| StartError::ModelFiles {
        name: model.name.clone(),
        reason,
    };
    let config = model
        .files
        .iter()
        .find(|file| file.path == CONFIG_FILE)
        .ok_or_else(|| refused(format!("it has no {CONFIG_FILE}")))?;
    let weights: Vec<&LockedFile> = model
        .files
        .iter()
        .filter(|file| file.path.ends_with(WEIGHTS_SUFFIX))
        .collect();
    match weights.as_slice() {
        [one] => Ok((config, one)),
        [] => Err(refused(format!("it has no file {WEIGHTS_SUFFIX}"))),
        several => Err(refused(format!(
            "its weights are spread over {} files {WEIGHTS_SUFFIX}; one is needed",
            several.len()
        ))),
    }
}

/// The folder of the model `name` inside the project, written with `/`.
fn model_folder(name: &str) -> String {
    format!("{MODELS_FOLDER}/{name}")
}

/// The list of the models of `project`, checked; an empty one if there is no file.
fn read_models(project: &Project) -> Result<ModelsLock, CoreError> {
    let limits = &project.limits;
    let path = resolve_in_project(
        &project.folder,
        MODELS_LOCK_FILE,
        limits.graph.max_text_bytes,
    )?;
    if easylabs_ir::is_missing(&path) {
        return Ok(ModelsLock::new());
    }
    let list = ModelsLock::load(&path, limits.files.max_file_bytes)?;
    list.check(limits)?;
    Ok(list)
}

/// What the receipt of an installed entry is read with. The library checked the entry
/// against the limits of the user when it was loaded; these only keep a file that is no
/// receipt from being read without end.
const RECEIPT_LIMITS: CatalogLimits = CatalogLimits {
    max_catalog_bytes: 16 * 1024 * 1024,
    max_entries: 0,
    max_files_per_entry: 4_096,
    max_file_bytes: u64::MAX,
    max_dependencies: 256,
    max_name_bytes: 1_024,
    max_path_bytes: 4_096,
    max_text_bytes: 64 * 1024,
};

/// See [`Core::take_installed_model`].
fn take_installed(
    project: &Project,
    folder: &Path,
    name: Option<&str>,
) -> Result<TakenModel, CoreError> {
    let entry = InUse::of_folder(folder, RECEIPT_LIMITS).map_err(|error| CoreError::Shortened {
        code: error.code().to_owned(),
        message: error.to_string(),
        node: None,
        graph_problem: false,
        left_over: Vec::new(),
    })?;
    let model = ModelToTake {
        name: name.unwrap_or(entry.id()).to_owned(),
        source: entry.source().unwrap_or(entry.id()).to_owned(),
        revision: entry.version().to_owned(),
        files: entry
            .files()
            .iter()
            .map(|file| ModelFile {
                path: file.path.clone(),
                from: entry.files_folder().join(&file.path),
                sha256: file.sha256.clone(),
                bytes: file.bytes,
            })
            .collect(),
    };
    take(project, &model)
}

/// See [`Core::take_model`].
fn take(project: &Project, model: &ModelToTake) -> Result<TakenModel, CoreError> {
    let limits = &project.limits;
    let entry = LockedModel {
        name: model.name.clone(),
        source: model.source.clone(),
        revision: model.revision.clone(),
        files: model
            .files
            .iter()
            .map(|file| LockedFile {
                path: file.path.clone(),
                sha256: file.sha256.clone(),
                bytes: file.bytes,
            })
            .collect(),
    };
    // The entry alone first: until its name is checked, no folder is made for it.
    ModelsLock {
        schema_version: SCHEMA_VERSION,
        models: vec![entry.clone()],
    }
    .check(limits)?;
    parts(&entry)?;
    let _lock = lock_models(&project.folder, limits)?;
    let mut list = read_models(project)?;
    let key = file_name_key(&entry.name);
    let listed = list
        .models
        .iter()
        .find(|listed| file_name_key(&listed.name) == key);
    let is_new = match listed {
        None => true,
        Some(listed) if *listed == entry => false,
        Some(listed) => {
            return Err(StartError::ModelNameTaken {
                name: listed.name.clone(),
            }
            .into());
        }
    };
    if is_new {
        list.models.push(entry.clone());
        list.check(limits)?;
    }
    let mut taking = Taking::default();
    let done = (|| -> Result<(), CoreError> {
        for file in &model.files {
            taking.place(&project.folder, &entry.name, file, limits)?;
        }
        if is_new {
            let (_, written) = write_in_project(
                &project.folder,
                MODELS_LOCK_FILE,
                limits.graph.max_text_bytes,
                list.to_toml()?.as_bytes(),
                WriteOptions { overwrite: true },
            )?;
            taking.left_over.extend(written.left_over);
        }
        Ok(())
    })();
    match done {
        Ok(()) => Ok(TakenModel {
            model: entry,
            linked: taking.linked,
            left_over: taking.left_over,
        }),
        Err(error) => Err(taking.undo(error)),
    }
}

/// Locks the models of `project` for one call; the lock ends when the returned value is
/// dropped, also when the program ends in any way.
fn lock_models(project: &Path, limits: &Limits) -> Result<HeldLock, CoreError> {
    let longest = limits.graph.max_text_bytes;
    make_folder(&resolve_in_project(project, MODELS_FOLDER, longest)?)?;
    // The folder may have been made just now; it is checked again on disk.
    let path = resolve_in_project(project, &format!("{MODELS_FOLDER}/{TAKING_LOCK}"), longest)?;
    let file = run_folder::open_lock(&path, "opening the lock of the models")?;
    match file.try_lock() {
        Ok(()) => Ok(HeldLock::of(file)),
        Err(TryLockError::WouldBlock) => Err(StartError::ModelsBusy.into()),
        Err(TryLockError::Error(error)) => Err(CoreError::io("locking the models", &path, &error)),
    }
}

fn make_folder(path: &Path) -> Result<(), CoreError> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(CoreError::io("creating the folder", path, &error)),
    }
}

/// What one call of [`take`] has placed so far.
#[derive(Debug, Default)]
struct Taking {
    /// The files this call gave their names, in order, each with what it is, if the system
    /// can tell files apart. That is read by its name right after the file got it: a file
    /// another program puts under the name in that moment would count as the file placed.
    placed: Vec<(PathBuf, Option<OwnFile>)>,
    /// The folders this call made, outermost first.
    folders: Vec<PathBuf>,
    linked: usize,
    left_over: Vec<LeftOver>,
}

impl Taking {
    /// Puts `file` in its place in the folder of the model `name`, unless it is there.
    fn place(
        &mut self,
        project: &Path,
        name: &str,
        file: &ModelFile,
        limits: &Limits,
    ) -> Result<(), CoreError> {
        let relative = format!("{}/{}", model_folder(name), file.path);
        let longest = limits.graph.max_text_bytes;
        for (at, _) in relative.match_indices('/') {
            let folder = resolve_in_project(project, &relative[..at], longest)?;
            if folder.symlink_metadata().is_err() {
                make_folder(&folder)?;
                self.folders.push(folder);
            }
        }
        // The folders may have been made just now; the path is checked again on disk.
        let path = resolve_in_project(project, &relative, longest)?;
        if path.symlink_metadata().is_ok() {
            return match verify_file(&path, &file.sha256, Some(file.bytes), file.bytes) {
                Ok(_) => Ok(()),
                Err(error @ (VerifyError::Io { .. } | VerifyError::Path(_))) => {
                    Err(error.with_shown(&relative).into())
                }
                Err(_) => Err(StartError::ModelFileTaken {
                    name: name.to_owned(),
                    file: relative,
                }
                .into()),
            };
        }
        let placed = link_or_copy(
            &file.from,
            &file.sha256,
            file.bytes,
            &path,
            &RetryLimits::default(),
        )
        .map_err(|error| match error {
            // The file outside the project is named by its place in the model.
            PlaceError::Source(error) => CoreError::from(error.with_shown(&file.path)),
            PlaceError::Target(error) => error.with_shown(&relative).into(),
        })?;
        let own = OwnFile::of_name(&path).ok();
        self.placed.push((path, own));
        self.linked += usize::from(placed.linked);
        self.left_over
            .extend(placed.written.left_over.map(|left| left.beside(&relative)));
        Ok(())
    }

    /// Takes away what this call placed, after `error` ended it, and returns the error with
    /// the temporary files that stay.
    fn undo(self, error: CoreError) -> CoreError {
        // If the list may have been written, its files have to stay.
        if let CoreError::Path(easylabs_ir::PathError::Write(WriteError::Io {
            stage: easylabs_ir::WriteStage::Unclear,
            ..
        })) = &error
        {
            return error.leaving(self.left_over);
        }
        for (path, own) in self.placed.iter().rev() {
            // Only while the name still holds the file this call placed.
            if let Some(own) = own {
                let _ = remove_own(path, *own, &RetryLimits::default());
            }
        }
        // Only empty folders go: a file someone else put there keeps its folder.
        for folder in self.folders.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
        error.leaving(self.left_over)
    }
}
