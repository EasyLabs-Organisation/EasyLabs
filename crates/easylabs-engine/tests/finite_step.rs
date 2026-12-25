//! A step whose loss was finite can still break the model: an optimizer may return or
//! keep numbers that are not finite. Such a step is refused and not applied, so the
//! session never holds, and never saves, a model that cannot train on. An evaluation
//! whose loss or outputs are not finite is refused as well. A step whose loss is not finite
//! is refused for its loss, even if the optimizer failed on what followed from it.

mod common;

use common::{Scratch, Setup, Task, block_use, mlp, saved_bytes};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, EngineError, Ops, Optimizer,
    ParamStep, StepInfo, TARGET, TensorHandle,
};
use easylabs_ir::ParamValue;

/// Returns values that are not a number for every tensor.
struct Poisoning;

impl Optimizer for Poisoning {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        _info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        let zeros = ops.zeros_like(param.value)?;
        Ok(ops.div(zeros, zeros)?)
    }
}

/// Leaves the tensors as they are, but keeps an infinity as its state.
struct Hoarding;

impl Optimizer for Hoarding {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        _info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        let shape = ops.shape(param.value)?;
        let ones = ops.full(&shape, 1.0)?;
        let zeros = ops.zeros_like(param.value)?;
        let infinite = ops.div(ones, zeros)?;
        ops.set_state(&format!("broken/{}", param.name), infinite)?;
        Ok(param.value)
    }
}

fn optimizer(id: &str, make: fn() -> Box<dyn Optimizer>) -> Block {
    Block {
        spec: BlockSpec::native(id, BlockKind::Optimizer, "Broken", "Breaks the model."),
        example: CheckCase::default(),
        factory: BlockFactory::optimizer(move |_| Ok(make())),
    }
}

/// The reference graph without attention, trained with the optimizer `id`.
fn setup_with(id: &str) -> Setup {
    let mut setup = Setup::new(mlp());
    setup
        .registry
        .register(optimizer("test.poisoning", || Box::new(Poisoning)))
        .unwrap();
    setup
        .registry
        .register(optimizer("test.hoarding", || Box::new(Hoarding)))
        .unwrap();
    setup.optimizer = block_use(id, &[]);
    setup
}

/// Requires the first step of `setup` to be refused with a message that contains
/// `expected`, and the session to stay exactly as it was.
fn assert_step_refused(setup: &Setup, expected: &str) {
    let scratch = Scratch::new("finite-step");
    let mut session = setup.cpu();
    let before = saved_bytes(session.as_ref(), &scratch, "before");
    let report = session.train_step(&Task::new(setup.seed).next_batch());
    let error = report.unwrap_err();
    assert_eq!(error.code(), "EL-API-403");
    let message = error.to_string();
    assert!(
        message.starts_with("the optimizer of the recipe: "),
        "{message}"
    );
    assert!(message.contains(expected), "{message}");
    assert!(message.contains("not applied"), "{message}");
    assert_eq!(session.steps_done(), 0);
    assert!(before == saved_bytes(session.as_ref(), &scratch, "after"));
}

#[test]
fn an_optimizer_that_returns_values_that_are_not_a_number_is_refused() {
    assert_step_refused(
        &setup_with("test.poisoning"),
        "the step left the trainable tensor \"emb/weight\" with values that are not finite",
    );
}

#[test]
fn an_optimizer_that_keeps_an_infinity_is_refused() {
    assert_step_refused(
        &setup_with("test.hoarding"),
        "the step left its state \"broken/emb/weight\" with values that are not finite",
    );
}

#[test]
fn an_evaluation_whose_loss_or_outputs_are_not_finite_is_refused() {
    // The case: a learning rate of 1e30 makes a first step with a sound
    // loss and finite weights, which are so large that the model computes no finite number
    // on the same batch any more.
    let scratch = Scratch::new("eval-not-finite");
    let mut setup = Setup::new(mlp());
    setup.schedule = block_use("std.constant", &[("lr", ParamValue::Float(1e30))]);
    let mut session = setup.cpu();
    let batch = Task::new(setup.seed).next_batch();
    assert!(session.train_step(&batch).unwrap().loss.is_finite());
    let before = saved_bytes(session.as_ref(), &scratch, "before");

    let error = session.eval(&batch).unwrap_err();
    assert_eq!(error.code(), "EL-API-403");
    let message = error.to_string();
    assert!(message.starts_with("the loss of the recipe: "), "{message}");
    assert!(message.contains("not finite"), "{message}");

    // Without a target only the outputs are computed, and they are refused by name.
    let mut without_target = batch.clone();
    without_target.remove(TARGET);
    let error = session.eval(&without_target).unwrap_err();
    assert_eq!(error.code(), "EL-API-403");
    let message = error.to_string();
    assert!(message.starts_with("node \"out\": "), "{message}");
    assert!(message.contains("output \"out\""), "{message}");
    assert!(message.contains("not finite"), "{message}");

    // Neither evaluation changed the session.
    assert_eq!(session.steps_done(), 1);
    assert!(before == saved_bytes(session.as_ref(), &scratch, "after"));
}

/// Moves every tensor absurdly far in the first step, so that the loss of the next step is
/// not finite; from then on it fails if `FAILS`, and otherwise poisons the tensors.
struct Wrecking<const FAILS: bool>;

impl<const FAILS: bool> Optimizer for Wrecking<FAILS> {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        if info.step == 0 {
            return Ok(ops.mul_scalar(param.value, 1e30)?);
        }
        if FAILS {
            return Err(BlockError::Invalid {
                reason: "the gradient is not finite".to_owned(),
            });
        }
        let zeros = ops.zeros_like(param.value)?;
        Ok(ops.div(zeros, zeros)?)
    }
}

#[test]
fn a_loss_that_is_not_finite_is_named_before_what_the_optimizer_made_of_it() {
    for (id, make) in [
        (
            "test.wrecking_then_poisoning",
            (|| Box::new(Wrecking::<false>)) as fn() -> Box<dyn Optimizer>,
        ),
        ("test.wrecking_then_failing", || Box::new(Wrecking::<true>)),
    ] {
        let scratch = Scratch::new(id);
        let mut setup = Setup::new(mlp());
        setup.registry.register(optimizer(id, make)).unwrap();
        setup.optimizer = block_use(id, &[]);
        let mut session = setup.cpu();
        let mut task = Task::new(setup.seed);
        assert!(
            session
                .train_step(&task.next_batch())
                .unwrap()
                .loss
                .is_finite()
        );
        let before = saved_bytes(session.as_ref(), &scratch, "before");

        // The optimizer of the second step leaves values that are not finite, or fails;
        // the step is refused for its loss, which caused that.
        let error = session.train_step(&task.next_batch()).unwrap_err();
        assert_eq!(error.code(), "EL-API-404", "{id}: {error}");
        let EngineError::NonFiniteLoss { step, loss } = error else {
            panic!("{id}: expected a loss that is not finite, got {error}");
        };
        assert_eq!(step, 1, "{id}");
        assert!(!loss.is_finite(), "{id}: {loss}");
        assert_eq!(session.steps_done(), 1, "{id}");
        assert!(before == saved_bytes(session.as_ref(), &scratch, "after"));
    }
}
