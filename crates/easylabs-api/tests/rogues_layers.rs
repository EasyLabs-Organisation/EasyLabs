//! The gallery of wrong layers: each one computes plausible values but breaks one rule of
//! the acceptance check, and each has to be refused with a message that names the fault.
//! Next to them stand sound layers that look alike and have to pass.

mod common;

use common::{
    example_input, floats, function_block, host_values, named,
    rogues::{OverwritingOps, Sightings, check, refused},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, CheckSettings, Comparison, Expected, Forward, GradientCheck,
    HostTensor, Init, Layer, Ops, OpsError, ParamDecl, ParamGroup, PortTypes, TensorHandle,
    Tensors, check_block, port_type,
};
use easylabs_ir::Dim;
use std::collections::BTreeMap;
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

/// A mask of the shape of `x`: `value` everywhere but `first` at the first element.
fn mask(
    ops: &mut dyn Ops,
    x: TensorHandle,
    first: f32,
    value: f32,
) -> Result<TensorHandle, BlockError> {
    let shape = ops.shape(x)?;
    let count = shape.iter().product::<usize>();
    let mut values = vec![value; count];
    values[0] = first;
    Ok(ops.tensor_f32(&shape, &values)?)
}

/// `x` scaled by `scale` everywhere but at the first element, whose derivative is taken
/// out when `cut` holds.
fn scaled_with_first(
    ops: &mut dyn Ops,
    x: TensorHandle,
    scale: f32,
    cut: bool,
) -> Result<TensorHandle, BlockError> {
    if !cut {
        let factors = mask(ops, x, 1.0, scale)?;
        return Ok(ops.mul(x, factors)?);
    }
    let rest = mask(ops, x, 0.0, scale)?;
    let first = mask(ops, x, 1.0, 0.0)?;
    let kept = ops.mul(x, rest)?;
    let frozen = ops.detach(x)?;
    let frozen = ops.mul(frozen, first)?;
    Ok(ops.add(kept, frozen)?)
}

const GRADIENT: &str = "rule: every input the output depends on has a gradient that agrees with \
                        the central difference";
const FINITE: &str = "rule: no result of any run is infinite or not a number";
const REPEATABLE: &str =
    "rule: every run at the same point gives the same bits, whatever ran before";
const PLACES: &str =
    "rule: probes lie at random points, near the edges, near zero and at other sizes";
const UNCHANGED: &str = "rule: inputs and trainable tensors hold the same values after a run";
const REFERENCE: &str = "rule: the values agree with the reference the block states";

/// The derivative is missing everywhere.
#[test]
fn rogue_with_a_gradient_of_zero() {
    let block = function_block("rogue.zero", |ops, x| Ok(ops.detach(x)?));
    refused(check(&block), "EL-API-306", GRADIENT);
}

/// `2 detach(x) - x`: the value is `x`, the derivative -1.
#[test]
fn rogue_with_the_wrong_sign() {
    let block = function_block("rogue.sign", |ops, x| {
        let frozen = ops.detach(x)?;
        let twice = ops.mul_scalar(frozen, 2.0)?;
        Ok(ops.sub(twice, x)?)
    });
    refused(check(&block), "EL-API-306", GRADIENT);
}

/// `x + detach(x)`: the value is `2 x`, the derivative 1.
#[test]
fn rogue_off_by_a_factor() {
    let block = function_block("rogue.factor", |ops, x| {
        let frozen = ops.detach(x)?;
        Ok(ops.add(x, frozen)?)
    });
    refused(check(&block), "EL-API-306", GRADIENT);
}

/// Only the derivative of the first element is missing.
#[test]
fn rogue_wrong_at_a_single_element() {
    let block = function_block("rogue.single", |ops, x| {
        scaled_with_first(ops, x, 1.0, true)
    });
    refused(check(&block), "EL-API-306", GRADIENT);
}

/// The derivative of the first element is missing, and its neighbours are 100000 times
/// larger, so that a tolerance on the whole tensor would cover the fault.
#[test]
fn rogue_wrong_at_a_single_element_next_to_large_ones() {
    let block = function_block("rogue.mixed", |ops, x| {
        scaled_with_first(ops, x, 100_000.0, true)
    });
    refused(check(&block), "EL-API-306", GRADIENT);
}

