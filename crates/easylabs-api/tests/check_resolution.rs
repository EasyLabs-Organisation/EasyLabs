//! The gradient check only trusts a difference whose signal stands out from the rounding
//! of the values it is taken from: a large constant in the output must not hide a
//! derivative that is missing.

mod common;

use common::{deriving_ops, function_block};
use easylabs_api::{
    Block, BlockError, BlockFactory, CheckSettings, Forward, GradientCheck, Layer, Ops, ParamDecl,
    PortTypes, Tensors, check_block, port_type,
};

/// `scale * x + constant`, with the derivative of `x` taken out unless `derived`.
struct Offset {
    scale: f32,
    constant: f32,
    derived: bool,
}

impl Layer for Offset {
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
        let mut x = call.inputs.get("x")?;
        if !self.derived {
            x = ops.detach(x)?;
        }
        let scaled = ops.mul_scalar(x, self.scale)?;
        Ok(Tensors::one("out", ops.add_scalar(scaled, self.constant)?))
    }
}

fn offset_block(scale: f32, constant: f32, derived: bool) -> Block {
    Block {
        factory: BlockFactory::layer(move |_| {
            Ok(Box::new(Offset {
                scale,
                constant,
                derived,
            }))
        }),
        ..function_block("test.offset", |_, x| Ok(x))
    }
}

fn settings(seed: u64) -> CheckSettings {
    CheckSettings {
        seed,
        ..CheckSettings::default()
    }
}

#[test]
fn a_missing_derivative_is_found_whatever_constant_is_added_to_the_value() {
    // Inputs between -1 and 1. Next to 10^4 an f32 still resolves steps of 2^-10, so the
    // slope is measurable; the check has to measure it instead of letting the rounding of
    // the large value cover the whole signal.
    for (scale, constant) in [(1.0, 0.0), (1.0, 1.0e3), (1.0, 1.0e4), (1.0e-3, 0.0)] {
        let block = offset_block(scale, constant, false);
        for seed in 0..25 {
            match check_block(&block, &mut deriving_ops, &settings(seed)) {
                Err(error) => assert_eq!(
                    error.code(),
                    "EL-API-306",
                    "{scale} * x + {constant}, seed {seed}: {error}"
                ),
                Ok(report) => {
                    panic!(
                        "{scale} * x + {constant} without derivative passed at seed {seed}: {report:?}"
                    )
                }
            }
        }
    }
}

#[test]
fn a_missing_derivative_never_passes_even_where_rounding_hides_the_slope() {
    // Next to 10^5 and 10^6 the rounding of the value is as large as anything a probe
    // step changes: the check cannot tell a slope from rounding and must not pass.
    for (scale, constant) in [(1.0, 1.0e5), (1.0, 1.0e6), (1.0e-3, 1.0)] {
        let block = offset_block(scale, constant, false);
        for seed in 0..25 {
            match check_block(&block, &mut deriving_ops, &settings(seed)) {
                Err(error) => assert!(
                    ["EL-API-306", "EL-API-309"].contains(&error.code()),
                    "{scale} * x + {constant}, seed {seed}: {error}"
                ),
                Ok(report) => {
                    panic!(
                        "{scale} * x + {constant} without derivative passed at seed {seed}: {report:?}"
                    )
                }
            }
        }
    }
}

#[test]
fn the_same_functions_with_their_derivative_pass() {
    for (scale, constant) in [(1.0, 0.0), (1.0, 1.0e3), (1.0, 1.0e4), (1.0e-3, 0.0)] {
        let block = offset_block(scale, constant, true);
        for seed in 0..25 {
            let report = check_block(&block, &mut deriving_ops, &settings(seed))
                .unwrap_or_else(|error| panic!("{scale} * x + {constant}, seed {seed}: {error}"));
            assert_eq!(
                report.gradient,
                GradientCheck::Passed { points: 3 },
                "{scale} * x + {constant}, seed {seed}"
            );
        }
    }
}

#[test]
fn a_block_that_does_not_depend_on_its_input_passes() {
    // 0 * x + 0.73: not a bit of the value moves at any step, and the derived change is
    // exactly 0. The slope is 0 as far as an f32 can tell.
    let block = offset_block(0.0, 0.73, true);
    for seed in 0..25 {
        let report = check_block(&block, &mut deriving_ops, &settings(seed)).unwrap();
        assert_eq!(
            report.gradient,
            GradientCheck::Passed { points: 3 },
            "seed {seed}"
        );
    }
}
