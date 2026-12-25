//! The gallery of wrong optimizers and schedules.

mod common;

use common::{constant_block, momentum_block, reference_ops, rogues::refused};
use easylabs_api::{
    Block, BlockError, BlockFactory, CheckSettings, Expected, Ops, Optimizer, ParamStep,
    Reevaluate, Schedule, SchedulePoint, StepInfo, TensorHandle, check_block,
};
use std::sync::atomic::{AtomicUsize, Ordering};

const MOVES: &str =
    "rule: an optimizer moves every tensor with a gradient, downhill at its first step";
const REPEATABLE: &str =
    "rule: every run at the same point gives the same bits, whatever ran before";
const REFERENCE: &str = "rule: a schedule agrees with the reference it states";
const RATES: &str = "rule: a schedule gives a finite rate of at least 0 at every step of runs of \
                     several lengths";

fn check(block: &Block) -> Result<easylabs_api::CheckReport, easylabs_api::CheckError> {
    check_block(block, &mut reference_ops, &CheckSettings::default())
}

/// Plain gradient descent that leaves every tensor after the first unchanged.
struct SkipsAllButFirst;

impl Optimizer for SkipsAllButFirst {
    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        _reevaluate: &mut Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        params
            .iter()
            .enumerate()
            .map(|(place, param)| {
                if place > 0 {
                    return Ok(param.value);
                }
                let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
                Ok(ops.sub(param.value, change)?)
            })
            .collect()
    }
}

#[test]
fn rogue_optimizer_that_skips_a_tensor() {
    let block = Block {
        factory: BlockFactory::optimizer(|_| Ok(Box::new(SkipsAllButFirst))),
        ..momentum_block()
    };
    refused(check(&block), "EL-API-312", MOVES);
}

/// Steps along the gradient instead of against it.
struct Ascends;

impl Optimizer for Ascends {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
        Ok(ops.add(param.value, change)?)
    }
}

#[test]
fn rogue_optimizer_that_climbs() {
    let block = Block {
        factory: BlockFactory::optimizer(|_| Ok(Box::new(Ascends))),
        ..momentum_block()
    };
    refused(check(&block), "EL-API-312", MOVES);
}

/// Gradient descent that stops moving a tensor after its first step.
struct StopsAfterFirstStep;

impl Optimizer for StopsAfterFirstStep {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        if info.step > 0 {
            return Ok(param.value);
        }
        let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
        Ok(ops.sub(param.value, change)?)
    }
}

#[test]
fn rogue_optimizer_that_stops_after_its_first_step() {
    let block = Block {
        factory: BlockFactory::optimizer(|_| Ok(Box::new(StopsAfterFirstStep))),
        ..momentum_block()
    };
    refused(check(&block), "EL-API-312", MOVES);
}

/// Gradient descent whose rate grows with a counter shared by all instances.
#[test]
fn rogue_optimizer_not_repeatable() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    struct Counting;
    impl Optimizer for Counting {
        fn step(
            &mut self,
            ops: &mut dyn Ops,
            param: &ParamStep<'_>,
            info: &StepInfo,
        ) -> Result<TensorHandle, BlockError> {
            let calls = CALLS.fetch_add(1, Ordering::Relaxed) as f32;
            let rate = info.learning_rate * (1.0 + calls * 1e-3);
            let change = ops.mul_scalar(param.gradient, rate)?;
            Ok(ops.sub(param.value, change)?)
        }
    }
    let block = Block {
        factory: BlockFactory::optimizer(|_| Ok(Box::new(Counting))),
        ..momentum_block()
    };
    refused(check(&block), "EL-API-305", REPEATABLE);
}

/// Keeps a step counter for all its tensors in one state, as a global optimizer may.
struct GlobalCounter;

impl Optimizer for GlobalCounter {
    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        _reevaluate: &mut Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        let count = match ops.state("counter")? {
            None => 0.0,
            Some(kept) => ops.item(kept)?,
        };
        if count != info.step as f32 {
            return Err(BlockError::Invalid {
                reason: format!("step {} but the counter is at {count}", info.step),
            });
        }
        let next = ops.scalar(count + 1.0)?;
        ops.set_state("counter", next)?;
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
fn control_optimizer_with_a_global_counter_passes() {
    let block = Block {
        factory: BlockFactory::optimizer(|_| Ok(Box::new(GlobalCounter))),
        ..momentum_block()
    };
    check(&block).unwrap();
}

/// A schedule computed by a function of the step and the length of the run. Like the
/// block it stands in for, it claims the same rate of 0.5 at every step, and states that
/// as its reference.
struct Function(fn(&SchedulePoint) -> f32);

impl Schedule for Function {
    fn learning_rate(&mut self, _ops: &mut dyn Ops, at: &SchedulePoint) -> Result<f32, BlockError> {
        Ok((self.0)(at))
    }

