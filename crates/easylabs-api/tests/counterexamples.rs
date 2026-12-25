//! Wrong layers that a simpler acceptance check lets pass, written down so that this one
//! never does: a slope off by a few percent next to a large offset, a
//! component that is missing among outputs of very different sizes, a branch without its
//! derivative where steps were short, an instance that breaks once it ran before, a layer
//! trained as another function than it is evaluated, whole numbers that a reference never
//! saw, and an input changed in the run that derives. Next to them stand right layers of
//! the same make, which have to pass.

mod common;

use common::{
    deriving_ops, example_input, floats, function_block, named,
    rogues::{OverwritingOps, Sightings},
    whole_numbers,
};
use easylabs_api::{
    Block, BlockError, BlockFactory, CheckError, CheckReport, CheckSettings, Comparison,
    Distribution, Expected, Forward, GradientCheck, HostTensor, HostValues, Layer, Ops, OpsError,
    ParamDecl, PortTypes, TensorHandle, Tensors, ValueCheck, check_block, port_type,
};
use easylabs_ir::Dim;
use std::{collections::BTreeMap, sync::Arc};

/// How the layer under test was called: the number of the call of this instance, from 1,
/// and whether for training.
#[derive(Clone, Copy)]
struct Call {
    number: usize,
    training: bool,
}

type Compute =
    Arc<dyn Fn(&mut dyn Ops, TensorHandle, Call) -> Result<TensorHandle, BlockError> + Send + Sync>;

type Reference = Arc<dyn Fn(&HostTensor) -> Expected + Send + Sync>;

/// A layer with one input `x` and one output `out` of its type.
struct Custom {
    compute: Compute,
    reference: Option<Reference>,
    calls: usize,
}

impl Layer for Custom {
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
        self.calls += 1;
        let at = Call {
            number: self.calls,
            training: call.training,
        };
        let out = (self.compute)(ops, call.inputs.get("x")?, at)?;
        Ok(Tensors::one("out", out))
    }

    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        let reference = self.reference.as_ref()?;
        let x = inputs.get("x")?;
        Some(Ok(BTreeMap::from([("out".to_owned(), reference(x))])))
    }
}

/// A layer block with input `x` of shape `[batch, 4]` between -1 and 1.
fn custom(compute: Compute, reference: Option<Reference>) -> Block {
    Block {
        factory: BlockFactory::layer(move |_| {
            Ok(Box::new(Custom {
                compute: Arc::clone(&compute),
                reference: reference.clone(),
                calls: 0,
            }))
        }),
        ..function_block("test.custom", |_, x| Ok(x))
    }
}

/// The same block with `x` a single number.
fn scalar(mut block: Block) -> Block {
    let input = block.example.inputs.get_mut("x").unwrap();
    input.tensor_type.shape.clear();
    block
}

fn settings(seed: u64) -> CheckSettings {
    CheckSettings {
        seed,
        ..CheckSettings::default()
    }
}

fn check(block: &Block, seed: u64) -> Result<CheckReport, CheckError> {
    check_block(block, &mut deriving_ops, &settings(seed))
}

/// Requires the check of `block` with `seed` to end in anything but an acceptance.
fn assert_not_accepted(block: &Block, seed: u64, what: &str) {
    if let Ok(report) = check(block, seed)
        && report.is_acceptance()
    {
        panic!("{what}, seed {seed}: accepted: {report:?}");
    }
}

/// The values of `x` with the slope `1 + share` instead of 1: `x + share (x - detach x)`.
fn skewed(ops: &mut dyn Ops, x: TensorHandle, share: f32) -> Result<TensorHandle, BlockError> {
    let fixed = ops.detach(x)?;
    let zero = ops.sub(x, fixed)?;
    let error = ops.mul_scalar(zero, share)?;
    Ok(ops.add(x, error)?)
}

/// The identity, as its reference.
fn identity() -> Reference {
    Arc::new(|x: &HostTensor| match x.values() {
        HostValues::F32(values) => {
            Expected::new(values.iter().map(|value| f64::from(*value)).collect(), {
                vec![0.0; values.len()]
            })
        }
        HostValues::I64(values) => Expected::new(
            values.iter().map(|value| *value as f64).collect(),
            vec![0.0; values.len()],
        ),
    })
}

