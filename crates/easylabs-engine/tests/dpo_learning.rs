//! Direct Preference Optimization teaches a small language model a preference it did not
//! have, on pairs it never saw, and what that costs on the text it was trained on.
//!
//! The text: sequences `x, s, s+d, s+2d, ...` (mod the vocabulary) with a random first
//! token `x`, a random start `s` and a step `d` of 1 or 2, each equally often. A model
//! trained on it learns to continue a sequence in its step, and that after `x, s` both steps
//! are equally likely. The preference: count in ones. A pair has the prompt `x, s`, the
//! chosen answer `s+1, s+2, ...` and the rejected answer `s+2, s+4, ...` of the same
//! length.
//!
//! The run learns from three in four of the pairs that start at `s` from 0 to 23. It is
//! measured on two sets of pairs it never saw: the other fourth of those pairs (other first
//! tokens and lengths with the same starts), and every pair that starts at `s` from 24 to
//! 31, starts that no pair of the run has.

mod common;

use common::{
    Setup, VOCAB, block_use,
    llama_small::{self, small},
    lora::{same_names, source},
    parameters_of,
};
use easylabs_api::{Batch, Generator, HostTensor, PreferencePair, Session, TARGET};
use easylabs_ir::{ParamValue, PreferenceSpec};

/// The tokens of a sequence of the text: the first token `x`, then `length - 1` tokens
/// from `start` on in steps of `step`.
fn sequence(first: i64, start: i64, step: i64, length: usize) -> Vec<i64> {
    let vocabulary = VOCAB as i64;
    std::iter::once(first)
        .chain((0..length as i64 - 1).map(|i| (start + i * step) % vocabulary))
        .collect()
}

/// The length of a sequence of the text.
const LENGTH: usize = 9;
/// Sequences per step of the training on the text.
const ROWS: usize = 32;
/// Steps of the training on the text.
const TEXT_STEPS: u64 = 600;
/// Pairs per step of the run on preference pairs.
const PAIRS: usize = 16;
/// Steps of the run on preference pairs.
const PAIR_STEPS: u64 = 100;
/// `beta` of the run on preference pairs.
const BETA: f64 = 1.0;
/// The learning rate of the run on preference pairs.
const PAIR_RATE: f64 = 0.003;
/// The starts of the pairs the run learns from; the others are held out.
const LEARNED_STARTS: i64 = 24;

/// A batch of `ROWS` sequences of the text, drawn from `generator`, with `step` as the
/// step if given and a random step otherwise.
fn text_batch(generator: &mut Generator, step: Option<i64>) -> Batch {
    let mut ids = Vec::with_capacity(ROWS * (LENGTH - 1));
    let mut targets = Vec::with_capacity(ROWS * (LENGTH - 1));
    for _ in 0..ROWS {
        let first = (generator.next_u64() % VOCAB as u64) as i64;
        let start = (generator.next_u64() % VOCAB as u64) as i64;
        let step = step.unwrap_or(1 + (generator.next_u64() % 2) as i64);
        let tokens = sequence(first, start, step, LENGTH);
        ids.extend_from_slice(&tokens[..LENGTH - 1]);
        targets.extend_from_slice(&tokens[1..]);
    }
    let shape = vec![ROWS, LENGTH - 1];
    Batch::from([
        (
            "ids".to_owned(),
            HostTensor::i64(shape.clone(), ids).unwrap(),
        ),
        (TARGET.to_owned(), HostTensor::i64(shape, targets).unwrap()),
    ])
}

/// A pair of the preference: count in ones.
fn counting_pair(first: i64, start: i64, length: usize) -> PreferencePair {
    let answer = |step: i64| sequence(0, start + step, step, length + 1)[1..].to_vec();
    PreferencePair {
        prompt: vec![first, start],
        chosen: answer(1),
        rejected: answer(2),
    }
}

/// Every pair with a start in `starts`, answers of 3 to 5 tokens.
fn pairs(starts: std::ops::Range<i64>, seed: u64) -> Vec<PreferencePair> {
    let mut generator = Generator::for_name(seed, "pair lengths");
    let mut list = Vec::new();
    for start in starts {
        for first in 0..VOCAB as i64 {
            let length = 3 + (generator.next_u64() % 3) as usize;
            list.push(counting_pair(first, start, length));
        }
    }
    list
}

/// The setup of the small model with AdamW at the constant learning rate `rate`.
fn setup(seed: u64, rate: f64, steps: u64) -> Setup {
    let mut setup = llama_small::setup(&small(true, false, 2)).with_adamw();
    setup.schedule = block_use("std.constant", &[("lr", ParamValue::Float(rate))]);
    setup.total_steps = steps;
    setup.seed = seed;
    setup
}

/// The mean cross entropy of the model on `batches` of the text.
fn text_loss(session: &mut dyn Session, batches: &[Batch]) -> f64 {
    let total: f64 = batches
        .iter()
        .map(|batch| f64::from(session.eval(batch).unwrap().loss.unwrap()))
        .sum();
    total / batches.len() as f64
}

