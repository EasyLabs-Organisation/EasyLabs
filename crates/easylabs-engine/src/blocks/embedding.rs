//! `std.embedding` and `std.position`: tables with one trainable row per token or position.

use super::{
    example,
    reference::{self, Answer, Bound},
    shapes::{INPUT, OUTPUT, float_input, refused, single_output, starting_scale, width},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Forward, HostTensor, Init, InputSpec,
    Layer, Ops, OutputSpec, ParamDecl, ParamGroup, ParamKind, ParamSpec, PortTypes, Tensors,
    port_type,
};
use easylabs_ir::{DType, Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

/// The name of the table of both blocks.
const TABLE: &str = "weight";

/// A table of `rows` rows. Its starting values are spread so that a row of `width` numbers
/// has a length of about 1, whatever the width: the layers behind it then start with
/// inputs of a usable size.
fn table(rows: usize, width: usize) -> ParamDecl {
    ParamDecl {
        name: TABLE.to_owned(),
        shape: vec![rows, width],
        init: Init::Normal {
            deviation: starting_scale(width),
        },
        group: ParamGroup::Embedding,
    }
}

/// Replaces every token id by its row of a trainable table.
struct Embedding {
    vocabulary: usize,
    width: usize,
}

impl Layer for Embedding {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let ids = port_type(inputs, INPUT)?;
        if ids.dtype != DType::I64 {
            let reason = format!(
                "holds {} values, token ids ({}) are needed",
                ids.dtype,
                DType::I64
            );
            return Err(refused(INPUT, reason));
        }
        let mut shape = ids.shape.clone();
        shape.push(Dim::Fixed(self.width));
        Ok(single_output(TensorType {
            dtype: DType::F32,
            shape,
        }))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(vec![table(self.vocabulary, self.width)])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let ids = call.inputs.get(INPUT)?;
        let mut shape = ops.shape(ids)?;
        let count: usize = shape.iter().product();
        let flat = ops.reshape(ids, &[count])?;
        let rows = ops.select(call.params.get(TABLE)?, 0, flat)?;
        shape.push(self.width);
        Ok(Tensors::one(OUTPUT, ops.reshape(rows, &shape)?))
    }

    /// The row of the table for every token id, copied as it is.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        let computed = (|| {
            let (_, ids) = reference::wholes(inputs, INPUT)?;
            let (_, table) = reference::floats(params, TABLE)?;
            reference::looked_up((TABLE, table), (INPUT, ids), self.vocabulary, self.width)
        })();
        reference::answer(OUTPUT, computed)
    }
}

/// Adds a trainable row per position, so that the model can tell positions apart.
struct Position {
    context: usize,
}

impl Position {
    fn too_long(&self, length: usize) -> BlockError {
        refused(
            INPUT,
            format!(
                "holds sequences of {length} positions, the context of the model is {}",
                self.context
            ),
        )
    }
}

impl Layer for Position {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = float_input(inputs, INPUT, 2)?;
        width(INPUT, input)?;
        match input.shape.get(input.rank() - 2) {
            Some(Dim::Fixed(length)) if *length > self.context => Err(self.too_long(*length)),
            _ => Ok(single_output(input.clone())),
        }
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let input = float_input(inputs, INPUT, 2)?;
        Ok(vec![table(self.context, width(INPUT, input)?)])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let input = call.inputs.get(INPUT)?;
        let shape = ops.shape(input)?;
        let Some(length) = shape.len().checked_sub(2).map(|axis| shape[axis]) else {
            return Err(refused(
                INPUT,
                format!("has shape {shape:?}, two axes are needed"),
            ));
        };
        if length > self.context {
            return Err(self.too_long(length));
        }
        let rows = ops.slice(call.params.get(TABLE)?, 0, 0, length)?;
        Ok(Tensors::one(OUTPUT, ops.add(input, rows)?))
    }

    /// Every feature plus the number of the table for its position and feature.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        let computed = (|| {
            let (shape, input) = reference::floats(inputs, INPUT)?;
            let (_, width) = reference::lines(shape, input.len())?;
            let length = shape
                .len()
                .checked_sub(2)
                .map(|axis| shape[axis])
                .ok_or_else(|| {
                    refused(INPUT, format!("has shape {shape:?}, two axes are needed"))
                })?;
            if length > self.context {
                return Err(self.too_long(length));
            }
            let (_, table) = reference::floats(params, TABLE)?;
            reference::sized(TABLE, table, self.context * width)?;
            Ok(input
                .iter()
                .enumerate()
                .map(|(place, value)| {
                    let position = place / width % length;
                    let added = table[position * width + place % width];
                    Bound::exact(*value).add(Bound::exact(added))
                })
                .collect())
        })();
        reference::answer(OUTPUT, computed)
    }
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let embedding = Block {
        spec: BlockSpec {
            params: vec![
                ParamSpec::required(
                    "vocab",
                    ParamKind::Int,
                    "How many different tokens there are.",
                ),
                ParamSpec::required(
                    "width",
                    ParamKind::Int,
                    "How many numbers describe one token.",
                ),
            ],
            inputs: vec![InputSpec::wired(INPUT, "Token ids.")],
            outputs: vec![OutputSpec::new(OUTPUT, "One row of numbers per token.")],
            ..BlockSpec::native(
                "std.embedding",
                BlockKind::Layer,
                "Embedding",
                "Turns every token into a list of numbers the model can compute with. The \
                 lists are learned.",
            )
        },
        example: example::case(
            &[("vocab", ParamValue::Int(5)), ("width", ParamValue::Int(4))],
            &[(INPUT, example::tokens(5))],
        ),
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(Embedding {
                vocabulary: params.size("vocab")?,
                width: params.size("width")?,
            }))
        }),
    };
    let position = Block {
        spec: BlockSpec {
            params: vec![ParamSpec::required(
                "context",
                ParamKind::Int,
                "The longest sequence the model reads at once.",
            )],
            inputs: vec![InputSpec::wired(INPUT, "Features, one row per position.")],
            outputs: vec![OutputSpec::new(
                OUTPUT,
                "The features with the position added.",
            )],
            ..BlockSpec::native(
                "std.position",
                BlockKind::Layer,
                "Position",
                "Adds a learned list of numbers per position, so that the model knows the \
                 order of the tokens.",
            )
        },
        example: example::case(
            &[("context", ParamValue::Int(8))],
            &[(INPUT, example::features(4))],
        ),
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(Position {
                context: params.size("context")?,
            }))
        }),
    };
    vec![embedding, position]
}
