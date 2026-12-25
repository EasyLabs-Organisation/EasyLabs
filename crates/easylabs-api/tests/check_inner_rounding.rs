//! A block can round its numbers inside more coarsely than its outputs show. Its outputs
//! then move by whole steps of that rounding, or not at all, where a small entry of the
//! derivative says that they move a little: the entry looks wrong at every length of the
//! step, although it is right. The check tells it from a wrong one by how far that rounding
//! throws the outputs anyway.

mod common;

use common::{deriving_ops, function_block};
use easylabs_api::{
    Block, BlockError, BlockFactory, CheckSettings, Forward, GradientCheck, Init, Layer, Ops,
    OpsError, ParamDecl, ParamGroup, PortTypes, TensorHandle, Tensors, check_block, port_type,
};

/// What a [`Coarse`] layer derives. Its values are the same in every case.
#[derive(Debug, Clone, Copy)]
enum Derived {
    /// The slopes of its values.
    Right,
    /// The slope by `x` times this factor.
    X(f32),
    /// The slope by `small` times this factor.
    Small(f32),
}

/// `((x + small / 10^6) + 1000) - 1000`, with `small` trainable and near 1.
///
/// Next to 1000 an `f32` moves in steps of 2^-14, so the outputs move in these steps,
/// although an `f32` between -1 and 1 holds far finer ones. The slope by `small` is 10^-6:
/// even at the longest step of the check, `small` moves an output by less than one of them.
struct Coarse(Derived);

impl Layer for Coarse {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, "x")?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(vec![ParamDecl {
            name: "small".to_owned(),
            shape: vec![4],
            init: Init::Constant(1.0),
            group: ParamGroup::Gain,
        }])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let mut x = call.inputs.get("x")?;
        let mut small = call.params.get("small")?;
        match self.0 {
            Derived::Right => {}
            Derived::X(factor) => x = sloped(ops, x, factor)?,
            Derived::Small(factor) => small = sloped(ops, small, factor)?,
        }
        let share = ops.mul_scalar(small, 1.0e-6)?;
        let sum = ops.add(x, share)?;
        let lifted = ops.add_scalar(sum, 1000.0)?;
        Ok(Tensors::one("out", ops.add_scalar(lifted, -1000.0)?))
    }
}

/// The values of `x` with the slope `factor` instead of 1: what is added is 0.
fn sloped(ops: &mut dyn Ops, x: TensorHandle, factor: f32) -> Result<TensorHandle, OpsError> {
    let fixed = ops.detach(x)?;
    let zero = ops.sub(x, fixed)?;
    let error = ops.mul_scalar(zero, factor - 1.0)?;
    ops.add(x, error)
}

fn coarse(derived: Derived) -> Block {
    Block {
        factory: BlockFactory::layer(move |_| Ok(Box::new(Coarse(derived)))),
        ..function_block("test.coarse", |_, x| Ok(x))
    }
}

fn settings(seed: u64) -> CheckSettings {
    CheckSettings {
        seed,
        ..CheckSettings::default()
    }
}

#[test]
fn a_right_layer_that_rounds_coarsely_inside_passes() {
    let block = coarse(Derived::Right);
    for seed in 0..10 {
        let report = check_block(&block, &mut deriving_ops, &settings(seed))
            .unwrap_or_else(|error| panic!("seed {seed}: {error}"));
        assert_eq!(
            report.gradient,
            GradientCheck::Passed { points: 3 },
            "seed {seed}"
        );
    }
}

#[test]
fn a_wrong_slope_is_refused_however_coarsely_the_layer_rounds_inside() {
    // The slope by `x`, of about the size of 1, five in a hundred off, missing or of the
    // other sign; the slope by `small` so much too large that its outputs would have to move
    // further than the rounding inside throws them.
    for derived in [
        Derived::X(1.05),
        Derived::X(0.0),
        Derived::X(-1.0),
        Derived::Small(100.0),
        Derived::Small(1000.0),
        Derived::Small(-1000.0),
    ] {
        let block = coarse(derived);
        for seed in 0..10 {
            match check_block(&block, &mut deriving_ops, &settings(seed)) {
                Err(error) => assert_eq!(
                    error.code(),
                    "EL-API-306",
                    "{derived:?}, seed {seed}: {error}"
                ),
                Ok(report) => panic!("{derived:?} passed at seed {seed}: {report:?}"),
            }
        }
    }
}
