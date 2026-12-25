//! Every run of a block during its check is held to what the block announced: the same
//! outputs, of the same types and shapes, with finite values. That includes the runs next
//! to a probe point and the run that derives the gradient.

mod common;

use common::{deriving_ops, example, example_input, floats, function_block, named};
use easylabs_api::{
    Block, BlockError, BlockFactory, CheckSettings, Forward, Layer, Ops, OpsError, OutputSpec,
    ParamDecl, PortTypes, Tensors, check_block, port_type,
};
use easylabs_ir::Dim;
use std::sync::{
    OnceLock,
    atomic::{AtomicU32, Ordering},
};

/// How a layer misbehaves, by the number of sets of tensor operations the check has made.
/// At one probe point the first three are the run, the repeated run and the run that
/// derives the gradient; the runs next to the point follow.
#[derive(Clone, Copy)]
enum Later {
    /// The output `extra` is left out next to the point, from the fourth set on.
    DropsExtra,
    /// The output `out` has one row instead of one per example in the third set, the run
    /// that derives.
    OneRow,
}

/// `out = x` and `extra = x` with the derivative of `extra` taken out, so the gradient of
/// `extra` is wrong.
struct Changing {
    calls: &'static AtomicU32,
    later: Later,
}

impl Layer for Changing {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let x = port_type(inputs, "x")?.clone();
        Ok(PortTypes::from([
            ("extra".to_owned(), x.clone()),
            ("out".to_owned(), x),
        ]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let x = call.inputs.get("x")?;
        let made = self.calls.load(Ordering::Relaxed);
        let late = match self.later {
            Later::DropsExtra => made >= 4,
            Later::OneRow => made == 3,
        };
        let extra = ops.detach(x)?;
        let mut outputs = Tensors::one("out", x);
        match (late, self.later) {
            (true, Later::DropsExtra) => {}
            (true, Later::OneRow) => {
                let row = ops.slice(x, 0, 0, 1)?;
                outputs.insert("out", row);
                outputs.insert("extra", extra);
            }
            (false, _) => outputs.insert("extra", extra),
        }
        Ok(outputs)
    }
}

fn changing_block(calls: &'static AtomicU32, later: Later) -> Block {
    let mut block = Block {
        factory: BlockFactory::layer(move |_| Ok(Box::new(Changing { calls, later }))),
        ..function_block("test.changing", |_, x| Ok(x))
    };
    block
        .spec
        .outputs
        .push(OutputSpec::new("extra", "The input once more."));
    block
}

/// One probe point, with tensor operations that count how often they are made.
fn check_counted(block: &Block, calls: &'static AtomicU32) -> Result<(), String> {
    let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
        calls.fetch_add(1, Ordering::Relaxed);
        deriving_ops(seed)
    };
    let settings = CheckSettings {
        points: 1,
        ..CheckSettings::default()
    };
    match check_block(block, &mut make_ops, &settings) {
        Ok(report) => Err(format!("the block passed: {report:?}")),
        Err(error) => {
            assert_eq!(error.code(), "EL-API-303", "{error}");
            Ok(())
        }
    }
}

#[test]
fn an_output_that_is_missing_next_to_a_probe_point_is_refused() {
    // The gradient of `extra` is wrong, but next to the point `extra` is not returned, so
    // a difference that folds whatever comes back would agree with the derived slope of
    // `out` alone.
    static CALLS: AtomicU32 = AtomicU32::new(0);
    let block = changing_block(&CALLS, Later::DropsExtra);
    check_counted(&block, &CALLS).unwrap();
}

#[test]
fn an_output_of_another_shape_in_the_run_that_derives_is_refused() {
    // In the third run, the one that derives, `out` has one row. Weighted with weights of
    // three rows it would be broadcast instead of refused.
    static CALLS: AtomicU32 = AtomicU32::new(0);
    let block = changing_block(&CALLS, Later::OneRow);
    check_counted(&block, &CALLS).unwrap();
}

#[test]
fn a_value_near_the_largest_number_without_its_derivative_is_refused() {
    // exp(x) without its derivative, near 3.4e38. A difference steps by a share of the
    // width of the range, here a thousandth, and stays below ln(f32::MAX) = 88.7228: both
    // sides are finite, and the slope they measure is not the derived 0.
    let mut block = function_block("test.overflow", |ops, x| {
        let value = ops.exp(x)?;
        Ok(ops.detach(value)?)
    });
    block.example = example(&[(
        "x",
        example_input(floats(&[named("batch"), Dim::Fixed(4)]), 88.720, 88.721),
    )]);
    let error = check_block(&block, &mut deriving_ops, &CheckSettings::default()).unwrap_err();
    assert_eq!(error.code(), "EL-API-306", "{error}");
}

#[test]
fn a_value_that_is_infinite_on_the_sides_of_a_probe_point_is_refused() {
    // `x` with its derivative at the first point the check draws, and `x` plus infinity
    // wherever else. The run, its repetition and the run that derives see the first point;
    // the runs next to it, a step to either side, are the first to see the infinity. An
    // infinite difference must not count as agreement.
    static FIRST: OnceLock<Vec<u32>> = OnceLock::new();
    let block = function_block("test.beside", |ops, x| {
        let bits: Vec<u32> = ops.read(x)?.iter().map(|value| value.to_bits()).collect();
        if *FIRST.get_or_init(|| bits.clone()) == bits {
            return Ok(x);
        }
        let infinity = ops.scalar(f32::INFINITY)?;
        Ok(ops.add(x, infinity)?)
    });
    let error = check_block(&block, &mut deriving_ops, &CheckSettings::default()).unwrap_err();
    assert_eq!(error.code(), "EL-API-304", "{error}");
    assert!(
        error.to_string().contains("next to a probe point"),
        "{error}"
    );
}
