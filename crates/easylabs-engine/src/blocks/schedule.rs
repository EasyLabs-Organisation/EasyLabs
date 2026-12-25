//! `std.constant` and `std.cosine`: the learning rate at every step.

use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, Expected, Ops, ParamKind,
    ParamSpec, Params, Schedule, SchedulePoint,
};
use easylabs_ir::ParamValue;
use std::collections::BTreeMap;

/// Reads a learning rate: a finite number that is not negative.
fn rate(params: &Params, name: &str) -> Result<f64, BlockError> {
    let value = params.float(name)?;
    if value.is_finite() && value >= 0.0 && value <= f64::from(f32::MAX) {
        Ok(value)
    } else {
        Err(BlockError::Param {
            param: name.to_owned(),
            reason: format!("is {value}, a learning rate of at least 0 is needed"),
        })
    }
}

/// The reference of a rate `value` in `f64`: the rate is rounded once to `f32`, by at
/// most half the distance to the next `f32`.
fn rounded_once(value: f64) -> Expected {
    let smallest = f64::from(f32::from_bits(1));
    Expected::single(
        value,
        value.abs() * f64::from(f32::EPSILON) / 2.0 + smallest / 2.0,
    )
}

/// The same learning rate at every step.
struct Constant {
    rate: f64,
}

impl Schedule for Constant {
    fn learning_rate(
        &mut self,
        _ops: &mut dyn Ops,
        _at: &SchedulePoint,
    ) -> Result<f32, BlockError> {
        Ok(self.rate as f32)
    }

    fn reference(&self, _at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        Some(Ok(rounded_once(self.rate)))
    }
}

/// A learning rate that rises in a straight line during the warm-up and then falls along
/// half a cosine wave to its floor at the last step.
///
/// The warm-up of `W` steps ends at the full rate. Of the `N - W` steps after it, the first
/// starts the fall at the full rate as well and the last ends it at the floor. A single
/// step after the warm-up is the last one: the peak of the warm-up starts its fall, and
/// it takes the floor. A run of a single step without a warm-up takes the full rate. A
/// warm-up that does not end before the last step leaves no step to fall in and is
/// refused at the first step.
struct Cosine {
    rate: f64,
    floor: f64,
    warmup: u64,
}

impl Schedule for Cosine {
    fn learning_rate(&mut self, _ops: &mut dyn Ops, at: &SchedulePoint) -> Result<f32, BlockError> {
        if self.warmup > 0 && self.warmup >= at.total_steps {
            return Err(BlockError::Param {
                param: "warmup".to_owned(),
                reason: format!(
                    "is {}, but the run has {} steps; the warm-up has to end before the last \
                     step, so that the rate can fall to its floor",
                    self.warmup, at.total_steps
                ),
            });
        }
        if at.step < self.warmup {
            return Ok((self.rate * (at.step + 1) as f64 / self.warmup as f64) as f32);
        }
        let progress = match at.total_steps.saturating_sub(self.warmup) {
            // A run of a single step without a warm-up.
            0 | 1 if self.warmup == 0 => 0.0,
            // One step after the warm-up: it is the last one.
            0 | 1 => 1.0,
            falling => ((at.step - self.warmup) as f64 / (falling - 1) as f64).min(1.0),
        };
        let wave = 0.5 * (1.0 + (std::f64::consts::PI * progress).cos());
        Ok((self.floor + (self.rate - self.floor) * wave) as f32)
    }

    /// The rate written out step by step: during the warm-up the share `(step + 1) / W` of
    /// the full rate; after it the floor plus the rest of the rate times `cos²` of a
    /// quarter turn times the share of the fall that has passed, from the full rate at the
    /// first step after the warm-up to the floor at the last step.
    fn reference(&self, at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        let step = at.step as f64;
        let warmup = self.warmup as f64;
        if at.step < self.warmup {
            return Some(Ok(rounded_once(self.rate * (step + 1.0) / warmup)));
        }
        // The steps after the warm-up: the first is at the top, the last at the floor.
        let after = at.total_steps.saturating_sub(self.warmup);
        let passed = if after <= 1 {
            // A single step after a warm-up ends it at the floor; a run of a single step
            // without one keeps the full rate.
            if self.warmup == 0 { 0.0 } else { 1.0 }
        } else {
            ((step - warmup) / (after - 1) as f64).min(1.0)
        };
        let half_angle = std::f64::consts::FRAC_PI_2 * passed;
        let rate = self.floor + (self.rate - self.floor) * half_angle.cos().powi(2);
        // The two ways to the cosine round differently in `f64`, by far less than `f32`.
        let mut expected = rounded_once(rate);
        expected.allowance[0] += self.rate * 1e-12;
        Some(Ok(expected))
    }
}

fn example(params: &[(&str, ParamValue)]) -> CheckCase {
    CheckCase {
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
        inputs: BTreeMap::new(),
        sizes: BTreeMap::new(),
        steps: 12,
        learning_rate: 0.0,
    }
}

fn rate_param() -> ParamSpec {
    ParamSpec::required(
        "lr",
        ParamKind::Float,
        "The learning rate: how far one step moves the model.",
    )
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let constant = Block {
        spec: BlockSpec {
            params: vec![rate_param()],
            ..BlockSpec::native(
                "std.constant",
                BlockKind::Schedule,
                "Constant rate",
                "Uses the same learning rate from the first step to the last.",
            )
        },
        example: example(&[("lr", ParamValue::Float(0.1))]),
        factory: BlockFactory::schedule(|params| {
            Ok(Box::new(Constant {
                rate: rate(params, "lr")?,
            }))
        }),
    };
    let cosine = Block {
        spec: BlockSpec {
            params: vec![
                rate_param(),
                ParamSpec::optional(
                    "warmup",
                    ParamKind::Int,
                    ParamValue::Int(0),
                    "For how many steps the learning rate rises from near 0 to its full value. \
                     The warm-up has to end before the last step.",
                ),
                ParamSpec::optional(
                    "floor",
                    ParamKind::Float,
                    ParamValue::Float(0.0),
                    "The learning rate the run ends with.",
                )
                .advanced(),
            ],
            ..BlockSpec::native(
                "std.cosine",
                BlockKind::Schedule,
                "Cosine decay",
                "Starts with large steps and ends with small ones: the learning rate falls \
                 smoothly, along half a cosine wave, until the run ends.",
            )
        },
        example: example(&[
            ("lr", ParamValue::Float(0.1)),
            ("warmup", ParamValue::Int(3)),
        ]),
        factory: BlockFactory::schedule(|params| {
            let warmup = params.int("warmup")?;
            let warmup = u64::try_from(warmup).map_err(|_| BlockError::Param {
                param: "warmup".to_owned(),
                reason: format!("is {warmup}, a number of steps of at least 0 is needed"),
            })?;
            let (rate, floor) = (rate(params, "lr")?, rate(params, "floor")?);
            if floor > rate {
                return Err(BlockError::Param {
                    param: "floor".to_owned(),
                    reason: format!("is {floor}, which is above the learning rate {rate}"),
                });
            }
            Ok(Box::new(Cosine {
                rate,
                floor,
                warmup,
            }))
        }),
    };
    vec![constant, cosine]
}