/// The same scales with the derivative intact pass.
#[test]
fn control_with_large_neighbours_passes() {
    let block = function_block("control.mixed", |ops, x| {
        scaled_with_first(ops, x, 100_000.0, false)
    });
    let report = check(&block).unwrap();
    assert!(report.is_acceptance(), "{report:?}");
}

/// Right at the first probe point, the derivative missing from the second one on.
#[test]
fn rogue_right_only_at_the_first_probe() {
    static FIRST: OnceLock<f32> = OnceLock::new();
    let block = function_block("rogue.late", |ops, x| {
        let value = ops.read(x)?[0];
        let first = *FIRST.get_or_init(|| value);
        Ok(if first == value { x } else { ops.detach(x)? })
    });
    refused(check(&block), "EL-API-306", GRADIENT);
}

/// `a * x + b * x` with the derivative for `b` missing.
struct MissingParameterGradient;

impl Layer for MissingParameterGradient {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, "x")?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let param = |name: &str| ParamDecl {
            name: name.to_owned(),
            shape: vec![4],
            init: Init::Constant(1.0),
            group: ParamGroup::Gain,
        };
        Ok(vec![param("a"), param("b")])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let x = call.inputs.get("x")?;
        let a = ops.mul(x, call.params.get("a")?)?;
        let b = ops.detach(call.params.get("b")?)?;
        let b = ops.mul(x, b)?;
        Ok(Tensors::one("out", ops.add(a, b)?))
    }
}

#[test]
fn rogue_without_the_gradient_of_one_parameter() {
    let block = Block {
        factory: BlockFactory::layer(|_| Ok(Box::new(MissingParameterGradient))),
        ..function_block("rogue.parameter", |_, x| Ok(x))
    };
    let message = refused(check(&block), "EL-API-306", GRADIENT);
    assert!(message.contains("\"b\""), "{message}");
}

/// Gives `x` when it computes values, and `x + infinity` in the run that derives: the third
/// time it sees the same values, after the run and its repetition.
#[test]
fn rogue_infinite_only_when_derived() {
    static SEEN: Sightings = Sightings::new();
    let block = function_block("rogue.third_infinite", |ops, x| {
        let values = ops.read(x)?;
        Ok(if SEEN.count(&values) == 3 {
            ops.add_scalar(x, f32::INFINITY)?
        } else {
            x
        })
    });
    refused(check(&block), "EL-API-304", FINITE);
}

/// As before, with a value that is not a number.
#[test]
fn rogue_not_a_number_only_when_derived() {
    static SEEN: Sightings = Sightings::new();
    let block = function_block("rogue.third_nan", |ops, x| {
        let values = ops.read(x)?;
        Ok(if SEEN.count(&values) == 3 {
            ops.add_scalar(x, f32::NAN)?
        } else {
            x
        })
    });
    refused(check(&block), "EL-API-304", FINITE);
}

/// `detach(x) + 1e9`: next to a large constant no step of the check moves a bit of the
/// output, so neither the missing nor a present derivative can be told.
#[test]
fn rogue_without_derivative_next_to_a_large_offset() {
    let block = function_block("rogue.offset", |ops, x| {
        let frozen = ops.detach(x)?;
        Ok(ops.add_scalar(frozen, 1e9)?)
    });
    refused(check(&block), "EL-API-309", GRADIENT);
}

/// The same with inputs from -1000 to 1000, whose outputs differ within every call.
#[test]
fn rogue_without_derivative_next_to_a_large_offset_over_a_wide_range() {
    let mut block = function_block("rogue.offset_wide", |ops, x| {
        let frozen = ops.detach(x)?;
        Ok(ops.add_scalar(frozen, 1e9)?)
    });
    let input = block.example.inputs.get_mut("x").unwrap();
    input.low = -1000.0;
    input.high = 1000.0;
    refused(check(&block), "EL-API-309", GRADIENT);
}

/// Right only for inputs of the shape of the example, `[3, 4]`.
#[test]
fn rogue_right_only_for_the_shape_of_the_example() {
    let block = function_block("rogue.shape", |ops, x| {
        Ok(if ops.shape(x)? == [3, 4] {
            x
        } else {
            ops.detach(x)?
        })
    });
    refused(check(&block), "EL-API-306", PLACES);
}

