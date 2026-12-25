//! Evaluating a checkpoint of a run on a split of a dataset, without training.
//!
//! The worker reads the copies of the run folder the order names, each checked against the
//! fingerprint the core recorded, prepares the model exactly as the run did (same graph,
//! blocks, batch size and seed), loads the checkpoint after checking its checksum, and runs
//! the model on the split without changing it. It writes nothing. While it runs, it tells the
//! core how many of the batches are done: once before the first batch, after the last one, and
//! in between as often as [`Pace`] allows.
//!
//! Plain text is cut from its start into pieces of `context + 1` bytes: a sequence and the
//! byte that follows it, the form of a sequence in training. In a split of examples every
//! example is a sequence, in the order of the file. Every sequence is evaluated, in order and
//! in batches of the batch size of the recipe, of which the last one may be smaller: so runs
//! with other batch sizes are measured on the same data. The loss is the mean over the
//! sequences, where each batch counts with the loss it gave as often as it has sequences,
//! summed in order as 64-bit numbers, so the same checkpoint and the same data give the same
//! bits. Where the first output of the model holds a score for every possible answer at every
//! position, the worker also counts the positions whose highest score (the first one, on a
//! tie) is the right answer.
//!
//! A run on preference pairs is evaluated on the pairs of a split: how often its model gives
//! the preferred answer the higher probability, by how much, and its loss on the tokens of the
//! preferred answers.

use crate::{
    Outcome,
    blocks::run_registry,
    channel::Output,
    checkpoint::Recorded,
    codes,
    copies::RunCopies,
    data::load_split,
    failure::{coded, engine_call, failure, guarded, within},
    graph_input::{TokenInput, token_input, training_batch},
    model::Filling,
    preference::{
        Halt, evaluate as judge, preference_batch,
        run::{prefer, split},
    },
    train::checkpoint_limit,
};
use easylabs_api::{Batch, CompileRequest, Engine, HostTensor, HostValues, Session, TARGET};
use easylabs_core::{
    Failure,
    protocol::{EvaluateJob, EvaluationAnswer, PairsAnswer, WorkerMessage},
};
use easylabs_engine::{BurnEngine, STANDARD_BLOCKS_REVISION};
use easylabs_ir::{DatasetFormat, Graph, Recipe};
use std::{
    io::Write,
    ops::ControlFlow,
    time::{Duration, Instant},
};

/// The shortest time between two reports of progress, except for the first and the last one.
/// A batch may take microseconds, and a line for each would cost more than the batch.
const REPORT_EVERY: Duration = Duration::from_millis(100);

/// Answers the order to evaluate `job`.
pub(crate) fn run<W: Write>(job: &EvaluateJob, output: &mut Output<W>) -> Outcome {
    match guarded("evaluating the run", || evaluate(job, output)) {
        Ok(report) => {
            if output.send(&WorkerMessage::Evaluated { report }) {
                Outcome::Done
            } else {
                Outcome::Broken
            }
        }
        Err(failure) => output.fail(&within(failure, &job.project)),
    }
}

/// When progress is reported.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    reported: Option<Instant>,
}

impl Pace {
    /// Whether progress is reported at the time `now`; the first time it always is.
    pub(crate) fn is_due(&mut self, now: Instant) -> bool {
        let due = self
            .reported
            .is_none_or(|reported| now.saturating_duration_since(reported) >= REPORT_EVERY);
        if due {
            self.reported = Some(now);
        }
        due
    }
}

/// Tells the core that `done` of `total` parts of the order, for an evaluation its batches,
/// are done.
pub(crate) fn report_progress<W: Write>(
    output: &mut Output<W>,
    done: usize,
    total: usize,
) -> Result<(), Failure> {
    let message = WorkerMessage::Progress {
        done: u64::try_from(done).unwrap_or(u64::MAX),
        total: u64::try_from(total).unwrap_or(u64::MAX),
    };
    if output.send(&message) {
        Ok(())
    } else {
        Err(failure(
            codes::PROTOCOL,
            "the core no longer reads the output",
        ))
    }
}

