//! `std.grouped_attention`: causal self-attention in which several query heads share one
//! head of keys and values, with the rotary position embedding. The attention of
//! Llama-style models.

use super::{
    causal::{finite_part, mark_broken, mix},
    example,
    reference::{self, Answer, Bound, Heads},
    rope::{Rotation, theta_param},
    shapes::{INPUT, OUTPUT, affine, float_input, refused, single_output, starting_scale, width},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Forward, HostTensor, Init, InputSpec,
    Layer, Ops, OutputSpec, ParamDecl, ParamGroup, ParamKind, ParamSpec, Params, PortTypes,
    TensorHandle, Tensors,
};
use easylabs_ir::ParamValue;
use std::collections::BTreeMap;

/// Lets every position gather information from itself and the positions before it.
///
/// The input `[.., seq, width]` is projected into `heads` query heads and `kv_heads` heads
/// of keys and values, each `width / heads` wide. Query head `h` reads key and value head
/// `h / (heads / kv_heads)`: consecutive query heads share a head, as published models
/// order them. Queries and keys are turned by the rotary position embedding unless it is
/// switched off; each query scores every earlier key by their product divided by the square
/// root of the head width, a softmax turns the scores into shares, and the shares mix the
/// values. A last matrix mixes the heads back into `width` features.
///
/// With as many key and value heads as query heads and without the rotation this is
/// `std.attention`.
struct GroupedAttention {
    heads: usize,
    kv_heads: usize,
    rotation: Option<Rotation>,
    bias: bool,
}

impl GroupedAttention {
    fn build(params: &Params) -> Result<Self, BlockError> {
        let heads = params.size("heads")?;
        let kv_heads = params.size("kv_heads")?;
        if !heads.is_multiple_of(kv_heads) {
            return Err(BlockError::Param {
                param: "kv_heads".to_owned(),
                reason: format!(
                    "is {kv_heads}, which does not divide the {heads} query heads; every key \
                     and value head serves the same number of query heads"
                ),
            });
        }
        let rotation = match params.bool("rope")? {
            true => Some(Rotation::from_param(params, "theta")?),
            false => None,
        };
        Ok(Self {
            heads,
            kv_heads,
            rotation,
            bias: params.bool("bias")?,
        })
    }

    /// The width of one head for features of `width`.
    fn head_width(&self, width: usize) -> Result<usize, BlockError> {
        if !width.is_multiple_of(self.heads) {
            return Err(refused(
                INPUT,
                format!(
                    "has {width} features, which cannot be split evenly among {} heads",
                    self.heads
                ),
            ));
        }
        let head_width = width / self.heads;
        if self.rotation.is_some() {
            Rotation::check_width(head_width, INPUT)?;
        }
        Ok(head_width)
    }

    /// The width of all key heads, or of all value heads, together.
    fn shared_width(&self, width: usize) -> Result<usize, BlockError> {
        Ok(self.head_width(width)? * self.kv_heads)
    }
}

/// A projection matrix `[inputs, outputs]` with uniform starting values.
fn matrix(name: &str, inputs: usize, outputs: usize) -> ParamDecl {
    ParamDecl {
        name: name.to_owned(),
        shape: vec![inputs, outputs],
        init: Init::Uniform {
            bound: starting_scale(inputs),
        },
        group: ParamGroup::Weight,
    }
}

/// A bias of `width` zeros.
fn bias(name: &str, width: usize) -> ParamDecl {
    ParamDecl {
        name: name.to_owned(),
        shape: vec![width],
        init: Init::Constant(0.0),
        group: ParamGroup::Bias,
    }
}

