//! Preparing a run before its worker starts: the limits it may use, the copies it is
//! computed from, its folder and lock; and for a run that is continued, the checks of its
//! folder against its manifest and the checkpoint it continues from.

use crate::{
    CoreError, Project, RunOptions,
    own_blocks::{UsedBlock, used_blocks},
    protocol::{BlockRef, ResumeFrom, TrainJob},
    publish::publish_new,
    run_folder::{self, CHECKPOINTS_FOLDER, FILES_FOLDER, STAGING_FOLDER, run_folder},
    service::never,
    start,
    train_job::{Start, TrainPlan},
    training_kind,
    trust_store::TrustStore,
    worker_rules::verify_recorded,
};
use easylabs_data::{DataError, TRAIN_SPLIT, VALIDATION_SPLIT};
use easylabs_ir::{
    BlockSource, DatasetManifest, DatasetSplit, FreeConfirmation, Graph, Hardware, JsonFile,
    Limits, Recipe, RunIdentity, RunManifest, RunStatus, SCHEMA_VERSION, SafetyProfile, TrustError,
    read_in_project, resolve_in_project,
};
use std::{fs, path::Path};

/// The limits a run may use, and what has to be recorded for them.
struct RunLimits {
    limits: Limits,
    profile: SafetyProfile,
    /// Whether the user confirmed the free profile for the run.
    confirmed: bool,
    /// A confirmation the user gives with this request: it is recorded in the settings only
    /// once the run is prepared, so a run that is refused leaves none behind.
    to_record: Option<RunIdentity>,
}

impl RunLimits {
    /// Records the confirmation the user gave with this request, if there is one.
    fn record(&self, store: &TrustStore) -> Result<(), CoreError> {
        match &self.to_record {
            Some(identity) => store.confirm_free(identity).map(drop),
            None => Ok(()),
        }
    }
}

/// The limits `run_id` may use under the profile in effect, with the user's confirmation of
/// the free profile where it is needed. `confirm_free` is a new confirmation, which the
/// caller records once the run is prepared ([`RunLimits::record`]).
///
/// A confirmation counts for the one start or continuation it is given with: one recorded
/// for an earlier start of the run grants nothing, so every segment of a run in the free
/// profile is confirmed by the user right before it computes. The record in the settings
/// says what the user confirmed, it is no permission.
fn run_limits(
    hardware: &Hardware,
    project: &Project,
    run_id: &str,
    recipe_sha256: &str,
    confirm_free: bool,
) -> Result<RunLimits, CoreError> {
    let profile = project.effective.profile().ok_or(TrustError::ReadOnly)?;
    let identity = RunIdentity {
        project: project.folder.clone(),
        run_id: run_id.to_owned(),
        recipe_sha256: recipe_sha256.to_owned(),
    };
    let given = confirm_free && profile.requires_confirmation();
    let confirmation: Option<FreeConfirmation> =
        given.then(|| FreeConfirmation::given_by_user(identity.clone()));
    let limits = project
        .effective
        .run_limits(hardware, &identity, confirmation.as_ref())?;
    Ok(RunLimits {
        limits,
        profile,
        confirmed: confirmation.is_some(),
        to_record: given.then_some(identity),
    })
}

/// Reads a JSON file of the project, refused before it is read if it is larger than a JSON
/// file may be ([`json_bytes`](crate::project_write::json_bytes)).
fn read(project: &Path, relative: &str, limits: &Limits) -> Result<Vec<u8>, CoreError> {
    Ok(read_in_project(
        project,
        relative,
        limits.graph.max_text_bytes,
        crate::project_write::json_bytes(limits),
    )?)
}

/// What a run is made from besides its recipe that the project no longer has as it was
/// ([`Core::changed_since`](crate::Core::changed_since)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangedInput {
    /// The graph.
    Graph,
    /// The dataset: its description, or a file of it that the run read.
    Data,
    /// The source of a block of the project.
    Block,
    /// The weights the run started from.
    Start,
}

