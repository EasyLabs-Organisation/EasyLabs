//! The acceptance check: sound blocks pass, and each kind of fault is refused by name.

mod common;

use common::{
    comparison_example, constant_block, deriving_ops, embedding_block, example, example_input,
    floats, function_block, greedy_block, input_ids_block, mean_abs_block, mean_of_terms,
    momentum_block, mse_block, named, optimizer_example, reference_ops, sampler_example,
    scale_block, values,
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckError, CheckReport, CheckSettings,
    Expected, Forward, Generator, GradientCheck, HostTensor, Init, Layer, Loss, Ops, OpsError,
    Optimizer, ParamDecl, ParamGroup, ParamStep, PortTypes, Reevaluate, Sampler, Schedule,
    SchedulePoint, SourceFault, StepInfo, TensorHandle, Tensors, UseError, check_block, port_type,
};
use easylabs_ir::{BlockId, DType, Dim, ParamValue, TensorType};
use std::sync::atomic::{AtomicU32, Ordering};

/// Checks a block with the reference implementation, which cannot derive.
fn check_values(block: &Block) -> Result<CheckReport, CheckError> {
    check_block(block, &mut reference_ops, &CheckSettings::default())
}

/// Checks a block with tensor operations that can derive.
fn check_fully(block: &Block) -> Result<CheckReport, CheckError> {
    check_block(block, &mut deriving_ops, &CheckSettings::default())
}

const PASSED_AT_EVERY_POINT: GradientCheck = GradientCheck::Passed { points: 3 };

#[test]
fn a_sound_layer_passes_with_its_gradient_checked() {
    let report = check_fully(&scale_block()).unwrap();
    assert_eq!(report.block.as_str(), "test.scale");
    assert_eq!(report.kind, BlockKind::Layer);
    assert_eq!(report.gradient, PASSED_AT_EVERY_POINT);

    let tanh = function_block("test.tanh", |ops, x| Ok(ops.tanh(x)?));
    assert_eq!(check_fully(&tanh).unwrap().gradient, PASSED_AT_EVERY_POINT);
}

#[test]
fn without_derivatives_the_report_says_that_the_gradient_was_not_checked() {
    let report = check_values(&scale_block()).unwrap();
    assert_eq!(
        report.gradient,
        GradientCheck::NotRun {
            reason: "the reference implementation computes values only, no derivatives".to_owned()
        }
    );
}

#[test]
fn a_layer_that_returns_another_shape_than_it_announced_is_refused() {
    let block = function_block("test.collapse", |ops, x| Ok(ops.sum_axis(x, 1)?));

    let error = check_values(&block).unwrap_err();

    assert_eq!(error.code(), "EL-API-303");
    assert_eq!(
        error.to_string(),
        "the block \"test.collapse\" fails the shape check: the output \"out\" was announced as \
         f32 values of shape [3, 4], but holds f32 values of shape [3, 1]"
    );
}

#[test]
fn a_layer_that_returns_another_element_type_than_it_announced_is_refused() {
    let block = function_block("test.argmax", |ops, x| {
        let best = ops.argmax(x, 1)?;
        Ok(ops.reshape(best, &[3, 1])?)
    });
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-303");
    assert!(
        error
            .to_string()
            .contains("but holds i64 values of shape [3, 1]"),
        "{error}"
    );
}

#[test]
fn a_layer_whose_gradient_is_wrong_is_refused() {
    // Meant as x squared, but one factor is taken out of the derivative: the engine
    // derives x where the true slope is 2x.
    let block = function_block("test.half_gradient", |ops, x| {
        let constant = ops.detach(x)?;
        Ok(ops.mul(x, constant)?)
    });
    assert!(
        check_values(&block).is_ok(),
        "the values themselves are sound"
    );

    let error = check_fully(&block).unwrap_err();

    assert_eq!(error.code(), "EL-API-306");
    let CheckError::Gradient {
        block,
        variable,
        entry,
        derived,
        measured,
    } = &error
    else {
        panic!("expected a gradient fault, got {error:?}");
    };
    assert_eq!(block.as_str(), "test.half_gradient");
    assert_eq!(variable, "the input \"x\"");
    assert!(entry.starts_with("element "), "{entry}");
    assert!(
        (measured / derived - 2.0).abs() < 0.05,
        "derived {derived}, measured {measured}"
    );
    assert!(error.to_string().starts_with(
        "the gradient of the block \"test.half_gradient\" is wrong for the input \"x\""
    ));
}