fn evaluate<W: Write>(
    job: &EvaluateJob,
    output: &mut Output<W>,
) -> Result<EvaluationAnswer, Failure> {
    let limits = &job.limits;
    let format = |error: easylabs_ir::FormatError| coded(error.code(), &error);
    let copies = RunCopies {
        project: &job.project,
        run_folder: &job.run_folder,
        run_id: &job.run_id,
        limits,
    };
    let recipe = copies.recipe(&job.recipe_sha256)?;
    let graph = copies.graph(&job.graph_sha256)?;
    job.dataset.check(limits).map_err(format)?;
    let input = token_input(&graph)?;
    if recipe.preference.is_some() && job.dataset.format == DatasetFormat::JsonLines {
        return evaluate_pairs(job, &recipe, &graph, &input, output);
    }
    let data = load_split(&job.project, &job.dataset, &job.split, &input, limits)?;
    let (length, sequences) = (data.length(), data.sequences());
    if sequences == 0 {
        return Err(failure(
            codes::EVALUATION,
            format!("the split \"{}\" {}", job.split, data.no_sequence()),
        ));
    }
    let rows = usize::try_from(recipe.batch).unwrap_or(usize::MAX).max(1);
    let (whole, rest) = (sequences / rows, sequences % rows);
    let batches = sequences.div_ceil(rows);
    let engine = BurnEngine::new().with_checkpoint_limit(checkpoint_limit(limits));
    let registry = run_registry(&job.project, &job.blocks, &graph, limits, &engine)?;
    let mut sum = 0.0_f64;
    let mut correct = Some(0_u64);
    let mut pace = Pace::default();
    // A session computes with batches of one size, so the smaller last batch has its own.
    for (size, indices) in [(rows, 0..whole), (rest, whole..batches)] {
        if indices.is_empty() {
            continue;
        }
        let batch_types = training_batch(size, length);
        let request = CompileRequest {
            graph: &graph,
            registry: &registry,
            limits,
            batch: &batch_types,
            loss: &recipe.loss,
            optimizer: &recipe.optimizer,
            schedule: &recipe.schedule,
            total_steps: recipe.steps,
            device: recipe.device,
            seed: recipe.seed,
        };
        let mut session = engine_call("preparing the model", || engine.compile(&request))?;
        // A checkpoint continues only a session for batches of the size it was trained with.
        if recipe.preference.is_some() || size != rows {
            load_by_name(job, &recipe, &request, &input, length, session.as_mut())?;
        } else {
            recorded(job).load_into(session.as_mut(), &recipe)?;
        }
        for index in indices {
            if pace.is_due(Instant::now()) {
                report_progress(output, index, batches)?;
            }
            let batch = data.sequence_batch(index * rows, size)?;
            let report = engine_call("evaluating a batch", || session.eval(&batch))?;
            let loss = report.loss.ok_or_else(|| {
                failure(
                    codes::EVALUATION,
                    "the model gave no loss for a batch with targets",
                )
            })?;
            sum += f64::from(loss) * size as f64;
            let right = report
                .outputs
                .first()
                .and_then(|scores| right_guesses(scores, &batch));
            correct = correct.zip(right).map(|(total, right)| total + right);
        }
    }
    report_progress(output, batches, batches)?;
    let batches_counted = u64::try_from(batches).unwrap_or(u64::MAX);
    let mean = sum / sequences as f64;
    if !mean.is_finite() {
        return Err(failure(
            codes::EVALUATION,
            format!("the mean loss of the batches is {mean}, not a finite number"),
        ));
    }
    Ok(EvaluationAnswer {
        // The checkpoint was held to it as it was loaded.
        step: job.checkpoint.step,
        sequence_length: u64::try_from(length).unwrap_or(u64::MAX),
        sequences: u64::try_from(sequences).unwrap_or(u64::MAX),
        batches: batches_counted,
        loss_bits: mean.to_bits(),
        correct,
        pairs: None,
    })
}

