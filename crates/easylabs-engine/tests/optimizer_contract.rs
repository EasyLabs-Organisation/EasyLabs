//! What the engine promises an optimizer: plain values without a recording, state of its
//! own, and a way to evaluate the loss of the batch again at other values.

mod common;

use common::{
    Scratch, Setup, Task, block_use, checked, loss_bits, mlp, noisy_setup, saved_bytes, train,
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, Evaluation, ExampleInput,
    Ops, Optimizer, PARAMETER, ParamStep, Reevaluate, StepInfo, TensorHandle,
};
use easylabs_ir::{DType, Dim, TensorType};
use std::collections::BTreeMap;

fn broken(reason: impl Into<String>) -> BlockError {
    BlockError::Invalid {
        reason: reason.into(),
    }
}

/// Gradient descent that tries the full step and half of it, evaluates the loss again at
/// both and keeps the better one. On the way it checks what the engine promises.
struct TwoTries;

impl TwoTries {
    fn moved(
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        rate: f32,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        params
            .iter()
            .map(|param| {
                let change = ops.mul_scalar(param.gradient, rate)?;
                Ok(ops.sub(param.value, change)?)
            })
            .collect()
    }
}

impl Optimizer for TwoTries {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
        Ok(ops.sub(param.value, change)?)
    }

    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        reevaluate: &mut Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        // An optimizer step is not recorded: no derivative of its own is available.
        let first = params
            .first()
            .ok_or_else(|| broken("no trainable tensor"))?;
        for refused in [
            ops.watch(first.value).err(),
            ops.gradients(first.value, &[first.value]).err(),
        ] {
            match refused.map(|error| error.code()) {
                Some("EL-API-007") => {}
                other => return Err(broken(format!("a derivative answered {other:?}"))),
            }
        }

        // At the current values the loss and the gradients are those of the step itself.
        let here: Vec<TensorHandle> = params.iter().map(|param| param.value).collect();
        let again = reevaluate(ops, &here)?;
        if again.gradients.len() != params.len() {
            return Err(broken("another number of gradients"));
        }
        for (param, gradient) in params.iter().zip(&again.gradients) {
            if ops.read(param.gradient)? != ops.read(*gradient)? {
                return Err(broken(format!("{}: another gradient", param.name)));
            }
        }
        let loss_here = ops.item(again.loss)?;

        // The state written before an evaluation is still the optimizer's own afterwards.
        let counted = match ops.state("steps")? {
            Some(steps) => ops.add_scalar(steps, 1.0)?,
            None => ops.scalar(1.0)?,
        };
        ops.set_state("steps", counted)?;

        let full = Self::moved(ops, params, info.learning_rate)?;
        let half = Self::moved(ops, params, info.learning_rate * 0.5)?;
        let loss_full = reevaluate(ops, &full)?.loss;
        let loss_half = reevaluate(ops, &half)?.loss;
        let (loss_full, loss_half) = (ops.item(loss_full)?, ops.item(loss_half)?);
        let seen = ops
            .state("steps")?
            .ok_or_else(|| broken("the state is gone"))?;
        if ops.item(seen)? != (info.step + 1) as f32 {
            return Err(broken("the state belongs to someone else"));
        }
        let kept = ops.tensor_f32(&[3], &[loss_here, loss_full, loss_half])?;
        ops.set_state("losses", kept)?;
        // An evaluation takes one tensor per trainable tensor, no fewer.
        if reevaluate(ops, &here[..1]).is_ok() {
            return Err(broken("an evaluation at too few tensors was accepted"));
        }
        Ok(if loss_full <= loss_half { full } else { half })
    }
}

fn two_tries() -> Block {
    let parameter = ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Fixed(2), Dim::Fixed(2)],
        },
        low: -1.0,
        high: 1.0,
    };
    Block {
        spec: BlockSpec::native(
            "test.two_tries",
            BlockKind::Optimizer,
            "Two tries",
            "Tries a full and a half step and keeps the better one.",
        ),
        example: CheckCase {
            inputs: BTreeMap::from([(PARAMETER.to_owned(), parameter)]),
            steps: 2,
            learning_rate: 0.1,
            ..CheckCase::default()
        },
        factory: BlockFactory::optimizer(|_| Ok(Box::new(TwoTries))),
    }
}

fn with_two_tries(mut setup: Setup) -> Setup {
    setup.registry.register(two_tries()).unwrap();
    setup.optimizer = block_use("test.two_tries", &[]);
    setup
}

