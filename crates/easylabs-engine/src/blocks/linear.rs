//! `std.linear`, `std.head` and `std.ffn`: layers made of matrix products.
//!
//! Every position is computed on its own, but the trainable tensors are shared: their
//! gradient sums over all positions. A position whose gradient is zero has to add an exact
//! zero there, also when it holds a number that is not finite or one whose product leaves
//! the range of `f32`; zero times infinity would be NaN. On the processor the products
//! keep such zeros themselves and the layers compute the plain formula. Elsewhere a
//! [`Guard`] makes every number that enters a product finite first, and a position that
//! held a number that is not finite (in its input, or in the widened features of
//! `std.ffn`) gives NaN in every feature at the very end, where its gradient stops. For
//! inputs in range no bit changes.

use super::{
    causal::Guard,
    example,
    reference::{self, Answer, product_params},
    shapes::{
        INPUT, OUTPUT, affine, float_input, single_output, starting_scale, width, with_width,
    },
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Forward, HostTensor, Init, InputSpec,
    Layer, Ops, OutputSpec, ParamDecl, ParamGroup, ParamKind, ParamSpec, PortTypes, Tensors,
};
use easylabs_ir::ParamValue;
use std::collections::BTreeMap;

/// A matrix `[inputs, outputs]` with uniform starting values, under `name`.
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

/// A bias of `width` zeros, under `name`.
fn bias(name: &str, width: usize) -> ParamDecl {
    ParamDecl {
        name: name.to_owned(),
        shape: vec![width],
        init: Init::Constant(0.0),
        group: ParamGroup::Bias,
    }
}

/// Mixes the features of every position into `width` new ones: a matrix product and,
/// unless it is switched off, an added bias. `std.head` is the same layer with the
/// vocabulary as its width.
struct Linear {
    width: usize,
    bias: bool,
}

impl Layer for Linear {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = float_input(inputs, INPUT, 1)?;
        width(INPUT, input)?;
        Ok(single_output(with_width(input, self.width)))
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let from = width(INPUT, float_input(inputs, INPUT, 1)?)?;
        let mut params = vec![matrix("weight", from, self.width)];
        if self.bias {
            params.push(bias("bias", self.width));
        }
        Ok(params)
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let added = match self.bias {
            true => Some(call.params.get("bias")?),
            false => None,
        };
        let mut guard = Guard::new(ops);
        let input = guard.enter(ops, call.inputs.get(INPUT)?)?;
        let result = affine(ops, input, call.params.get("weight")?, added)?;
        Ok(Tensors::one(OUTPUT, guard.leave(ops, result)?))
    }

    /// For every position, the sum over the features of feature times weight, plus the
    /// bias, in `f64`.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        let computed = (|| {
            let (shape, input) = reference::floats(inputs, INPUT)?;
            let (_, from) = reference::lines(shape, input.len())?;
            let bias = self.bias.then_some("bias");
            let (weight, bias) = product_params(params, "weight", bias, from, self.width)?;
            Ok(reference::affine(
                &reference::exact(input),
                from,
                weight,
                self.width,
                bias,
            ))
        })();
        reference::answer(OUTPUT, computed)
    }
}

/// The feed-forward part of a transformer block: widen, bend with GELU, narrow again.
struct FeedForward {
    ratio: usize,
}

impl FeedForward {
    fn hidden(&self, width: usize) -> Result<usize, BlockError> {
        width
            .checked_mul(self.ratio)
            .ok_or_else(|| BlockError::Param {
                param: "ratio".to_owned(),
                reason: format!(
                    "is {}, which is too large for a width of {width}",
                    self.ratio
                ),
            })
    }
}