/// The checkpoint `job` names.
fn recorded(job: &EvaluateJob) -> Recorded<'_> {
    Recorded {
        project: &job.project,
        run_folder: &job.run_folder,
        file: &job.checkpoint.file,
        sha256: &job.checkpoint.sha256,
        step: job.checkpoint.step,
        limits: &job.limits,
        refusal: codes::EVALUATION,
    }
}

/// Fills `session` with the model of the run, by the names of its tensors, where its
/// checkpoint as a whole does not fit. That of a run on preference pairs continues only a
/// session that holds the model the run started with, which may be gone; that of any run only
/// a session for batches of its own size. `length` is the length of the sequences to evaluate,
/// which were likely those of the run. A checkpoint that another revision of the built-in
/// blocks wrote is refused as it is as a whole: the numbers would not be those of the run.
fn load_by_name(
    job: &EvaluateJob,
    recipe: &Recipe,
    request: &CompileRequest<'_>,
    input: &TokenInput,
    length: usize,
    session: &mut dyn Session,
) -> Result<(), Failure> {
    let filling = Filling {
        recipe,
        context: input.context,
        length: Some(length),
        computes: true,
        reference: job.checkpoint.reference.as_ref(),
    };
    match filling.fill(session, request, &recorded(job))? {
        Some(STANDARD_BLOCKS_REVISION) => Ok(()),
        written => Err(failure(
            codes::EVALUATION,
            format!(
                "the checkpoint was written with {} of the built-in blocks, this version \
                 computes with revision {STANDARD_BLOCKS_REVISION}, so it would measure another \
                 model",
                written.map_or_else(
                    || "an unknown revision".to_owned(),
                    |revision| format!("revision {revision}")
                )
            ),
        )),
    }
}

