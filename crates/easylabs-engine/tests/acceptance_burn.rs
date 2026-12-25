//! The acceptance check with this engine's own gradients: the formula cases that were
//! first checked against a test double, and every standard block under many seeds, so the
//! settings of the check are shown to hold for Burn.

mod acceptance;
mod common;

use common::{limits, noise};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, CheckSettings, ExampleInput, Forward,
    GradientCheck, Layer, Ops, OpsError, PREDICTION, ParamDecl, PortTypes, TARGET, TensorHandle,
    Tensors, check_block, port_type,
};
use easylabs_engine::BurnEngine;
use easylabs_formula::compile;
use easylabs_ir::DeviceChoice;

fn cpu_ops(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    BurnEngine::new().ops(DeviceChoice::Cpu, seed)
}

/// The formula as a block.
fn formula(source: &str, kind: BlockKind) -> Block {
    compile(source, kind, &limits().formula)
        .unwrap()
        .into_block("test.formula", "Formula", "A formula under test.")
}

/// The gradient check of `block` with the seed `seed`, or the error that refused it.
fn gradient(block: &Block, seed: u64) -> GradientCheck {
    let settings = CheckSettings {
        seed,
        ..CheckSettings::default()
    };
    check_block(block, &mut cpu_ops, &settings)
        .unwrap_or_else(|error| panic!("refused with seed {seed}: {error}"))
        .gradient
}

/// Checks the formula `source` with 25 draws of the probe points.
fn assert_passes_at_every_draw(source: &str, kind: BlockKind) {
    let block = formula(source, kind);
    for seed in 0..25 {
        assert_eq!(
            gradient(&block, seed),
            GradientCheck::Passed { points: 3 },
            "`{source}` with seed {seed}"
        );
    }
}

#[test]
fn formulas_with_kinks_pass_whatever_points_the_check_draws_relu() {
    assert_passes_at_every_draw("relu(x)", BlockKind::Layer);
}

#[test]
fn formulas_with_kinks_pass_whatever_points_the_check_draws_abs() {
    assert_passes_at_every_draw("abs(x)", BlockKind::Layer);
}

#[test]
fn formulas_with_kinks_pass_whatever_points_the_check_draws_max_and_min() {
    assert_passes_at_every_draw("max(x, 0.5) - min(x, -0.5)", BlockKind::Layer);
}

#[test]
fn formulas_with_kinks_pass_whatever_points_the_check_draws_in_a_loss() {
    assert_passes_at_every_draw("mean(abs(pred - target))", BlockKind::Loss);
}

#[test]
fn a_cross_entropy_formula_passes_once_its_example_holds_shares() {
    let mut cross_entropy = formula("-mean(target * log(pred))", BlockKind::Loss);
    let error = check_block(&cross_entropy, &mut cpu_ops, &CheckSettings::default())
        .err()
        .unwrap();
    assert_eq!(error.code(), "EL-API-304", "{error}");

    for name in [PREDICTION, TARGET] {
        if let Some(shares) = cross_entropy.example.inputs.get_mut(name) {
            *shares = ExampleInput {
                low: 0.1,
                high: 0.9,
                ..shares.clone()
            };
        }
    }
    assert_eq!(
        gradient(&cross_entropy, 0),
        GradientCheck::Passed { points: 3 }
    );
}

#[test]
fn the_example_formulas_of_the_formula_language_pass() {
    let derived = [
        ("mean(square(pred - target))", BlockKind::Loss),
        (
            "param slope = 0.2\nrelu(x) - slope * relu(-x)",
            BlockKind::Layer,
        ),
    ];
    for (source, kind) in derived {
        assert_eq!(
            gradient(&formula(source, kind), 0),
            GradientCheck::Passed { points: 3 },
            "{source}"
        );
    }
    let without_gradient = [
        ("mean(abs(pred - target))", BlockKind::Metric),
        ("lr", BlockKind::Schedule),
        ("lr * (1 - step / total_steps)", BlockKind::Schedule),
        (
            "param warmup = 4\nlr * min(1, (step + 1) / warmup)",
            BlockKind::Schedule,
        ),
    ];
    for (source, kind) in without_gradient {
        assert_eq!(
            gradient(&formula(source, kind), 0),
            GradientCheck::NotApplicable,
            "{source}"
        );
    }
}

