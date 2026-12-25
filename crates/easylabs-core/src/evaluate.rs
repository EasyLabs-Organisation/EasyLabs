//! Evaluating a run: the loss of one of its checkpoints, and where the model gives a score
//! per possible answer also how often its best guess is right, on a split of a dataset of the
//! project.
//!
//! Nothing is trained and nothing of the run changes: the core only reads the run folder
//! (no lock is taken, since taking one could create the lock file), and the worker gets an
//! order without a folder to write to. Only a state the run proves is evaluated: a
//! checkpoint its event log records, with the size and checksum the log records, read from a
//! run whose copies match its manifest. The data is the split of a dataset manifest of the
//! project, or of the run's own copy of its dataset; the worker checks the file of the split
//! against the size and checksum of the manifest before it reads it.
//!
//! Plain text is cut from its start into sequences of the length the model reads, each with
//! the byte that follows it as the target of its last position, exactly the form of a
//! sequence in training. In a split of examples every example is a sequence. All of them are
//! evaluated, in batches of the size of the recipe, of which the last one may be smaller: so
//! two runs with other batch sizes are measured on the same data. The loss is the mean over
//! the sequences. A run on preference pairs is evaluated on the pairs of a split, all of them:
//! how often it gives the preferred answer the higher probability, and by how much. The same
//! checkpoint and the same data give the same bits.
//!
//! A loss says something only if the numbers of the data mean to the model what they meant in
//! its training. So a run that learned token ids is not evaluated on plain text, whose bytes
//! are other numbers, nor on a dataset that names other classes or tokens than its own.
//!
//! A number on data the model has learned from says how well it remembers. The report tells
//! so, also where only a run learned from it whose weights this one goes on from
//! ([`EvaluationReport::trained_on`], [`EvaluationReport::other_data`],
//! [`EvaluationReport::start_unknown`]).
//!
//! An evaluation takes as long as its data needs. The worker reports how many of the batches
//! are done; only a worker that stays silent for longer than one that trains may
//! ([`WorkerTimes::silence`](crate::WorkerTimes::silence)) is ended.

use crate::{
    CoreError, Project,
    own_blocks::may_run,
    protocol::{BlockRef, Request, WorkerMessage},
    request::ask_long,
    run_folder::run_folder,
    runs::learned_part,
    service::Core,
    text::{clean_text, shown},
    training_kind::preference,
};
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DeviceChoice, Event, EventLog, JsonFile, Limits, LossMeasure,
    Recipe, RunFileKind, RunFileRecord, RunManifest, SCHEMA_VERSION, SafetyProfile, TrustError,
    VerifiedFile, read_in_project,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The copy of the dataset manifest in a run folder.
const DATASET_COPY: &str = "dataset.json";

/// A checkpoint the event log of a run records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluateCheckpoint {
    /// The number of steps the checkpoint holds.
    pub step: u64,
    /// The path of the checkpoint inside the run folder, written with `/`.
    pub file: String,
    /// The SHA-256 checksum the event log recorded for it.
    pub sha256: String,
    /// The file of the reference the run was measured against, for a run on preference pairs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<RunFileRecord>,
}

/// An order to evaluate a checkpoint of a run on a split of a dataset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluateJob {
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
    /// The limits of the evaluation.
    pub limits: Limits,
    /// The checkpoint to evaluate.
    pub checkpoint: EvaluateCheckpoint,
    /// The dataset that holds the split.
    pub dataset: DatasetManifest,
    /// The name of the split to evaluate on.
    pub split: String,
}

/// What the worker measured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationAnswer {
    /// The steps the evaluated checkpoint holds, as the engine counts them.
    pub step: u64,
    /// The length of a sequence: the context of the model for plain text, the length of the
    /// examples otherwise.
    pub sequence_length: u64,
    /// The sequences the split holds.
    pub sequences: u64,
    /// The batches evaluated: those of the batch size of the recipe, and a smaller one for the
    /// sequences left after them.
    pub batches: u64,
    /// The mean loss of the sequences, as the bits of a 64-bit float, so that it crosses the
    /// protocol without a change in its last digit.
    pub loss_bits: u64,
    /// The positions where the highest score of the model is the right answer, for plain
    /// text the byte that follows; none if the first output of the model is not one score
    /// per possible answer.
    pub correct: Option<u64>,
    /// How the model judges the split, if it holds preference pairs. A sequence is then a
    /// pair and every pair is evaluated, `sequence_length` is the longest text the model
    /// read, and the loss is the mean over the tokens of the preferred answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairs: Option<PairsAnswer>,
}

