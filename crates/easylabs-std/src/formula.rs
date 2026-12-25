//! The example formula that comes with EasyLabs: the cross entropy of one position, written
//! as a formula.
//!
//! The formula shows how the cross entropy is made of `exp`, `log` and `sum`. `sum` folds a
//! whole tensor into one number, not the scores of one position alone, so this formula is
//! only the cross entropy when the step holds a single position. The block this module
//! registers holds it to exactly that: it refuses a step of more than one position, a target
//! that is not one right answer, and a result that is not finite, instead of giving another
//! number. A formula for any number of positions is
//! `-mean(pick(log_softmax(pred), target))`; see `easylabs-formula`.

use crate::StdError;
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, CheckCase, ExampleInput, Expected, HostTensor,
    HostValues, Loss, Ops, PREDICTION, Registry, TARGET, TensorHandle,
};
use easylabs_formula::compile;
use easylabs_ir::{DType, Dim, FormulaLimits, TensorType};
use std::collections::BTreeMap;

/// The id of the example formula.
pub const CROSS_ENTROPY_FORMULA_ID: &str = "std.cross_entropy_formula";

/// The cross entropy of one position, written as a formula.
///
/// `pred` holds the scores of the model for the one position of the step, `target` a 1 at
/// the right token and 0 elsewhere. The formula is the logarithm of the sum of the
/// exponentials of all scores, less the score of the right token. The mean `m` of the
/// scores is taken out before the exponentials and added back after the logarithm:
/// `m + log(Σ exp(pred − m))` is the same number as `log(Σ exp(pred))`, but its sum is at
/// least 1 and overflows only when a score lies more than about 88 above the mean.
///
/// The block registered under [`CROSS_ENTROPY_FORMULA_ID`] computes it only for a step of
/// one position and refuses every other step: there the formula would mix the positions.
pub const CROSS_ENTROPY_FORMULA: &str = "\
# The cross entropy of one position, written as a formula.
# pred: the scores of the model for every token of that position.
# target: 1 at the right token, 0 at every other one.
# mean(pred) is taken out before exp and added back after log. That leaves the value
# as it is, but exp overflows only for a score far above the mean.
mean(pred) + log(sum(exp(pred - mean(pred)))) - sum(target * pred)
";

/// The number of scores of the example the acceptance check runs.
const EXAMPLE_TOKENS: usize = 5;

/// Adds the example formulas to `registry`, read under `limits`.
///
/// Fails if a formula cannot be read under these limits or its id is taken; the message
/// carries the code of the inner error.
pub fn register_example_formulas(
    registry: &mut Registry,
    limits: &FormulaLimits,
) -> Result<(), StdError> {
    let failed = |detail: String| StdError::Formula {
        id: CROSS_ENTROPY_FORMULA_ID.to_owned(),
        detail,
    };
    let formula = compile(CROSS_ENTROPY_FORMULA, BlockKind::Loss, limits)
        .map_err(|error| failed(format!("{} ({})", error, error.code())))?;
    let block = formula.into_block(
        CROSS_ENTROPY_FORMULA_ID,
        "Cross entropy of one position (teaching formula)",
        "The cross entropy of the built-in loss, written as a formula, for a step that holds \
         exactly one position: there it computes the same number. A step of more positions \
         is refused. The target is the id of the right token or a row of 0 and 1 with a \
         single 1.",
    );
    let block = one_position_only(block)
        .ok_or_else(|| failed("the formula was not read as a loss".to_owned()))?;
    registry
        .register(block)
        .map_err(|error| failed(format!("{} ({})", error, error.code())))
}

/// `block`, a loss formula, held to steps of one position, with an example of that kind.
fn one_position_only(block: Block) -> Option<Block> {
    let Block {
        spec,
        example,
        factory,
    } = block;
    let BlockFactory::Loss(build) = factory else {
        return None;
    };
    let factory = BlockFactory::loss(move |params| {
        Ok(Box::new(OnePosition {
            formula: build(params)?,
        }))
    });
    let positions = || vec![Dim::Fixed(1), Dim::Fixed(1)];
    let mut scores = positions();
    scores.push(Dim::Symbol("vocab".to_owned()));
    let example = CheckCase {
        inputs: BTreeMap::from([
            (
                PREDICTION.to_owned(),
                ExampleInput {
                    tensor_type: TensorType {
                        dtype: DType::F32,
                        shape: scores,
                    },
                    low: -2.5,
                    high: 2.5,
                },
            ),
            (
                TARGET.to_owned(),
                ExampleInput {
                    tensor_type: TensorType {
                        dtype: DType::I64,
                        shape: positions(),
                    },
                    low: 0.0,
                    high: EXAMPLE_TOKENS as f32,
                },
            ),
        ]),
        sizes: BTreeMap::from([("vocab".to_owned(), EXAMPLE_TOKENS)]),
        ..example
    };
    Some(Block {
        spec,
        example,
        factory,
    })
}

/// A loss formula that is only computed for a step of one position.
///
/// The target is either the id of the right token, `i64` in the shape of the scores without
/// their last axis, or a row of `f32` in the shape of the scores with a single 1 and 0
/// elsewhere. An id is turned into such a row before the formula sees it.
struct OnePosition {
    formula: Box<dyn Loss>,
}

