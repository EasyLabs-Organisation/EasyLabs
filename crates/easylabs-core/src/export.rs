//! Exporting the model of a run: from a checkpoint the log of the run proves, to a folder
//! other programs read (see `easylabs_weights::export_model`).
//!
//! The checkpoint of a run that trained an adapter holds the model from before and the adapter
//! apart. A worker computes the one into the other and writes the merged weights, and the
//! adapter as a file of its own, into the staging folder of the run; both are checked against
//! the checkpoint as they are exported, and the staging folder goes again.

use crate::{
    CoreError, Project, RunDetail, RunState,
    clock::Moment,
    evaluate::{Checkpoints, EvaluateCheckpoint, Reported, evaluation_limits, run_blocks},
    protocol::{BlockRef, Request, WorkerMessage},
    request::{ask_long, wrong_answer},
    run_folder::{self, run_folder},
    runs,
    service::{Core, never},
};
use easylabs_caps::KeepAwake;
use easylabs_ir::{
    ADAPTER_EXPORT, Event, EventLog, Graph, JsonFile, Limits, RunFileKind, RunStatus,
    SCHEMA_VERSION, TrustError, VerifiedFile, read_in_project, resolve_in_project, verify_file,
};
use easylabs_weights::{
    ExportError, ExportPlaces, ExportRequest, MergedModel, export_merged_model, export_model,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub use easylabs_weights::{
    DESCRIPTION_FILE as EXPORT_DESCRIPTION_FILE, ExportReport, Naming as ExportNaming,
};

/// How a run is exported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExportOptions {
    /// The step of the checkpoint to export; the last checkpoint of the run if none.
    pub step: Option<u64>,
    /// Whether the description records the time of the export. Without it nothing in the
    /// folder says when it was made.
    pub record_time: bool,
}

/// The most parts a worker may count while it merges an adapter: it reports a handful.
const MERGE_PARTS: u64 = 64;

/// How far the longest part of an export is, the merging of an adapter by a worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportProgress {
    /// The parts of the work done.
    pub done: u64,
    /// The parts there are.
    pub total: u64,
}

/// An order to compute the adapter of a checkpoint into the weights of its model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeJob {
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
    /// The checkpoint to merge.
    pub checkpoint: EvaluateCheckpoint,
    /// The folder inside the run folder the worker writes to, written with `/`; it exists and
    /// is empty.
    pub staging_folder: String,
}

/// What a worker wrote for a [`MergeJob`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergedFiles {
    /// The weights of the model with the adapter computed in, under their names in the model:
    /// `<staging_folder>/merged-weights.safetensors`.
    pub weights: StagedFile,
    /// The adapter alone, `<staging_folder>/adapter.safetensors`. None if an earlier version of
    /// the built-in blocks trained it: a file of this version would not say so.
    pub adapter: Option<StagedFile>,
}

/// A file a worker wrote into the folder of an order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StagedFile {
    /// The file inside the run folder, written with `/`.
    pub file: String,
    /// Its SHA-256 checksum, as 64 lower-case hex digits.
    pub sha256: String,
    /// Its size in bytes.
    pub bytes: u64,
}

/// The staging folder of a run while an export uses it; it is removed at the end of the
/// export, however that ends.
struct StagingFolder {
    path: PathBuf,
}

impl Drop for StagingFolder {
    fn drop(&mut self) {
        // What stays is no file of the run, and the next order that needs the folder removes it.
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Who follows the merging of an adapter, and who may stop it.
struct Merging<'a> {
    progress: &'a mut dyn FnMut(ExportProgress),
    cancelled: &'a dyn Fn() -> bool,
}

impl Core {
    /// Exports the model of the run `run_id` of `project` to the new folder `target`, as
    /// `easylabs_weights::export_model` describes: the weights of one checkpoint of the run
    /// with the graph, a description and a README. A run that trained an adapter is exported as
    /// the model with the adapter computed in, and with the adapter as a file beside it.
    ///
    /// Only a state the run proves is exported: the run may not be running and not be
    /// damaged, its copies have to match its manifest, and the checkpoint has to be one its
    /// log records, with the size and checksum the log records. The run is locked while it
    /// is exported, so that no job continues it meanwhile. `target` may not exist or has
    /// to be an empty folder, outside the project folder and outside the settings of
    /// EasyLabs; messages name it by its own name.
    ///
    /// Nothing is written into a project folder open for reading only: its run is only kept
    /// from being continued if it has a lock file, and one that trained an adapter is refused,
    /// because its model is computed inside the run folder.
    pub fn export_run(
        &self,
        project: &Project,
        run_id: &str,
        target: &Path,
        options: &ExportOptions,
    ) -> Result<ExportReport, CoreError> {
        self.export_run_cancellable(project, run_id, target, options, &mut |_| {}, &never)
    }

