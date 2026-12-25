//! An optimizer that only changes all trainable tensors together passes the check, and
//! the gradients it is handed are those of the loss it can evaluate again.

mod common;

use common::{optimizer_example, reference_ops};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckSettings, GradientCheck, Ops,
    Optimizer, ParamStep, Reevaluate, StepInfo, TensorHandle, check_block,
};

/// Gradient descent over all tensors at once, which first evaluates the loss again at the
/// current values and refuses to go on if the gradients differ from those it was handed:
/// a line search builds on that equality.
struct Global;

impl Optimizer for Global {
    fn step(
        &mut self,
        _ops: &mut dyn Ops,
        _param: &ParamStep<'_>,
        _info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        Err(BlockError::Unsupported {
            what: "all trainable tensors at once".to_owned(),
        })
    }

    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        reevaluate: &mut Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        let values: Vec<TensorHandle> = params.iter().map(|param| param.value).collect();
        let again = reevaluate(ops, &values)?;
        for (param, gradient) in params.iter().zip(&again.gradients) {
            let handed = ops.read(param.gradient)?;
            let evaluated = ops.read(*gradient)?;
            if handed != evaluated {
                return Err(BlockError::Invalid {
                    reason: format!(
                        "the gradient of \"{}\" handed over is {handed:?}, evaluated again at \
                         the same values it is {evaluated:?}",
                        param.name
                    ),
                });
            }
        }
        params
            .iter()
            .map(|param| {
                let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
                Ok(ops.sub(param.value, change)?)
            })
            .collect()
    }
}

fn global_block() -> Block {
    Block {
        spec: BlockSpec::native(
            "test.global",
            BlockKind::Optimizer,
            "Global",
            "Gradient descent over all tensors at once.",
        ),
        example: optimizer_example(),
        factory: BlockFactory::optimizer(|_| Ok(Box::new(Global))),
    }
}

#[test]
fn an_optimizer_that_only_steps_all_tensors_together_passes() {
    for seed in 0..5 {
        let settings = CheckSettings {
            seed,
            ..CheckSettings::default()
        };
        let report = check_block(&global_block(), &mut reference_ops, &settings)
            .unwrap_or_else(|error| panic!("seed {seed}: {error}"));
        assert_eq!(report.gradient, GradientCheck::NotApplicable);
    }
}

/// Gradient descent over all tensors at once that does not implement the step of a
/// single tensor at all.
struct OnlyAll;

impl Optimizer for OnlyAll {
    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        _reevaluate: &mut Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        params
            .iter()
            .map(|param| {
                let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
                Ok(ops.sub(param.value, change)?)
            })
            .collect()
    }
}

#[test]
fn an_optimizer_without_a_single_step_passes_and_refuses_that_step_plainly() {
    let block = Block {
        factory: BlockFactory::optimizer(|_| Ok(Box::new(OnlyAll))),
        ..global_block()
    };
    let report = check_block(&block, &mut reference_ops, &CheckSettings::default()).unwrap();
    assert_eq!(report.gradient, GradientCheck::NotApplicable);

    let mut ops = easylabs_api::RefOps::new(0);
    let value = ops.scalar(1.0).unwrap();
    let param = ParamStep {
        name: "w",
        group: easylabs_api::ParamGroup::Weight,
        value,
        gradient: value,
    };
    let info = StepInfo {
        step: 0,
        learning_rate: 0.1,
    };
    let error = OnlyAll.step(&mut ops, &param, &info).unwrap_err();
    assert_eq!(error.code(), "EL-API-105");
    assert!(error.to_string().contains("\"w\" on its own"), "{error}");
}
