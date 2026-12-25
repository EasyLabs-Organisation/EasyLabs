//! Training one segment of a run.

use crate::{
    Outcome,
    blocks::run_registry,
    channel::{CancelFlag, Output},
    checkpoint::{self, Recorded},
    codes,
    data::{SplitData, load_training},
    evaluate::Pace,
    failure::{coded, engine_call, failure, guarded, within},
    graph_input::{token_input, training_batch},
    lora,
    preference::{
        Alive, Halt, preference_batch,
        run::{PairRun, StepDone, prefer},
    },
    start, steps,
};
use easylabs_api::{CompileRequest, Engine, Session};
use easylabs_core::{
    Failure,
    protocol::{TrainJob, WorkerMessage},
};
use easylabs_engine::BurnEngine;
use easylabs_ir::{
    DatasetManifest, DeviceChoice, Event, Graph, JsonFile, Limits, Measure, Recipe, SCHEMA_VERSION,
    read_in_project,
};
use std::{ops::ControlFlow, time::Instant};

const BYTES_PER_MIB: u64 = 1024 * 1024;
/// A checkpoint may take this share of the worker's memory (here a quarter): loading one
/// holds up to three copies at once, see `BurnEngine::with_checkpoint_limit`.
const CHECKPOINT_SHARE_OF_MEMORY: u64 = 4;

/// The largest checkpoint of a run under `limits`: what fits beside the session in the
/// worker's memory, and never more than a file the run may stream.
pub(crate) fn checkpoint_limit(limits: &Limits) -> u64 {
    let share = u64::from(limits.worker.memory_mib).saturating_mul(BYTES_PER_MIB)
        / CHECKPOINT_SHARE_OF_MEMORY;
    share.min(limits.files.max_streamed_bytes)
}

/// What a run learns from.
enum Data {
    /// Sequences of a text or examples.
    Sequences(SplitData),
    /// Preference pairs.
    Pairs(Box<PairRun>),
}

/// Everything a segment is computed from, read from the copies in the run folder.
struct Prepared {
    recipe: Recipe,
    data: Data,
    session: Box<dyn Session>,
    device: String,
}

/// Trains the segment `job` and reports it on `output` until it ends or `cancel` is set.
pub(crate) fn run<W: std::io::Write>(
    job: &TrainJob,
    cancel: &CancelFlag,
    output: &mut Output<W>,
) -> Outcome {
    // Everything before the first step, the look for the device included, is guarded: a
    // panic in it is reported as a failure with a code.
    let prepared = match guarded("preparing the run", || prepare(job, output)) {
        Ok(prepared) => prepared,
        Err(failure) => return output.fail(&within(failure, &job.project)),
    };
    let mut segment = Segment {
        job,
        prepared,
        output,
        done: job.resume.as_ref().map_or(0, |resume| resume.step),
        last_checkpoint: job.resume.as_ref().map(|resume| resume.step),
        last_loss: job.resume.as_ref().and_then(|resume| resume.loss),
    };
    match segment.train(cancel) {
        Ok(outcome) => outcome,
        Err(failure) => segment.output.fail(&within(failure, &job.project)),
    }
}

/// Reads a copy of the run folder and checks its fingerprint against the one the core
/// recorded.
fn read_copy<T>(
    job: &TrainJob,
    name: &str,
    expected: &str,
    parse: impl FnOnce(&[u8]) -> Result<(T, String), Failure>,
) -> Result<T, Failure> {
    let limits = &job.limits;
    let bytes = read_in_project(
        &job.project,
        &format!("{}/{name}", job.run_folder),
        limits.graph.max_text_bytes,
        limits.files.max_file_bytes,
    )
    .map_err(|error| coded(error.code(), &error))?;
    let (value, found) = parse(&bytes)?;
    if found != expected {
        return Err(failure(
            codes::COPY_CHANGED,
            format!(
                "the copy {name} of the run \"{}\" is not the file the core recorded",
                job.run_id
            ),
        ));
    }
    Ok(value)
}