#[test]
fn an_optimizer_can_evaluate_the_loss_again() {
    let mut setup = with_two_tries(Setup::new(mlp()));
    setup.total_steps = 150;
    let mut session = setup.cpu();
    let reports = train(session.as_mut(), &mut Task::new(setup.seed), 150);
    assert!(
        reports[149].loss < 0.5,
        "{} -> {}",
        reports[0].loss,
        reports[149].loss
    );
}

#[test]
fn an_optimizer_that_evaluates_again_repeats_and_continues_exactly() {
    let scratch = Scratch::new("two-tries");
    let run = |name: &str| {
        let setup = with_two_tries(Setup::new(mlp()));
        let mut session = setup.cpu();
        train(session.as_mut(), &mut Task::new(setup.seed), 6);
        saved_bytes(session.as_ref(), &scratch, name)
    };
    assert!(run("first") == run("second"));

    let setup = with_two_tries(Setup::new(mlp()));
    let mut task = Task::new(setup.seed);
    let mut started = setup.cpu();
    train(started.as_mut(), &mut task, 2);
    let path = scratch.file("checkpoint");
    started.save(&path).unwrap();
    let mut continued = with_two_tries(Setup::new(mlp())).cpu();
    continued.load(checked(&path)).unwrap();
    train(continued.as_mut(), &mut task, 4);
    assert!(run("whole") == saved_bytes(continued.as_ref(), &scratch, "continued"));
}

#[test]
fn a_step_that_fails_inside_an_evaluation_leaves_nothing_behind() {
    // The optimizer under test evaluates once, then at tensors the engine refuses, and
    // reports that error: in the middle of the step, after the noise layers have drawn
    // numbers and counted calls in the step and in the first evaluation.
    let scratch = Scratch::new("probing-fails");
    let setup = probing(noisy_setup(), Probes::FailsInside);
    let mut session = setup.cpu();
    let error = session
        .train_step(&Task::new(setup.seed).next_batch())
        .unwrap_err();
    assert_eq!(error.code(), "EL-API-403");
    let message = error.to_string();
    assert!(
        message.starts_with("the optimizer of the recipe: "),
        "{message}"
    );
    assert!(
        message.contains("in place of the trainable tensor"),
        "{message}"
    );
    // Neither the random numbers that were drawn nor the calls the layers counted remain.
    assert_eq!(session.steps_done(), 0);
    let untouched = saved_bytes(setup.cpu().as_ref(), &scratch, "fresh");
    assert!(untouched == saved_bytes(session.as_ref(), &scratch, "after"));
}

/// What [`Probing`] evaluates before it takes the plain step of gradient descent.
#[derive(Debug, Clone, Copy)]
enum Probes {
    /// Nothing.
    None,
    /// The current values, the values after the step and the current values again; both
    /// evaluations at the current values have to give the gradients of the step.
    Agreeing,
    /// Tensors the engine has to refuse, then the current values, which have to give the
    /// gradients of the step all the same.
    Refused,
    /// The values after the step, then tensors the engine refuses: the step fails inside
    /// an evaluation.
    FailsInside,
}

/// Gradient descent with evaluations of the loss before the step.
struct Probing(Probes);

impl Probing {
    /// The current values, with a tensor of shape `[1]` in place of each tensor of one
    /// axis: the operations broadcast it, so only the engine can refuse it.
    fn narrowed(
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
    ) -> Result<Vec<TensorHandle>, BlockError> {
        let mut narrowed = Vec::with_capacity(params.len());
        for param in params {
            narrowed.push(if ops.shape(param.value)?.len() == 1 {
                ops.tensor_f32(&[1], &[0.5])?
            } else {
                param.value
            });
        }
        if narrowed
            .iter()
            .zip(params)
            .all(|(at, param)| *at == param.value)
        {
            return Err(broken("no trainable tensor has one axis"));
        }
        Ok(narrowed)
    }

    /// Requires `gradients` to be those of the step, bit for bit.
    fn same_gradients(
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        gradients: &[TensorHandle],
    ) -> Result<(), BlockError> {
        if gradients.len() != params.len() {
            return Err(broken("another number of gradients"));
        }
        for (param, gradient) in params.iter().zip(gradients) {
            if ops.read(param.gradient)? != ops.read(*gradient)? {
                return Err(broken(format!("{}: another gradient", param.name)));
            }
        }
        Ok(())
    }

    /// Requires an evaluation to be refused with a reason that holds `expected`.
    fn refused(
        evaluation: Result<Evaluation, BlockError>,
        expected: &str,
    ) -> Result<(), BlockError> {
        match evaluation {
            Ok(_) => Err(broken(format!("an evaluation ({expected}) was accepted"))),
            Err(error) if error.to_string().contains(expected) => Ok(()),
            Err(error) => Err(broken(format!("refused for another reason: {error}"))),
        }
    }
}

