//! The acceptance check of one block within what a load may still do.
//!
//! How often [`check_block`] runs a block is its own affair and grows with its thoroughness
//! and with the size of the example. So nothing here relies on a number: every run is
//! counted when it begins, and refused if the [`Meter`] refuses.
//!
//! The check asks for new tensor operations once per run, which is where a run is counted.
//! One run of an optimizer or a schedule calls the block once per step of its example,
//! which can be very many, so for these two kinds every call is counted instead.

use crate::watch::{Meter, Stop};
use easylabs_api::{
    Block, BlockError, BlockFactory, CheckError, CheckReport, CheckSettings, Expected, MakeOps,
    Ops, OpsError, Optimizer, ParamStep, Params, PortTypes, Reevaluate, Schedule, SchedulePoint,
    StepInfo, TensorHandle, check_block,
};
use std::sync::Arc;

/// Checks `block`, whose example holds `values` values, as long as `meter` allows it.
///
/// If the meter refused ([`Meter::stopped`]), the result says nothing about the block,
/// whatever it is.
pub(crate) fn check(
    block: Block,
    values: u64,
    make_ops: &mut MakeOps<'_>,
    settings: &CheckSettings,
    meter: &Arc<Meter>,
) -> Result<CheckReport, CheckError> {
    let per_step = matches!(
        block.factory,
        BlockFactory::Optimizer(_) | BlockFactory::Schedule(_)
    );
    let per_run = if per_step {
        0
    } else {
        values.saturating_add(declared_values(&block))
    };
    let block = metered(block, values, meter);
    let mut counted = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
        meter.take(per_run).map_err(|stop| OpsError::Unsupported {
            operation: "check",
            reason: stop.to_string(),
        })?;
        make_ops(seed)
    };
    check_block(&block, &mut counted, settings)
}

/// The values of the trainable tensors the layer `block` declares for its example: every
/// run fills and reads them as it does the inputs. 0 for a block of another kind, and for a
/// layer that refuses its example, which the check reports.
fn declared_values(block: &Block) -> u64 {
    if !matches!(block.factory, BlockFactory::Layer(_)) {
        return 0;
    }
    let case = &block.example;
    let types: PortTypes = case
        .inputs
        .iter()
        .map(|(name, input)| (name.clone(), input.tensor_type.clone()))
        .collect();
    let declared = || {
        let layer = block.build_layer(&case.params).ok()?;
        layer.infer(&types).ok()?;
        layer.declare_params(&types).ok()
    };
    declared()
        .unwrap_or_default()
        .iter()
        .map(|tensor| tensor.element_count().unwrap_or(u64::MAX))
        .fold(0, u64::saturating_add)
}

/// `block` with every call of an optimizer or a schedule counted by `meter`; a block of
/// another kind as it is.
///
/// The wrappers below pass on every method of their trait. A method with a body of its own
/// in the trait has to be passed on too: without that, the check would meet the body of the
/// trait instead of the block.
fn metered(mut block: Block, values: u64, meter: &Arc<Meter>) -> Block {
    let meter = Arc::clone(meter);
    block.factory = match block.factory {
        BlockFactory::Optimizer(build) => BlockFactory::optimizer(move |params: &Params| {
            Ok(Box::new(Metered {
                block: build(params)?,
                values,
                meter: Arc::clone(&meter),
            }))
        }),
        BlockFactory::Schedule(build) => BlockFactory::schedule(move |params: &Params| {
            Ok(Box::new(Metered {
                block: build(params)?,
                values,
                meter: Arc::clone(&meter),
            }))
        }),
        factory => factory,
    };
    block
}

/// A block whose calls are counted.
struct Metered<B> {
    block: B,
    /// The values one call reads.
    values: u64,
    meter: Arc<Meter>,
}

impl<B> Metered<B> {
    /// Counts one call that reads `times` tensors of the example.
    fn take(&self, times: usize) -> Result<(), BlockError> {
        let times = u64::try_from(times).unwrap_or(u64::MAX);
        self.meter
            .take(self.values.saturating_mul(times))
            .map_err(|stop: Stop| BlockError::Invalid {
                reason: stop.to_string(),
            })
    }
}

impl Optimizer for Metered<Box<dyn Optimizer>> {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        self.take(1)?;
        self.block.step(ops, param, info)
    }

    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        reevaluate: &mut Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        self.take(params.len())?;
        self.block.step_all(ops, params, info, reevaluate)
    }
}

impl Schedule for Metered<Box<dyn Schedule>> {
    fn learning_rate(&mut self, ops: &mut dyn Ops, at: &SchedulePoint) -> Result<f32, BlockError> {
        self.take(1)?;
        self.block.learning_rate(ops, at)
    }

    fn reference(&self, at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        if let Err(error) = self.take(1) {
            return Some(Err(error));
        }
        self.block.reference(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::{CancelSignal, Watch};
    use easylabs_api::{BlockKind, BlockSpec, CheckCase, RefOps};
    use std::{
        sync::atomic::{AtomicU64, Ordering},
        thread,
        time::Duration,
    };

    /// The steps of the example: the check asks for the rate of every one of them.
    const STEPS: u64 = 4096;
    /// How long one step of a run of [`STEPS`] steps takes at least.
    const STEP_MILLIS: u64 = 5;
    /// The time of the load, enough for the 200th part of one such run.
    const LOAD_MILLIS: u64 = 1_000;

    /// A constant rate that takes a while at every step of a run of [`STEPS`] steps, and
    /// counts these steps.
    struct Slow {
        asked: Arc<AtomicU64>,
    }

    impl Schedule for Slow {
        fn learning_rate(
            &mut self,
            _ops: &mut dyn Ops,
            at: &SchedulePoint,
        ) -> Result<f32, BlockError> {
            if at.total_steps == STEPS {
                self.asked.fetch_add(1, Ordering::Relaxed);
                thread::sleep(Duration::from_millis(STEP_MILLIS));
            }
            Ok(0.5)
        }
    }

    #[test]
    fn a_long_run_ends_at_the_step_at_which_the_time_is_over() {
        let asked = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&asked);
        let block = Block {
            spec: BlockSpec::native("test.slow", BlockKind::Schedule, "Slow", "A slow rate."),
            example: CheckCase {
                steps: STEPS,
                ..CheckCase::default()
            },
            factory: BlockFactory::schedule(move |_: &Params| {
                Ok(Box::new(Slow {
                    asked: Arc::clone(&counter),
                }))
            }),
        };
        let watch = Watch::start(&CancelSignal::new(), LOAD_MILLIS);
        let meter = Arc::new(Meter::new(watch, u64::MAX));
        let mut make_ops =
            |seed: u64| -> Result<Box<dyn Ops>, OpsError> { Ok(Box::new(RefOps::new(seed))) };
        let settings = CheckSettings::default();
        let checked = check(block, 0, &mut make_ops, &settings, &meter);
        assert!(checked.is_err());
        assert_eq!(meter.stopped(), Some(Stop::Time));
        // No step begins once the time is over, and each one takes a while.
        let asked = asked.load(Ordering::Relaxed);
        let most = LOAD_MILLIS / STEP_MILLIS;
        assert!(
            (1..=most).contains(&asked),
            "{asked} of {STEPS} steps, {most} fit"
        );
    }
}
