//! The model of a run, ready to answer an input: prepared from the copies in the run folder
//! and filled with the weights of one of its checkpoints.
//!
//! The model is prepared for sequences of any length, since an input has a length of its
//! own. A checkpoint belongs to the batches of its run and can be continued only with
//! those, so its weights are taken from it by their names instead; what the optimizer kept
//! stays in the file. It is held to what an evaluation and a run that continues ask of it
//! all the same: the recorded checksum and steps ([`Recorded`]). Only the revision of the
//! built-in blocks that wrote it is not required to be that of this version: it is told
//! instead, for whoever shows the answer.
//!
//! The checkpoint of a run that trained an adapter holds the model as it was before and the
//! adapter next to it. The model goes in first, then the adapter with its numbers, so the
//! session computes as the run did after that step.

use crate::{
    blocks::run_registry,
    checkpoint::{ADAPTER_PREFIX, Recorded, STATE_PREFIX, same_names},
    codes,
    copies::RunCopies,
    failure::{coded, engine_call, failure},
    graph_input::{TokenInput, token_input, training_batch},
    lora,
    preference::preference_batch,
};
use easylabs_api::{CompileRequest, Engine, PortTypes, Session, WeightSource};
use easylabs_core::{
    Failure,
    protocol::{BlockRef, EvaluateCheckpoint, MergeJob, TryOutJob},
};
use easylabs_engine::{BurnEngine, RunKind, checkpoint_origin, reference_start};
use easylabs_ir::{Limits, Recipe, RunFileRecord};
use easylabs_weights::{WeightFile, WeightLimits, WeightsReader};
use std::{fs::File, iter::once, path::Path};

/// What the name of such a tensor starts with if a block of the graph keeps it.
const NODE_STATE_PREFIX: &str = "state:node.";
/// How many lengths of a sequence are tried to find out how a checkpoint was written.
const LENGTHS_TRIED: usize = 4_096;

/// The model of a run after one of its checkpoints, as an order names it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModelOfRun<'a> {
    project: &'a Path,
    run_folder: &'a str,
    run_id: &'a str,
    recipe_sha256: &'a str,
    graph_sha256: &'a str,
    blocks: &'a [BlockRef],
    limits: &'a Limits,
    checkpoint: &'a EvaluateCheckpoint,
    /// Whether the model is to compute, which needs what its blocks keep between steps.
    computes: bool,
    /// The code of the refusal of a checkpoint that holds another number of steps.
    refusal: &'static str,
}

impl<'a> From<&'a TryOutJob> for ModelOfRun<'a> {
    fn from(job: &'a TryOutJob) -> Self {
        Self {
            project: &job.project,
            run_folder: &job.run_folder,
            run_id: &job.run_id,
            recipe_sha256: &job.recipe_sha256,
            graph_sha256: &job.graph_sha256,
            blocks: &job.blocks,
            limits: &job.limits,
            checkpoint: &job.checkpoint,
            computes: true,
            refusal: codes::TRY_OUT,
        }
    }
}

impl<'a> From<&'a MergeJob> for ModelOfRun<'a> {
    fn from(job: &'a MergeJob) -> Self {
        Self {
            project: &job.project,
            run_folder: &job.run_folder,
            run_id: &job.run_id,
            recipe_sha256: &job.recipe_sha256,
            graph_sha256: &job.graph_sha256,
            blocks: &job.blocks,
            limits: &job.limits,
            checkpoint: &job.checkpoint,
            computes: false,
            refusal: codes::ADAPTER,
        }
    }
}

/// A model with its weights.
pub(crate) struct LoadedModel {
    /// The session; it is only evaluated.
    pub(crate) session: Box<dyn Session>,
    /// Where the input goes.
    pub(crate) input: TokenInput,
    /// The revision of the built-in blocks that wrote the checkpoint; none if it cannot be
    /// told.
    pub(crate) written_with: Option<u32>,
    /// Whether the session computes with an adapter the run trained.
    pub(crate) adapted: bool,
}

/// Prepares the model `job` and fills it from its checkpoint.
///
/// This is the one place a model to try out or to merge gets its weights: all of them, those
/// of an adapter included, come from the checkpoint, or the model is refused.
pub(crate) fn load(job: &ModelOfRun<'_>) -> Result<LoadedModel, Failure> {
    let limits = job.limits;
    let copies = RunCopies {
        project: job.project,
        run_folder: job.run_folder,
        run_id: job.run_id,
        limits,
    };
    let recipe = copies.recipe(job.recipe_sha256)?;
    let graph = copies.graph(job.graph_sha256)?;
    let input = token_input(&graph)?;
    let engine = BurnEngine::new();
    let registry = run_registry(job.project, job.blocks, &graph, limits, &engine)?;
    let batch = easylabs_std::batch_types();
    let request = CompileRequest {
        graph: &graph,
        registry: &registry,
        limits,
        batch: &batch,
        loss: &recipe.loss,
        optimizer: &recipe.optimizer,
        schedule: &recipe.schedule,
        total_steps: recipe.steps,
        device: recipe.device,
        seed: recipe.seed,
    };
    let mut session = engine_call("preparing the model", || engine.compile(&request))?;
    let checkpoint = Recorded {
        project: job.project,
        run_folder: job.run_folder,
        file: &job.checkpoint.file,
        sha256: &job.checkpoint.sha256,
        step: job.checkpoint.step,
        limits,
        refusal: job.refusal,
    };
    let filling = Filling {
        recipe: &recipe,
        context: input.context,
        length: None,
        computes: job.computes,
        reference: job.checkpoint.reference.as_ref(),
    };
    let written_with = filling.fill(session.as_mut(), &request, &checkpoint)?;
    Ok(LoadedModel {
        session,
        input,
        written_with,
        adapted: recipe.adapter.is_some(),
    })
}

