//! The example formula: cross entropy written in the formula language computes what the
//! built-in `std.cross_entropy` computes, for a step that holds one position, and refuses
//! every step it would get wrong.
//!
//! # Tolerance
//!
//! Both losses compute in `f32`, by different routes: the built-in one takes the logarithm
//! of the softmax and picks the right entry; the formula takes the mean of the scores out,
//! sums the exponentials of what is left, takes the logarithm, adds the mean back and
//! subtracts the score of the right entry. For scores of at most 8 in size and up to 29
//! tokens, what is left after the mean is at most 16 in size; adding up to 29 exponentials
//! in `f32` costs at most 29 · 2^-24 ≈ 1.7e-6 of the sum, which is 1.7e-6 after the
//! logarithm, and adding and subtracting numbers below 20 costs at most 2 · 20 · 2^-24 ≈
//! 2.4e-6. Each route is therefore within about 4e-6 of the exact value, and the two within
//! about 8e-6 of each other. The test allows 2e-5, more than twice that, and checks both
//! against a computation in `f64` with the same allowance. For larger scores every
//! rounding grows with the largest score; [`allowance`] adds eight such roundings.
//!
//! Training with each of the two losses starts from the same weights and gets gradients
//! that differ only by such rounding. After 20 steps of plain SGD the losses of the two
//! runs are allowed to differ by 1e-4: twenty times the allowance of a single step, as if
//! every step added its full rounding difference to the next.

mod common;

use common::{generators, limits, registry};
use easylabs_api::{
    Batch, BlockError, CheckSettings, CompileRequest, Engine, Generator, GradientCheck, HostTensor,
    Ops, OpsError, PortTypes, Registry, TARGET, check_block,
};
use easylabs_engine::BurnEngine;
use easylabs_ir::{BlockUse, DType, DeviceChoice, Dim, Graph, ParamValue, TensorType};
use easylabs_std::{
    CROSS_ENTROPY_FORMULA, CROSS_ENTROPY_FORMULA_ID, IDS, batch_types, register_example_formulas,
};

/// The largest difference allowed between two computations of the loss of one position.
const ONE_POSITION: f32 = 2e-5;
/// The largest difference allowed between the losses of the two runs after 20 steps.
const TWENTY_STEPS: f32 = 1e-4;
/// How many letter pairs the steps of the training comparison cycle over.
const PAIRS: usize = 4;

fn cpu_ops(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    BurnEngine::new().ops(DeviceChoice::Cpu, seed)
}

fn uses(id: &str) -> BlockUse {
    BlockUse {
        id: id.into(),
        params: Default::default(),
    }
}

/// The loss `id` of the registry for scores `[1, 1, tokens]` and a target that is the token
/// `right`: as an id for the built-in loss, as a row of 0 and 1 for the formula.
fn loss_of(registry: &Registry, id: &str, scores: &[f32], right: usize) -> f32 {
    let mut ops = cpu_ops(0).unwrap();
    let tokens = scores.len();
    let prediction = ops
        .tensor(&HostTensor::f32(vec![1, 1, tokens], scores.to_vec()).unwrap())
        .unwrap();
    let target = if id == CROSS_ENTROPY_FORMULA_ID {
        let mut row = vec![0.0; tokens];
        row[right] = 1.0;
        HostTensor::f32(vec![1, 1, tokens], row).unwrap()
    } else {
        HostTensor::i64(vec![1, 1], vec![right as i64]).unwrap()
    };
    let target = ops.tensor(&target).unwrap();
    let mut loss = registry.loss(&uses(id)).unwrap();
    let value = loss.loss(ops.as_mut(), prediction, target).unwrap();
    ops.item(value).unwrap()
}

/// The cross entropy of one position in `f64`, with the largest score taken out first.
fn exact(scores: &[f32], right: usize) -> f64 {
    let largest = scores.iter().copied().fold(f32::MIN, f32::max) as f64;
    let total: f64 = scores.iter().map(|s| (*s as f64 - largest).exp()).sum();
    largest + total.ln() - scores[right] as f64
}

#[test]
fn the_formula_is_read_and_passes_the_acceptance_check_on_the_engine() {
    let registry = registry();
    let block = registry.get(&CROSS_ENTROPY_FORMULA_ID.into()).unwrap();
    assert!(CROSS_ENTROPY_FORMULA.contains("log(sum(exp(pred - mean(pred))))"));
    let report = check_block(block, &mut cpu_ops, &CheckSettings::default()).unwrap();
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
}

#[test]
fn registering_the_formulas_twice_is_refused() {
    let mut registry = registry();
    let error = register_example_formulas(&mut registry, &limits().formula).unwrap_err();
    assert_eq!(error.code(), "EL-STD-009");
    assert!(error.to_string().contains("EL-API-201"), "{error}");
}