/// Requires `block` to be refused with a wrong gradient at each of 25 seeds.
fn assert_refused_at_every_seed(block: &Block) {
    for seed in 0..25 {
        let settings = CheckSettings {
            seed,
            ..CheckSettings::default()
        };
        match check_block(block, &mut deriving_ops, &settings) {
            Err(error) => assert_eq!(
                error.code(),
                "EL-API-306",
                "{} with seed {seed}: {error}",
                block.spec.id
            ),
            Ok(report) => panic!("{} with seed {seed} passed: {report:?}", block.spec.id),
        }
    }
}

#[test]
fn layers_without_their_derivative_or_with_a_wrong_one_are_refused_at_every_seed() {
    let faulty: [(&str, common::Function); 4] = [
        // A case that once passed wrongly: nothing is derived, and the constant 1000 makes the
        // values large against their slope.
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
    for (id, function) in faulty {
        let block = function_block(id, function);
        assert!(check_values(&block).is_ok(), "{id}: the values are sound");
        assert_refused_at_every_seed(&block);
    }
}

/// What a [`two_factor_block`] computes from its input and its trainable tensors.
type TwoFactors =
    fn(&mut dyn Ops, TensorHandle, TensorHandle, TensorHandle) -> Result<TensorHandle, BlockError>;

/// A layer with the trainable tensors `first` and `second`, each as wide as its input.
struct TwoFactorLayer(TwoFactors);

impl Layer for TwoFactorLayer {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, "x")?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let factor = |name: &str| ParamDecl {
            name: name.to_owned(),
            shape: vec![4],
            init: Init::Constant(1.0),
            group: ParamGroup::Gain,
        };
        Ok(vec![factor("first"), factor("second")])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let (x, first, second) = (
            call.inputs.get("x")?,
            call.params.get("first")?,
            call.params.get("second")?,
        );
        Ok(Tensors::one("out", (self.0)(ops, x, first, second)?))
    }
}

fn two_factor_block(id: &str, function: TwoFactors) -> Block {
    let mut block = function_block(id, |_, x| Ok(x));
    block.factory = BlockFactory::layer(move |_| Ok(Box::new(TwoFactorLayer(function))));
    block
}

#[test]
fn a_layer_that_derives_only_some_of_its_trainable_values_is_refused_at_every_seed() {
    // x * first + x * second + 1000, with nothing derived for `second`.
    let block = two_factor_block("test.second_detached", |ops, x, first, second| {
        let second = ops.detach(second)?;
        let one = ops.mul(x, first)?;
        let other = ops.mul(x, second)?;
        let sum = ops.add(one, other)?;
        Ok(ops.add_scalar(sum, 1000.0)?)
    });
    assert_refused_at_every_seed(&block);
    // x * first * second, with only the first two of the four values of `first` derived.
    let block = two_factor_block("test.half_derived", |ops, x, first, second| {
        let fixed = ops.detach(first)?;
        let kept = ops.tensor_f32(&[4], &[1.0, 1.0, 0.0, 0.0])?;
        let left = ops.tensor_f32(&[4], &[0.0, 0.0, 1.0, 1.0])?;
        let derived = ops.mul(first, kept)?;
        let constant = ops.mul(fixed, left)?;
        let factor = ops.add(derived, constant)?;
        let scaled = ops.mul(x, factor)?;
        Ok(ops.mul(scaled, second)?)
    });
    assert_refused_at_every_seed(&block);
    // The same layers with every value derived pass.
    let sound = two_factor_block("test.both", |ops, x, first, second| {
        let one = ops.mul(x, first)?;
        let other = ops.mul(x, second)?;
        let sum = ops.add(one, other)?;
        Ok(ops.add_scalar(sum, 1000.0)?)
    });
    for seed in 0..25 {
        let settings = CheckSettings {
            seed,
            ..CheckSettings::default()
        };
        let report = check_block(&sound, &mut deriving_ops, &settings).unwrap();
        assert_eq!(report.gradient, PASSED_AT_EVERY_POINT, "seed {seed}");
    }
}