/// How a model judges preference pairs, as the worker measured it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairsAnswer {
    /// The tokens of all preferred answers.
    pub chosen_tokens: u64,
    /// The share of pairs whose preferred answer the model gives a higher probability, as the
    /// bits of a 64-bit float.
    pub chosen_share_bits: u64,
    /// The mean of `log p(chosen) - log p(rejected)`, as the bits of a 64-bit float.
    pub mean_margin_bits: u64,
}

/// How a model judges preference pairs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairsReport {
    /// The share of pairs, from 0 to 1, whose preferred answer the model gives a higher
    /// probability than the other one.
    pub chosen_share: f64,
    /// The mean of `log p(chosen) - log p(rejected)`.
    pub mean_margin: f64,
}

/// Which checkpoint of a run is evaluated, on which data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluateOptions {
    /// The step of the checkpoint; the last checkpoint of the run if none.
    pub step: Option<u64>,
    /// The dataset manifest inside the project; the run's own copy of its dataset if none.
    pub dataset: Option<String>,
    /// The name of the split.
    pub split: String,
}

impl EvaluateOptions {
    /// The last checkpoint, on the split `split` of the run's own dataset.
    pub fn split(split: &str) -> Self {
        Self {
            step: None,
            dataset: None,
            split: split.to_owned(),
        }
    }
}

/// How far an evaluation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvaluationProgress {
    /// The batches evaluated.
    pub done_batches: u64,
    /// The batches there are.
    pub total_batches: u64,
}

/// The result of an evaluation.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluationReport {
    /// The run.
    pub run_id: String,
    /// The steps the evaluated checkpoint holds.
    pub step: u64,
    /// The checksum of the evaluated checkpoint, as the log records it.
    pub checkpoint_sha256: String,
    /// The dataset manifest inside the project the split comes from; for the run's own
    /// copy, `runs/<run_id>/dataset.json`.
    pub dataset_file: String,
    /// The name of the dataset.
    pub dataset: String,
    /// The name of the split.
    pub split: String,
    /// The checksum of the file of the split.
    pub split_sha256: String,
    /// The length of a sequence.
    pub sequence_length: u64,
    /// The sequences the split holds, all of them evaluated.
    pub sequences: u64,
    /// The batches evaluated.
    pub batches: u64,
    /// The mean loss.
    pub loss: f64,
    /// The positions where the best guess of the model is the right answer, for plain text
    /// the byte that follows, if the model gives a score per possible answer.
    pub correct: Option<u64>,
    /// The positions evaluated.
    pub positions: u64,
    /// Whether the split is data the run learned from, or a run whose weights it goes on
    /// from: then the evaluation does not measure how the model does on data it has not seen.
    pub trained_on: bool,
    /// Whether the run, or one whose weights it goes on from, learned from data that is no part
    /// of the evaluated dataset. If this dataset was made from that data, the model knows the
    /// split all the same, and nothing here can tell.
    pub other_data: bool,
    /// Whether a run whose weights the run goes on from is no longer in the project, or cannot be
    /// read. Nobody knows then what that one learned from: it may be this split.
    pub start_unknown: bool,
    /// How the model judges the split, if it holds preference pairs, which a run on pairs is
    /// evaluated on. A sequence is then a pair, and the loss is the mean over the tokens of
    /// the preferred answers, `positions` many.
    pub pairs: Option<PairsReport>,
    /// How `loss` was measured: only losses with the same measure can be compared.
    pub measure: LossMeasure,
}

impl EvaluationReport {
    /// The share of positions where the best guess is right, between 0 and 1.
    pub fn accuracy(&self) -> Option<f64> {
        let correct = self.correct?;
        (self.positions > 0).then(|| correct as f64 / self.positions as f64)
    }
}