    /// [`Core::export_run`], which tells `progress` how far the worker is that merges the
    /// adapter of the run, and which ends at once with that worker once `cancelled` says so;
    /// nothing of the export is written then. A run without an adapter needs no worker: its
    /// export reports nothing and goes on to its end. Until then the computer does not go to
    /// sleep by itself, as while a run computes.
    pub fn export_run_cancellable(
        &self,
        project: &Project,
        run_id: &str,
        target: &Path,
        options: &ExportOptions,
        progress: &mut dyn FnMut(ExportProgress),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ExportReport, CoreError> {
        // Reading, merging and writing a large model can take longer than a computer waits for
        // its person before it goes to sleep.
        let _awake = KeepAwake::begin();
        // A message names the export folder by its own name, never by the folders above it.
        let shown = target.file_name().map_or_else(
            || target.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let mut merging = Merging {
            progress,
            cancelled,
        };
        self.export_in(project, run_id, target, &shown, options, &mut merging)
            .map_err(|error| self.within(project)(error.name_folder(target, &shown)))
    }

    fn export_in(
        &self,
        project: &Project,
        run_id: &str,
        target: &Path,
        shown: &str,
        options: &ExportOptions,
        merging: &mut Merging<'_>,
    ) -> Result<ExportReport, CoreError> {
        let limits = &project.limits;
        let detail = runs::detail(project, run_id, &self.config().hardware)?;
        if detail.summary.state == RunState::Running {
            return Err(CoreError::RunBusy {
                run: run_id.to_owned(),
            });
        }
        // From here on no job can continue the run; the log is read again under the lock.
        let _lock = match self.writable(project) {
            Ok(_) => Some(run_folder::lock(&project.folder, run_id, limits)?),
            Err(CoreError::Trust(TrustError::ReadOnly)) => {
                run_folder::lock_for_reading(&project.folder, run_id, limits)?
            }
            Err(error) => return Err(error),
        };
        let mut found = Checkpoints::default();
        let log = runs::run_events(project, run_id, limits, &mut |event| {
            // One that was deleted to free its space is no checkpoint of the run any more.
            if runs::is_there(&project.folder, run_id, limits, event) {
                found.take(event);
            }
        })?;
        let mut checkpoints = found.checkpoints;
        let chosen = match options.step {
            None => checkpoints.pop(),
            Some(step) => checkpoints
                .into_iter()
                .rev()
                .find(|found| found.step == step),
        };
        let Some(recorded) = chosen else {
            return Err(match options.step {
                None => ExportError::NoCheckpoint,
                Some(step) => ExportError::NoCheckpointAt { step },
            }
            .into());
        };
        let step = recorded.step;
        let single = EventLog {
            events: vec![Event::Checkpoint {
                step,
                file: recorded.file.clone(),
                sha256: recorded.sha256.clone(),
            }],
            torn_tail: false,
        };
        let folder = run_folder(run_id);
        let checkpoint = single
            .resume_point(&project.folder, &folder, limits)?
            .ok_or(ExportError::NoCheckpoint)?
            .open(limits)?;

        let manifest = &detail.manifest;
        let graph = Graph::from_json(&read_in_project(
            &project.folder,
            &format!("{folder}/graph.json"),
            limits.graph.max_text_bytes,
            limits.files.max_file_bytes,
        )?)?;
        if graph.fingerprint()? != manifest.graph_sha256 {
            return Err(CoreError::RunMismatch {
                run: run_id.to_owned(),
                detail: "the copy graph.json has another fingerprint than recorded".to_owned(),
            });
        }
        let recipe = &detail.recipe;
        if recipe.fingerprint()? != manifest.recipe_sha256 {
            return Err(CoreError::RunMismatch {
                run: run_id.to_owned(),
                detail: "the copy recipe.json has another fingerprint than recorded".to_owned(),
            });
        }
        let finished = log.status == RunStatus::Finished
            && step == recipe.steps
            && log
                .last_checkpoint
                .as_ref()
                .is_some_and(|last| last.step == step);
        let request = ExportRequest {
            checkpoint,
            step,
            planned_steps: recipe.steps,
            finished,
            graph: &graph,
            recipe,
            recipe_fingerprint: &manifest.recipe_sha256,
            dataset_fingerprint: &manifest.dataset_sha256,
            engine: &manifest.engine,
            exported_utc: options.record_time.then(|| Moment::now().iso()),
            limits,
        };
        let places = ExportPlaces {
            project: Some(project.folder.clone()),
            settings: Some(self.config().settings.clone()),
        };
        if recipe.adapter.is_none() {
            return Ok(export_model(target, shown, &places, request)?);
        }
        // The export takes the opened files over, so they are closed before their folder goes.
        let (_staging, merged) = self.merge(project, &detail, recorded, merging)?;
        Ok(export_merged_model(
            target, shown, &places, request, merged,
        )?)
    }

    /// Lets a worker compute the adapter of `checkpoint` of the run `detail` into its model,
    /// and opens what it wrote. The run is locked by the caller.
    fn merge(
        &self,
        project: &Project,
        detail: &RunDetail,
        checkpoint: EvaluateCheckpoint,
        merging: &mut Merging<'_>,
    ) -> Result<(StagingFolder, MergedModel), CoreError> {
        let (root, manifest) = (&project.folder, &detail.manifest);
        let run_id = &manifest.run_id;
        let folder = run_folder(run_id);
        let limits = evaluation_limits(self, project);
        // Before anything is written: the worker computes with the blocks of the run.
        let blocks = run_blocks(project, manifest, &folder)?;
        // The worker writes into the run folder.
        self.writable(project)?;
        let staging_folder = run_folder::fresh_staging(root, run_id, &project.limits)?;
        let staging = StagingFolder {
            path: resolve_in_project(
                root,
                &format!("{folder}/{staging_folder}"),
                limits.graph.max_text_bytes,
            )?,
        };
        let request = Request::Merge {
            schema_version: SCHEMA_VERSION,
            job: MergeJob {
                project: root.clone(),
                run_folder: folder.clone(),
                run_id: run_id.clone(),
                recipe_sha256: manifest.recipe_sha256.clone(),
                graph_sha256: manifest.graph_sha256.clone(),
                blocks,
                limits,
                checkpoint,
                staging_folder: staging_folder.clone(),
            },
        };
        let folders = self.inside(project);
        let settings = self.worker_settings();
        let mut reported = Reported::new(MERGE_PARTS);
        let answer = ask_long(
            settings,
            &folders,
            &limits,
            &request,
            "merges the adapter",
            merging.cancelled,
            &mut |done, total| {
                let accepted = reported.accept(done, total)?;
                (merging.progress)(ExportProgress {
                    done: accepted.done_batches,
                    total: accepted.total_batches,
                });
                Ok(())
            },
        )?;
        let files = match answer {
            WorkerMessage::Merged { files } => files,
            _ => return Err(wrong_answer("merge")),
        };
        let open = |kind: RunFileKind, staged: &StagedFile| {
            let expected = format!("{staging_folder}/{}", run_folder::file_name(kind));
            open_staged(root, &folder, &expected, staged, &limits)
        };
        let weights = open(RunFileKind::MergedWeights, &files.weights)?;
        let adapter = files
            .adapter
            .as_ref()
            .filter(|_| ADAPTER_EXPORT.adapter)
            .map(|staged| open(RunFileKind::Adapter, staged))
            .transpose()?;
        Ok((staging, MergedModel { weights, adapter }))
    }
}

/// Opens the file `staged` a worker reported, if it is the file `expected` of the run folder
/// `folder` with the size and the checksum it stated.
fn open_staged(
    project: &Path,
    folder: &str,
    expected: &str,
    staged: &StagedFile,
    limits: &Limits,
) -> Result<VerifiedFile, CoreError> {
    if staged.file != expected {
        return Err(CoreError::WorkerProtocol {
            detail: format!("it names another file than \"{expected}\" for its answer"),
        });
    }
    let relative = format!("{folder}/{expected}");
    let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
    let most = limits.files.max_streamed_bytes;
    verify_file(&path, &staged.sha256, Some(staged.bytes), most)
        .map_err(|error| error.with_shown(&relative).into())
}
