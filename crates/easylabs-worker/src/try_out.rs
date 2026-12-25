//! Trying a checkpoint of a run out on one input, without training.
//!
//! The model is prepared from the copies of the run folder, each checked against the
//! fingerprint the core recorded, and filled from the checkpoint after its checksum was
//! checked ([`model`](crate::model)). It computes as it does in an evaluation: without the
//! optimizer and without dropout. The worker writes nothing.
//!
//! The first output of the graph holds a score for every possible answer. If there are as
//! many answers as tokens, and the dataset names no classes, the answer is the tokens that
//! follow the input, chosen one after the other by the sampler chain of `easylabs-decode`;
//! each goes to the core at once. Otherwise the answer is the classes of the last position.
//! A request to cancel stops the answer before its next token.
//!
//! A checkpoint of another revision of the built-in blocks answers, too, unlike in an
//! evaluation or a run that is continued. The worker says before the answer that the revision
//! is an earlier one, or that it cannot be told.

use crate::{
    Outcome,
    channel::{CancelFlag, Output},
    codes,
    failure::{coded, engine_call, failure, guarded, within},
    graph_input::IDS,
    model::{LoadedModel, ModelOfRun, load},
};
use easylabs_api::{Batch, EvalReport, HostTensor, HostValues, Registry};
use easylabs_core::{
    Failure,
    protocol::{
        BEST_CLASSES, BEST_TOKENS, IdChance, TryOutJob, TryOutPiece, TryOutSettings, TryOutStop,
        WorkerMessage,
    },
};
use easylabs_decode::{
    DecodeError, FinishReason, GenerateLimits, GenerateSettings, GeneratedToken, ParamRange,
    SessionModel, block_ids, generate_ids, log_softmax, register_samplers,
};
use easylabs_engine::STANDARD_BLOCKS_REVISION;
use easylabs_ir::{BlockId, BlockUse, ParamValue};
use std::{collections::BTreeMap, io::Write, time::Duration};

/// The place of the scores among the outputs of a graph.
const SCORES: usize = 0;

/// Answers the order to try `job` out, until the answer is complete or `cancel` is set.
pub(crate) fn run<W: Write>(
    job: &TryOutJob,
    cancel: &CancelFlag,
    output: &mut Output<W>,
) -> Outcome {
    match guarded("trying the model out", || answer(job, cancel, output)) {
        Ok(Some(end)) if output.send(&WorkerMessage::TriedOut { end }) => Outcome::Done,
        // The core does not listen any more.
        Ok(_) => Outcome::Broken,
        Err(failure) => output.fail(&within(failure, &job.project)),
    }
}

/// Sends the answer piece by piece and returns why it ended; none if the core cannot be
/// reached any more.
fn answer<W: Write>(
    job: &TryOutJob,
    cancel: &CancelFlag,
    output: &mut Output<W>,
) -> Result<Option<TryOutStop>, Failure> {
    let LoadedModel {
        mut session,
        input,
        written_with,
        ..
    } = load(&ModelOfRun::from(job))?;
    check_input(&job.ids, input.vocab, input.context)?;
    if cancel.is_set() {
        return Ok(Some(TryOutStop::Cancelled));
    }
    if let Some(piece) = blocks_piece(written_with)
        && !output.send(&WorkerMessage::Tried { piece })
    {
        return Ok(None);
    }
    let ids = job.ids.iter().map(|id| i64::from(*id)).collect();
    let ids = HostTensor::i64(vec![1, job.ids.len()], ids)
        .map_err(|error| failure(codes::TRY_OUT, error.to_string()))?;
    let batch = Batch::from([(IDS.to_owned(), ids)]);
    let report = engine_call("computing the answer", || session.eval(&batch))?;
    let scores = last_scores(&report, job.ids.len())?;
    let tokens = i64::try_from(scores.len()).is_ok_and(|width| width == input.vocab);
    if job.classes || !tokens {
        let piece = classes(&scores)?;
        let sent = output.send(&WorkerMessage::Tried { piece });
        return Ok(sent.then_some(TryOutStop::Answered));
    }
    let mut model = SessionModel::new(session, IDS, SCORES, scores.len(), input.context)
        .map_err(|error| coded(error.code(), &error))?;
    let mut samplers = Registry::new();
    register_samplers(&mut samplers).map_err(|error| coded(error.code(), &error))?;
    let mut reached = true;
    let answer = generate_ids(
        &mut model,
        &samplers,
        &job.ids,
        &generate_settings(&job.settings),
        Some(cancel.flag()),
        &mut |token: &GeneratedToken| {
            let piece = token_piece(token);
            if !output.send(&WorkerMessage::Tried { piece }) {
                // Nobody reads the answer any more.
                reached = false;
                cancel.set();
            }
        },
    )
    .map_err(|error| decode_failure(&error))?;
    Ok(reached.then_some(match answer.finish {
        FinishReason::Cancelled => TryOutStop::Cancelled,
        FinishReason::MaxNewTokens | FinishReason::EndToken | FinishReason::TimeLimit => {
            TryOutStop::Length
        }
    }))
}