/// How a session gets the model of a checkpoint by the names of its tensors.
pub(crate) struct Filling<'a> {
    /// The recipe of the run.
    pub(crate) recipe: &'a Recipe,
    /// The most tokens of a sequence.
    pub(crate) context: usize,
    /// The length the sequences of the run likely had, where that is known.
    pub(crate) length: Option<usize>,
    /// Whether the model is to compute, see [`ModelOfRun`].
    pub(crate) computes: bool,
    /// The file of the reference the run was measured against, for a run on preference pairs.
    pub(crate) reference: Option<&'a RunFileRecord>,
}

impl Filling<'_> {
    /// Puts the model of `checkpoint` into `session`, which was compiled for `request` and not
    /// changed since, and its trained adapter if the run has one; gives the revision of the
    /// built-in blocks that wrote the checkpoint, none if it cannot be told.
    pub(crate) fn fill(
        &self,
        session: &mut dyn Session,
        request: &CompileRequest<'_>,
        checkpoint: &Recorded<'_>,
    ) -> Result<Option<u32>, Failure> {
        let (mut weights, written_with) = checkpoint_weights(checkpoint, request, self)?;
        let plan = same_names(&weights.names());
        engine_call("loading the checkpoint", || {
            session.load_weights(&mut weights, &plan)
        })?;
        if let Some(adapter) = &self.recipe.adapter {
            lora::attach_trained(session, adapter, checkpoint)?;
        }
        Ok(written_with)
    }

    /// The batches the run may have had, the likely ones first.
    fn batches(&self) -> Vec<PortTypes> {
        if self.recipe.preference.is_some() {
            return vec![preference_batch()];
        }
        // How long the sequences of the run were stands only in its data, which a try-out does
        // not need: plain text fills the context, examples may be shorter.
        let rows = usize::try_from(self.recipe.batch).unwrap_or(usize::MAX);
        let known = self.length.filter(|length| *length != self.context);
        once(self.context)
            .chain(known)
            .chain(1..self.context)
            .take(LENGTHS_TRIED)
            .map(|length| training_batch(rows, length))
            .collect()
    }

    /// The identity of the model a run on preference pairs started with, as the reference file
    /// of the run of `checkpoint` states it; none if it states none.
    fn start_of_pairs(&self, checkpoint: &Recorded<'_>) -> Result<Option<String>, Failure> {
        let Some(reference) = self.reference else {
            return Ok(None);
        };
        let recorded = Recorded {
            file: &reference.file,
            sha256: &reference.sha256,
            ..*checkpoint
        };
        let file = recorded.open()?;
        let path = file.path().to_owned();
        let limits = WeightLimits::for_profile(checkpoint.limits);
        // It only says which revision wrote the checkpoint: one that says nothing of use leaves
        // that open.
        let stated = WeightsReader::new(file.into_file(), &limits)
            .ok()
            .and_then(|reader| reference_start(&path, reader.header().metadata()).ok());
        Ok(stated)
    }
}

/// The weights of the model in `checkpoint`, once it is the file the log recorded, without
/// those of an adapter of the run, and the revision of the built-in blocks that wrote it for
/// `request` as `run` says; none if it cannot be told.
fn checkpoint_weights(
    checkpoint: &Recorded<'_>,
    request: &CompileRequest<'_>,
    run: &Filling<'_>,
) -> Result<(WeightFile<File>, Option<u32>), Failure> {
    let limits = checkpoint.limits;
    let verified = checkpoint.open()?;
    let path = verified.path().to_owned();
    let reader = WeightsReader::new(verified.into_file(), &WeightLimits::for_profile(limits))
        .map_err(|error| coded(error.code(), &error))?;
    let (adapter, start) = (run.recipe.adapter.as_ref(), run.start_of_pairs(checkpoint)?);
    let kind = RunKind {
        adapter,
        preference: run.recipe.preference.as_ref().zip(start.as_deref()),
    };
    let origin = engine_call("reading how the checkpoint was written", || {
        let entries = reader.header().metadata();
        checkpoint_origin(request, &kind, run.batches(), &path, entries)
    })?;
    checkpoint.check_steps(origin.steps_done)?;
    // Without it the model would answer otherwise than it does in its run.
    let kept = reader
        .header()
        .tensors()
        .iter()
        .find(|tensor| tensor.name().starts_with(NODE_STATE_PREFIX));
    if let Some(kept) = kept.filter(|_| run.computes) {
        return Err(failure(
            codes::KEPT_STATE,
            format!(
                "a block of the model keeps \"{}\" between steps, which cannot be put into a \
                 model that is tried out",
                kept.name()
            ),
        ));
    }
    // An adapter the run did not train is no part of its model either: its tensors stay among
    // the weights, and the session refuses them.
    let weights = WeightFile::new(reader, |name| {
        !name.starts_with(STATE_PREFIX) && (adapter.is_none() || !name.starts_with(ADAPTER_PREFIX))
    })
    .map_err(|error| coded(error.code(), &error))?;
    Ok((weights, origin.revision))
}