/// What the run did for one seed.
#[derive(Debug)]
struct Outcome {
    text_loss_after_text: f64,
    held_out_before: f64,
    held_out_after: f64,
    new_starts_before: f64,
    new_starts_after: f64,
    learned_before: f64,
    learned_after: f64,
    margin_before: f64,
    margin_after: f64,
    text_before: [f64; 3],
    text_after: [f64; 3],
}

fn run(seed: u64) -> Outcome {
    // The model learns the text.
    let mut text_model = setup(seed, 0.01, TEXT_STEPS).cpu();
    let mut generator = Generator::for_name(seed, "text");
    for _ in 0..TEXT_STEPS {
        text_model
            .train_step(&text_batch(&mut generator, None))
            .unwrap();
    }
    // Text it has not seen: both steps, ones only, twos only.
    let mut held = Generator::for_name(seed, "held-out text");
    let measured: Vec<Vec<Batch>> = [None, Some(1), Some(2)]
        .iter()
        .map(|step| (0..4).map(|_| text_batch(&mut held, *step)).collect())
        .collect();
    let text_before = [0, 1, 2].map(|kind| text_loss(text_model.as_mut(), &measured[kind]));

    // A new run on preference pairs starts from the trained model.
    let weights = parameters_of(text_model.as_ref());
    let mut session = setup(seed, PAIR_RATE, PAIR_STEPS).cpu();
    session
        .load_weights(&mut source(&weights), &same_names(weights.keys()))
        .unwrap();
    session.prefer(&PreferenceSpec { beta: BETA }).unwrap();
    let mut all = pairs(0..LEARNED_STARTS, seed);
    // Every fourth pair, in an order of its own, is held out.
    let mut shuffle = Generator::for_name(seed, "held-out pairs");
    for at in (1..all.len()).rev() {
        all.swap(at, (shuffle.next_u64() % (at as u64 + 1)) as usize);
    }
    let held_out = all.split_off(all.len() * 3 / 4);
    let learned = all;
    let new_starts = pairs(LEARNED_STARTS..VOCAB as i64, seed + 100);
    let learned_reference = session.preference_reference(&learned).unwrap();
    let before_held_out = session.eval_preferences(&held_out, None).unwrap().measures;
    let before_new_starts = session
        .eval_preferences(&new_starts, None)
        .unwrap()
        .measures;
    let before_learned = session.eval_preferences(&learned, None).unwrap().measures;

    let mut order = Generator::for_name(seed, "pair order");
    for _ in 0..PAIR_STEPS {
        let positions: Vec<usize> = (0..PAIRS)
            .map(|_| (order.next_u64() % learned.len() as u64) as usize)
            .collect();
        let batch: Vec<PreferencePair> = positions.iter().map(|at| learned[*at].clone()).collect();
        let reference = learned_reference.select(&positions).unwrap();
        let report = session.train_preferences(&batch, &reference).unwrap();
        assert!(report.loss.is_finite());
    }
    let after_held_out = session.eval_preferences(&held_out, None).unwrap().measures;
    let after_new_starts = session
        .eval_preferences(&new_starts, None)
        .unwrap()
        .measures;
    let after_learned = session.eval_preferences(&learned, None).unwrap().measures;
    let text_after = [0, 1, 2].map(|kind| text_loss(session.as_mut(), &measured[kind]));
    Outcome {
        text_loss_after_text: text_before[0],
        held_out_before: before_held_out.preferred,
        held_out_after: after_held_out.preferred,
        new_starts_before: before_new_starts.preferred,
        new_starts_after: after_new_starts.preferred,
        learned_before: before_learned.preferred,
        learned_after: after_learned.preferred,
        margin_before: before_held_out.mean_margin,
        margin_after: after_held_out.mean_margin,
        text_before,
        text_after,
    }
}