impl Layer for FeedForward {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = float_input(inputs, INPUT, 1)?;
        self.hidden(width(INPUT, input)?)?;
        Ok(single_output(input.clone()))
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let width = width(INPUT, float_input(inputs, INPUT, 1)?)?;
        let hidden = self.hidden(width)?;
        Ok(vec![
            matrix("expand_weight", width, hidden),
            bias("expand_bias", hidden),
            matrix("project_weight", hidden, width),
            bias("project_bias", width),
        ])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let params = call.params;
        let mut guard = Guard::new(ops);
        let input = guard.enter(ops, call.inputs.get(INPUT)?)?;
        let widened = affine(
            ops,
            input,
            params.get("expand_weight")?,
            Some(params.get("expand_bias")?),
        )?;
        let bent = ops.gelu(widened)?;
        // A widened feature can leave the range of `f32` although the input is in it.
        let bent = guard.enter(ops, bent)?;
        let narrowed = affine(
            ops,
            bent,
            params.get("project_weight")?,
            Some(params.get("project_bias")?),
        )?;
        Ok(Tensors::one(OUTPUT, guard.leave(ops, narrowed)?))
    }

    /// Widen with the first matrix and bias, bend every number with GELU, narrow with the
    /// second matrix and bias, in `f64`.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        let computed = (|| {
            let (shape, input) = reference::floats(inputs, INPUT)?;
            let (_, width) = reference::lines(shape, input.len())?;
            let hidden = self.hidden(width)?;
            let (expand, expand_bias) =
                product_params(params, "expand_weight", Some("expand_bias"), width, hidden)?;
            let (project, project_bias) = product_params(
                params,
                "project_weight",
                Some("project_bias"),
                hidden,
                width,
            )?;
            let widened =
                reference::affine(&reference::exact(input), width, expand, hidden, expand_bias);
            let bent: Vec<_> = widened.into_iter().map(reference::gelu).collect();
            Ok(reference::affine(
                &bent,
                hidden,
                project,
                width,
                project_bias,
            ))
        })();
        reference::answer(OUTPUT, computed)
    }
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let features_in = || vec![InputSpec::wired(INPUT, "Features, one row per position.")];
    let linear = Block {
        spec: BlockSpec {
            params: vec![
                ParamSpec::required(
                    "width",
                    ParamKind::Int,
                    "How many features the layer gives out per position.",
                ),
                ParamSpec::optional(
                    "bias",
                    ParamKind::Bool,
                    ParamValue::Bool(true),
                    "Whether a learned value is added to every output feature.",
                )
                .advanced(),
            ],
            inputs: features_in(),
            outputs: vec![OutputSpec::new(OUTPUT, "The mixed features.")],
            ..BlockSpec::native(
                "std.linear",
                BlockKind::Layer,
                "Linear",
                "Mixes the features of every position into new ones with a learned matrix.",
            )
        },
        example: example::case(
            &[("width", ParamValue::Int(5))],
            &[(INPUT, example::features(4))],
        ),
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(Linear {
                width: params.size("width")?,
                bias: params.bool("bias")?,
            }))
        }),
    };
    let head = Block {
        spec: BlockSpec {
            params: vec![ParamSpec::required(
                "vocab",
                ParamKind::Int,
                "How many different tokens there are.",
            )],
            inputs: features_in(),
            outputs: vec![OutputSpec::new(
                OUTPUT,
                "One score per token of the vocabulary, for every position.",
            )],
            ..BlockSpec::native(
                "std.head",
                BlockKind::Layer,
                "Output head",
                "Turns the features of every position into a score for every token that \
                 could come next.",
            )
        },
        example: example::case(
            &[("vocab", ParamValue::Int(5))],
            &[(INPUT, example::features(4))],
        ),
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(Linear {
                width: params.size("vocab")?,
                bias: true,
            }))
        }),
    };
    let feed_forward = Block {
        spec: BlockSpec {
            params: vec![ParamSpec::optional(
                "ratio",
                ParamKind::Int,
                ParamValue::Int(4),
                "How many times wider the layer is inside than outside.",
            )],
            inputs: features_in(),
            outputs: vec![OutputSpec::new(OUTPUT, "Features of the same width.")],
            ..BlockSpec::native(
                "std.ffn",
                BlockKind::Layer,
                "Feed-forward",
                "Lets every position think on its own: widens the features, bends them with \
                 GELU and narrows them again.",
            )
        },
        example: example::case(
            &[("ratio", ParamValue::Int(2))],
            &[(INPUT, example::features(4))],
        ),
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(FeedForward {
                ratio: params.size("ratio")?,
            }))
        }),
    };
    vec![linear, head, feed_forward]
}