/// Why an evaluation was refused. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EvaluationError {
    /// The dataset has no split of that name.
    #[error("the dataset \"{dataset}\" has no split \"{split}\"; its splits are: {known}")]
    UnknownSplit {
        /// The dataset.
        dataset: String,
        /// The split asked for.
        split: String,
        /// The splits it has.
        known: String,
    },
    /// The run has no checkpoint, or none at the step asked for.
    #[error("{}", no_checkpoint_text(.run, .step))]
    NoCheckpoint {
        /// The run.
        run: String,
        /// The step asked for; none for the last checkpoint.
        step: Option<u64>,
    },
    /// The run learned token ids, and the data is plain text.
    #[error(
        "the run \"{run}\" learned the token ids of the dataset \"{learned}\", but the text of \
         the dataset \"{dataset}\" would reach the model byte by byte, as numbers that mean \
         something else to it; a dataset of the same token ids can be evaluated"
    )]
    TextForTokenIds {
        /// The run.
        run: String,
        /// Its dataset.
        learned: String,
        /// The dataset of the split asked for.
        dataset: String,
    },
    /// Both datasets name their classes, and not the same ones in the same order.
    #[error(
        "the run \"{run}\" learned the classes of the dataset \"{learned}\", but the dataset \
         \"{dataset}\" names other classes or gives them in another order, so an answer of the \
         model would be counted as another class"
    )]
    OtherClasses {
        /// The run.
        run: String,
        /// Its dataset.
        learned: String,
        /// The dataset of the split asked for.
        dataset: String,
    },
    /// Both datasets say what their token ids stand for, and it is not the same.
    #[error(
        "the run \"{run}\" learned the tokens of the dataset \"{learned}\", but in the dataset \
         \"{dataset}\" the same token ids stand for other tokens, so the model would read \
         something else than what is written there"
    )]
    OtherVocabulary {
        /// The run.
        run: String,
        /// Its dataset.
        learned: String,
        /// The dataset of the split asked for.
        dataset: String,
    },
}

fn no_checkpoint_text(run: &str, step: &Option<u64>) -> String {
    match step {
        Some(step) => format!(
            "the log of the run \"{run}\" records no checkpoint after step {step}; only a \
             state the log records can be evaluated"
        ),
        None => format!(
            "the run \"{run}\" has no checkpoint yet; it writes one every few steps and at \
             its end"
        ),
    }
}

impl EvaluationError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownSplit { .. } => "EL-CORE-121",
            Self::NoCheckpoint { .. } => "EL-CORE-122",
            Self::TextForTokenIds { .. } => "EL-CORE-190",
            Self::OtherClasses { .. } => "EL-CORE-191",
            Self::OtherVocabulary { .. } => "EL-CORE-192",
        }
    }

    /// Every text of the error that may hold a path.
    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::UnknownSplit {
                dataset,
                split,
                known,
            } => vec![dataset, split, known],
            Self::NoCheckpoint { run, .. } => vec![run],
            Self::TextForTokenIds {
                run,
                learned,
                dataset,
            }
            | Self::OtherClasses {
                run,
                learned,
                dataset,
            }
            | Self::OtherVocabulary {
                run,
                learned,
                dataset,
            } => vec![run, learned, dataset],
        }
    }
}

impl Core {
    /// Evaluates a checkpoint of the run `run_id` of `project` on a split of a dataset, as
    /// the module text describes, without training and without changing the run.
    pub fn evaluate_run(
        &self,
        project: &Project,
        run_id: &str,
        options: &EvaluateOptions,
    ) -> Result<EvaluationReport, CoreError> {
        self.evaluate_run_cancellable(
            project,
            run_id,
            options,
            &mut |_| {},
            &crate::service::never,
        )
    }