    fn reference(&self, _at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        Some(Ok(Expected::single(0.5, 0.0)))
    }
}

fn schedule_block(rate: fn(&SchedulePoint) -> f32) -> Block {
    Block {
        factory: BlockFactory::schedule(move |_| Ok(Box::new(Function(rate)))),
        ..constant_block()
    }
}

/// A constant rate of 0.5 that jumps to 5 at the last step.
#[test]
fn rogue_schedule_jumping_at_the_last_step() {
    let block = schedule_block(|at| {
        if at.step + 1 == at.total_steps {
            5.0
        } else {
            0.5
        }
    });
    let message = refused(check(&block), "EL-API-310", REFERENCE);
    assert!(
        message.contains("at step 3 of a run of 4 steps"),
        "{message}"
    );
}

/// The constant rate it claims passes.
#[test]
fn control_schedule_with_its_reference_passes() {
    check(&schedule_block(|_| 0.5)).unwrap();
}

/// A rate below 0.
#[test]
fn rogue_schedule_with_a_negative_rate() {
    let block = schedule_block(|_| -0.5);
    refused(check(&block), "EL-API-312", RATES);
}

/// `0.5 / (5 - step)`: fine for the four steps of the example, infinite at the sixth step
/// of a longer run.
#[test]
fn rogue_schedule_that_breaks_in_a_longer_run() {
    let block = schedule_block(|at| 0.5 / (5.0 - at.step as f32));
    refused(check(&block), "EL-API-304", RATES);
}

/// Gives 0.5 at its first call and 0.25 at every later one, whatever step it is asked
/// about: the rate depends on how often the instance was asked.
struct CountsCalls(u64);

impl Schedule for CountsCalls {
    fn learning_rate(&mut self, _ops: &mut dyn Ops, at: &SchedulePoint) -> Result<f32, BlockError> {
        self.0 += 1;
        Ok(if self.0 > at.total_steps { 0.25 } else { 0.5 })
    }
}

#[test]
fn rogue_schedule_depending_on_earlier_calls() {
    let block = Block {
        factory: BlockFactory::schedule(|_| Ok(Box::new(CountsCalls(0)))),
        ..constant_block()
    };
    refused(check(&block), "EL-API-305", REPEATABLE);
}

/// The rate 0.5 at every step, except where `refuses` says the schedule cannot serve the
/// step; there it fails with an error of its own.
struct Refusing(fn(&SchedulePoint) -> bool);

impl Schedule for Refusing {
    fn learning_rate(&mut self, _ops: &mut dyn Ops, at: &SchedulePoint) -> Result<f32, BlockError> {
        if (self.0)(at) {
            return Err(BlockError::Invalid {
                reason: format!("cannot serve a run of {} steps", at.total_steps),
            });
        }
        Ok(0.5)
    }

    fn reference(&self, _at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        Some(Ok(Expected::single(0.5, 0.0)))
    }
}

fn refusing_block(refuses: fn(&SchedulePoint) -> bool) -> Block {
    Block {
        factory: BlockFactory::schedule(move |_| Ok(Box::new(Refusing(refuses)))),
        ..constant_block()
    }
}

/// A warm-up of 3 steps cannot be served by runs of 1 or 2 steps: the schedule says so at
/// their first step, and is held to every other run.
#[test]
fn control_schedule_that_refuses_runs_shorter_than_its_warm_up_passes() {
    check(&refusing_block(|at| at.total_steps < 3)).unwrap();
}

/// A run it began, it has to serve to the end.
#[test]
fn rogue_schedule_that_gives_up_in_the_middle_of_a_run() {
    let error = check(&refusing_block(|at| at.step >= 10)).unwrap_err();
    assert_eq!(error.code(), "EL-API-307", "{error}");
}

/// The example (4 steps), one step longer and twice as long and one more it has to serve.
#[test]
fn rogue_schedule_that_refuses_the_runs_of_its_example() {
    for length in [4, 5, 9] {
        let refuses: fn(&SchedulePoint) -> bool = match length {
            4 => |at| at.total_steps == 4,
            5 => |at| at.total_steps == 5,
            _ => |at| at.total_steps == 9,
        };
        let error = check(&refusing_block(refuses)).unwrap_err();
        assert_eq!(error.code(), "EL-API-307", "run of {length}: {error}");
    }
}