/// What every seed has to show; the reasons are those of the task itself.
fn check(seed: u64, outcome: &Outcome) {
    // The task itself: the model has learned the text. The best a model can do is to be
    // unsure of the start after the random first token (ln 32) and of the first step
    // (ln 2), and sure of every other of the eight tokens: (ln 32 + ln 2) / 8 = 0.52 nats
    // per token. One that has learned nothing loses ln 32 = 3.47 per token.
    let best = (32.0_f64.ln() + 2.0_f64.ln()) / 8.0;
    assert!(
        outcome.text_loss_after_text < best + 0.15,
        "seed {seed}: {outcome:?}"
    );
    assert!(
        (0.2..=0.8).contains(&outcome.learned_before),
        "seed {seed}: {outcome:?}"
    );
    // Before the run, the text gives no reason to prefer either answer: about half of the
    // held-out pairs either way. The model judges the pairs of one start much alike, so a
    // share moves in steps of up to 1/24 (1/8 for the new starts) around one half; 0.2 to
    // 0.8 leaves room for that.
    for before in [outcome.held_out_before, outcome.new_starts_before] {
        assert!((0.2..=0.8).contains(&before), "seed {seed}: {outcome:?}");
    }
    // After it, the preference holds on the held-out pairs: at least nine in ten, and at
    // least 0.3 more than before.
    assert!(outcome.held_out_after >= 0.9, "seed {seed}: {outcome:?}");
    assert!(
        outcome.held_out_after - outcome.held_out_before >= 0.3,
        "seed {seed}: {outcome:?}"
    );
    // On starts no pair of the run has, it holds less far, but clearly: on more than half
    // of those pairs, which a model that guesses does not reach, and at least 0.2 more than
    // before, more than one of the eight starts.
    assert!(outcome.new_starts_after > 0.5, "seed {seed}: {outcome:?}");
    assert!(
        outcome.new_starts_after - outcome.new_starts_before >= 0.2,
        "seed {seed}: {outcome:?}"
    );
    assert!(
        outcome.margin_after > outcome.margin_before,
        "seed {seed}: {outcome:?}"
    );
    assert!(
        outcome.learned_after >= outcome.held_out_after - 0.1,
        "seed {seed}: {outcome:?}"
    );
    // The other side is measured, not judged: the loss on the text it was trained on, all
    // of it, steps of one only, steps of two only.
    assert!(
        outcome.text_after.iter().all(|loss| loss.is_finite()),
        "seed {seed}: {outcome:?}"
    );
}

/// One line of the table of a seed: text loss after the text, (A), (B) and the learned
/// pairs before and after, and the text loss before and after (all, ones, twos).
fn row(seed: u64, outcome: &Outcome) -> String {
    let text = |losses: [f64; 3]| format!("{:.3} / {:.3} / {:.3}", losses[0], losses[1], losses[2]);
    format!(
        "| {seed} | {:.3} | {:.3} -> {:.3} | {:.3} -> {:.3} | {:.3} -> {:.3} | {:.2} -> {:.2} | {} -> {} |",
        outcome.text_loss_after_text,
        outcome.held_out_before,
        outcome.held_out_after,
        outcome.new_starts_before,
        outcome.new_starts_after,
        outcome.learned_before,
        outcome.learned_after,
        outcome.margin_before,
        outcome.margin_after,
        text(outcome.text_before),
        text(outcome.text_after),
    )
}

#[test]
fn preference_pairs_teach_a_preference_that_holds_on_pairs_never_seen() {
    for seed in [1_u64, 2, 3] {
        let outcome = run(seed);
        eprintln!("{}", row(seed, &outcome));
        check(seed, &outcome);
    }
}

/// The seeds of the measurement over many seeds, and the mean the share on new starts has
/// to reach over all of them.
const MANY_SEEDS: std::ops::RangeInclusive<u64> = 1..=12;
const MEAN_ON_NEW_STARTS: f64 = 0.75;

/// The measurement over many seeds: every seed shows what `check` asks, and over all twelve
/// the share on new starts after the run is at least 0.75 on average. It takes about a
/// minute and a half per seed in a debug build, so it runs only when asked for
/// (`--ignored`). `EASYLABS_DPO_SEEDS=first-last` runs a part of the seeds; the mean is
/// then printed for that part and judged only when all twelve ran.
#[test]
#[ignore = "about twenty minutes in a debug build; run with --ignored"]
fn preference_pairs_teach_the_preference_on_every_one_of_twelve_seeds() {
    let seeds = match std::env::var("EASYLABS_DPO_SEEDS") {
        Ok(part) => {
            let (first, last) = part
                .split_once('-')
                .expect("EASYLABS_DPO_SEEDS is first-last, such as 5-8");
            let first: u64 = first.trim().parse().expect("a first seed");
            let last: u64 = last.trim().parse().expect("a last seed");
            first..=last
        }
        Err(_) => MANY_SEEDS,
    };
    let all = seeds == MANY_SEEDS;
    let mut outcomes = Vec::new();
    for seed in seeds {
        let outcome = run(seed);
        eprintln!("{}", row(seed, &outcome));
        outcomes.push((seed, outcome));
    }
    let sum: f64 = outcomes
        .iter()
        .map(|(_, outcome)| outcome.new_starts_after)
        .sum();
    eprintln!(
        "new starts after: sum {sum:.6} over {} seeds, mean {:.6}",
        outcomes.len(),
        sum / outcomes.len() as f64
    );
    for (seed, outcome) in &outcomes {
        check(*seed, outcome);
    }
    if all {
        assert!(sum / outcomes.len() as f64 >= MEAN_ON_NEW_STARTS);
    } else {
        eprintln!(
            "NOT CHECKED: the mean of at least {MEAN_ON_NEW_STARTS} over all twelve seeds; only \
             {} of them ran",
            outcomes.len()
        );
    }
}