#[test]
fn a_layer_that_gives_a_value_that_is_not_finite_is_refused() {
    // The inputs lie between -1 and 1, so the logarithm sees negative numbers.
    let block = function_block("test.log", |ops, x| {
        let shifted = ops.add_scalar(x, -10.0)?;
        Ok(ops.log(shifted)?)
    });

    let error = check_values(&block).unwrap_err();

    assert_eq!(error.code(), "EL-API-304");
    assert_eq!(
        error.to_string(),
        "the block \"test.log\" gives a value that is not finite: the output \"out\""
    );
    assert_eq!(check_fully(&block).unwrap_err().code(), "EL-API-304");
}

#[test]
fn a_layer_that_changes_between_two_runs_is_refused() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    let block = function_block("test.counter", |ops, x| {
        let calls = CALLS.fetch_add(1, Ordering::Relaxed);
        Ok(ops.add_scalar(x, calls as f32)?)
    });

    let error = check_values(&block).unwrap_err();

    assert_eq!(error.code(), "EL-API-305");
    assert_eq!(
        error.to_string(),
        "the block \"test.counter\" is not deterministic: the output \"out\" differs between \
         two runs with the same seed"
    );
}

#[test]
fn a_layer_with_seeded_random_numbers_is_deterministic() {
    use easylabs_api::Distribution;
    let block = function_block("test.noise", |ops, x| {
        let shape = ops.shape(x)?;
        let noise = ops.random(
            Distribution::Normal {
                mean: 0.0,
                deviation: 1.0,
            },
            &shape,
        )?;
        Ok(ops.add(x, noise)?)
    });
    // The same draws at both points of a central difference: the gradient check holds.
    assert_eq!(check_fully(&block).unwrap().gradient, PASSED_AT_EVERY_POINT);
}

#[test]
fn a_layer_that_fails_while_it_runs_is_reported_with_its_error() {
    let block = function_block("test.bad_axis", |ops, x| Ok(ops.softmax(x, 7)?));
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-307");
    assert_eq!(
        error.to_string(),
        "the block \"test.bad_axis\" failed while its example ran: softmax: axis 7 does not \
         exist in a tensor of rank 2"
    );
}

#[test]
fn layers_with_whole_number_inputs_are_checked_too() {
    // Token ids in, token ids out: nothing to derive.
    let report = check_fully(&input_ids_block()).unwrap();
    assert_eq!(report.gradient, GradientCheck::NotApplicable);

    // The lookup of an embedding is not an operation the test double records, so only
    // the values are checked here.
    assert!(check_values(&embedding_block()).is_ok());
}

#[test]
fn an_example_that_does_not_fit_the_block_is_reported() {
    let mut block = scale_block();
    block.example.inputs.clear();
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-302");
    assert_eq!(
        error.to_string(),
        "the example of the block \"test.scale\" cannot be run: it has to state the tensors \
         {\"x\"}, but states {}"
    );

    let mut block = scale_block();
    block.example.sizes.clear();
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-302");
    assert!(
        error
            .to_string()
            .ends_with("the tensor \"x\": nothing states the length \"batch\"")
    );

    let mut block = scale_block();
    let x = block.example.inputs.get_mut("x").unwrap();
    (x.low, x.high) = (1.0, 1.0);
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-302");
    assert!(
        error.to_string().ends_with("from 1 to 1, holds no value"),
        "{error}"
    );
}

#[test]
fn an_example_with_parameters_the_block_refuses_is_reported_with_the_code_of_the_use() {
    let mut block = scale_block();
    block.example.params = values(&[("width", ParamValue::Int(0))]);
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-216");

    // The shape check of the layer itself refuses the example input.
    let mut block = scale_block();
    block.example.params = values(&[("width", ParamValue::Int(5))]);
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-307");
}

#[test]
fn settings_that_check_nothing_are_refused() {
    let no_points = CheckSettings {
        points: 0,
        ..CheckSettings::default()
    };
    let error = check_block(&scale_block(), &mut reference_ops, &no_points).unwrap_err();
    assert_eq!(error.code(), "EL-API-301");

    let no_difference = CheckSettings {
        difference: 0.0,
        ..CheckSettings::default()
    };
    let error = check_block(&scale_block(), &mut reference_ops, &no_difference).unwrap_err();
    assert_eq!(error.code(), "EL-API-301");
}