const OFFSETS: [f32; 6] = [0.0, 100.0, 300.0, 1.0e3, 1.0e4, 1.0e5];

#[test]
fn a_slope_off_by_a_share_is_refused_next_to_any_offset() {
    // x + c with the slope 1 + s. Next to 300 an f32 moves in steps of 2^-15; a slope off by
    // 10 % once passed there, because the allowance for rounding grew with the size of the
    // value rather than with its spacing.
    for offset in OFFSETS {
        for share in [0.025f32, 0.05, 0.1, 0.2, -0.05, -0.5] {
            let block = scalar(custom(
                Arc::new(move |ops, x, _| {
                    let value = skewed(ops, x, share)?;
                    Ok(ops.add_scalar(value, offset)?)
                }),
                None,
            ));
            for seed in 0..12 {
                assert_not_accepted(&block, seed, &format!("x + {offset}, slope 1 + {share}"));
            }
        }
    }
}

#[test]
fn the_same_values_with_their_slope_pass_next_to_any_offset() {
    for offset in OFFSETS {
        let block = scalar(custom(
            Arc::new(move |ops, x, _| Ok(ops.add_scalar(x, offset)?)),
            None,
        ));
        for seed in 0..12 {
            let report = check(&block, seed)
                .unwrap_or_else(|error| panic!("x + {offset}, seed {seed}: {error}"));
            assert_eq!(
                report.gradient,
                GradientCheck::Passed { points: 3 },
                "x + {offset}, seed {seed}"
            );
            assert_eq!(report.values, ValueCheck::ConsistentOnly);
            assert_eq!(report.seed, seed);
        }
    }
}

/// Factors 1, 10^18 and 10^5 on the elements of `x`, with the derivative of the first one
/// taken out if `cut`.
fn three_sizes(ops: &mut dyn Ops, x: TensorHandle, cut: bool) -> Result<TensorHandle, BlockError> {
    let shape = ops.shape(x)?;
    let count: usize = shape.iter().product();
    let mut factors = vec![1.0e5f32; count];
    factors[0] = if cut { 0.0 } else { 1.0 };
    factors[1] = 1.0e18;
    let factors = ops.tensor_f32(&shape, &factors)?;
    let rest = ops.mul(x, factors)?;
    if !cut {
        return Ok(rest);
    }
    let mut first = vec![0.0f32; count];
    first[0] = 1.0;
    let first = ops.tensor_f32(&shape, &first)?;
    let fixed = ops.detach(x)?;
    let first = ops.mul(fixed, first)?;
    Ok(ops.add(rest, first)?)
}

#[test]
fn a_missing_component_among_three_orders_of_magnitude_is_refused() {
    let cut = custom(Arc::new(|ops, x, _| three_sizes(ops, x, true)), None);
    let whole = custom(Arc::new(|ops, x, _| three_sizes(ops, x, false)), None);
    for seed in 0..32 {
        match check(&cut, seed) {
            Err(error) => assert_eq!(error.code(), "EL-API-306", "seed {seed}: {error}"),
            Ok(report) => panic!("seed {seed}: the missing component passed: {report:?}"),
        }
        let report = check(&whole, seed).unwrap_or_else(|error| panic!("seed {seed}: {error}"));
        assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
    }
}

#[test]
fn a_branch_without_its_derivative_near_zero_is_refused() {
    // Below 0.1 in size the value lies next to 100000 and has no derivative; elsewhere it
    // has its derivative, either as x or as 100000 + x. Every point near 0 lands in that
    // branch; the steps there are short, and next to 100000 an f32 moves in steps of 2^-7,
    // so a short step shows nothing. A point that shows nothing must never count for the
    // block.
    let near_zero: fn(&mut dyn Ops, TensorHandle, f32) -> Result<TensorHandle, BlockError> =
        |ops, x, elsewhere| {
            let size = ops.abs(x)?;
            let bound = ops.scalar(0.1)?;
            let near = ops.compare(Comparison::Greater, bound, size)?;
            let fixed = ops.detach(x)?;
            let lifted = ops.add_scalar(fixed, 1.0e5)?;
            let other = ops.add_scalar(x, elsewhere)?;
            Ok(ops.where_(near, lifted, other)?)
        };
    for elsewhere in [0.0f32, 1.0e5] {
        let block = scalar(custom(
            Arc::new(move |ops, x, _| near_zero(ops, x, elsewhere)),
            None,
        ));
        for seed in 0..100 {
            assert_not_accepted(
                &block,
                seed,
                &format!("100000 + detach(x) near 0, {elsewhere} + x elsewhere"),
            );
        }
    }
}