fn refused(input: &str, reason: String) -> BlockError {
    BlockError::Input {
        input: input.to_owned(),
        reason,
    }
}

impl OnePosition {
    /// The one-hot row the formula reads as its target.
    fn one_hot(
        ops: &mut dyn Ops,
        scores: &[usize],
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        let tokens = scores.last().copied().unwrap_or(0);
        let target_shape = ops.shape(target)?;
        match ops.dtype(target)? {
            DType::I64 => {
                if target_shape != scores[..scores.len() - 1] {
                    return Err(refused(
                        TARGET,
                        format!(
                            "has shape {target_shape:?}; token ids need the shape of the \
                             scores {scores:?} without their last axis"
                        ),
                    ));
                }
                let ids = ops.read_i64(target)?;
                let right = match ids.as_slice() {
                    [id] if (0..tokens as i64).contains(id) => *id as usize,
                    [id] => {
                        return Err(refused(
                            TARGET,
                            format!("is the id {id}, but there are {tokens} scores"),
                        ));
                    }
                    _ => {
                        return Err(refused(
                            TARGET,
                            format!("holds {} ids instead of one", ids.len()),
                        ));
                    }
                };
                let mut row = vec![0.0; tokens];
                row[right] = 1.0;
                Ok(ops.tensor_f32(scores, &row)?)
            }
            DType::F32 => {
                if target_shape != scores {
                    return Err(refused(
                        TARGET,
                        format!(
                            "has shape {target_shape:?}; a row of 0 and 1 needs the shape of \
                             the scores {scores:?}"
                        ),
                    ));
                }
                let row = ops.read(target)?;
                let ones = row.iter().filter(|value| **value == 1.0).count();
                let zeros = row.iter().filter(|value| **value == 0.0).count();
                if ones != 1 || ones + zeros != row.len() {
                    return Err(refused(
                        TARGET,
                        "is not a row of 0 with a single 1 at the right token".to_owned(),
                    ));
                }
                Ok(target)
            }
            other => Err(refused(
                TARGET,
                format!("holds {other} values; token ids or a row of 0 and 1 are needed"),
            )),
        }
    }
}

impl Loss for OnePosition {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        let Some((_, before)) = prediction.shape.split_last() else {
            return Err(refused(
                PREDICTION,
                "has no axes; the scores of the tokens need one".to_owned(),
            ));
        };
        if let Some(length) = before.iter().find_map(|dim| match dim {
            Dim::Fixed(length) if *length != 1 => Some(*length),
            _ => None,
        }) {
            return Err(refused(
                PREDICTION,
                format!(
                    "has an axis of {length} positions; this formula computes the cross \
                     entropy of one position only, std.cross_entropy computes it for more"
                ),
            ));
        }
        let fits = match target.dtype {
            DType::I64 => target.shape == before,
            DType::F32 => target.shape == prediction.shape,
            _ => false,
        };
        if !fits {
            return Err(refused(
                TARGET,
                format!(
                    "has type {target:?}; it needs token ids (i64) in the shape of the scores \
                     without their last axis, or a row of 0 and 1 (f32) in the shape of the \
                     scores"
                ),
            ));
        }
        self.formula.accepts(prediction, prediction)
    }

    fn loss(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        let scores = ops.shape(prediction)?;
        let Some((_, before)) = scores.split_last() else {
            return Err(refused(
                PREDICTION,
                "has no axes; the scores of the tokens need one".to_owned(),
            ));
        };
        let positions: usize = before.iter().product();
        if positions != 1 {
            return Err(refused(
                PREDICTION,
                format!(
                    "has shape {scores:?}, which is {positions} positions; this formula \
                     computes the cross entropy of one position only, std.cross_entropy \
                     computes it for more"
                ),
            ));
        }
        let target = Self::one_hot(ops, &scores, target)?;
        let loss = self.formula.loss(ops, prediction, target)?;
        let value = ops.item(loss)?;
        if !value.is_finite() {
            return Err(BlockError::Invalid {
                reason: format!(
                    "the cross entropy came out as {value}: a score lies more than about 88 \
                     above the mean of the scores, and its exponential does not fit in f32; \
                     std.cross_entropy takes the largest score out and has no such limit"
                ),
            });
        }
        Ok(loss)
    }

    /// The reference of the formula, for the target as the formula reads it: a token id
    /// becomes its row of 0 and a single 1, as in [`Loss::loss`].
    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        let HostValues::I64(ids) = target.values() else {
            return self.formula.reference(prediction, target);
        };
        let tokens = prediction.shape().last().copied().unwrap_or(0);
        let right = match ids.as_slice() {
            [id] if (0..tokens as i64).contains(id) => *id as usize,
            _ => {
                return Some(Err(refused(
                    TARGET,
                    format!("holds the ids {ids:?}; one id below {tokens} is needed"),
                )));
            }
        };
        let mut row = vec![0.0; tokens];
        row[right] = 1.0;
        match HostTensor::f32(prediction.shape().to_vec(), row) {
            Ok(row) => self.formula.reference(prediction, &row),
            Err(error) => Some(Err(error.into())),
        }
    }
}