#[test]
fn for_one_position_the_formula_computes_the_built_in_cross_entropy() {
    let registry = registry();
    let mut generator = Generator::for_name(7, "scores");
    let mut largest_difference = 0.0f32;
    for draw in 0..60 {
        let tokens = [2, 5, 29][draw % 3];
        let scores: Vec<f32> = (0..tokens).map(|_| generator.uniform(-8.0, 8.0)).collect();
        let right = (generator.next_u64() % tokens as u64) as usize;
        let built_in = loss_of(&registry, "std.cross_entropy", &scores, right);
        let formula = loss_of(&registry, CROSS_ENTROPY_FORMULA_ID, &scores, right);
        let exact = exact(&scores, right);
        let difference = (built_in - formula).abs();
        largest_difference = largest_difference.max(difference);
        assert!(
            difference <= ONE_POSITION,
            "draw {draw}: {built_in} and {formula}"
        );
        assert!(
            (f64::from(built_in) - exact).abs() <= f64::from(ONE_POSITION),
            "{draw}"
        );
        assert!(
            (f64::from(formula) - exact).abs() <= f64::from(ONE_POSITION),
            "{draw}"
        );
    }
    println!("largest difference over 60 draws: {largest_difference:e}");
}

/// The graph of `tiny-mlp`, a recipe with plain SGD, and batches of one position each: the
/// letter at place `step % PAIRS` of the text and the letter after it. Cycling over a few
/// pairs lets a later step be compared with an earlier step on the same pair.
struct OnePosition {
    graph: Graph,
    registry: Registry,
    letters: Vec<i64>,
}

impl OnePosition {
    fn new() -> Self {
        let library = common::library();
        let letters = generators::STORY
            .chars()
            .filter_map(|c| generators::LETTERS.find(c))
            .map(|id| id as i64)
            .collect();
        Self {
            graph: library.template("tiny-mlp").unwrap().graph().clone(),
            registry: registry(),
            letters,
        }
    }

    /// The losses of 20 steps with the loss `id`.
    fn losses(&self, id: &str) -> Vec<f32> {
        let tokens = generators::LETTERS.chars().count();
        let formula = id == CROSS_ENTROPY_FORMULA_ID;
        let mut batch_types: PortTypes = batch_types();
        if formula {
            let one_hot = TensorType {
                dtype: DType::F32,
                shape: vec![
                    Dim::Symbol("batch".to_owned()),
                    Dim::Symbol("seq".to_owned()),
                    Dim::Fixed(tokens),
                ],
            };
            batch_types.insert(TARGET.to_owned(), one_hot);
        }
        let limits = limits();
        let schedule = BlockUse {
            id: "std.constant".into(),
            params: [("lr".to_owned(), ParamValue::Float(0.5))].into(),
        };
        let mut session = BurnEngine::new()
            .compile(&CompileRequest {
                graph: &self.graph,
                registry: &self.registry,
                limits: &limits,
                batch: &batch_types,
                loss: &uses(id),
                optimizer: &uses("std.sgd"),
                schedule: &schedule,
                total_steps: 20,
                device: DeviceChoice::Cpu,
                seed: 17,
            })
            .unwrap();
        (0..20)
            .map(|step| {
                let place = step % PAIRS;
                let (letter, next) = (self.letters[place], self.letters[place + 1]);
                let target = if formula {
                    let mut row = vec![0.0; tokens];
                    row[next as usize] = 1.0;
                    HostTensor::f32(vec![1, 1, tokens], row).unwrap()
                } else {
                    HostTensor::i64(vec![1, 1], vec![next]).unwrap()
                };
                let batch = Batch::from([
                    (
                        IDS.to_owned(),
                        HostTensor::i64(vec![1, 1], vec![letter]).unwrap(),
                    ),
                    (TARGET.to_owned(), target),
                ]);
                session.train_step(&batch).unwrap().loss
            })
            .collect()
    }
}

#[test]
fn a_model_trained_with_the_formula_learns_as_with_the_built_in_loss() {
    let setup = OnePosition::new();
    let built_in = setup.losses("std.cross_entropy");
    let formula = setup.losses(CROSS_ENTROPY_FORMULA_ID);
    let mut largest_difference = 0.0f32;
    for (step, (one, other)) in built_in.iter().zip(&formula).enumerate() {
        let difference = (one - other).abs();
        largest_difference = largest_difference.max(difference);
        assert!(difference <= TWENTY_STEPS, "step {step}: {one} and {other}");
    }
    let first: f32 = built_in[..PAIRS].iter().sum();
    let last: f32 = built_in[20 - PAIRS..].iter().sum();
    assert!(last < first, "{built_in:?}");
    println!(
        "loss over the {PAIRS} pairs {:.4} -> {:.4}, largest difference over 20 steps: \
         {largest_difference:e}",
        first / PAIRS as f32,
        last / PAIRS as f32
    );
}