/// The derivative is missing where an input is closer to 0 than 0.01.
#[test]
fn rogue_wrong_near_zero() {
    let block = function_block("rogue.near_zero", |ops, x| {
        let size = ops.abs(x)?;
        let small = ops.full(&[], 0.01)?;
        let near = ops.compare(Comparison::Greater, small, size)?;
        let frozen = ops.detach(x)?;
        Ok(ops.where_(near, frozen, x)?)
    });
    refused(check(&block), "EL-API-306", PLACES);
}

/// The derivative is missing where an input is above 0.99, close to the upper end of the
/// range of the example.
#[test]
fn rogue_wrong_near_the_edge_of_the_range() {
    let block = function_block("rogue.edge", |ops, x| {
        let bound = ops.full(&[], 0.99)?;
        let beyond = ops.compare(Comparison::Greater, x, bound)?;
        let frozen = ops.detach(x)?;
        Ok(ops.where_(beyond, frozen, x)?)
    });
    refused(check(&block), "EL-API-306", PLACES);
}

/// Gives `x` at the first call of an instance and not a number from the second call on.
struct BreaksOnSecondCall(bool);

impl Layer for BreaksOnSecondCall {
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
        let x = call.inputs.get("x")?;
        let out = if self.0 {
            ops.add_scalar(x, f32::NAN)?
        } else {
            x
        };
        self.0 = true;
        Ok(Tensors::one("out", out))
    }
}

#[test]
fn rogue_broken_from_the_second_call_of_an_instance() {
    let block = Block {
        factory: BlockFactory::layer(|_| Ok(Box::new(BreaksOnSecondCall(false)))),
        ..function_block("rogue.second_call", |_, x| Ok(x))
    };
    refused(check(&block), "EL-API-304", REPEATABLE);
}

/// Remembers the input of its first call and gives it back at every later call.
struct RemembersFirstInput(Option<Vec<f32>>);

impl Layer for RemembersFirstInput {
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
        let x = call.inputs.get("x")?;
        let shape = ops.shape(x)?;
        let values = ops.read(x)?;
        let out = match &self.0 {
            Some(first) if first.len() == values.len() => ops.tensor_f32(&shape, first)?,
            _ => {
                self.0 = Some(values);
                x
            }
        };
        Ok(Tensors::one("out", out))
    }
}

#[test]
fn rogue_depending_on_earlier_calls() {
    let block = Block {
        factory: BlockFactory::layer(|_| Ok(Box::new(RemembersFirstInput(None)))),
        ..function_block("rogue.remembers", |_, x| Ok(x))
    };
    refused(check(&block), "EL-API-305", REPEATABLE);
}

/// Adds a thousandth of the number of calls so far, counted over all instances.
#[test]
fn rogue_depending_on_a_call_counter() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let block = function_block("rogue.counter", |ops, x| {
        let calls = CALLS.fetch_add(1, Ordering::Relaxed);
        Ok(ops.add_scalar(x, calls as f32 * 1e-3)?)
    });
    refused(check(&block), "EL-API-305", REPEATABLE);
}

/// Adds noise from a generator of its own instead of [`Ops::random`]: the seed of the
/// check does not repeat it.
#[test]
fn rogue_not_repeatable_with_the_same_seed() {
    static STATE: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let block = function_block("rogue.own_noise", |ops, x| {
        let mut state = STATE.load(Ordering::Relaxed);
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        STATE.store(state, Ordering::Relaxed);
        let noise = (state >> 40) as f32 / (1u64 << 24) as f32 * 1e-3;
        Ok(ops.add_scalar(x, noise)?)
    });
    refused(check(&block), "EL-API-305", REPEATABLE);
}

/// Evaluates as `x`, but as `2 x` once the same instance was trained.
struct ChangesAfterTraining(bool);

impl Layer for ChangesAfterTraining {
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
        let x = call.inputs.get("x")?;
        if call.training {
            self.0 = true;
            return Ok(Tensors::one("out", x));
        }
        let out = if self.0 { ops.mul_scalar(x, 2.0)? } else { x };
        Ok(Tensors::one("out", out))
    }
}