#[test]
fn tolerances_that_let_every_gradient_pass_are_refused() {
    for tolerance in [f32::INFINITY, f32::NAN, -0.01] {
        for settings in [
            CheckSettings {
                relative_tolerance: tolerance,
                ..CheckSettings::default()
            },
            CheckSettings {
                absolute_tolerance: tolerance,
                ..CheckSettings::default()
            },
        ] {
            let error = check_block(&scale_block(), &mut deriving_ops, &settings).unwrap_err();
            assert_eq!(error.code(), "EL-API-301", "{settings:?}");
        }
    }
    let exact = CheckSettings {
        relative_tolerance: 0.0,
        ..CheckSettings::default()
    };
    assert!(check_block(&scale_block(), &mut reference_ops, &exact).is_ok());
}

#[test]
fn tensor_operations_that_cannot_be_made_are_reported() {
    let mut make_ops = |_: u64| -> Result<Box<dyn Ops>, OpsError> {
        Err(OpsError::Backend {
            operation: "open",
            reason: "the device is gone".to_owned(),
        })
    };
    let error = check_block(&scale_block(), &mut make_ops, &CheckSettings::default()).unwrap_err();
    assert_eq!(error.code(), "EL-API-308");
    assert!(
        error
            .to_string()
            .ends_with("open failed in the engine: the device is gone")
    );
}

#[test]
fn a_sound_loss_passes_with_its_gradient_checked() {
    let report = check_fully(&mse_block()).unwrap();
    assert_eq!(report.kind, BlockKind::Loss);
    assert_eq!(report.gradient, PASSED_AT_EVERY_POINT);
}

/// A loss built from a function of prediction and target, which claims the mean of
/// `term` over the elements: its reference.
fn loss_block(
    id: &str,
    loss: fn(&mut dyn Ops, TensorHandle, TensorHandle) -> Result<TensorHandle, BlockError>,
    term: fn(f64, f64) -> f64,
) -> Block {
    struct FunctionLoss(
        fn(&mut dyn Ops, TensorHandle, TensorHandle) -> Result<TensorHandle, BlockError>,
        fn(f64, f64) -> f64,
    );
    impl Loss for FunctionLoss {
        fn accepts(&self, _: &TensorType, _: &TensorType) -> Result<(), BlockError> {
            Ok(())
        }
        fn loss(
            &mut self,
            ops: &mut dyn Ops,
            prediction: TensorHandle,
            target: TensorHandle,
        ) -> Result<TensorHandle, BlockError> {
            (self.0)(ops, prediction, target)
        }
        fn reference(
            &self,
            prediction: &HostTensor,
            target: &HostTensor,
        ) -> Option<Result<Expected, BlockError>> {
            Some(Ok(mean_of_terms(prediction, target, self.1)))
        }
    }
    Block {
        spec: BlockSpec::native(id, BlockKind::Loss, "Loss", "A loss for a test."),
        example: comparison_example(),
        factory: BlockFactory::loss(move |_| Ok(Box::new(FunctionLoss(loss, term)))),
    }
}

/// The square of the difference, the term of a mean squared error.
fn squared(prediction: f64, target: f64) -> f64 {
    (prediction - target) * (prediction - target)
}

#[test]
fn a_loss_that_does_not_return_a_single_number_is_refused() {
    let block = loss_block(
        "test.per_element",
        |ops, prediction, target| {
            let difference = ops.sub(prediction, target)?;
            Ok(ops.square(difference)?)
        },
        squared,
    );
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-303");
    assert!(
        error.to_string().ends_with(
            "the output \"result\" was announced as f32 values of shape [], but holds f32 \
             values of shape [3, 4]"
        ),
        "{error}"
    );
}

#[test]
fn a_loss_whose_gradient_is_wrong_or_not_finite_is_refused() {
    let detached = loss_block(
        "test.detached",
        |ops, prediction, target| {
            let difference = ops.sub(prediction, target)?;
            let constant = ops.detach(difference)?;
            let product = ops.mul(difference, constant)?;
            Ok(ops.mean(product)?)
        },
        squared,
    );
    let error = check_fully(&detached).unwrap_err();
    assert_eq!(error.code(), "EL-API-306");
    assert!(
        error.to_string().contains("for the input \"prediction\""),
        "{error}"
    );

    // The logarithm of a difference that is negative about half of the time.
    let logarithm = loss_block(
        "test.log_loss",
        |ops, prediction, target| {
            let difference = ops.sub(prediction, target)?;
            let logarithm = ops.log(difference)?;
            Ok(ops.mean(logarithm)?)
        },
        |prediction, target| (prediction - target).ln(),
    );
    assert_eq!(check_fully(&logarithm).unwrap_err().code(), "EL-API-304");
}