    /// [`Core::evaluate_run`], which tells `progress` how far it is, from the moment the
    /// model and the data are ready, and which ends at once with its worker once `cancelled`
    /// says so.
    pub fn evaluate_run_cancellable(
        &self,
        project: &Project,
        run_id: &str,
        options: &EvaluateOptions,
        progress: &mut dyn FnMut(EvaluationProgress),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<EvaluationReport, CoreError> {
        self.evaluate_in(project, run_id, options, progress, cancelled)
            .map_err(self.within(project))
    }

    fn evaluate_in(
        &self,
        project: &Project,
        run_id: &str,
        options: &EvaluateOptions,
        progress: &mut dyn FnMut(EvaluationProgress),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<EvaluationReport, CoreError> {
        let project = self.open_project_cancellable(&project.folder, cancelled)?;
        let detail = self.run_detail(&project, run_id)?;
        let folder = run_folder(run_id);
        // Before anything else: the worker computes with the blocks of the run.
        let blocks = run_blocks(&project, &detail.manifest, &folder)?;
        let mut checkpoints = checkpoints_of(self, &project, run_id)?;
        let chosen = match options.step {
            Some(step) => checkpoints.into_iter().find(|found| found.step == step),
            None => checkpoints.pop(),
        };
        let checkpoint = chosen.ok_or_else(|| EvaluationError::NoCheckpoint {
            run: run_id.to_owned(),
            step: options.step,
        })?;
        refuse_gpu_when_read_only(&project, &detail.recipe)?;
        let limits = evaluation_limits(self, &project);
        let root = &project.folder;
        // The checkpoint is checked here already, so that a changed file is refused before a
        // worker starts; the worker checks it once more when it reads it.
        drop(open_checkpoint(root, &folder, &checkpoint, &limits)?);
        let read = |relative: &str| {
            read_in_project(
                root,
                relative,
                limits.graph.max_text_bytes,
                limits.files.max_file_bytes,
            )
        };
        let own_copy = format!("{folder}/{DATASET_COPY}");
        let trained = DatasetManifest::from_json(&read(&own_copy)?)?;
        let dataset_file = options.dataset.clone().unwrap_or(own_copy);
        crate::media::refuse_media_data(root, &dataset_file, &limits)?;
        let dataset = DatasetManifest::from_json(&read(&dataset_file)?)?;
        dataset.check(&limits)?;
        let started = detail.manifest.start.as_ref().map(|record| &record.source);
        let on_pairs =
            detail.recipe.preference.is_some() && dataset.format == DatasetFormat::JsonLines;
        if on_pairs {
            let file = options.dataset.as_deref().unwrap_or(&detail.recipe.data);
            preference::check_data(&project, started, &dataset, file)?;
        } else {
            crate::start::check_data(&project, started, &dataset)?;
        }
        check_meaning(run_id, &detail.recipe, &trained, &dataset)?;
        let Some(split) = dataset
            .splits
            .iter()
            .find(|split| split.name == options.split)
        else {
            return Err(EvaluationError::UnknownSplit {
                dataset: dataset.name.clone(),
                split: clean_text(&options.split, false, 256),
                known: dataset
                    .splits
                    .iter()
                    .map(|split| split.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            }
            .into());
        };
        let before = crate::start::ancestry(&project, started)?;
        let mut learned = before.learned;
        learned.extend(learned_part(&trained).map(str::to_owned));
        let trained_on = learned.contains(&split.sha256);
        let other_data = learned
            .iter()
            .any(|known| dataset.splits.iter().all(|part| part.sha256 != *known));
        let job = EvaluateJob {
            project: root.clone(),
            run_folder: folder,
            run_id: run_id.to_owned(),
            recipe_sha256: detail.manifest.recipe_sha256.clone(),
            graph_sha256: detail.manifest.graph_sha256.clone(),
            blocks,
            limits,
            checkpoint: checkpoint.clone(),
            dataset: dataset.clone(),
            split: split.name.clone(),
        };
        let request = Request::Evaluate {
            schema_version: SCHEMA_VERSION,
            job,
        };
        // Every sequence of a split takes at least a byte of it.
        let mut reported = Reported::new(split.bytes);
        let answer = match ask_long(
            self.worker_settings(),
            &self.inside(&project),
            &limits,
            &request,
            "evaluates",
            cancelled,
            &mut |done, total| {
                progress(reported.accept(done, total)?);
                Ok(())
            },
        )? {
            WorkerMessage::Evaluated { report } => report,
            _ => {
                return Err(protocol(
                    "its answer does not belong to the order \"evaluate\"",
                ));
            }
        };
        let batch = u64::from(detail.recipe.batch);
        if answer.pairs.is_some() != on_pairs {
            return Err(protocol(
                "it measured the split in another way than the run asks for",
            ));
        }
        let checked = check_answer(&answer, checkpoint.step, batch)?;
        Ok(EvaluationReport {
            run_id: run_id.to_owned(),
            step: answer.step,
            checkpoint_sha256: checkpoint.sha256,
            dataset_file,
            dataset: dataset.name.clone(),
            split: split.name.clone(),
            split_sha256: split.sha256.clone(),
            sequence_length: answer.sequence_length,
            sequences: answer.sequences,
            batches: answer.batches,
            loss: checked.loss,
            correct: answer.correct,
            positions: checked.positions,
            trained_on,
            other_data,
            start_unknown: before.unknown,
            pairs: checked.pairs,
            measure: measure_of(&detail.recipe, &detail.manifest, on_pairs, &split.sha256),
        })
    }
}

/// Refuses `dataset` if its numbers mean something else than those of `trained`, which the run
/// `run_id` with `recipe` learned from: the evaluation would work and give a number that says
/// nothing.
///
/// What a run learned before, from the weights it goes on from, does not count here: it has
/// learned the meaning of its own data since.
fn check_meaning(
    run_id: &str,
    recipe: &Recipe,
    trained: &DatasetManifest,
    dataset: &DatasetManifest,
) -> Result<(), EvaluationError> {
    let learned_ids = trained.format == DatasetFormat::JsonLines && recipe.preference.is_none();
    if learned_ids && dataset.format == DatasetFormat::Text {
        return Err(EvaluationError::TextForTokenIds {
            run: run_id.to_owned(),
            learned: shown(&trained.name),
            dataset: shown(&dataset.name),
        });
    }
    // A dataset that does not name them says nothing about them.
    if differ(&trained.classes, &dataset.classes) {
        return Err(EvaluationError::OtherClasses {
            run: run_id.to_owned(),
            learned: shown(&trained.name),
            dataset: shown(&dataset.name),
        });
    }
    if differ(&trained.vocabulary, &dataset.vocabulary) {
        return Err(EvaluationError::OtherVocabulary {
            run: run_id.to_owned(),
            learned: shown(&trained.name),
            dataset: shown(&dataset.name),
        });
    }
    Ok(())
}

/// Whether both lists name something and are not the same, in the same order.
fn differ<T: PartialEq>(known: &[T], found: &[T]) -> bool {
    !known.is_empty() && !found.is_empty() && known != found
}

/// How the loss of the run with `recipe` and `manifest` is measured on the data with the
/// checksum `data_sha256`, as preference pairs if `on_pairs` says so.
fn measure_of(
    recipe: &Recipe,
    manifest: &RunManifest,
    on_pairs: bool,
    data_sha256: &str,
) -> LossMeasure {
    let loss = (!on_pairs).then(|| recipe.loss.clone());
    let own = loss
        .as_ref()
        .and_then(|loss| manifest.blocks.iter().find(|source| source.id == loss.id));
    LossMeasure {
        loss_sha256: own.map(|source| source.sha256.clone()),
        loss,
        from_pairs: recipe.preference.is_some(),
        data_sha256: data_sha256.to_owned(),
    }
}

/// The checkpoints the log of the run `run_id` records, in its order.
pub(crate) fn checkpoints_of(
    core: &Core,
    project: &Project,
    run_id: &str,
) -> Result<Vec<EvaluateCheckpoint>, CoreError> {
    let mut found = Checkpoints::default();
    core.run_events(project, run_id, &mut |event| found.take(event))?;
    Ok(found.checkpoints)
}

/// The checkpoints of a log, gathered event by event.
#[derive(Debug, Default)]
pub(crate) struct Checkpoints {
    pub(crate) checkpoints: Vec<EvaluateCheckpoint>,
    /// The reference the checkpoints that follow are measured against.
    reference: Option<RunFileRecord>,
}

impl Checkpoints {
    /// Takes the next event of the log.
    pub(crate) fn take(&mut self, event: &Event) {
        match event {
            Event::Checkpoint { step, file, sha256 } => {
                self.checkpoints.push(EvaluateCheckpoint {
                    step: *step,
                    file: file.clone(),
                    sha256: sha256.clone(),
                    reference: self.reference.clone(),
                });
            }
            Event::File {
                kind: kind @ RunFileKind::PreferenceReference,
                file,
                sha256,
                bytes,
                ..
            } => {
                self.reference = Some(RunFileRecord {
                    kind: *kind,
                    file: file.clone(),
                    sha256: sha256.clone(),
                    bytes: *bytes,
                });
            }
            _ => {}
        }
    }
}

/// Opens `checkpoint` of the run in `folder` of the project `root` once its size and
/// checksum are those the log records.
pub(crate) fn open_checkpoint(
    root: &Path,
    folder: &str,
    checkpoint: &EvaluateCheckpoint,
    limits: &Limits,
) -> Result<Option<VerifiedFile>, CoreError> {
    let log = EventLog {
        events: vec![Event::Checkpoint {
            step: checkpoint.step,
            file: checkpoint.file.clone(),
            sha256: checkpoint.sha256.clone(),
        }],
        torn_tail: false,
    };
    match log.resume_point(root, folder, limits)? {
        Some(point) => Ok(Some(point.open(limits)?)),
        None => Ok(None),
    }
}

/// The copies of the project blocks a run of `project` with `manifest` in `folder` uses, for
/// a worker: what the run was made with, whatever the project holds now. Refused while the
/// user has not allowed the project ([`may_run`]).
pub(crate) fn run_blocks(
    project: &Project,
    manifest: &RunManifest,
    folder: &str,
) -> Result<Vec<BlockRef>, CoreError> {
    may_run(project, manifest.blocks.iter().map(|source| &source.id))?;
    Ok(manifest
        .blocks
        .iter()
        .map(|source| BlockRef {
            id: source.id.clone(),
            file: format!("{folder}/{}", source.file),
            sha256: source.sha256.clone(),
        })
        .collect())
}

/// Refuses a computation on the graphics card in a project open for reading only: it starts
/// the driver of the card, and that only in a project the user allows runs in.
pub(crate) fn refuse_gpu_when_read_only(
    project: &Project,
    recipe: &Recipe,
) -> Result<(), CoreError> {
    if project.effective.profile().is_none() && recipe.device == DeviceChoice::Gpu {
        return Err(TrustError::ReadOnly.into());
    }
    Ok(())
}

/// The limits an evaluation and a try-out use: those of the profile in effect, those of the
/// standard profile for the free one (neither asks for a confirmation), and those of the
/// learning profile, the strictest, for a folder open for reading only. They are the limits a
/// check of the project gets.
pub(crate) fn evaluation_limits(core: &Core, project: &Project) -> Limits {
    let profile = match project.effective.profile() {
        None => SafetyProfile::Learning,
        Some(SafetyProfile::Free) => SafetyProfile::Standard,
        Some(profile) => profile,
    };
    profile.limits(&core.config().hardware)
}

fn protocol(detail: &str) -> CoreError {
    CoreError::WorkerProtocol {
        detail: detail.to_owned(),
    }
}

/// What the worker reported about its progress so far: an untrusted line has to agree with
/// the lines before it, and a worker that only counts on does not hold an order open for ever.
#[derive(Debug)]
pub(crate) struct Reported {
    /// The most parts there can be, for an evaluation the most batches the split can hold.
    most: u64,
    last: Option<EvaluationProgress>,
}

impl Reported {
    pub(crate) fn new(most: u64) -> Self {
        Self { most, last: None }
    }

    /// The progress `done` of `total`, if it can follow what was reported before.
    pub(crate) fn accept(
        &mut self,
        done: u64,
        total: u64,
    ) -> Result<EvaluationProgress, CoreError> {
        let follows = self
            .last
            .is_none_or(|last| last.total_batches == total && last.done_batches < done);
        if !follows || done > total || total == 0 || total > self.most {
            return Err(protocol(&format!(
                "it reports {done} of {total} parts done, which does not fit what it reported \
                 before or what there is to do"
            )));
        }
        let progress = EvaluationProgress {
            done_batches: done,
            total_batches: total,
        };
        self.last = Some(progress);
        Ok(progress)
    }
}

/// The numbers that follow from an answer once it is checked.
#[derive(Debug)]
struct Checked {
    positions: u64,
    loss: f64,
    pairs: Option<PairsReport>,
}

/// Checks the answer of a worker against the order: an untrusted line has to agree with
/// itself and with the checkpoint and batch size of the run.
fn check_answer(answer: &EvaluationAnswer, step: u64, batch: u64) -> Result<Checked, CoreError> {
    if answer.step != step {
        return Err(protocol(&format!(
            "it evaluated a checkpoint of step {}, the order named step {step}",
            answer.step
        )));
    }
    let loss = f64::from_bits(answer.loss_bits);
    if !loss.is_finite() {
        return Err(protocol("it reports a loss that is not a finite number"));
    }
    // Every sequence and every pair is evaluated, and the last batch may be smaller.
    if answer.sequences == 0 || answer.batches != answer.sequences.div_ceil(batch.max(1)) {
        return Err(protocol(&format!(
            "it reports {} batches of {batch} sequences from {} sequences",
            answer.batches, answer.sequences
        )));
    }
    if let Some(pairs) = &answer.pairs {
        let report = PairsReport {
            chosen_share: f64::from_bits(pairs.chosen_share_bits),
            mean_margin: f64::from_bits(pairs.mean_margin_bits),
        };
        // Every preferred answer has at least one token.
        let counted = pairs.chosen_tokens >= answer.sequences && answer.correct.is_none();
        let sensible = (0.0..=1.0).contains(&report.chosen_share) && report.mean_margin.is_finite();
        if !counted || !sensible {
            return Err(protocol(
                "it reports numbers about the preference pairs that contradict each other",
            ));
        }
        return Ok(Checked {
            positions: pairs.chosen_tokens,
            loss,
            pairs: Some(report),
        });
    }
    let positions = answer
        .sequences
        .checked_mul(answer.sequence_length)
        .filter(|positions| *positions > 0)
        .ok_or_else(|| protocol("it reports sequences without positions"))?;
    if answer.correct.is_some_and(|correct| correct > positions) {
        return Err(protocol(
            "it reports more right guesses than positions evaluated",
        ));
    }
    Ok(Checked {
        positions,
        loss,
        pairs: None,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        EvaluationAnswer, EvaluationProgress, PairsAnswer, Reported, check_answer, check_meaning,
    };
    use easylabs_ir::{
        ClassName, DatasetFormat, DatasetManifest, PreferenceSpec, Recipe, SCHEMA_VERSION,
    };
    use easylabs_std::Library;

    /// A dataset with the name `name`; what it holds does not matter here.
    fn dataset(name: &str, format: DatasetFormat) -> DatasetManifest {
        DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: name.to_owned(),
            title: None,
            format,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: Vec::new(),
        }
    }

    fn recipe() -> Recipe {
        let library = Library::builtin().unwrap();
        library.template("tiny-bytes").unwrap().recipe().clone()
    }

    #[test]
    fn a_run_that_learned_token_ids_is_not_measured_on_text() {
        let numbers = dataset("numbers", DatasetFormat::JsonLines);
        let text = dataset("text", DatasetFormat::Text);
        let refused = check_meaning("r1", &recipe(), &numbers, &text).unwrap_err();
        assert_eq!(refused.code(), "EL-CORE-190");
        let message = refused.to_string();
        for name in ["r1", "numbers", "text"] {
            assert!(message.contains(&format!("\"{name}\"")), "{message}");
        }
        for (trained, other) in [(&text, &text), (&numbers, &numbers), (&text, &numbers)] {
            check_meaning("r1", &recipe(), trained, other).unwrap();
        }
        // Pairs have the same form of file, and reach a model byte by byte as text does.
        let pairs = Recipe {
            preference: Some(PreferenceSpec { beta: 0.1 }),
            ..recipe()
        };
        check_meaning("r1", &pairs, &numbers, &text).unwrap();
    }

    #[test]
    fn classes_and_tokens_have_to_be_the_same_only_where_both_datasets_name_them() {
        let class = |name: &str| ClassName {
            en: name.to_owned(),
            de: name.to_owned(),
        };
        let silent = dataset("silent", DatasetFormat::JsonLines);
        let named = DatasetManifest {
            classes: vec![class("no"), class("yes")],
            vocabulary: vec!["a".to_owned(), "b".to_owned()],
            ..dataset("named", DatasetFormat::JsonLines)
        };
        let code = |trained: &DatasetManifest, other: &DatasetManifest| {
            let answer = check_meaning("r1", &recipe(), trained, other);
            answer.map_err(|error| error.code())
        };
        for (trained, other) in [(&named, &named), (&named, &silent), (&silent, &named)] {
            assert_eq!(code(trained, other), Ok(()));
        }
        let mut classes = named.clone();
        classes.classes.reverse();
        assert_eq!(code(&named, &classes), Err("EL-CORE-191"));
        let mut tokens = named.clone();
        tokens.vocabulary.push("c".to_owned());
        assert_eq!(code(&named, &tokens), Err("EL-CORE-192"));
        // Only one of the two is named by both.
        tokens.classes.clear();
        assert_eq!(code(&named, &tokens), Err("EL-CORE-192"));
    }

    /// Fifty sequences of 16 positions in batches of eight: six whole ones and one of two.
    fn answer() -> EvaluationAnswer {
        EvaluationAnswer {
            step: 30,
            sequence_length: 16,
            sequences: 50,
            batches: 7,
            loss_bits: 2.5_f64.to_bits(),
            correct: Some(100),
            pairs: None,
        }
    }

    #[test]
    fn an_answer_about_pairs_counts_every_pair_and_agrees_with_itself() {
        // Ten pairs in groups of four, with 25 tokens in their preferred answers.
        let pairs = |chosen_tokens, share: f64, margin: f64| EvaluationAnswer {
            sequences: 10,
            batches: 3,
            correct: None,
            pairs: Some(PairsAnswer {
                chosen_tokens,
                chosen_share_bits: share.to_bits(),
                mean_margin_bits: margin.to_bits(),
            }),
            ..answer()
        };
        let checked = check_answer(&pairs(25, 0.7, -1.5), 30, 4).unwrap();
        assert_eq!(checked.positions, 25);
        let report = checked.pairs.unwrap();
        assert_eq!((report.chosen_share, report.mean_margin), (0.7, -1.5));
        let guessing = EvaluationAnswer {
            correct: Some(1),
            ..pairs(25, 0.7, 0.0)
        };
        for wrong in [
            pairs(9, 0.7, 0.0),
            pairs(25, 1.1, 0.0),
            pairs(25, f64::NAN, 0.0),
            pairs(25, 0.7, f64::INFINITY),
            guessing,
        ] {
            let refused = check_answer(&wrong, 30, 4).unwrap_err();
            assert_eq!(refused.code(), "EL-CORE-011", "{wrong:?}");
        }
        assert!(check_answer(&pairs(25, 0.7, 0.0), 30, 2).is_err());
    }

    #[test]
    fn an_answer_that_agrees_with_the_order_is_taken_as_it_is() {
        let checked = check_answer(&answer(), 30, 8).unwrap();
        assert_eq!(checked.positions, 800);
        assert_eq!(checked.loss.to_bits(), 2.5_f64.to_bits());
    }

    #[test]
    fn progress_counts_up_to_a_total_that_stays() {
        let mut reported = Reported::new(100);
        for done in [0, 1, 7, 10] {
            assert_eq!(
                reported.accept(done, 10).unwrap(),
                EvaluationProgress {
                    done_batches: done,
                    total_batches: 10,
                }
            );
        }
    }

    #[test]
    fn progress_that_contradicts_itself_or_the_data_is_refused() {
        // After 3 of 10: the same again, a step back, another total, more than there are.
        for (done, total) in [(3, 10), (2, 10), (4, 11), (11, 10)] {
            let mut reported = Reported::new(100);
            reported.accept(3, 10).unwrap();
            let refused = reported.accept(done, total).unwrap_err();
            assert_eq!(refused.code(), "EL-CORE-011", "{done} of {total}");
        }
        // More batches than the split has bytes, and none at all.
        for total in [101, 0] {
            let refused = Reported::new(100).accept(0, total).unwrap_err();
            assert_eq!(refused.code(), "EL-CORE-011", "0 of {total}");
        }
    }

    #[test]
    fn an_answer_that_contradicts_the_order_or_itself_is_refused() {
        let mut wrong = Vec::new();
        let mut other_step = answer();
        other_step.step = 20;
        wrong.push(other_step);
        // One batch too many, none, and only the whole ones: the rest is never left out.
        for batches in [8, 0, 6] {
            let mut other = answer();
            other.batches = batches;
            wrong.push(other);
        }
        let mut nothing = answer();
        nothing.sequences = 0;
        nothing.batches = 0;
        wrong.push(nothing);
        let mut huge = answer();
        huge.batches = u64::MAX;
        wrong.push(huge);
        let mut empty = answer();
        empty.sequence_length = 0;
        wrong.push(empty);
        let mut guesses = answer();
        guesses.correct = Some(801);
        wrong.push(guesses);
        for loss in [f64::NAN, f64::INFINITY] {
            let mut odd = answer();
            odd.loss_bits = loss.to_bits();
            wrong.push(odd);
        }
        for answer in wrong {
            let refused = check_answer(&answer, 30, 8).unwrap_err();
            assert_eq!(refused.code(), "EL-CORE-011", "{answer:?}");
        }
    }
}
