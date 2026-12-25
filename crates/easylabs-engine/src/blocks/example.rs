//! The examples the standard blocks bring along for the acceptance check.

use easylabs_api::{CheckCase, ExampleInput};
use easylabs_ir::{DType, Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

/// The number of sequences in an example.
const BATCH: usize = 2;
/// The number of positions of a sequence in an example.
const SEQUENCE: usize = 3;

fn named(name: &str) -> Dim {
    Dim::Symbol(name.to_owned())
}

/// Token ids `[batch, seq]` below `vocabulary`.
pub(crate) fn tokens(vocabulary: usize) -> ExampleInput {
    ExampleInput {
        tensor_type: TensorType {
            dtype: DType::I64,
            shape: vec![named("batch"), named("seq")],
        },
        low: 0.0,
        high: vocabulary as f32,
    }
}

/// Features `[batch, seq, width]` between -1 and 1.
pub(crate) fn features(width: usize) -> ExampleInput {
    ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: vec![named("batch"), named("seq"), Dim::Fixed(width)],
        },
        low: -1.0,
        high: 1.0,
    }
}

/// An example with these parameter values and tensors.
pub(crate) fn case(params: &[(&str, ParamValue)], inputs: &[(&str, ExampleInput)]) -> CheckCase {
    CheckCase {
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
        inputs: inputs
            .iter()
            .map(|(name, input)| ((*name).to_owned(), input.clone()))
            .collect(),
        sizes: BTreeMap::from([("batch".to_owned(), BATCH), ("seq".to_owned(), SEQUENCE)]),
        steps: 0,
        learning_rate: 0.0,
    }
}