/// Evaluates the model of a run on preference pairs on the pairs of the split, all of them, in
/// groups of the size of a step.
fn evaluate_pairs<W: Write>(
    job: &EvaluateJob,
    recipe: &Recipe,
    graph: &Graph,
    input: &TokenInput,
    output: &mut Output<W>,
) -> Result<EvaluationAnswer, Failure> {
    let limits = &job.limits;
    let engine = BurnEngine::new().with_checkpoint_limit(checkpoint_limit(limits));
    let registry = run_registry(&job.project, &job.blocks, graph, limits, &engine)?;
    let batch = preference_batch();
    let request = CompileRequest {
        graph,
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
    load_by_name(
        job,
        recipe,
        &request,
        input,
        input.context,
        session.as_mut(),
    )?;
    prefer(session.as_mut(), recipe)?;
    let go_on = &mut || ControlFlow::Continue(());
    let pairs = split(&job.project, &job.dataset, &job.split, input, limits, go_on)
        .map_err(Halt::into_failure)?;
    let rows = usize::try_from(recipe.batch).unwrap_or(usize::MAX).max(1);
    let groups = pairs.len().div_ceil(rows);
    let (mut done, mut pace) = (0, Pace::default());
    let mut reporting = || {
        let heard = !pace.is_due(Instant::now()) || report_progress(output, done, groups).is_ok();
        done += 1;
        if heard {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    };
    let judged =
        judge(session.as_mut(), &pairs, rows, &mut reporting).map_err(Halt::into_failure)?;
    report_progress(output, groups, groups)?;
    let sensible = [judged.chosen_loss, judged.mean_margin]
        .iter()
        .all(|value| value.is_finite());
    if !sensible {
        return Err(failure(
            codes::EVALUATION,
            "the model gives an answer of the pairs no finite probability",
        ));
    }
    let count = |number: usize| u64::try_from(number).unwrap_or(u64::MAX);
    Ok(EvaluationAnswer {
        step: job.checkpoint.step,
        sequence_length: count(pairs.longest()),
        sequences: judged.pairs,
        batches: count(groups),
        loss_bits: judged.chosen_loss.to_bits(),
        correct: None,
        pairs: Some(PairsAnswer {
            chosen_tokens: judged.chosen_tokens,
            chosen_share_bits: judged.chosen_share.to_bits(),
            mean_margin_bits: judged.mean_margin.to_bits(),
        }),
    })
}

/// The positions of `batch` where the highest score of `scores` is the target; none unless
/// `scores` holds 32-bit scores of the shape `[rows, length, values]` for targets of the
/// shape `[rows, length]`, with a score for every value a target has.
fn right_guesses(scores: &HostTensor, batch: &Batch) -> Option<u64> {
    let targets = batch.get(TARGET)?;
    let (HostValues::F32(scores_values), HostValues::I64(target_values)) =
        (scores.values(), targets.values())
    else {
        return None;
    };
    let [rows, length, values] = scores.shape() else {
        return None;
    };
    if targets.shape() != [*rows, *length] || *values == 0 {
        return None;
    }
    let mut right = 0_u64;
    for (position, target) in target_values.iter().enumerate() {
        let row = scores_values.get(position * values..(position + 1) * values)?;
        let target = usize::try_from(*target)
            .ok()
            .filter(|target| target < values)?;
        let mut best = 0;
        for (index, score) in row.iter().enumerate() {
            if *score > row[best] {
                best = index;
            }
        }
        if best == target {
            right += 1;
        }
    }
    Some(right)
}

#[cfg(test)]
mod tests {
    use super::{Pace, REPORT_EVERY, right_guesses};
    use easylabs_api::{Batch, HostTensor, TARGET};
    use std::time::Instant;

    #[test]
    fn progress_is_reported_at_the_start_and_then_at_a_steady_pace() {
        let mut pace = Pace::default();
        let start = Instant::now();
        assert!(pace.is_due(start));
        assert!(!pace.is_due(start));
        assert!(!pace.is_due(start + REPORT_EVERY / 2));
        assert!(pace.is_due(start + REPORT_EVERY));
        assert!(!pace.is_due(start + REPORT_EVERY));
        assert!(pace.is_due(start + REPORT_EVERY * 2));
    }

    fn batch(targets: Vec<i64>, shape: Vec<usize>) -> Batch {
        Batch::from([(TARGET.to_owned(), HostTensor::i64(shape, targets).unwrap())])
    }

    #[test]
    fn a_guess_is_right_where_the_highest_score_is_the_target() {
        // One row, two positions, three values: the best guesses are 2 and, on a tie, 0.
        let scores = HostTensor::f32(vec![1, 2, 3], vec![0.1, 0.2, 0.9, 0.5, 0.5, -1.0]).unwrap();
        assert_eq!(
            right_guesses(&scores, &batch(vec![2, 0], vec![1, 2])),
            Some(2)
        );
        assert_eq!(
            right_guesses(&scores, &batch(vec![2, 1], vec![1, 2])),
            Some(1)
        );
        assert_eq!(
            right_guesses(&scores, &batch(vec![0, 2], vec![1, 2])),
            Some(0)
        );
    }

    #[test]
    fn scores_of_another_form_give_no_count() {
        let flat = HostTensor::f32(vec![1, 6], vec![0.0; 6]).unwrap();
        assert_eq!(right_guesses(&flat, &batch(vec![1, 0], vec![1, 2])), None);
        let scores = HostTensor::f32(vec![1, 2, 3], vec![0.0; 6]).unwrap();
        assert_eq!(
            right_guesses(&scores, &batch(vec![1, 0, 0], vec![1, 3])),
            None
        );
        // A target the scores have no value for.
        assert_eq!(right_guesses(&scores, &batch(vec![3, 0], vec![1, 2])), None);
        assert_eq!(
            right_guesses(&scores, &batch(vec![-1, 0], vec![1, 2])),
            None
        );
        let ids = HostTensor::i64(vec![1, 2, 3], vec![0; 6]).unwrap();
        assert_eq!(right_guesses(&ids, &batch(vec![1, 0], vec![1, 2])), None);
    }
}