/// What is said before the answer of a checkpoint that the revision `written_with` of the
/// built-in blocks wrote, or one that cannot be told; nothing if it is the revision that
/// computes the answer.
fn blocks_piece(written_with: Option<u32>) -> Option<TryOutPiece> {
    let current = STANDARD_BLOCKS_REVISION;
    match written_with {
        Some(STANDARD_BLOCKS_REVISION) => None,
        Some(written) => Some(TryOutPiece::EarlierBlocks { written, current }),
        None => Some(TryOutPiece::UnknownBlocks { current }),
    }
}

/// Checks that `ids` are an input for a model that knows the ids below `vocab` and reads at
/// most `context` of them. The core checked it too; a longer input would be cut unseen.
fn check_input(ids: &[u32], vocab: i64, context: usize) -> Result<(), Failure> {
    if ids.is_empty() || ids.len() > context {
        return Err(failure(
            codes::TRY_OUT,
            format!(
                "the input has {} tokens, the model reads 1 to {context}",
                ids.len()
            ),
        ));
    }
    if let Some(id) = ids.iter().find(|id| i64::from(**id) >= vocab) {
        return Err(failure(
            codes::TRY_OUT,
            format!("the input holds the token {id}, the model knows {vocab} of them"),
        ));
    }
    Ok(())
}

/// The scores of the last of `positions` positions in the first output of a model, for one
/// sequence. An output with one row for the whole sequence counts as its last position.
fn last_scores(report: &EvalReport, positions: usize) -> Result<Vec<f32>, Failure> {
    let refused = |reason: &str| {
        failure(
            codes::TRY_OUT,
            format!("the first output of the model {reason}, so there is no answer to show"),
        )
    };
    let Some(output) = report.outputs.get(SCORES) else {
        return Err(refused("does not exist"));
    };
    let HostValues::F32(values) = output.values() else {
        return Err(refused("holds no scores but whole numbers"));
    };
    let width = output.shape().last().copied().unwrap_or(0);
    let rows = values.len().checked_div(width).unwrap_or(0);
    if output.shape().len() < 2 || (rows != positions && rows != 1) {
        return Err(refused(&format!(
            "has the shape {:?}, which holds no score per possible answer for an input of \
             {positions} tokens",
            output.shape()
        )));
    }
    Ok(values
        .get(values.len().saturating_sub(width)..)
        .unwrap_or_default()
        .to_vec())
}

/// The likeliest classes of `scores`, one score for each class.
fn classes(scores: &[f32]) -> Result<TryOutPiece, Failure> {
    let shares = log_softmax(scores).map_err(|error| decode_failure(&error))?;
    let mut best: Vec<(usize, f64)> = shares.into_iter().enumerate().collect();
    // The order of the scores; of equal ones the lower number comes first, as the sort
    // keeps the order of what is equal.
    best.sort_by(|(_, left), (_, right)| right.total_cmp(left));
    Ok(TryOutPiece::Classes {
        count: number(scores.len()),
        best: best
            .into_iter()
            .take(BEST_CLASSES)
            .map(|(id, share)| chance(number(id), share))
            .collect(),
    })
}

fn token_piece(token: &GeneratedToken) -> TryOutPiece {
    TryOutPiece::Token {
        index: number(token.index),
        id: token.id,
        probability: probability(token.log_probability),
        best: token
            .alternatives
            .iter()
            .map(|other| chance(other.id, other.log_probability))
            .collect(),
    }
}

fn chance(id: u32, log_probability: f64) -> IdChance {
    IdChance {
        id,
        probability: probability(log_probability),
    }
}

/// The probability of a natural logarithm; rounding never takes it above 1.
fn probability(log_probability: f64) -> f64 {
    log_probability.exp().min(1.0)
}