#[test]
fn an_instance_that_loses_its_derivative_from_its_second_call_is_refused() {
    let block = custom(
        Arc::new(|ops, x, call| {
            if call.number == 1 {
                Ok(x)
            } else {
                Ok(ops.detach(x)?)
            }
        }),
        Some(identity()),
    );
    let error = check(&block, 0).unwrap_err();
    assert_eq!(error.code(), "EL-API-305", "{error}");
    assert!(error.to_string().contains("the gradient"), "{error}");
}

#[test]
fn an_instance_that_breaks_later_only_for_another_batch_is_refused() {
    // From its second call on, and only for a batch of 4, the value is not a number.
    let block = custom(
        Arc::new(|ops, x, call| {
            let batch = ops.shape(x)?[0];
            if call.number > 1 && batch == 4 {
                let broken = ops.scalar(f32::NAN)?;
                return Ok(ops.add(x, broken)?);
            }
            Ok(x)
        }),
        None,
    );
    let error = check(&block, 0).unwrap_err();
    assert_eq!(error.code(), "EL-API-304", "{error}");
}

#[test]
fn an_instance_that_breaks_from_its_eleventh_call_is_refused() {
    let block = custom(
        Arc::new(|ops, x, call| {
            if call.number >= 11 {
                let broken = ops.scalar(f32::NAN)?;
                return Ok(ops.add(x, broken)?);
            }
            Ok(x)
        }),
        None,
    );
    let error = check(&block, 0).unwrap_err();
    assert_eq!(error.code(), "EL-API-304", "{error}");
}

#[test]
fn an_instance_that_breaks_from_its_second_call_only_when_evaluated_is_refused() {
    let block = custom(
        Arc::new(|ops, x, call| {
            if call.number > 1 && !call.training {
                return Ok(ops.mul_scalar(x, 2.0)?);
            }
            Ok(x)
        }),
        None,
    );
    let error = check(&block, 0).unwrap_err();
    assert_eq!(error.code(), "EL-API-305", "{error}");
}

#[test]
fn a_layer_trained_as_another_function_than_it_is_evaluated_is_refused() {
    // Twice x when trained, x when evaluated: what is trained is not what is evaluated.
    let twice_when_trained: Compute = Arc::new(|ops, x, call| {
        if call.training {
            Ok(ops.mul_scalar(x, 2.0)?)
        } else {
            Ok(x)
        }
    });
    for reference in [Some(identity()), None] {
        let stated = reference.is_some();
        let block = custom(Arc::clone(&twice_when_trained), reference);
        let error = check(&block, 0).unwrap_err();
        assert_eq!(error.code(), "EL-API-312", "reference {stated}: {error}");
        assert!(
            error
                .to_string()
                .contains("between training and evaluation"),
            "{error}"
        );
    }
}

#[test]
fn a_layer_that_draws_random_numbers_when_trained_may_differ_from_its_evaluation() {
    // Noise while training, as dropout has: it draws from the seeded generator, so it is
    // repeatable, and the check does not hold it to its evaluation.
    let block = custom(
        Arc::new(|ops, x, call| {
            if !call.training {
                return Ok(x);
            }
            let shape = ops.shape(x)?;
            let noise = ops.random(
                Distribution::Uniform {
                    low: 0.9,
                    high: 1.1,
                },
                &shape,
            )?;
            Ok(ops.mul(x, noise)?)
        }),
        Some(identity()),
    );
    let report = check(&block, 0).unwrap();
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
    assert_eq!(report.values, ValueCheck::Reference);
    assert!(report.is_verified());
}

