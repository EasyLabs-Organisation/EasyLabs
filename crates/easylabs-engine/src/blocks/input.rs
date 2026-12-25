//! `std.input_ids`: where token ids enter a graph.

use super::{
    example,
    shapes::{OUTPUT, refused, single_output},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Expected, Forward, HostTensor,
    HostValues, InputSpec, Layer, Ops, OutputSpec, ParamDecl, ParamKind, ParamSpec, PortTypes,
    Tensors, port_type,
};
use easylabs_ir::{DType, Dim, ParamValue};
use std::collections::BTreeMap;

/// The name of the batch field the token ids are read from.
const IDS: &str = "ids";

/// Hands the token ids of the batch to the graph and holds them to the vocabulary and the
/// context length of the model.
struct InputIds {
    vocabulary: usize,
    context: usize,
}

impl Layer for InputIds {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let ids = port_type(inputs, IDS)?;
        if ids.dtype != DType::I64 {
            let reason = format!("holds {} values, {} is needed", ids.dtype, DType::I64);
            return Err(refused(IDS, reason));
        }
        match ids.shape.last() {
            None => Err(refused(IDS, "has no axis, at least one is needed")),
            Some(Dim::Fixed(length)) if *length > self.context => Err(refused(
                IDS,
                format!(
                    "holds sequences of {length} tokens, the context of the model is {}",
                    self.context
                ),
            )),
            Some(_) => Ok(single_output(ids.clone())),
        }
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let ids = call.inputs.get(IDS)?;
        let length = ops.shape(ids)?.last().copied().unwrap_or_default();
        if length > self.context {
            let reason = format!(
                "holds sequences of {length} tokens, the context of the model is {}",
                self.context
            );
            return Err(refused(IDS, reason));
        }
        // Compared as whole numbers: as `f32`, ids above 2^24 would be rounded.
        let vocabulary = i64::try_from(self.vocabulary).unwrap_or(i64::MAX);
        let outside = |token: &&i64| !(0..vocabulary).contains(*token);
        if let Some(token) = ops.read_i64(ids)?.iter().find(outside) {
            let reason = format!(
                "holds the token {token}, the vocabulary has {} entries",
                self.vocabulary
            );
            return Err(refused(IDS, reason));
        }
        Ok(Tensors::one(OUTPUT, ids))
    }

    /// The token ids as they came, exactly.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        let Some(HostValues::I64(ids)) = inputs.get(IDS).map(HostTensor::values) else {
            return Some(Err(refused(IDS, "is not given as token ids")));
        };
        // Ids beyond 2^53 have no exact f64; the check refuses to compare them at all.
        let values = ids.iter().map(|id| *id as f64).collect();
        let expected = Expected::new(values, vec![0.0; ids.len()]);
        Some(Ok(BTreeMap::from([(OUTPUT.to_owned(), expected)])))
    }
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let spec = BlockSpec {
        params: vec![
            ParamSpec::required(
                "vocab",
                ParamKind::Int,
                "How many different tokens there are.",
            ),
            ParamSpec::required(
                "context",
                ParamKind::Int,
                "The longest sequence of tokens the model reads at once.",
            ),
        ],
        inputs: vec![InputSpec::fed(
            IDS,
            "The token ids of the batch, one sequence per row.",
        )],
        outputs: vec![OutputSpec::new(OUTPUT, "The token ids, unchanged.")],
        ..BlockSpec::native(
            "std.input_ids",
            BlockKind::Layer,
            "Token input",
            "Where the text enters the model, as one number per token. Checks that every \
             token is part of the vocabulary and that no sequence is longer than the context.",
        )
    };
    let example = example::case(
        &[
            ("vocab", ParamValue::Int(5)),
            ("context", ParamValue::Int(8)),
        ],
        &[(IDS, example::tokens(5))],
    );
    let factory = BlockFactory::layer(|params| {
        Ok(Box::new(InputIds {
            vocabulary: params.size("vocab")?,
            context: params.size("context")?,
        }))
    });
    vec![Block {
        spec,
        example,
        factory,
    }]
}