/// The formula for `scores` and `target` on the processor, as a direct call of the loss.
fn formula_on(scores: HostTensor, target: HostTensor) -> Result<f32, BlockError> {
    let registry = registry();
    let mut ops = cpu_ops(0).unwrap();
    let prediction = ops.tensor(&scores).unwrap();
    let target = ops.tensor(&target).unwrap();
    let mut loss = registry.loss(&uses(CROSS_ENTROPY_FORMULA_ID)).unwrap();
    let value = loss.loss(ops.as_mut(), prediction, target)?;
    Ok(ops.item(value).unwrap())
}

/// One position with `scores` and the target `right`, given as a row of 0 and 1.
fn one_position(scores: &[f32], right: usize) -> Result<f32, BlockError> {
    let tokens = scores.len();
    let mut row = vec![0.0; tokens];
    row[right] = 1.0;
    formula_on(
        HostTensor::f32(vec![1, 1, tokens], scores.to_vec()).unwrap(),
        HostTensor::f32(vec![1, 1, tokens], row).unwrap(),
    )
}

/// What the formula may be off by for `scores`, beyond [`ONE_POSITION`].
///
/// In `f32` every step rounds to a relative 2^-24. The formula adds the mean of the scores,
/// the logarithm of the sum and the right score, numbers up to the largest score in size,
/// and the differences of the scores from their mean reach twice that before the
/// exponential. Eight roundings of the largest score are therefore allowed on top of the
/// allowance for small scores.
fn allowance(scores: &[f32]) -> f64 {
    let largest = scores
        .iter()
        .fold(0.0f32, |most, score| most.max(score.abs()));
    f64::from(ONE_POSITION) + 8.0 * f64::from(f32::EPSILON) * f64::from(largest)
}

#[test]
fn the_formula_refuses_a_step_of_more_than_one_position() {
    // Two positions with the scores [2, 2] each and the first token right. The cross
    // entropy is ln 2 at each; a formula that folds both positions into one sum gives
    // ln 4 + 2 - 4, a negative "loss".
    for shape in [vec![1, 2, 2], vec![2, 1, 2], vec![2, 2], vec![3, 1, 1, 2]] {
        let positions: usize = shape[..shape.len() - 1].iter().product();
        let scores = HostTensor::f32(shape.clone(), vec![2.0; 2 * positions]).unwrap();
        let target = HostTensor::f32(shape.clone(), [1.0, 0.0].repeat(positions)).unwrap();
        let outcome = formula_on(scores, target);
        let Err(error) = outcome else {
            panic!("{shape:?}: {outcome:?} instead of a refusal");
        };
        assert!(error.to_string().contains("one position"), "{error}");
    }
    // A graph whose scores have a fixed axis of several positions is refused when the run
    // is prepared, not only when it computes.
    let registry = registry();
    let loss = registry.loss(&uses(CROSS_ENTROPY_FORMULA_ID)).unwrap();
    let fixed = |dtype, shape: &[usize]| TensorType {
        dtype,
        shape: shape.iter().map(|length| Dim::Fixed(*length)).collect(),
    };
    assert!(
        loss.accepts(
            &fixed(DType::F32, &[1, 2, 5]),
            &fixed(DType::F32, &[1, 2, 5])
        )
        .is_err()
    );
    assert!(
        loss.accepts(
            &fixed(DType::F32, &[1, 1, 5]),
            &fixed(DType::F32, &[1, 1, 5])
        )
        .is_ok()
    );
    assert!(
        loss.accepts(&fixed(DType::F32, &[1, 1, 5]), &fixed(DType::I64, &[1, 1]))
            .is_ok()
    );
    // A target that only broadcasts to the scores is not a target of this formula.
    assert!(
        loss.accepts(&fixed(DType::F32, &[1, 1, 5]), &fixed(DType::F32, &[1, 5]))
            .is_err()
    );
}

#[test]
fn for_one_position_the_formula_stays_right_for_large_and_small_scores() {
    // Two equal scores, the first right: the cross entropy is ln 2 however large or small
    // the two scores are.
    for value in [0.0, 20.0, 100.0, -100.0, 1000.0, -1000.0] {
        let scores = [value, value];
        let loss = one_position(&scores, 0).unwrap_or_else(|e| panic!("{value}: {e}"));
        let error = (f64::from(loss) - std::f64::consts::LN_2).abs();
        assert!(error <= allowance(&scores), "{value}: {loss}");
    }
}