#[test]
fn rogue_evaluating_differently_after_training() {
    let block = Block {
        factory: BlockFactory::layer(|_| Ok(Box::new(ChangesAfterTraining(false)))),
        ..function_block("rogue.after_training", |_, x| Ok(x))
    };
    refused(check(&block), "EL-API-305", REPEATABLE);
}

/// Overwrites its input with its doubled values, on a backend that allows that.
#[test]
fn rogue_changing_its_input() {
    let block = function_block("rogue.overwrites", |ops, x| {
        let doubled = ops.mul_scalar(x, 2.0)?;
        ops.set_state(&OverwritingOps::key(x), doubled)?;
        Ok(x)
    });
    let mut overwriting =
        |seed| -> Result<Box<dyn Ops>, OpsError> { Ok(Box::new(OverwritingOps::new(seed))) };
    refused(
        check_block(&block, &mut overwriting, &CheckSettings::default()),
        "EL-API-313",
        UNCHANGED,
    );
}

/// A sound layer that keeps its input on that backend passes there.
#[test]
fn control_on_the_overwriting_backend_passes() {
    let block = function_block("control.square", |ops, x| Ok(ops.square(x)?));
    let mut overwriting =
        |seed| -> Result<Box<dyn Ops>, OpsError> { Ok(Box::new(OverwritingOps::new(seed))) };
    let report = check_block(&block, &mut overwriting, &CheckSettings::default()).unwrap();
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
}

/// A layer may keep a state that changes what it computes: the state belongs to the model
/// and is saved with it. Every run of the check starts without one.
#[test]
fn control_with_a_state_of_its_own_passes() {
    let block = function_block("control.state", |ops, x| {
        let before = ops.state("before")?;
        let squares = ops.square(x)?;
        ops.set_state("before", squares)?;
        Ok(match before {
            Some(before) => ops.sub(squares, before)?,
            None => squares,
        })
    });
    let report = check(&block).unwrap();
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
}

/// `relu` passes, kinks and all: points next to a kink are replaced, never counted.
#[test]
fn control_with_a_kink_passes() {
    let block = function_block("control.relu", |ops, x| Ok(ops.relu(x)?));
    let report = check(&block).unwrap();
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
}

/// A layer with an input range far from 1 passes: the probe steps follow the range.
#[test]
fn control_on_a_narrow_range_passes() {
    let mut block = function_block("control.fifth", |ops, x| {
        let square = ops.square(x)?;
        let fourth = ops.square(square)?;
        Ok(ops.mul(x, fourth)?)
    });
    block.example.inputs.insert(
        "x".to_owned(),
        example_input(floats(&[named("batch"), Dim::Fixed(4)]), 0.0, 1e-6),
    );
    let report = check(&block).unwrap();
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
}

/// A layer that computes `factor x`, with the derivative `factor`, and states `x` as its
/// reference: the identity it claims to be.
struct ClaimsIdentity(f32);

impl Layer for ClaimsIdentity {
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
        let x = call.inputs.get("x")?;
        Ok(Tensors::one("out", ops.mul_scalar(x, self.0)?))
    }

    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        let x = inputs.get("x")?;
        Some(Ok(BTreeMap::from([(
            "out".to_owned(),
            Expected::within(host_values(x), 0.0, 0.0),
        )])))
    }
}

fn claims_identity(id: &str, factor: f32) -> Block {
    Block {
        factory: BlockFactory::layer(move |_| Ok(Box::new(ClaimsIdentity(factor)))),
        ..function_block(id, |_, x| Ok(x))
    }
}

/// Gives `2 x` with the derivative 2, consistent in itself, while its reference states `x`.
#[test]
fn rogue_with_values_its_reference_does_not_give() {
    let block = claims_identity("rogue.reference", 2.0);
    let message = refused(check(&block), "EL-API-310", REFERENCE);
    assert!(message.contains("\"out\", element 0"), "{message}");
}

/// The identity with the same reference passes.
#[test]
fn control_with_values_its_reference_gives() {
    let report = check(&claims_identity("control.identity", 1.0)).unwrap();
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
}
