//! `std.cross_entropy`: the loss of a model that scores the next token.

use super::example;
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Expected, HostTensor, HostValues, Loss,
    Ops, PREDICTION, TARGET, TensorHandle,
};
use easylabs_ir::{DType, TensorType};

/// The mean, over all positions, of how surprised the model is by the right token: the
/// negative logarithm of the share its scores give that token.
struct CrossEntropy;

impl Loss for CrossEntropy {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        let refused = |reason: String| Err(BlockError::Invalid { reason });
        if prediction.dtype != DType::F32 || target.dtype != DType::I64 {
            return refused(format!(
                "the cross entropy compares scores ({}) with token ids ({}), but was given \
                 {prediction} and {target}",
                DType::F32,
                DType::I64
            ));
        }
        match prediction.shape.split_last() {
            Some((_, positions)) if positions == target.shape => Ok(()),
            _ => refused(format!(
                "the scores have the type {prediction} and the targets the type {target}; the \
                 targets need the shape of the scores without their last axis"
            )),
        }
    }

    fn loss(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        let mut places = ops.shape(target)?;
        let Some(vocabulary_axis) = ops.shape(prediction)?.len().checked_sub(1) else {
            return Err(BlockError::Invalid {
                reason: "the scores have no axis for the vocabulary".to_owned(),
            });
        };
        let shares = ops.log_softmax(prediction, vocabulary_axis)?;
        places.push(1);
        let right = ops.reshape(target, &places)?;
        let chosen = ops.gather(shares, vocabulary_axis, right)?;
        let mean = ops.mean(chosen)?;
        Ok(ops.neg(mean)?)
    }

    /// The definition once more, in `f64`: for every position the logarithm of the sum of
    /// the exponentials of the scores, less the score of the right token, and the mean of
    /// that over the positions.
    ///
    /// The allowance covers the rounding of `f32`: the scores are shifted by their largest
    /// one, summed over the vocabulary and the positions, and each step rounds by a part
    /// of the size of the numbers it handles.
    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        Some(cross_entropy(prediction, target))
    }
}

/// The cross entropy of the scores `prediction` against the token ids `target`, and how
/// far an `f32` computation of it may be off.
fn cross_entropy(prediction: &HostTensor, target: &HostTensor) -> Result<Expected, BlockError> {
    let refused = |reason: String| Err(BlockError::Invalid { reason });
    let (HostValues::F32(scores), HostValues::I64(tokens)) = (prediction.values(), target.values())
    else {
        return refused("the cross entropy compares scores with token ids".to_owned());
    };
    let vocabulary = prediction.shape().last().copied().unwrap_or(0);
    if vocabulary == 0 || scores.len() != tokens.len() * vocabulary {
        return refused(format!(
            "{} scores do not hold {} positions of a vocabulary of {vocabulary}",
            scores.len(),
            tokens.len()
        ));
    }
    if tokens.is_empty() {
        return refused("there is no position to take the mean over".to_owned());
    }
    let mut total = 0.0;
    let mut size = 0.0;
    for (row, token) in scores.chunks(vocabulary).zip(tokens) {
        let Some(right) = usize::try_from(*token)
            .ok()
            .and_then(|token| row.get(token))
        else {
            return refused(format!(
                "the token id {token} is outside the vocabulary of {vocabulary}"
            ));
        };
        let row: Vec<f64> = row.iter().map(|score| f64::from(*score)).collect();
        let largest = row.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let spread: f64 = row.iter().map(|score| (score - largest).exp()).sum();
        let term = largest + spread.ln() - f64::from(*right);
        total += term;
        size += largest.abs() + f64::from(*right).abs() + spread.ln() + term;
    }
    let count = tokens.len() as f64;
    let rounding = (count + vocabulary as f64 + 8.0) * f64::from(f32::EPSILON);
    Ok(Expected::single(
        total / count,
        rounding * size / count + f64::from(f32::MIN_POSITIVE),
    ))
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    const VOCABULARY: usize = 5;
    vec![Block {
        spec: BlockSpec::native(
            "std.cross_entropy",
            BlockKind::Loss,
            "Cross entropy",
            "Measures how much of its belief the model put on the right next token. It is 0 \
             when the model is always sure and right, and grows the more it is wrong.",
        ),
        example: example::case(
            &[],
            &[
                (PREDICTION, example::features(VOCABULARY)),
                (TARGET, example::tokens(VOCABULARY)),
            ],
        ),
        factory: BlockFactory::loss(|_| Ok(Box::new(CrossEntropy))),
    }]
}