#[test]
fn a_loss_that_refuses_the_types_of_its_example_is_reported() {
    let mut block = mse_block();
    let target = block.example.inputs.get_mut("target").unwrap();
    target.tensor_type = floats(&[named("batch"), Dim::Fixed(5)]);
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-307");
    assert!(
        error
            .to_string()
            .contains("the prediction is f32[batch, 4], the target is f32[batch, 5]")
    );

    let mut block = mse_block();
    block.example.inputs.remove("target");
    assert_eq!(check_values(&block).unwrap_err().code(), "EL-API-302");
}

#[test]
fn a_sound_metric_passes_and_has_no_gradient() {
    let report = check_fully(&mean_abs_block()).unwrap();
    assert_eq!(report.kind, BlockKind::Metric);
    assert_eq!(report.gradient, GradientCheck::NotApplicable);
}

#[test]
fn a_sound_optimizer_passes_in_both_forms() {
    let report = check_values(&momentum_block()).unwrap();
    assert_eq!(report.kind, BlockKind::Optimizer);
    assert_eq!(report.gradient, GradientCheck::NotApplicable);
}

/// An optimizer built from a function for the form that takes one tensor.
fn optimizer_block(
    id: &str,
    step: fn(&mut dyn Ops, &ParamStep<'_>, &StepInfo) -> Result<TensorHandle, BlockError>,
) -> Block {
    struct FunctionOptimizer(
        fn(&mut dyn Ops, &ParamStep<'_>, &StepInfo) -> Result<TensorHandle, BlockError>,
    );
    impl Optimizer for FunctionOptimizer {
        fn step(
            &mut self,
            ops: &mut dyn Ops,
            param: &ParamStep<'_>,
            info: &StepInfo,
        ) -> Result<TensorHandle, BlockError> {
            (self.0)(ops, param, info)
        }
    }
    Block {
        spec: BlockSpec::native(
            id,
            BlockKind::Optimizer,
            "Optimizer",
            "An optimizer for a test.",
        ),
        example: optimizer_example(),
        factory: BlockFactory::optimizer(move |_| Ok(Box::new(FunctionOptimizer(step)))),
    }
}

#[test]
fn an_optimizer_that_changes_the_shape_of_a_tensor_is_refused() {
    let block = optimizer_block("test.flatten", |ops, param, _| {
        Ok(ops.reshape(param.value, &[6])?)
    });
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-303");
    assert!(
        error.to_string().ends_with(
            "the tensor \"check/single\" holds f32 values of shape [2, 3], but the optimizer \
             returned f32 values of shape [6]"
        ),
        "{error}"
    );
}

#[test]
fn an_optimizer_that_gives_values_that_are_not_finite_is_refused() {
    // Divides by a velocity that is zero at the first step.
    let block = optimizer_block("test.divide", |ops, param, _| {
        let zeros = ops.zeros_like(param.value)?;
        Ok(ops.div(param.gradient, zeros)?)
    });
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-304");
    assert!(
        error
            .to_string()
            .ends_with("the new values of the tensor \"check/single\" after step 0"),
        "{error}"
    );
}

#[test]
fn an_optimizer_that_changes_between_two_runs_is_refused() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    // Descends, and drifts by a share of the number of calls before: every step moves
    // downhill, but no two runs give the same values.
    let block = optimizer_block("test.drifting", |ops, param, info| {
        let calls = CALLS.fetch_add(1, Ordering::Relaxed);
        let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
        let descended = ops.sub(param.value, change)?;
        Ok(ops.add_scalar(descended, calls as f32 * 1.0e-6)?)
    });
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-305");
}

#[test]
fn an_optimizer_that_loses_a_tensor_in_the_form_for_all_is_refused() {
    struct DropsOne;
    impl Optimizer for DropsOne {
        fn step(
            &mut self,
            _ops: &mut dyn Ops,
            param: &ParamStep<'_>,
            _info: &StepInfo,
        ) -> Result<TensorHandle, BlockError> {
            Ok(param.value)
        }
        fn step_all(
            &mut self,
            _ops: &mut dyn Ops,
            params: &[ParamStep<'_>],
            _info: &StepInfo,
            _reevaluate: &mut Reevaluate<'_>,
        ) -> Result<Vec<TensorHandle>, BlockError> {
            Ok(params.iter().skip(1).map(|param| param.value).collect())
        }
    }
    let block = Block {
        factory: BlockFactory::optimizer(|_| Ok(Box::new(DropsOne))),
        ..optimizer_block("test.drops_one", |_, param, _| Ok(param.value))
    };
    // The instance that is given a single tensor goes through the form for all as well,
    // and loses it first.
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-303");
    assert!(
        error
            .to_string()
            .ends_with("it was given 1 trainable tensors at once and returned 0"),
        "{error}"
    );
}

#[test]
fn an_optimizer_example_without_steps_is_reported() {
    let mut block = momentum_block();
    block.example.steps = 0;
    assert_eq!(check_values(&block).unwrap_err().code(), "EL-API-302");

    let mut block = momentum_block();
    block.example.learning_rate = f32::NAN;
    assert_eq!(check_values(&block).unwrap_err().code(), "EL-API-302");
}

#[test]
fn a_sound_schedule_passes() {
    let report = check_values(&constant_block()).unwrap();
    assert_eq!(report.kind, BlockKind::Schedule);
    assert_eq!(report.gradient, GradientCheck::NotApplicable);
}

#[test]
fn a_schedule_that_gives_a_rate_that_is_not_finite_is_refused() {
    /// Divides by the number of the step, which is zero at the start.
    struct Inverse;
    impl Schedule for Inverse {
        fn learning_rate(
            &mut self,
            _ops: &mut dyn Ops,
            at: &SchedulePoint,
        ) -> Result<f32, BlockError> {
            Ok(1.0 / at.step as f32)
        }
    }
    let block = Block {
        spec: BlockSpec::native(
            "test.inverse",
            BlockKind::Schedule,
            "Inverse",
            "One over step.",
        ),
        example: example(&[]),
        factory: BlockFactory::schedule(|_| Ok(Box::new(Inverse))),
    };
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-304");
    assert_eq!(
        error.to_string(),
        "the block \"test.inverse\" gives a value that is not finite: the learning rate at \
         step 0 of a run of 4 steps"
    );
}

#[test]
fn a_sound_sampler_passes() {
    let report = check_values(&greedy_block()).unwrap();
    assert_eq!(report.kind, BlockKind::Sampler);
    assert_eq!(report.gradient, GradientCheck::NotApplicable);
}

/// A sampler built from a function of the scores.
fn sampler_block(
    id: &str,
    sample: fn(&mut dyn Ops, TensorHandle) -> Result<TensorHandle, BlockError>,
) -> Block {
    struct FunctionSampler(fn(&mut dyn Ops, TensorHandle) -> Result<TensorHandle, BlockError>);
    impl Sampler for FunctionSampler {
        fn sample(
            &mut self,
            ops: &mut dyn Ops,
            logits: TensorHandle,
        ) -> Result<TensorHandle, BlockError> {
            (self.0)(ops, logits)
        }
    }
    Block {
        spec: BlockSpec::native(id, BlockKind::Sampler, "Sampler", "A sampler for a test."),
        example: sampler_example(),
        factory: BlockFactory::sampler(move |_| Ok(Box::new(FunctionSampler(sample)))),
    }
}

#[test]
fn a_sampler_that_keeps_the_vocabulary_axis_is_refused() {
    let block = sampler_block("test.keeps_axis", |ops, logits| Ok(ops.argmax(logits, 1)?));
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-303");
    assert!(
        error.to_string().ends_with(
            "the output \"result\" was announced as i64 values of shape [3], but holds i64 \
             values of shape [3, 1]"
        ),
        "{error}"
    );
}

#[test]
fn a_sampler_that_chooses_a_token_outside_the_vocabulary_is_refused() {
    let block = sampler_block(
        "test.beyond",
        |ops, _| Ok(ops.tensor_i64(&[3], &[0, 5, 1])?),
    );
    let error = check_values(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-303");
    assert!(
        error
            .to_string()
            .ends_with("it chose the token 5, the vocabulary has 5 entries"),
        "{error}"
    );
}

#[test]
fn a_sampler_with_seeded_random_choices_passes_and_one_with_other_choices_does_not() {
    use easylabs_api::Distribution;
    let seeded = sampler_block("test.noisy", |ops, logits| {
        let shape = ops.shape(logits)?;
        let noise = ops.random(
            Distribution::Uniform {
                low: 0.0,
                high: 1.0,
            },
            &shape,
        )?;
        let noisy = ops.add(logits, noise)?;
        let best = ops.argmax(noisy, 1)?;
        Ok(ops.reshape(best, &shape[..1])?)
    });
    assert!(check_values(&seeded).is_ok());

    static CALLS: AtomicU32 = AtomicU32::new(0);
    let drifting = sampler_block("test.drifting", |ops, _| {
        let token = i64::from(CALLS.fetch_add(1, Ordering::Relaxed) % 5);
        Ok(ops.tensor_i64(&[3], &[token; 3])?)
    });
    assert_eq!(check_values(&drifting).unwrap_err().code(), "EL-API-305");
}

#[test]
fn a_gradient_that_is_not_finite_is_refused_even_where_the_value_is_finite() {
    // prediction / target with a tiny target: the value fits an f32, but the slope with
    // respect to the target, -prediction / target^2, does not.
    let mut block = loss_block(
        "test.ratio",
        |ops, prediction, target| {
            let ratio = ops.div(prediction, target)?;
            Ok(ops.mean(ratio)?)
        },
        |prediction, target| prediction / target,
    );
    let shape = floats(&[named("batch"), Dim::Fixed(4)]);
    block.example = example(&[
        ("prediction", example_input(shape.clone(), 1e-10, 2e-10)),
        ("target", example_input(shape, 1e-30, 2e-30)),
    ]);
    assert!(
        check_values(&block).is_ok(),
        "the values themselves are finite"
    );

    let error = check_fully(&block).unwrap_err();

    assert_eq!(error.code(), "EL-API-304");
    assert_eq!(
        error.to_string(),
        "the block \"test.ratio\" gives a value that is not finite: the gradient with respect \
         to the input \"target\""
    );
}

/// The distance from a point, with the kink of the function at that point.
struct DistanceFrom(f32);

impl Layer for DistanceFrom {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = port_type(inputs, "x")?.clone();
        Ok(PortTypes::from([("out".to_owned(), input)]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let moved = ops.add_scalar(call.inputs.get("x")?, -self.0)?;
        Ok(Tensors::one("out", ops.abs(moved)?))
    }
}

#[test]
fn a_kink_at_a_probe_point_does_not_refuse_a_sound_layer() {
    // The kink lies on the first number the check draws for the input, where a difference
    // across it measures neither of the two slopes.
    let drawn = Generator::for_name(CheckSettings::default().seed, "input/x").uniform(-1.0, 1.0);
    let block = Block {
        factory: BlockFactory::layer(move |_| Ok(Box::new(DistanceFrom(drawn)))),
        ..function_block("test.kink", |_, x| Ok(x))
    };

    let report = check_fully(&block).unwrap();

    assert_eq!(report.gradient, PASSED_AT_EVERY_POINT);
}

/// `x` minus `x` cut to a multiple of `1 / teeth`: a sawtooth whose slope is 1 between
/// its jumps.
fn sawtooth(ops: &mut dyn Ops, x: TensorHandle, teeth: f32) -> Result<TensorHandle, BlockError> {
    let scaled = ops.mul_scalar(x, teeth)?;
    let whole = ops.cast(scaled, DType::I64)?;
    let steps = ops.cast(whole, DType::F32)?;
    let floor = ops.mul_scalar(steps, 1.0 / teeth)?;
    Ok(ops.sub(x, floor)?)
}

#[test]
fn a_sawtooth_whose_teeth_shorter_steps_resolve_passes() {
    // A jump every 1/40: with twelve numbers per probe point, some number lies within the
    // probe distance of a jump, but shorter steps no longer reach it, and between its
    // jumps the slope is the derived one.
    let block = function_block("test.sawtooth", |ops, x| sawtooth(ops, x, 40.0));
    assert_eq!(check_fully(&block).unwrap().gradient, PASSED_AT_EVERY_POINT);
}

#[test]
fn a_layer_whose_slope_cannot_be_measured_is_refused() {
    // A sawtooth with a jump every 1/100000: every step the check takes, down to a 1024th
    // of the probe distance, crosses jumps. Across them the values do not rise on average:
    // at every length of the step the measured slope is close to 0, the derived one is 1,
    // so the block is refused for a wrong gradient, at two lengths of the step.
    let block = function_block("test.sawtooth", |ops, x| sawtooth(ops, x, 1.0e5));
    assert!(
        check_values(&block).is_ok(),
        "the values themselves are sound"
    );

    let error = check_fully(&block).unwrap_err();

    assert_eq!(error.code(), "EL-API-306", "{error}");
    assert!(
        error.to_string().starts_with(
            "the gradient of the block \"test.sawtooth\" is wrong for the input \"x\""
        ),
        "{error}"
    );
}

#[test]
fn a_layer_whose_slope_is_lost_in_its_rounding_is_refused() {
    // 10^-9 x + 10^8, with its derivative: next to 10^8 an f32 moves in steps of 8, and no
    // step the check takes moves the value by one of them. The derivative may be right, but
    // nothing shows it, so the block cannot be accepted.
    let block = function_block("test.lost", |ops, x| {
        let small = ops.mul_scalar(x, 1.0e-9)?;
        Ok(ops.add_scalar(small, 1.0e8)?)
    });

    let error = check_fully(&block).unwrap_err();

    assert_eq!(error.code(), "EL-API-309", "{error}");
    assert!(
        error.to_string().starts_with(
            "the gradient of the block \"test.lost\" cannot be checked for the input \"x\""
        ),
        "{error}"
    );
}

#[test]
fn a_layer_that_is_flat_where_its_gradient_is_not_is_refused() {
    // Next to a million an `f32` moves in steps of 1/16: around most points the result
    // does not move at all, to either side, while the derived slope is 1. Every element
    // of `x` closer to 0 than 1/32 gives exactly 0, and stays 0 across the whole probe
    // distance of 0.01. The outputs are measured in tiers of size, so these zeros are
    // measured on their own: a slope of the size of the tolerance would have moved them,
    // they did not move, so the block is flat there while its derived slope is not, and it
    // is refused for a wrong gradient. Where the probe crosses a step of 1/16 instead, it
    // would be refused as one whose slope cannot be measured; refused it is either way.
    let block = function_block("test.staircase", |ops, x| {
        let lifted = ops.add_scalar(x, 1.0e6)?;
        Ok(ops.add_scalar(lifted, -1.0e6)?)
    });

    let error = check_fully(&block).unwrap_err();

    assert_eq!(error.code(), "EL-API-306", "{error}");
    assert!(
        error.to_string().contains("the measured slope is 0"),
        "{error}"
    );
}

/// A user interface explains a fault in the language of the person. It needs the code and the
/// values for that; the message is one English sentence.
#[test]
fn a_failed_check_is_data_too_and_a_fault_in_the_source_comes_first() {
    let block = BlockId::new("my.loss");
    let of_the_check = |code: &str| SourceFault::new(code).with("block", "my.loss");
    let not_finite = CheckError::NotFinite {
        block: block.clone(),
        what: "the loss".to_owned(),
    };
    assert_eq!(not_finite.fault(), of_the_check("EL-API-304"));
    assert_eq!(not_finite.position(), (None, None));

    let named = SourceFault::new("EL-SCRIPT-004").with("name", "scal");
    let source = |fault| BlockError::Source {
        line: Some(2),
        column: Some(10),
        message: "there is no function `scal`".to_owned(),
        fault,
    };
    let known = source(Some(Box::new(named.clone())));
    for error in [
        CheckError::Block {
            block: block.clone(),
            source: known.clone(),
        },
        CheckError::Use(UseError::Rejected {
            block: block.clone(),
            source: known,
        }),
    ] {
        assert_eq!(error.fault(), named, "{error}");
        assert_eq!(error.position(), (Some(2), Some(10)), "{error}");
    }
    let unknown = CheckError::Block {
        block,
        source: source(None),
    };
    assert_eq!(unknown.fault(), of_the_check("EL-API-307"));
}