/// Twelve seeds in three parts, so that a block whose check takes long is checked by three
/// tests side by side. The seeds 0 to 3 are run with the tests of the blocks themselves.
mod every_standard_block_passes {
    mod with_the_seeds_4_to_7 {
        crate::acceptance::every_standard_block!(4..8);
    }
    mod with_the_seeds_8_to_11 {
        crate::acceptance::every_standard_block!(8..12);
    }
    mod with_the_seeds_12_to_15 {
        crate::acceptance::every_standard_block!(12..16);
    }
}

/// What a [`Faulty`] layer computes from its input.
type Function = fn(&mut dyn Ops, TensorHandle) -> Result<TensorHandle, BlockError>;

/// A layer without trainable tensors whose values are sound but whose derivative is not.
struct Faulty(Function);

impl Layer for Faulty {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, "x")?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        Ok(Tensors::one("out", (self.0)(ops, call.inputs.get("x")?)?))
    }
}

#[test]
fn layers_without_their_derivative_or_with_a_wrong_one_are_refused_at_every_seed() {
    let faulty: [(&str, Function); 4] = [
        // A case that once passed wrongly: 1000 + detach(x) with Burn.
        ("test.detached", |ops, x| {
            let fixed = ops.detach(x)?;
            Ok(ops.add_scalar(fixed, 1000.0)?)
        }),
        // The value x + 1000 with the slope -1 instead of 1.
        ("test.wrong_sign", |ops, x| {
            let fixed = ops.detach(x)?;
            let twice = ops.mul_scalar(fixed, 2.0)?;
            let value = ops.sub(twice, x)?;
            Ok(ops.add_scalar(value, 1000.0)?)
        }),
        // The value x + 1000 with the slope 2 instead of 1.
        ("test.twice", |ops, x| {
            let fixed = ops.detach(x)?;
            let twice = ops.mul_scalar(x, 2.0)?;
            let value = ops.sub(twice, fixed)?;
            Ok(ops.add_scalar(value, 1000.0)?)
        }),
        // The value x with the slope 1.05: five in a hundred off.
        ("test.five_percent", |ops, x| {
            let fixed = ops.detach(x)?;
            let more = ops.mul_scalar(x, 1.05)?;
            let less = ops.mul_scalar(fixed, 0.05)?;
            Ok(ops.sub(more, less)?)
        }),
    ];
    // A single number, and a tensor of two times three.
    for scalar in [true, false] {
        for (id, function) in faulty {
            let mut block = noise::block();
            if scalar {
                let input = block.example.inputs.get_mut("x").unwrap();
                input.tensor_type.shape.clear();
            }
            block.factory = BlockFactory::layer(move |_| Ok(Box::new(Faulty(function))));
            for seed in 0..25 {
                let settings = CheckSettings {
                    seed,
                    ..CheckSettings::default()
                };
                match check_block(&block, &mut cpu_ops, &settings) {
                    Err(error) => {
                        assert_eq!(error.code(), "EL-API-306", "{id} with seed {seed}: {error}")
                    }
                    Ok(report) => panic!("{id} (scalar {scalar}) with seed {seed}: {report:?}"),
                }
            }
        }
    }
}

#[test]
fn a_slope_off_by_a_share_is_refused_next_to_an_offset_with_burn() {
    // x + 300 with the slope 1.1: next to 300 an f32 moves in steps of 2^-15, fine enough
    // to show ten percent. With Burn's own gradients it once passed at every seed.
    let skewed: Function = |ops, x| {
        let fixed = ops.detach(x)?;
        let zero = ops.sub(x, fixed)?;
        let error = ops.mul_scalar(zero, 0.1)?;
        let value = ops.add(x, error)?;
        Ok(ops.add_scalar(value, 300.0)?)
    };
    let right: Function = |ops, x| Ok(ops.add_scalar(x, 300.0)?);
    for (function, wrong) in [(skewed, true), (right, false)] {
        let mut block = noise::block();
        block
            .example
            .inputs
            .get_mut("x")
            .unwrap()
            .tensor_type
            .shape
            .clear();
        block.factory = BlockFactory::layer(move |_| Ok(Box::new(Faulty(function))));
        for seed in 100..116 {
            let settings = CheckSettings {
                seed,
                ..CheckSettings::default()
            };
            match (check_block(&block, &mut cpu_ops, &settings), wrong) {
                (Err(error), true) => assert!(
                    ["EL-API-306", "EL-API-309"].contains(&error.code()),
                    "seed {seed}: {error}"
                ),
                (Ok(report), true) => panic!("the skewed slope passed at seed {seed}: {report:?}"),
                (Ok(report), false) => {
                    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 })
                }
                (Err(error), false) => panic!("x + 300 refused at seed {seed}: {error}"),
            }
        }
    }
}