impl Optimizer for Probing {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        TwoTries.step(ops, param, info)
    }

    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        reevaluate: &mut Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        let here: Vec<TensorHandle> = params.iter().map(|param| param.value).collect();
        let after = TwoTries::moved(ops, params, info.learning_rate)?;
        match self.0 {
            Probes::None => {}
            Probes::Agreeing => {
                let first = reevaluate(ops, &here)?;
                Self::same_gradients(ops, params, &first.gradients)?;
                reevaluate(ops, &after)?;
                let again = reevaluate(ops, &here)?;
                Self::same_gradients(ops, params, &again.gradients)?;
            }
            Probes::Refused => {
                Self::refused(reevaluate(ops, &here[..1]), "trainable tensors")?;
                let narrowed = Self::narrowed(ops, params)?;
                Self::refused(reevaluate(ops, &narrowed), "shape")?;
                let huge = here
                    .iter()
                    .map(|value| ops.mul_scalar(*value, 1e30))
                    .collect::<Result<Vec<_>, _>>()?;
                Self::refused(reevaluate(ops, &huge), "finite")?;
                let again = reevaluate(ops, &here)?;
                Self::same_gradients(ops, params, &again.gradients)?;
            }
            Probes::FailsInside => {
                reevaluate(ops, &after)?;
                let narrowed = Self::narrowed(ops, params)?;
                reevaluate(ops, &narrowed)?;
            }
        }
        Ok(after)
    }
}

/// The setup with an optimizer that evaluates as `probes` says.
fn probing(mut setup: Setup, probes: Probes) -> Setup {
    let id = format!("test.probing.{probes:?}").to_lowercase();
    let mut block = two_tries();
    block.spec = BlockSpec::native(
        id.as_str(),
        BlockKind::Optimizer,
        "Probing",
        "Evaluates the loss again before a step of gradient descent.",
    );
    block.factory = BlockFactory::optimizer(move |_| Ok(Box::new(Probing(probes))));
    setup.registry.register(block).unwrap();
    setup.optimizer = block_use(&id, &[]);
    setup
}

/// What the noise layers keep in a checkpoint: the position of their streams of random
/// numbers and the bytes of their states, by name.
fn noise_record(bytes: &[u8]) -> Vec<(String, String)> {
    let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    let header: serde_json::Value = serde_json::from_slice(&bytes[8..8 + length]).unwrap();
    let data = &bytes[8 + length..];
    let entry: serde_json::Value =
        serde_json::from_str(header["__metadata__"]["easylabs"].as_str().unwrap()).unwrap();
    let mut record = Vec::new();
    for (block, position) in entry["generators"].as_object().unwrap() {
        record.push((format!("generator {block}"), position.to_string()));
    }
    for (name, tensor) in header.as_object().unwrap() {
        if name.starts_with("state:node.noise") {
            let offsets = &tensor["data_offsets"];
            let (start, end) = (
                usize::try_from(offsets[0].as_u64().unwrap()).unwrap(),
                usize::try_from(offsets[1].as_u64().unwrap()).unwrap(),
            );
            record.push((name.clone(), format!("{:?}", &data[start..end])));
        }
    }
    assert!(record.len() >= 4, "{record:?}");
    record
}

#[test]
fn evaluations_see_the_random_numbers_and_state_of_the_step_and_change_neither() {
    // The noise layers draw new numbers and count their calls on every walk through the
    // graph. An evaluation starts from what they kept before the step, so it sees the
    // numbers of the step itself and finds its gradients; what it changes is forgotten.
    let scratch = Scratch::new("probing-noise");
    let run = |probes: Probes| {
        let setup = probing(noisy_setup(), probes);
        let mut session = setup.cpu();
        let reports = train(session.as_mut(), &mut Task::new(setup.seed), 4);
        let name = format!("{probes:?}");
        (
            loss_bits(&reports),
            noise_record(&saved_bytes(session.as_ref(), &scratch, &name)),
        )
    };
    let plain = run(Probes::None);
    // One call per step: the counters hold 4, as f32 bytes.
    let four = format!("{:?}", 4.0_f32.to_le_bytes());
    let counted: Vec<&(String, String)> = plain
        .1
        .iter()
        .filter(|(name, _)| name.ends_with(":calls"))
        .collect();
    assert_eq!(counted.len(), 2, "{:?}", plain.1);
    assert!(
        counted.iter().all(|(_, bytes)| *bytes == four),
        "{counted:?}"
    );
    assert!(run(Probes::Agreeing) == plain);
    assert!(run(Probes::Refused) == plain);
}