#[test]
fn moving_every_score_by_the_same_amount_leaves_the_formula_as_it_is() {
    let mut generator = Generator::for_name(11, "shifted scores");
    for draw in 0..30 {
        let tokens = [2, 5, 29][draw % 3];
        let scores: Vec<f32> = (0..tokens).map(|_| generator.uniform(-8.0, 8.0)).collect();
        let right = (generator.next_u64() % tokens as u64) as usize;
        let exact = exact(&scores, right);
        for shift in [-1000.0, -100.0, -20.0, 20.0, 88.5, 100.0, 1000.0] {
            let moved: Vec<f32> = scores.iter().map(|score| score + shift).collect();
            let loss = one_position(&moved, right)
                .unwrap_or_else(|e| panic!("draw {draw}, shift {shift}: {e}"));
            assert!(
                (f64::from(loss) - exact).abs() <= allowance(&moved),
                "draw {draw}, shift {shift}: {loss} instead of {exact}"
            );
        }
    }
}

#[test]
fn a_score_far_above_the_mean_is_refused_and_never_an_infinite_loss() {
    // The mean of [0, 200] is 100, and exp(100) does not fit in f32.
    let outcome = one_position(&[0.0, 200.0], 1);
    let Err(error) = outcome else {
        panic!("{outcome:?} instead of a refusal");
    };
    assert!(error.to_string().contains("88"), "{error}");
}

#[test]
fn the_formula_refuses_a_target_that_is_not_a_single_right_answer() {
    for row in [
        [0.5, 0.5, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 0.0, 0.0],
        [2.0, -1.0, 0.0],
        [0.0, 1.0 + f32::EPSILON, 0.0],
    ] {
        let outcome = formula_on(
            HostTensor::f32(vec![1, 1, 3], vec![0.5, -1.0, 2.0]).unwrap(),
            HostTensor::f32(vec![1, 1, 3], row.to_vec()).unwrap(),
        );
        assert!(outcome.is_err(), "{row:?}: {outcome:?}");
    }
}

#[test]
fn the_formula_takes_the_id_of_the_right_token_like_the_built_in_loss() {
    let registry = registry();
    let scores = [0.5, -1.0, 2.0, 0.25];
    for right in 0..scores.len() {
        let by_id = formula_on(
            HostTensor::f32(vec![1, 1, 4], scores.to_vec()).unwrap(),
            HostTensor::i64(vec![1, 1], vec![right as i64]).unwrap(),
        )
        .unwrap();
        assert_eq!(by_id, one_position(&scores, right).unwrap());
        let built_in = loss_of(&registry, "std.cross_entropy", &scores, right);
        assert!(
            (by_id - built_in).abs() <= ONE_POSITION,
            "{by_id} {built_in}"
        );
    }
    for wrong in [-1, 4] {
        let outcome = formula_on(
            HostTensor::f32(vec![1, 1, 4], scores.to_vec()).unwrap(),
            HostTensor::i64(vec![1, 1], vec![wrong]).unwrap(),
        );
        assert!(outcome.is_err(), "{wrong}: {outcome:?}");
    }
}

#[test]
fn a_run_with_the_formula_refuses_a_batch_of_more_than_one_position() {
    // The recipe of tiny-mlp with the formula as its loss and the batches of the template:
    // 16 examples of 16 positions. The run may be prepared, but no step may count.
    let library = common::library();
    let template = library.template("tiny-mlp").unwrap();
    let registry = registry();
    let limits = limits();
    let recipe = template.recipe();
    let mut session = BurnEngine::new()
        .compile(&CompileRequest {
            graph: template.graph(),
            registry: &registry,
            limits: &limits,
            batch: &batch_types(),
            loss: &uses(CROSS_ENTROPY_FORMULA_ID),
            optimizer: &recipe.optimizer,
            schedule: &recipe.schedule,
            total_steps: recipe.steps,
            device: DeviceChoice::Cpu,
            seed: recipe.seed,
        })
        .unwrap();
    let data = template.sample_data("train").unwrap();
    let batch = data.batch(&[0, 1]).unwrap();
    let error = session.train_step(&batch).unwrap_err();
    assert!(error.to_string().contains("one position"), "{error}");
    let single = Batch::from([
        (
            IDS.to_owned(),
            HostTensor::i64(vec![1, 1], vec![data.examples()[0].ids[0]]).unwrap(),
        ),
        (
            TARGET.to_owned(),
            HostTensor::i64(vec![1, 1], vec![data.examples()[0].target[0]]).unwrap(),
        ),
    ]);
    let report = session.train_step(&single).unwrap();
    assert!(report.loss.is_finite() && report.loss > 0.0, "{report:?}");
}