fn number(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn decode_failure(error: &DecodeError) -> Failure {
    coded(error.code(), error)
}

/// The settings of the generation loop for `settings`: the whole sampler chain, with min-p
/// off, since an order has no setting for it.
fn generate_settings(settings: &TryOutSettings) -> GenerateSettings {
    // A number of tokens beyond what the parameter holds leaves all of them, too.
    let top_k = i64::try_from(settings.top_k).unwrap_or(i64::MAX);
    let params = [
        (
            ParamRange::REPETITION_PENALTY,
            ParamValue::Float(settings.penalty),
        ),
        (
            ParamRange::TEMPERATURE,
            ParamValue::Float(settings.temperature),
        ),
        (ParamRange::TOP_K, ParamValue::Int(top_k)),
        (ParamRange::TOP_P, ParamValue::Float(settings.top_p)),
        (ParamRange::MIN_P, ParamValue::Float(0.0)),
    ];
    GenerateSettings {
        sampler: BlockUse {
            id: BlockId::new(block_ids::CHAIN),
            params: params
                .into_iter()
                .map(|(range, value)| (range.name.to_owned(), value))
                .collect::<BTreeMap<_, _>>(),
        },
        seed: settings.seed,
        limits: GenerateLimits {
            max_new_tokens: usize::try_from(settings.length).unwrap_or(usize::MAX),
            // The core ends a worker that is silent for too long or is to stop.
            time_limit: Duration::MAX,
            max_prompt_bytes: usize::MAX,
        },
        start_token: None,
        end_tokens: Vec::new(),
        alternatives: BEST_TOKENS,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        STANDARD_BLOCKS_REVISION, blocks_piece, check_input, classes, generate_settings,
        last_scores,
    };
    use crate::codes;
    use easylabs_api::{EvalReport, HostTensor, Registry};
    use easylabs_core::protocol::{TryOutPiece, TryOutSettings};
    use easylabs_decode::register_samplers;

    fn report(shape: Vec<usize>, values: Vec<f32>) -> EvalReport {
        EvalReport {
            loss: None,
            outputs: vec![HostTensor::f32(shape, values).unwrap()],
        }
    }

    #[test]
    fn the_scores_are_those_of_the_last_position() {
        let values: Vec<f32> = (0_u8..6).map(f32::from).collect();
        for shape in [vec![1, 3, 2], vec![3, 2]] {
            let scores = last_scores(&report(shape, values.clone()), 3).unwrap();
            assert_eq!(scores, [4.0, 5.0]);
        }
        // One row for the whole sequence.
        let scores = last_scores(&report(vec![1, 6], values.clone()), 3).unwrap();
        assert_eq!(scores, values);
    }

    #[test]
    fn an_output_without_a_score_per_answer_is_refused() {
        let ids = EvalReport {
            loss: None,
            outputs: vec![HostTensor::i64(vec![1, 2], vec![0, 1]).unwrap()],
        };
        let none = EvalReport {
            loss: None,
            outputs: Vec::new(),
        };
        for wrong in [
            report(vec![1, 2, 2], vec![0.0; 4]),
            report(vec![6], vec![0.0; 6]),
            ids,
            none,
        ] {
            let refused = last_scores(&wrong, 3).unwrap_err();
            assert_eq!(refused.code, codes::TRY_OUT, "{wrong:?}");
        }
    }

    #[test]
    fn classes_come_with_their_shares_the_likeliest_first() {
        // The logarithms of 1, 3 and 1: the shares are a fifth, three fifths and a fifth.
        let TryOutPiece::Classes { count, best } = classes(&[0.0, 3.0_f32.ln(), 0.0]).unwrap()
        else {
            panic!("the piece holds no classes");
        };
        assert_eq!(count, 3);
        let ids: Vec<u32> = best.iter().map(|chance| chance.id).collect();
        assert_eq!(ids, [1, 0, 2]);
        for (chance, expected) in best.iter().zip([0.6, 0.2, 0.2]) {
            assert!((chance.probability - expected).abs() < 1e-6, "{chance:?}");
        }
        assert_eq!(classes(&[f32::NAN, 0.0]).unwrap_err().code, "EL-DECODE-002");
    }

    #[test]
    fn only_the_revision_that_computes_the_answer_is_not_worth_a_word() {
        let current = STANDARD_BLOCKS_REVISION;
        assert_eq!(blocks_piece(Some(current)), None);
        assert_eq!(
            blocks_piece(Some(current - 1)),
            Some(TryOutPiece::EarlierBlocks {
                written: current - 1,
                current,
            })
        );
        assert_eq!(
            blocks_piece(None),
            Some(TryOutPiece::UnknownBlocks { current })
        );
    }

    #[test]
    fn an_input_the_model_cannot_read_is_refused() {
        assert!(check_input(&[0, 4, 2], 5, 3).is_ok());
        for wrong in [vec![], vec![0; 4], vec![0, 5]] {
            let refused = check_input(&wrong, 5, 3).unwrap_err();
            assert_eq!(refused.code, codes::TRY_OUT, "{wrong:?}");
        }
    }

    #[test]
    fn every_setting_reaches_the_sampler_chain() {
        let settings = TryOutSettings {
            temperature: 0.5,
            top_k: u64::MAX,
            top_p: 0.75,
            penalty: 1.5,
            length: 7,
            seed: 9,
        };
        let made = generate_settings(&settings);
        assert_eq!(made.seed, 9);
        assert_eq!(made.limits.max_new_tokens, 7);
        let shown = format!("{:?}", made.sampler.params);
        for part in ["0.5", "0.75", "1.5"] {
            assert!(shown.contains(part), "{shown}");
        }
        // The chain knows every parameter and takes these values.
        let mut registry = Registry::new();
        register_samplers(&mut registry).unwrap();
        assert!(registry.sampler(&made.sampler).is_ok());
        let fixed = generate_settings(&TryOutSettings::default());
        assert!(registry.sampler(&fixed.sampler).is_ok());
    }
}