/// Tells the core that the worker is alive, not more often than `pace` allows; says whether the
/// core still reads.
fn sign_of_life<W: std::io::Write>(output: &mut Output<W>, pace: &mut Pace) -> bool {
    !pace.is_due(Instant::now()) || output.send(&WorkerMessage::Progress { done: 0, total: 1 })
}

fn prepare<W: std::io::Write>(job: &TrainJob, output: &mut Output<W>) -> Result<Prepared, Failure> {
    let limits = &job.limits;
    let format = |error: easylabs_ir::FormatError| coded(error.code(), &error);
    let graph_error = |error: easylabs_ir::GraphError| coded(error.code(), &error);
    let recipe = read_copy(job, "recipe.json", &job.recipe_sha256, |bytes| {
        let recipe = Recipe::from_json(bytes).map_err(format)?;
        let found = recipe.fingerprint().map_err(format)?;
        Ok((recipe, found))
    })?;
    let graph = read_copy(job, "graph.json", &job.graph_sha256, |bytes| {
        let graph = Graph::from_json(bytes).map_err(graph_error)?;
        let found = graph.fingerprint().map_err(graph_error)?;
        Ok((graph, found))
    })?;
    let dataset = read_copy(job, "dataset.json", &job.dataset_sha256, |bytes| {
        let dataset = DatasetManifest::from_json(bytes).map_err(format)?;
        let found = dataset.fingerprint().map_err(format)?;
        Ok((dataset, found))
    })?;
    recipe.check(limits).map_err(format)?;
    dataset.check(limits).map_err(format)?;
    let input = token_input(&graph)?;
    let (data, batch) = if recipe.preference.is_some() {
        let mut pace = Pace::default();
        let mut alive = || {
            if sign_of_life(output, &mut pace) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        };
        let pairs = PairRun::load(&job.project, &dataset, &graph, &input, limits, &mut alive)
            .map_err(Halt::into_failure)?;
        (Data::Pairs(Box::new(pairs)), preference_batch())
    } else {
        let data = load_training(&job.project, &dataset, &input, limits)?;
        let rows = usize::try_from(recipe.batch).unwrap_or(usize::MAX);
        let batch = training_batch(rows, data.length());
        (Data::Sequences(data), batch)
    };
    let engine = BurnEngine::new().with_checkpoint_limit(checkpoint_limit(limits));
    let registry = run_registry(&job.project, &job.blocks, &graph, limits, &engine)?;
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
    let mut session = engine_call("preparing the run", || engine.compile(&request))?;
    // A checkpoint of a run that trains the whole model on pairs continues only the model the
    // run started with, so that one comes first there too.
    let whole_model_on_pairs = recipe.preference.is_some() && recipe.adapter.is_none();
    if job.resume.is_none() || whole_model_on_pairs {
        let weights = job.start.as_ref();
        start::begin(
            session.as_mut(),
            &graph,
            &job.project,
            &recipe,
            weights,
            limits,
        )?;
    }
    if let Some(resume) = &job.resume {
        if resume.step > recipe.steps {
            return Err(failure(
                codes::RESUME,
                format!(
                    "the order continues from step {}, the recipe has {} steps",
                    resume.step, recipe.steps
                ),
            ));
        }
        let checkpoint = Recorded {
            project: &job.project,
            run_folder: &job.run_folder,
            file: &resume.file,
            sha256: &resume.sha256,
            step: resume.step,
            limits,
            refusal: codes::RESUME,
        };
        checkpoint.load_into(session.as_mut(), &recipe)?;
    } else {
        lora::attach(session.as_mut(), &recipe)?;
        prefer(session.as_mut(), &recipe)?;
    }
    let device = device_name(&engine, recipe.device);
    Ok(Prepared {
        recipe,
        data,
        session,
        device,
    })
}

/// The name of the device of kind `kind`, as the engine lists it. A run on the processor
/// does not look for a graphics card.
fn device_name(engine: &BurnEngine, kind: DeviceChoice) -> String {
    engine.device(kind).map_or_else(
        || match kind {
            DeviceChoice::Cpu => "cpu".to_owned(),
            DeviceChoice::Gpu => "gpu".to_owned(),
        },
        |device| device.name,
    )
}