/// The first of what `manifest` pins that a new run of `recipe` would not get any more from
/// `project`, the way [`prepare_new`] reads it. What is gone or cannot be read counts as changed.
///
/// The files of the data and the weights are read whole. Once `cancelled` says so, that ends with
/// [`DataError::Cancelled`].
pub(crate) fn changed_input(
    project: &Project,
    recipe: &Recipe,
    manifest: &RunManifest,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<ChangedInput>, CoreError> {
    let (root, limits) = (&project.folder, &project.limits);
    // A file that was not read to its end because of a cancel did not prove anything.
    let changed = |input| {
        if cancelled() {
            Err(DataError::Cancelled.into())
        } else {
            Ok(Some(input))
        }
    };
    let graph = read(root, &recipe.graph, limits)
        .ok()
        .and_then(|bytes| Graph::from_json(&bytes).ok())
        .filter(|graph| graph.fingerprint().ok().as_ref() == Some(&manifest.graph_sha256));
    let Some(graph) = graph else {
        return changed(ChangedInput::Graph);
    };
    // On text a run reads only what it learns from, on pairs also those kept for checking.
    let on_pairs = recipe.preference.is_some();
    let is_read = |split: &DatasetSplit| {
        split.name == TRAIN_SPLIT || (on_pairs && split.name == VALIDATION_SPLIT)
    };
    let same = |split: &DatasetSplit| {
        let bytes = Some(split.bytes);
        verify_recorded(root, &split.file, &split.sha256, bytes, limits, cancelled).is_ok()
    };
    let data = read(root, &recipe.data, limits)
        .ok()
        .and_then(|bytes| DatasetManifest::from_json(&bytes).ok())
        .filter(|dataset| dataset.fingerprint().ok().as_ref() == Some(&manifest.dataset_sha256))
        .filter(|dataset| {
            dataset
                .splits
                .iter()
                .filter(|split| is_read(split))
                .all(same)
        });
    if data.is_none() {
        return changed(ChangedInput::Data);
    }
    let sources: Option<Vec<BlockSource>> = used_blocks(root, &graph, Some(recipe), limits)
        .ok()
        .map(|used| used.iter().map(UsedBlock::record).collect());
    let pinned = |source: &BlockSource| {
        let mut blocks = manifest.blocks.iter();
        blocks.any(|block| block.id == source.id && block.sha256 == source.sha256)
    };
    let sources = sources
        .filter(|sources| sources.len() == manifest.blocks.len() && sources.iter().all(pinned));
    let Some(sources) = sources else {
        return changed(ChangedInput::Block);
    };
    let start = start::find(project, recipe, &graph, &sources, cancelled)
        .ok()
        .map(|found| found.map(|found| found.record.sha256));
    let started = manifest.start.as_ref().map(|start| start.sha256.clone());
    if start == Some(started) {
        Ok(None)
    } else {
        changed(ChangedInput::Start)
    }
}

/// Prepares a new run of `recipe` in `project`.
pub(crate) fn prepare_new(
    store: &TrustStore,
    hardware: &Hardware,
    project: &Project,
    recipe: &Recipe,
    options: RunOptions,
) -> Result<TrainPlan, CoreError> {
    project.effective.profile().ok_or(TrustError::ReadOnly)?;
    let (run_id, run_path) = run_folder::allocate(&project.folder, &project.limits)?;
    // A temporary file that stays is named by its path inside the project.
    let mut left_over = Vec::new();
    let prepared = (|| {
        let lock = run_folder::lock(&project.folder, &run_id, &project.limits)?;
        let recipe_sha256 = recipe.fingerprint()?;
        let granted = run_limits(
            hardware,
            project,
            &run_id,
            &recipe_sha256,
            options.confirm_free,
        )?;
        let (limits, profile, confirmed) = (granted.limits, granted.profile, granted.confirmed);
        recipe.check(&limits)?;
        start::allow(profile, recipe)?;
        training_kind::allow(profile, recipe)?;
        let root = &project.folder;
        let graph_bytes = read(root, &recipe.graph, &limits)?;
        let graph = Graph::from_json(&graph_bytes)?;
        easylabs_ir::order(&graph, &limits.graph)?;
        crate::media::refuse_media_data(root, &recipe.data, &limits)?;
        let dataset_bytes = read(root, &recipe.data, &limits)?;
        let dataset = DatasetManifest::from_json(&dataset_bytes)?;
        dataset.check(&limits)?;
        training_kind::check_data(project, recipe, &dataset)?;
        let folder = run_folder(&run_id);
        let mut copy = |relative: &str, bytes: &[u8]| -> Result<(), CoreError> {
            let left = publish_new(&run_path.join(relative), bytes)?;
            left_over.extend(left.map(|left| left.beside(&format!("{folder}/{relative}"))));
            Ok(())
        };
        // The copy of the recipe is written only if a continuation can read it again.
        let recipe_bytes = recipe.to_json()?;
        crate::project_write::check_json_size(&recipe_bytes, "recipe.json", &limits)?;
        copy("recipe.json", &recipe_bytes)?;
        copy("graph.json", &graph_bytes)?;
        copy("dataset.json", &dataset_bytes)?;
        let used = used_blocks(root, &graph, Some(recipe), &limits)?;
        if !used.is_empty() {
            let copies = run_path.join("blocks");
            fs::create_dir(&copies)
                .map_err(|error| CoreError::io("creating the folder", &copies, &error))?;
        }
        for (relative, bytes) in used.iter().flat_map(|block| &block.copies) {
            copy(relative, bytes)?;
        }
        let sources: Vec<BlockSource> = used.iter().map(UsedBlock::record).collect();
        let blocks = used
            .iter()
            .map(|block| block.reference(Some(folder.as_str())))
            .collect();
        let found = start::find(project, recipe, &graph, &sources, &never)?;
        let (start_record, start_job) = found.map(|found| (found.record, found.job)).unzip();
        let draft = RunManifest {
            schema_version: SCHEMA_VERSION,
            run_id: run_id.clone(),
            created_utc: crate::clock::Moment::now().iso(),
            recipe_sha256: recipe_sha256.clone(),
            graph_sha256: graph.fingerprint()?,
            dataset_sha256: dataset.fingerprint()?,
            blocks: sources,
            engine: easylabs_ir::EngineInfo {
                name: String::new(),
                version: String::new(),
            },
            device: String::new(),
            profile,
            free_profile_confirmed: confirmed,
            limits,
            start: start_record,
            files: Vec::new(),
        };
        let staging_folder = run_folder::fresh_staging(root, &run_id, &project.limits)?;
        let job = TrainJob {
            project: root.clone(),
            run_folder: folder,
            run_id: run_id.clone(),
            recipe_sha256,
            graph_sha256: draft.graph_sha256.clone(),
            dataset_sha256: draft.dataset_sha256.clone(),
            blocks,
            limits,
            staging_folder,
            resume: None,
            start: start_job,
            stop_after: options.stop_after,
        };
        granted.record(store)?;
        Ok(TrainPlan {
            project: root.clone(),
            run_path: run_path.clone(),
            job,
            segment: 1,
            steps: recipe.steps,
            adapter: recipe.adapter.is_some(),
            pairs: recipe.preference.is_some(),
            limits,
            start: Start::New {
                draft: Box::new(draft),
            },
            lock: Some(lock),
            left_over: std::mem::take(&mut left_over),
            away: None,
        })
    })();
    prepared.map_err(|error: CoreError| {
        // The folder of the run goes with everything in it. If it cannot, the temporary
        // files that still stay in it are named with the error.
        if fs::remove_dir_all(&run_path).is_ok() {
            return error;
        }
        left_over.retain(|left| fs::symlink_metadata(&left.path).is_ok());
        error.leaving(left_over)
    })
}

/// Prepares the next segment of the run `run_id` of `project`.
pub(crate) fn prepare_resume(
    store: &TrustStore,
    hardware: &Hardware,
    project: &Project,
    run_id: &str,
    options: RunOptions,
) -> Result<TrainPlan, CoreError> {
    project.effective.profile().ok_or(TrustError::ReadOnly)?;
    let root = &project.folder;
    let reading = &project.limits;
    let run_path = run_folder::existing(root, run_id, reading)?;
    // Two machines never compute one run at the same time, and what a machine still has of it
    // comes here first.
    crate::elsewhere::refuse_if_seen_there(project, run_id)?;
    let folder = run_folder(run_id);
    let in_run = |name: &str| format!("{folder}/{name}");
    for name in [
        "run.lock",
        "events.jsonl",
        CHECKPOINTS_FOLDER,
        FILES_FOLDER,
        STAGING_FOLDER,
    ] {
        resolve_in_project(root, &in_run(name), reading.graph.max_text_bytes)?;
    }
    let lock = run_folder::lock(root, run_id, reading)?;
    // Asked again under the lock: until now another program could still send the run away.
    crate::elsewhere::refuse_while_there(project, run_id)?;
    // The state of the run by the one table, with the limits the run was made with: only a
    // run whose files prove where it stands goes on.
    let assessed = crate::runs::assess(root, run_id, reading, &mut |_| {})?;
    if assessed.log.status == RunStatus::Finished {
        return Err(CoreError::RunFinished {
            run: run_id.to_owned(),
        });
    }
    let checkpoint_device = assessed.checkpoint_device;
    let (manifest, recipe, summary) = (assessed.manifest, assessed.recipe, assessed.log);
    start::check_record(run_id, &recipe, &manifest)?;
    // Each segment has a folder of checkpoints, and a run folder holds no more folders than
    // a reader reads.
    let segment = summary.segments.saturating_add(1);
    if usize::try_from(segment).map_or(true, |segment| segment > reading.files.max_entries) {
        return Err(CoreError::Invalid {
            what: format!("continuing the run \"{run_id}\""),
            reason: format!(
                "it was computed in {} segments, as many as a run may have; it is not \
                 continued again",
                summary.segments
            ),
        });
    }
    let recipe_sha256 = recipe.fingerprint()?;
    let granted = run_limits(
        hardware,
        project,
        run_id,
        &recipe_sha256,
        options.confirm_free,
    )?;
    // The limits in effect now have to allow those the record names; the segment then
    // computes under the recorded ones, so that the record holds for every segment of the
    // run, whichever profile is in effect when it is continued. Only of memory it gets no more
    // than the machine it goes on on has to give.
    let limits = crate::runs::check_now(root, run_id, &manifest, &recipe, &granted.limits)?;
    start::allow(granted.profile, &recipe)?;
    training_kind::allow(granted.profile, &recipe)?;
    if let Some(record) = &summary.last_checkpoint {
        crate::runs::checkpoint_ref(root, run_id, record, &limits)?.open(&limits)?;
    }
    let blocks = manifest
        .blocks
        .iter()
        .map(|source| BlockRef {
            id: source.id.clone(),
            file: in_run(&source.file),
            sha256: source.sha256.clone(),
        })
        .collect();
    let resume = summary.last_checkpoint.as_ref().map(|record| ResumeFrom {
        step: record.step,
        file: record.file.clone(),
        sha256: record.sha256.clone(),
        loss: record.loss,
        reference: summary.reference.clone(),
    });
    // A checkpoint of its own holds every number of the run, the model under an adapter
    // included. Only without one does the run begin once more with the weights it started
    // from. A run that trains the whole model on preference pairs needs them always: its
    // checkpoints are bound to the model the run started with, which they no longer hold.
    let whole_model_on_pairs = recipe.preference.is_some() && recipe.adapter.is_none();
    let start = if resume.is_none() || whole_model_on_pairs {
        start::find_again(project, run_id, &manifest)?
    } else {
        None
    };
    granted.record(store)?;
    // The last change before the job: a continuation refused before leaves the folder of
    // the run as it was.
    let staging_folder = run_folder::fresh_staging(root, run_id, reading)?;
    let job = TrainJob {
        project: root.clone(),
        run_folder: folder,
        run_id: run_id.to_owned(),
        recipe_sha256,
        graph_sha256: manifest.graph_sha256.clone(),
        dataset_sha256: manifest.dataset_sha256.clone(),
        blocks,
        limits,
        staging_folder,
        resume,
        start,
        stop_after: options.stop_after,
    };
    Ok(TrainPlan {
        project: root.clone(),
        run_path,
        job,
        segment,
        steps: recipe.steps,
        adapter: recipe.adapter.is_some(),
        pairs: recipe.preference.is_some(),
        limits,
        start: Start::Resume {
            // Without a checkpoint nothing is carried over; the record still names the
            // device the run was made on.
            device: checkpoint_device.unwrap_or_else(|| manifest.device.clone()),
            allow_other_device: options.allow_other_device,
            manifest: Box::new(manifest),
            valid_bytes: summary.valid_bytes,
        },
        lock: Some(lock),
        left_over: Vec::new(),
        away: None,
    })
}
