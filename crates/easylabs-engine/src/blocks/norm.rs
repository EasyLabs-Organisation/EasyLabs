//! `std.layernorm` and `std.rmsnorm`: normalization over the features of a position.

use super::{
    example, reference,
    shapes::{INPUT, OUTPUT, float_input, single_output, width},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Expected, Forward, HostTensor, Init,
    InputSpec, Layer, Ops, OutputSpec, ParamDecl, ParamGroup, ParamKind, ParamSpec, Params,
    PortTypes, Tensors,
};
use easylabs_ir::ParamValue;
use std::collections::BTreeMap;

/// Which normalization a [`Norm`] applies.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Subtract the mean, divide by the standard deviation, scale and shift.
    Layer,
    /// Divide by the root of the mean of the squares, and scale.
    RootMeanSquare,
}

/// Brings the features of every position to a common size.
struct Norm {
    kind: Kind,
    epsilon: f32,
}

impl Norm {
    fn build(kind: Kind, params: &Params) -> Result<Self, BlockError> {
        let epsilon = params.float("epsilon")? as f32;
        if !(epsilon.is_finite() && epsilon > 0.0) {
            return Err(BlockError::Param {
                param: "epsilon".to_owned(),
                reason: format!("is {epsilon}, a small positive number is needed"),
            });
        }
        Ok(Self { kind, epsilon })
    }
}

fn vector(name: &str, width: usize, value: f32, group: ParamGroup) -> ParamDecl {
    ParamDecl {
        name: name.to_owned(),
        shape: vec![width],
        init: Init::Constant(value),
        group,
    }
}

impl Layer for Norm {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = float_input(inputs, INPUT, 1)?;
        width(INPUT, input)?;
        Ok(single_output(input.clone()))
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let width = width(INPUT, float_input(inputs, INPUT, 1)?)?;
        let mut params = vec![vector("gain", width, 1.0, ParamGroup::Gain)];
        if self.kind == Kind::Layer {
            params.push(vector("bias", width, 0.0, ParamGroup::Bias));
        }
        Ok(params)
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let input = call.inputs.get(INPUT)?;
        let gain = call.params.get("gain")?;
        let result = match self.kind {
            Kind::Layer => ops.layer_norm(input, gain, call.params.get("bias")?, self.epsilon)?,
            Kind::RootMeanSquare => ops.rms_norm(input, gain, self.epsilon)?,
        };
        Ok(Tensors::one(OUTPUT, result))
    }

    /// Every position on its own, in `f64`: layer norm `gain (x - mean) / sqrt(variance +
    /// epsilon) + bias`, RMS norm `gain x / sqrt(mean(x^2) + epsilon)`.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        let computed = (|| {
            let (shape, input) = reference::floats(inputs, INPUT)?;
            let (_, width) = reference::lines(shape, input.len())?;
            let (_, gain) = reference::floats(params, "gain")?;
            reference::sized("gain", gain, width)?;
            let bias = match self.kind {
                Kind::Layer => {
                    let (_, bias) = reference::floats(params, "bias")?;
                    reference::sized("bias", bias, width)?;
                    Some(bias)
                }
                Kind::RootMeanSquare => None,
            };
            Ok(input
                .chunks(width)
                .flat_map(|line| match bias {
                    Some(bias) => reference::layer_norm(line, gain, bias, self.epsilon),
                    None => reference::rms_norm(line, gain, self.epsilon),
                })
                .collect())
        })();
        reference::answer(OUTPUT, computed)
    }
}

fn block(kind: Kind, id: &str, title: &str, summary: &str) -> Block {
    Block {
        spec: BlockSpec {
            params: vec![
                ParamSpec::optional(
                    "epsilon",
                    ParamKind::Float,
                    ParamValue::Float(1e-5),
                    "A small number that keeps the division safe when all features are equal.",
                )
                .advanced(),
            ],
            inputs: vec![InputSpec::wired(INPUT, "Features, one row per position.")],
            outputs: vec![OutputSpec::new(OUTPUT, "The normalized features.")],
            ..BlockSpec::native(id, BlockKind::Layer, title, summary)
        },
        example: example::case(&[], &[(INPUT, example::features(4))]),
        factory: BlockFactory::layer(move |params| Ok(Box::new(Norm::build(kind, params)?))),
    }
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    vec![
        block(
            Kind::Layer,
            "std.layernorm",
            "Layer norm",
            "Brings the features of every position to mean 0 and spread 1, then scales and \
             shifts them with learned values. Keeps training stable.",
        ),
        block(
            Kind::RootMeanSquare,
            "std.rmsnorm",
            "RMS norm",
            "Divides the features of every position by their typical size and scales them \
             with learned values. A lighter relative of layer norm.",
        ),
    ]
}