/// A segment being trained.
struct Segment<'a, W: std::io::Write> {
    job: &'a TrainJob,
    prepared: Prepared,
    output: &'a mut Output<W>,
    /// The steps done, counted by the worker; the engine's own count is checked against it.
    done: u64,
    last_checkpoint: Option<u64>,
    last_loss: Option<f64>,
}

impl<W: std::io::Write> Segment<'_, W> {
    /// Sends `event`, once it is a valid line of an event log.
    fn emit(&mut self, event: Event) -> Result<(), Failure> {
        event.to_line().map_err(|error| {
            failure(
                codes::PROTOCOL,
                format!("the engine reported a value that cannot be logged: {error}"),
            )
        })?;
        if self.output.send(&WorkerMessage::Event { event }) {
            Ok(())
        } else {
            Err(failure(
                codes::PROTOCOL,
                "the core no longer reads the output",
            ))
        }
    }

    /// Gets the reference of a run on preference pairs, and reports its file if it was
    /// computed; says whether the run goes on, which it does not once `cancel` is set.
    fn reference(&mut self, cancel: &CancelFlag) -> Result<bool, Failure> {
        let job = self.job;
        let begun = self.on_pairs(cancel, |pairs, session, rows, alive| {
            pairs.begin(session, job, rows, alive)
        })?;
        match begun {
            Some(saved) => {
                if let Some(saved) = saved.flatten() {
                    self.report(saved)?;
                }
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// How the model judges the pairs that were held out; nothing for a run without such
    /// pairs, and nothing once `cancel` is set.
    fn held_out(&mut self, cancel: &CancelFlag) -> Result<Vec<Measure>, Failure> {
        let judged = self.on_pairs(cancel, |pairs, session, rows, alive| {
            pairs.held_out(session, rows, alive)
        })?;
        Ok(judged.flatten().unwrap_or_default())
    }

    /// Lets `compute` do something long with the pairs of a run on preference pairs, the
    /// session and the pairs of a step, while the core is told that the worker is alive.
    /// `Some(None)` for another run, none once `cancel` is set.
    fn on_pairs<T>(
        &mut self,
        cancel: &CancelFlag,
        compute: impl FnOnce(&mut PairRun, &mut dyn Session, usize, &mut Alive<'_>) -> Result<T, Halt>,
    ) -> Result<Option<Option<T>>, Failure> {
        let Prepared {
            recipe,
            data,
            session,
            ..
        } = &mut self.prepared;
        let Data::Pairs(pairs) = data else {
            return Ok(Some(None));
        };
        let rows = usize::try_from(recipe.batch).unwrap_or(usize::MAX);
        let output = &mut *self.output;
        let mut pace = Pace::default();
        let mut alive = || {
            if cancel.is_set() || !sign_of_life(output, &mut pace) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        match compute(pairs, session.as_mut(), rows, &mut alive) {
            Ok(computed) => Ok(Some(Some(computed))),
            Err(Halt::Cancelled) if cancel.is_set() => Ok(None),
            Err(halt) => Err(halt.into_failure()),
        }
    }

    /// Trains the next step.
    fn step(&mut self) -> Result<StepDone, Failure> {
        let Prepared {
            recipe,
            data,
            session,
            ..
        } = &mut self.prepared;
        let rows = usize::try_from(recipe.batch).unwrap_or(usize::MAX);
        match data {
            Data::Sequences(data) => {
                let batch = data.batch(recipe.seed, self.done, rows)?;
                let report = engine_call("computing a step", || session.train_step(&batch))?;
                Ok(StepDone {
                    step: report.step,
                    loss: report.loss,
                    learning_rate: report.learning_rate,
                    measures: Vec::new(),
                })
            }
            Data::Pairs(pairs) => pairs.step(session.as_mut(), recipe.seed, self.done, rows),
        }
    }

    /// Writes a checkpoint of the steps done, unless the last one holds them already.
    fn checkpoint(&mut self) -> Result<(), Failure> {
        let step = self.done;
        if self.last_checkpoint == Some(step) {
            return Ok(());
        }
        let saved = checkpoint::save(self.prepared.session.as_ref(), self.job, step)?;
        self.report(saved)?;
        self.last_checkpoint = Some(step);
        Ok(())
    }

    /// Writes the trained adapter as a file of its own, if the recipe trains one.
    fn adapter(&mut self) -> Result<(), Failure> {
        if self.prepared.recipe.adapter.is_none() {
            return Ok(());
        }
        let session = self.prepared.session.as_ref();
        let saved = checkpoint::save_adapter(session, self.job, self.done)?;
        self.report(saved)
    }

    /// Reports a file of the run that was written.
    fn report(&mut self, saved: checkpoint::Saved) -> Result<(), Failure> {
        self.emit(saved.event)?;
        // The file is complete; a temporary file the engine could not remove goes to
        // the core, which removes it or reports it.
        if let Some(left) = saved.left_over {
            let message = WorkerMessage::LeftOver {
                target: saved.file,
                file: left.shown,
                reason: left.reason,
            };
            if !self.output.send(&message) {
                return Err(failure(
                    codes::PROTOCOL,
                    "the core no longer reads the output",
                ));
            }
        }
        Ok(())
    }

    fn train(&mut self, cancel: &CancelFlag) -> Result<Outcome, Failure> {
        let planned = self.prepared.recipe.steps;
        steps::check_start(self.done, self.prepared.session.steps_done())?;
        self.emit(Event::Started {
            schema_version: SCHEMA_VERSION,
            run_id: self.job.run_id.clone(),
            step: self.done,
            device: self.prepared.device.clone(),
            inputs_sha256: None,
        })?;
        // Only a recipe that says what the model starts from may leave a part of it as it is.
        if self.prepared.recipe.start.is_some() {
            let session = &self.prepared.session;
            let counted = engine_call("counting the numbers that train", || {
                session.parameter_count()
            })?;
            self.emit(Event::Parameters {
                step: self.done,
                trainable: counted.trainable,
                frozen: counted.frozen,
            })?;
        }
        if !self.reference(cancel)? {
            return self.cancelled();
        }
        // What the pairs held out say before the run learns anything, so that a person sees what
        // it changed. A run that goes on from a checkpoint has it in its log already.
        if self.done == 0 {
            let values = self.held_out(cancel)?;
            if !values.is_empty() {
                self.emit(Event::Measures { step: 0, values })?;
            }
        }
        while self.done < planned {
            let stop = self.job.stop_after.is_some_and(|after| self.done >= after);
            if cancel.is_set() || stop {
                return self.cancelled();
            }
            let mut report = self.step()?;
            let held = self.prepared.session.steps_done();
            let step = steps::counted_step(self.done, report.step, held)?;
            self.done = step;
            let loss = f64::from(report.loss);
            self.emit(Event::Step {
                step,
                loss,
                learning_rate: f64::from(report.learning_rate),
            })?;
            self.last_loss = Some(loss);
            let due = step.is_multiple_of(self.prepared.recipe.checkpoint_every);
            if due || step == planned {
                report.measures.extend(self.held_out(cancel)?);
            }
            if !report.measures.is_empty() {
                self.emit(Event::Measures {
                    step,
                    values: report.measures,
                })?;
            }
            if due && step < planned {
                self.checkpoint()?;
            }
        }
        self.checkpoint()?;
        self.adapter()?;
        let Some(loss) = self.last_loss else {
            return Err(failure(
                codes::RESUME,
                "the run is at its last step, but the log recorded no loss for it",
            ));
        };
        self.emit(Event::Finished {
            step: self.done,
            loss,
        })?;
        Ok(Outcome::Done)
    }

    fn cancelled(&mut self) -> Result<Outcome, Failure> {
        if self.done > 0 {
            self.checkpoint()?;
        }
        self.emit(Event::Cancelled { step: self.done })?;
        Ok(Outcome::Done)
    }
}
