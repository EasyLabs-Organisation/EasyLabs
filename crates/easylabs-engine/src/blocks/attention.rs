//! `std.attention`: causal self-attention with several heads.

use super::{
    causal::{finite_part, mark_broken, mix},
    example,
    reference::{self, Bound, Heads},
    shapes::{INPUT, OUTPUT, affine, float_input, refused, single_output, starting_scale, width},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Expected, Forward, HostTensor, Init,
    InputSpec, Layer, Ops, OutputSpec, ParamDecl, ParamGroup, ParamKind, ParamSpec, PortTypes,
    TensorHandle, Tensors,
};
use easylabs_ir::ParamValue;
use std::collections::BTreeMap;

/// The trainable matrices: three that look at the input and one that mixes the result.
const MATRICES: [&str; 4] = ["query", "key", "value", "out"];

/// Lets every position gather information from itself and the positions before it.
///
/// The input `[.., seq, width]` is split into `heads` parts of equal width. Each part
/// scores every earlier position by the product of a query and a key, turns the scores
/// into shares with a softmax and takes that mix of the values.
struct Attention {
    heads: usize,
}

impl Attention {
    /// The width of one head for features of `width`.
    fn head_width(&self, width: usize) -> Result<usize, BlockError> {
        if width.is_multiple_of(self.heads) {
            Ok(width / self.heads)
        } else {
            Err(refused(
                INPUT,
                format!(
                    "has {width} features, which cannot be split evenly among {} heads",
                    self.heads
                ),
            ))
        }
    }
}

impl Layer for Attention {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = float_input(inputs, INPUT, 2)?;
        self.head_width(width(INPUT, input)?)?;
        Ok(single_output(input.clone()))
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let width = width(INPUT, float_input(inputs, INPUT, 2)?)?;
        Ok(MATRICES
            .iter()
            .map(|name| ParamDecl {
                name: (*name).to_owned(),
                shape: vec![width, width],
                init: Init::Uniform {
                    bound: starting_scale(width),
                },
                group: ParamGroup::Weight,
            })
            .collect())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let input = call.inputs.get(INPUT)?;
        let shape = ops.shape(input)?;
        let &[.., length, width] = shape.as_slice() else {
            return Err(refused(
                INPUT,
                format!("has shape {shape:?}, two axes are needed"),
            ));
        };
        let head_width = self.head_width(width)?;
        let sequences: usize = shape[..shape.len() - 2].iter().product();
        let heads = self.heads;
        let folded = ops.reshape(input, &[sequences, length, width])?;
        let (folded, input_broken) = finite_part(ops, folded)?;
        // [sequences, length, width] -> [sequences, heads, length, head_width]
        let split = |ops: &mut dyn Ops, matrix: &str| -> Result<TensorHandle, BlockError> {
            let projected = affine(ops, folded, call.params.get(matrix)?, None)?;
            let parted = ops.reshape(projected, &[sequences, length, heads, head_width])?;
            Ok(ops.transpose(parted, 1, 2)?)
        };
        let queries = split(ops, "query")?;
        let keys = split(ops, "key")?;
        let values = split(ops, "value")?;
        let sources_broken = ops.reshape(input_broken, &[sequences, 1, length, 1])?;
        let mixed = mix(ops, queries, keys, values, sources_broken)?;
        let joined = ops.transpose(mixed.values, 1, 2)?;
        let joined = ops.reshape(joined, &[sequences, length, width])?;
        let result = affine(ops, joined, call.params.get("out")?, None)?;
        let broken = ops.max_axis(mixed.broken, 1)?;
        let broken = ops.reshape(broken, &[sequences, length, 1])?;
        let result = mark_broken(ops, result, broken)?;
        Ok(Tensors::one(OUTPUT, ops.reshape(result, &shape)?))
    }

    /// The definition once more, in `f64`, position by position: the projections of the
    /// input, for every head and position the scores `q . k / sqrt(head width)` of itself
    /// and every earlier position, their softmax, the mix of the values with those shares,
    /// and the projection of the joined heads.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        reference::answer(OUTPUT, self.expected(inputs, params))
    }
}

impl Attention {
    /// The outputs the definition gives, with the bound of their rounding.
    fn expected(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Result<Vec<Bound>, BlockError> {
        let (shape, input) = reference::floats(inputs, INPUT)?;
        let &[.., length, width] = shape else {
            return Err(refused(
                INPUT,
                format!("has shape {shape:?}, two axes are needed"),
            ));
        };
        reference::lines(shape, input.len())?;
        let head_width = self.head_width(width)?;
        let mut matrices = Vec::with_capacity(MATRICES.len());
        for name in MATRICES {
            let (_, matrix) = reference::floats(params, name)?;
            reference::sized(name, matrix, width * width)?;
            matrices.push(matrix);
        }
        let input = reference::exact(input);
        let project = |matrix: &[f32]| reference::affine(&input, width, matrix, width, None);
        let joined = reference::attended(
            &project(matrices[0]),
            &project(matrices[1]),
            &project(matrices[2]),
            Heads {
                queries: self.heads,
                sources: self.heads,
                width: head_width,
                length,
            },
        );
        Ok(reference::affine(&joined, width, matrices[3], width, None))
    }
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let spec = BlockSpec {
        params: vec![ParamSpec::required(
            "heads",
            ParamKind::Int,
            "Into how many parts the features are split; each part looks at the sequence on \
             its own.",
        )],
        inputs: vec![InputSpec::wired(INPUT, "Features, one row per position.")],
        outputs: vec![OutputSpec::new(
            OUTPUT,
            "Features of the same shape, each position mixed with earlier ones.",
        )],
        ..BlockSpec::native(
            "std.attention",
            BlockKind::Layer,
            "Attention",
            "Lets every position look at the positions before it and take over what is \
             useful. A position never sees what comes after it.",
        )
    };
    vec![Block {
        spec,
        example: example::case(
            &[("heads", ParamValue::Int(2))],
            &[(INPUT, example::features(4))],
        ),
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(Attention {
                heads: params.size("heads")?,
            }))
        }),
    }]
}
