//! A run on preference pairs as a training, a check and an evaluation use it: the pairs its
//! dataset holds, the session it computes with, its reference and its steps.
//!
//! The pairs reach the model byte by byte, as plain text does; the core refuses a model with a
//! tokenizer of its own before a worker starts.

use super::{
    Alive, ByteEncoder, Halt, PairData, PairSource, REFERENCE_FILE, ReferenceSource, TokenRules,
    check_graph, evaluate, load_pairs, reference, step, step_measures,
};
use crate::{
    checkpoint::{Saved, Staging},
    codes,
    failure::{coded, engine_call, failure},
    graph_input::TokenInput,
};
use easylabs_api::{PreferenceReference, Session};
use easylabs_core::{Failure, protocol::TrainJob};
use easylabs_data::{TRAIN_SPLIT, VALIDATION_SPLIT};
use easylabs_ir::{
    DatasetManifest, Event, Graph, Limits, Measure, Recipe, RunFileKind, resolve_in_project,
};
use std::path::Path;

/// The pairs a run learns from, and those it is measured on where a checkpoint is due.
pub(crate) struct PairRun {
    learned: PairData,
    /// The pairs of the part `validation`, if the dataset has one.
    held_out: Option<PairData>,
    /// What the model gave the pairs before the first step; none until
    /// [`PairRun::begin`] has it.
    reference: Option<PreferenceReference>,
}

/// What a step computed, on pairs or on sequences.
pub(crate) struct StepDone {
    /// The number of the step, counted from 0 as the engine counts.
    pub(crate) step: u64,
    pub(crate) loss: f32,
    pub(crate) learning_rate: f32,
    pub(crate) measures: Vec<Measure>,
}

/// A measure as the log records it.
fn measure((name, value): (&'static str, f64)) -> Measure {
    Measure {
        name: name.to_owned(),
        value,
    }
}

/// The failure of a computation that was stopped because the core is gone.
fn unread() -> Failure {
    failure(codes::PROTOCOL, "the core no longer reads the output")
}

impl Halt {
    /// This as a failure, for a computation nobody but a core that is gone stops.
    pub(crate) fn into_failure(self) -> Failure {
        match self {
            Self::Cancelled => unread(),
            Self::Failed(failure) => failure,
        }
    }
}

/// Turns `session` into a run on pairs, if `recipe` asks for one. It holds the model the run
/// starts with, and its new adapter if it trains one.
pub(crate) fn prefer(session: &mut dyn Session, recipe: &Recipe) -> Result<(), Failure> {
    match &recipe.preference {
        Some(preference) => engine_call("preparing the training on preference pairs", || {
            session.prefer(preference)
        }),
        None => Ok(()),
    }
}

/// Reads the pairs of the part `split` of `dataset` for a model with the token input `input`.
pub(crate) fn split(
    project: &Path,
    dataset: &DatasetManifest,
    split: &str,
    input: &TokenInput,
    limits: &Limits,
    alive: &mut Alive<'_>,
) -> Result<PairData, Halt> {
    let mut rules = TokenRules {
        encoder: &mut ByteEncoder,
        start: None,
        vocabulary: usize::try_from(input.vocab).unwrap_or(0),
        context: input.context,
    };
    let source = PairSource {
        project,
        dataset,
        split,
        limits,
    };
    load_pairs(&source, &mut rules, alive)
}

impl PairRun {
    /// Reads the pairs of `dataset` for a run that computes `graph` with the token input
    /// `input`, once the graph is one such a run is offered for.
    pub(crate) fn load(
        project: &Path,
        dataset: &DatasetManifest,
        graph: &Graph,
        input: &TokenInput,
        limits: &Limits,
        alive: &mut Alive<'_>,
    ) -> Result<Self, Halt> {
        check_graph(graph)?;
        let learned = split(project, dataset, TRAIN_SPLIT, input, limits, alive)?;
        let kept = dataset
            .splits
            .iter()
            .any(|split| split.name == VALIDATION_SPLIT);
        let held_out = if kept {
            let pairs = split(project, dataset, VALIDATION_SPLIT, input, limits, alive)?;
            Some(pairs)
        } else {
            None
        };
        Ok(Self {
            learned,
            held_out,
            reference: None,
        })
    }

    /// The number of pairs the run learns from.
    pub(crate) fn pairs(&self) -> usize {
        self.learned.len()
    }

    /// The longest text the model reads of a pair the run learns from, in tokens.
    pub(crate) fn longest(&self) -> usize {
        self.learned.longest()
    }

    /// Gets the reference before the first step of the segment `job`. A run that begins
    /// computes it, in groups of `batch` pairs, and gets the file it was written to, to report
    /// it. A run that goes on from a checkpoint reads the file its log names and never computes
    /// it again: its model is no longer the one the run started with.
    pub(crate) fn begin(
        &mut self,
        session: &mut dyn Session,
        job: &TrainJob,
        batch: usize,
        alive: &mut Alive<'_>,
    ) -> Result<Option<Saved>, Halt> {
        let limits = &job.limits;
        let Some(resume) = &job.resume else {
            let (file, path) = Staging::from(job).place(REFERENCE_FILE)?;
            let source = ReferenceSource::Compute(&path);
            let computed = reference(session, &self.learned, batch, source, limits, alive)?;
            self.reference = Some(computed.values);
            return Ok(computed.saved.map(|saved| Saved {
                event: Event::File {
                    step: 0,
                    kind: RunFileKind::PreferenceReference,
                    file: file.clone(),
                    sha256: saved.sha256,
                    bytes: saved.bytes,
                },
                file,
                left_over: saved.left_over,
            }));
        };
        let Some(record) = &resume.reference else {
            return Err(failure(
                codes::RESUME,
                "the order continues a run on preference pairs without naming its reference",
            )
            .into());
        };
        let relative = format!("{}/{}", job.run_folder, record.file);
        let path = resolve_in_project(&job.project, &relative, limits.graph.max_text_bytes)
            .map_err(|error| coded(error.code(), &error))?;
        let source = ReferenceSource::Saved {
            file: &path,
            sha256: &record.sha256,
        };
        let read = reference(session, &self.learned, batch, source, limits, alive)?;
        self.reference = Some(read.values);
        Ok(None)
    }

    /// Trains the step that follows `done` steps on `batch` pairs.
    pub(crate) fn step(
        &self,
        session: &mut dyn Session,
        seed: u64,
        done: u64,
        batch: usize,
    ) -> Result<StepDone, Failure> {
        let reference = self.reference.as_ref().ok_or_else(|| {
            failure(
                codes::PREFERENCE_DATA,
                "a step on preference pairs needs their reference first",
            )
        })?;
        let report = step(session, &self.learned, reference, seed, done, batch)?;
        Ok(StepDone {
            step: report.step,
            loss: report.loss,
            learning_rate: report.learning_rate,
            measures: step_measures(&report).map(measure).into(),
        })
    }

    /// How the model judges the pairs that were held out, in groups of `batch` pairs; nothing
    /// if there are none.
    pub(crate) fn held_out(
        &self,
        session: &mut dyn Session,
        batch: usize,
        alive: &mut Alive<'_>,
    ) -> Result<Vec<Measure>, Halt> {
        let Some(pairs) = &self.held_out else {
            return Ok(Vec::new());
        };
        let judged = evaluate(session, pairs, batch, alive)?;
        Ok(judged.held_out_measures().map(measure).into())
    }
}