impl Layer for GroupedAttention {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = float_input(inputs, INPUT, 2)?;
        self.head_width(width(INPUT, input)?)?;
        if self.rotation.is_some() {
            Rotation::check_positions(input, INPUT)?;
        }
        Ok(single_output(input.clone()))
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let width = width(INPUT, float_input(inputs, INPUT, 2)?)?;
        let shared = self.shared_width(width)?;
        let mut params = vec![
            matrix("query", width, width),
            matrix("key", width, shared),
            matrix("value", width, shared),
            matrix("out", width, width),
        ];
        if self.bias {
            params.extend([
                bias("query_bias", width),
                bias("key_bias", shared),
                bias("value_bias", shared),
            ]);
        }
        Ok(params)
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
        let (heads, groups) = (self.heads, self.kv_heads);
        let share = heads / groups;
        let folded = ops.reshape(input, &[sequences, length, width])?;
        let (folded, input_broken) = finite_part(ops, folded)?;
        // [sequences, length, count * head_width] -> [sequences, count, length, head_width]
        let project =
            |ops: &mut dyn Ops, matrix: &str, count: usize| -> Result<TensorHandle, BlockError> {
                let added = match self.bias {
                    true => Some(call.params.get(&format!("{matrix}_bias"))?),
                    false => None,
                };
                let projected = affine(ops, folded, call.params.get(matrix)?, added)?;
                let parted = ops.reshape(projected, &[sequences, length, count, head_width])?;
                let mut split = ops.transpose(parted, 1, 2)?;
                if let Some(rotation) = self.rotation
                    && matrix != "value"
                {
                    split = rotation.apply(ops, split)?;
                }
                Ok(split)
            };
        let queries = project(ops, "query", heads)?;
        let keys = project(ops, "key", groups)?;
        let values = project(ops, "value", groups)?;
        // The query heads of one group read the same key and value head:
        // [sequences, groups, share, length, head_width] against
        // [sequences, groups, 1, length, head_width].
        let queries = ops.reshape(queries, &[sequences, groups, share, length, head_width])?;
        let keys = ops.reshape(keys, &[sequences, groups, 1, length, head_width])?;
        let values = ops.reshape(values, &[sequences, groups, 1, length, head_width])?;
        let sources_broken = ops.reshape(input_broken, &[sequences, 1, 1, length, 1])?;
        let mixed = mix(ops, queries, keys, values, sources_broken)?;
        let joined = ops.reshape(mixed.values, &[sequences, heads, length, head_width])?;
        let joined = ops.transpose(joined, 1, 2)?;
        let joined = ops.reshape(joined, &[sequences, length, width])?;
        let result = affine(ops, joined, call.params.get("out")?, None)?;
        let broken = ops.max_axis(mixed.broken, 1)?;
        let broken = ops.max_axis(broken, 2)?;
        let broken = ops.reshape(broken, &[sequences, length, 1])?;
        let result = mark_broken(ops, result, broken)?;
        Ok(Tensors::one(OUTPUT, ops.reshape(result, &shape)?))
    }

    /// The definition once more, in `f64`, position by position: the projections of the
    /// input with their biases, the queries and keys turned by angles worked out from
    /// `theta`, for every query head and position the scores `q . k / sqrt(head width)` of
    /// itself and every earlier position with the key head of its group, their softmax, the
    /// mix of the values of that group with those shares, and the projection of the joined
    /// heads.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        reference::answer(OUTPUT, self.expected(inputs, params))
    }
}

impl GroupedAttention {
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
        let input = reference::exact(input);
        // The features of every position in `count` heads side by side, turned if `turned`.
        let project = |matrix: &str, count: usize, turned: bool| {
            let to = count * head_width;
            let name = format!("{matrix}_bias");
            let added = self.bias.then_some(name.as_str());
            let (weight, bias) = reference::product_params(params, matrix, added, width, to)?;
            let projected = reference::affine(&input, width, weight, to, bias);
            Ok::<_, BlockError>(match self.rotation {
                Some(rotation) if turned => rotation.expected(&projected, to, head_width, length),
                _ => projected,
            })
        };
        let joined = reference::attended(
            &project("query", self.heads, true)?,
            &project("key", self.kv_heads, true)?,
            &project("value", self.kv_heads, false)?,
            Heads {
                queries: self.heads,
                sources: self.kv_heads,
                width: head_width,
                length,
            },
        );
        let (out, _) = reference::product_params(params, "out", None, width, width)?;
        Ok(reference::affine(&joined, width, out, width, None))
    }
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let spec = BlockSpec {
        params: vec![
            ParamSpec::required(
                "heads",
                ParamKind::Int,
                "Into how many query heads the features are split; each looks at the sequence \
                 on its own.",
            ),
            ParamSpec::required(
                "kv_heads",
                ParamKind::Int,
                "How many heads of keys and values there are. Each serves the same number of \
                 query heads; fewer of them save memory.",
            ),
            ParamSpec::optional(
                "rope",
                ParamKind::Bool,
                ParamValue::Bool(true),
                "Whether queries and keys are turned by the rotary position embedding.",
            )
            .advanced(),
            theta_param(),
            ParamSpec::optional(
                "bias",
                ParamKind::Bool,
                ParamValue::Bool(false),
                "Whether a learned value is added to the queries, keys and values.",
            )
            .advanced(),
        ],
        inputs: vec![InputSpec::wired(INPUT, "Features, one row per position.")],
        outputs: vec![OutputSpec::new(
            OUTPUT,
            "Features of the same shape, each position mixed with earlier ones.",
        )],
        ..BlockSpec::native(
            "std.grouped_attention",
            BlockKind::Layer,
            "Grouped attention",
            "Attention as in Llama-style models: lets every position look at the positions \
             before it, with several query heads sharing one head of keys and values and \
             with the rotary position embedding. A position never sees what comes after it.",
        )
    };
    vec![Block {
        spec,
        example: example::case(
            &[
                ("heads", ParamValue::Int(4)),
                ("kv_heads", ParamValue::Int(2)),
                ("bias", ParamValue::Bool(true)),
            ],
            &[(INPUT, example::features(8))],
        ),
        factory: BlockFactory::layer(|params| Ok(Box::new(GroupedAttention::build(params)?))),
    }]
}
