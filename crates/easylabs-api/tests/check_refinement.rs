//! A smooth block whose curve dominates a difference with the step of the settings is
//! measured again with shorter steps, and the part of the error the curve causes is taken
//! out, before the point is given up as one where no slope can be measured.

mod common;

use common::{deriving_ops, example, example_input, floats, function_block, named};
use easylabs_api::{Block, CheckSettings, GradientCheck, check_block};
use easylabs_ir::Dim;

fn settings(seed: u64) -> CheckSettings {
    CheckSettings {
        seed,
        ..CheckSettings::default()
    }
}

/// `function` probed with inputs from `low` up to `high`.
fn probed(block: Block, low: f32, high: f32) -> Block {
    Block {
        example: example(&[(
            "x",
            example_input(floats(&[named("batch"), Dim::Fixed(4)]), low, high),
        )]),
        ..block
    }
}

/// `1000000 * x * square(x)`: near 0 its slope is tiny, and with a step of 0.01 the cube
/// of the step is all a difference sees.
fn cubic() -> Block {
    function_block("test.cubic", |ops, x| {
        let square = ops.square(x)?;
        let cube = ops.mul(x, square)?;
        Ok(ops.mul_scalar(cube, 1.0e6)?)
    })
}

/// The same with the derivative of `square(x)` taken out: a third of the slope is left.
fn cubic_with_a_third_of_its_slope() -> Block {
    function_block("test.cubic", |ops, x| {
        let square = ops.square(x)?;
        let square = ops.detach(square)?;
        let cube = ops.mul(x, square)?;
        Ok(ops.mul_scalar(cube, 1.0e6)?)
    })
}

#[test]
fn a_steep_smooth_curve_near_zero_passes() {
    for (low, high) in [(0.0, 1.0e-6), (-1.0e-6, 1.0e-6), (-1.0, 1.0)] {
        let block = probed(cubic(), low, high);
        for seed in 0..25 {
            let report = check_block(&block, &mut deriving_ops, &settings(seed))
                .unwrap_or_else(|error| panic!("[{low}, {high}), seed {seed}: {error}"));
            assert_eq!(
                report.gradient,
                GradientCheck::Passed { points: 3 },
                "[{low}, {high}), seed {seed}"
            );
        }
    }
}

#[test]
fn a_wrong_slope_of_a_steep_curve_is_still_found() {
    for (low, high) in [(0.5, 1.0), (0.0, 1.0e-3)] {
        let block = probed(cubic_with_a_third_of_its_slope(), low, high);
        for seed in 0..25 {
            match check_block(&block, &mut deriving_ops, &settings(seed)) {
                Err(error) => assert!(
                    ["EL-API-306", "EL-API-309"].contains(&error.code()),
                    "[{low}, {high}), seed {seed}: {error}"
                ),
                Ok(report) => panic!("[{low}, {high}), seed {seed}: passed with {report:?}"),
            }
        }
    }
}

#[test]
fn a_missing_derivative_of_a_steep_curve_near_zero_never_passes() {
    let block = probed(
        function_block("test.cubic", |ops, x| {
            let square = ops.square(x)?;
            let cube = ops.mul(x, square)?;
            let cube = ops.detach(cube)?;
            Ok(ops.mul_scalar(cube, 1.0e6)?)
        }),
        0.0,
        1.0e-3,
    );
    for seed in 0..25 {
        match check_block(&block, &mut deriving_ops, &settings(seed)) {
            Err(error) => assert!(
                ["EL-API-306", "EL-API-309"].contains(&error.code()),
                "seed {seed}: {error}"
            ),
            Ok(report) => panic!("seed {seed}: passed with {report:?}"),
        }
    }
}