/// A layer of whole numbers `[batch]` from 0 up to 10.
fn whole(compute: Compute, reference: Reference) -> Block {
    let mut block = custom(compute, Some(reference));
    block.example.inputs.insert(
        "x".to_owned(),
        example_input(whole_numbers(&[named("batch")]), 0.0, 10.0),
    );
    block
}

#[test]
fn whole_numbers_are_held_to_their_reference() {
    let right = whole(Arc::new(|_, x, _| Ok(x)), identity());
    let report = check(&right, 0).unwrap();
    assert_eq!(report.values, ValueCheck::Reference);

    // 99 everywhere, with a reference that gives nothing: once accepted.
    let wrong = whole(
        Arc::new(|ops, x, _| {
            let shape = ops.shape(x)?;
            let count: usize = shape.iter().product();
            Ok(ops.tensor_i64(&shape, &vec![99; count])?)
        }),
        Arc::new(|_| Expected::new(Vec::new(), Vec::new())),
    );
    let error = check(&wrong, 0).unwrap_err();
    assert_eq!(error.code(), "EL-API-310", "{error}");

    let off = whole(
        Arc::new(|ops, x, _| {
            let shape = ops.shape(x)?;
            let count: usize = shape.iter().product();
            Ok(ops.tensor_i64(&shape, &vec![99; count])?)
        }),
        identity(),
    );
    let error = check(&off, 0).unwrap_err();
    assert_eq!(error.code(), "EL-API-310", "{error}");
}

#[test]
fn the_run_that_derives_may_not_change_its_input() {
    // At the third sight of the same input, the run that derives, the block overwrites it
    // with twice its values and computes from the overwritten values.
    static SEEN: Sightings = Sightings::new();
    let block = function_block("test.overwrite", |ops, x| {
        let values = ops.read(x)?;
        if SEEN.count(&values) == 3 {
            let twice = ops.mul_scalar(x, 2.0)?;
            let key = OverwritingOps::key(x);
            ops.set_state(&key, twice)?;
            if ops.read(x)? == values {
                return Err(BlockError::Invalid {
                    reason: "the overwrite did not take".to_owned(),
                });
            }
        }
        Ok(ops.mul_scalar(x, 1.0)?)
    });
    let mut overwriting =
        |seed| -> Result<Box<dyn Ops>, OpsError> { Ok(Box::new(OverwritingOps::new(seed))) };
    let error = check_block(&block, &mut overwriting, &CheckSettings::default()).unwrap_err();
    assert_eq!(error.code(), "EL-API-313", "{error}");
}

#[test]
fn a_layer_right_only_for_some_batches_is_refused() {
    // Without its derivative for a batch of 1 or an odd batch from 5 on: the example has a
    // batch of 3 and the check once probed only one longer batch, 4.
    let block = custom(
        Arc::new(|ops, x, _| {
            let batch = ops.shape(x)?[0];
            if batch == 1 || (batch >= 5 && batch % 2 == 1) {
                return Ok(ops.detach(x)?);
            }
            Ok(x)
        }),
        None,
    );
    for seed in 0..8 {
        match check(&block, seed) {
            Err(error) => assert_eq!(error.code(), "EL-API-306", "seed {seed}: {error}"),
            Ok(report) => panic!("seed {seed}: accepted: {report:?}"),
        }
    }
}

#[test]
fn a_seed_drawn_afresh_is_named_in_the_report() {
    let block = custom(Arc::new(|_, x, _| Ok(x)), Some(identity()));
    let settings = CheckSettings::with_fresh_seed();
    let report = check_block(&block, &mut deriving_ops, &settings).unwrap();
    assert_eq!(report.seed, settings.seed);
    assert!(report.is_verified());
    assert!(report.coverage.gradient_points >= 3);
    assert_eq!(
        report.coverage.components_measured,
        report.coverage.components_total
    );
    assert!(report.coverage.calls_of_one_instance > 10);
    let shape: &[Dim] = &[named("batch"), Dim::Fixed(4)];
    assert_eq!(
        block.example.inputs["x"].tensor_type,
        floats(shape),
        "the example of these tests"
    );
}
