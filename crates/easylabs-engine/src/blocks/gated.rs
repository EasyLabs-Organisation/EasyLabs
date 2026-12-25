//! `std.swiglu`: the gated feed-forward part of Llama-style models.
//!
//! Every position is computed on its own, but the matrices are shared: their gradient sums
//! over all positions, and a position whose gradient is zero has to add an exact zero, also
//! when it holds a number that is not finite or one whose product leaves the range of
//! `f32` (zero times infinity is NaN). On the processor the products keep such zeros
//! themselves and the layer computes the plain formula. Elsewhere a [`Guard`] makes every
//! number that enters a product finite first, and a position that held a number that is
//! not finite (in its input, in a widening or in the gated features) gives NaN in every
//! feature at the very end, where its gradient stops. For inputs in range no bit changes.

use super::{
    causal::Guard,
    example,
    reference::{self, Answer, Bound, product_params},
    shapes::{INPUT, OUTPUT, affine, float_input, single_output, starting_scale, width},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Forward, HostTensor, Init, InputSpec,
    Layer, Ops, OutputSpec, ParamDecl, ParamGroup, ParamKind, ParamSpec, PortTypes, Tensors,
};
use easylabs_ir::ParamValue;
use std::collections::BTreeMap;

/// Widens the features of every position twice, lets one widening gate the other, and
/// narrows the result again:
///
/// `down(silu(x gate) * (x up))` with `silu(z) = z * sigmoid(z)`,
///
/// with the matrices `gate` and `up` of `[width, hidden]` and `down` of `[hidden, width]`
/// and no bias. `hidden` is any number, as in published models, not a multiple of the
/// width.
struct SwiGlu {
    hidden: usize,
}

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

impl Layer for SwiGlu {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = float_input(inputs, INPUT, 1)?;
        width(INPUT, input)?;
        Ok(single_output(input.clone()))
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let width = width(INPUT, float_input(inputs, INPUT, 1)?)?;
        Ok(vec![
            matrix("gate", width, self.hidden),
            matrix("up", width, self.hidden),
            matrix("down", self.hidden, width),
        ])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let params = call.params;
        let mut guard = Guard::new(ops);
        let input = guard.enter(ops, call.inputs.get(INPUT)?)?;
        let gate = affine(ops, input, params.get("gate")?, None)?;
        let up = affine(ops, input, params.get("up")?, None)?;
        let gate = guard.enter(ops, gate)?;
        let up = guard.enter(ops, up)?;
        let opened = ops.sigmoid(gate)?;
        let activated = ops.mul(gate, opened)?;
        let gated = ops.mul(activated, up)?;
        // The product of two finite features can leave the range of `f32`.
        let gated = guard.enter(ops, gated)?;
        let result = affine(ops, gated, params.get("down")?, None)?;
        Ok(Tensors::one(OUTPUT, guard.leave(ops, result)?))
    }

    /// Both widenings of every position, `silu` of the first times the second, and the
    /// narrowing, in `f64`.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        let computed = (|| {
            let (shape, input) = reference::floats(inputs, INPUT)?;
            let (_, width) = reference::lines(shape, input.len())?;
            let hidden = self.hidden;
            let (gate, _) = product_params(params, "gate", None, width, hidden)?;
            let (up, _) = product_params(params, "up", None, width, hidden)?;
            let (down, _) = product_params(params, "down", None, hidden, width)?;
            let input = reference::exact(input);
            let gates = reference::affine(&input, width, gate, hidden, None);
            let widened = reference::affine(&input, width, up, hidden, None);
            let gated: Vec<Bound> = gates
                .iter()
                .zip(widened)
                .map(|(gate, feature)| gate.mul(gate.sigmoid()).mul(feature))
                .collect();
            Ok(reference::affine(&gated, hidden, down, width, None))
        })();
        reference::answer(OUTPUT, computed)
    }
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let spec = BlockSpec {
        params: vec![ParamSpec::required(
            "hidden",
            ParamKind::Int,
            "How many features the layer has inside. Published models state it as \
             intermediate_size.",
        )],
        inputs: vec![InputSpec::wired(INPUT, "Features, one row per position.")],
        outputs: vec![OutputSpec::new(OUTPUT, "Features of the same width.")],
        ..BlockSpec::native(
            "std.swiglu",
            BlockKind::Layer,
            "Gated feed-forward",
            "Lets every position think on its own, as in Llama-style models: widens the \
             features twice, lets one widening open or close the other (SiLU gate) and \
             narrows them again.",
        )
    };
    vec![Block {
        spec,
        example: example::case(
            &[("hidden", ParamValue::Int(6))],
            &[(INPUT, example::features(4))],
        ),
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(SwiGlu {
                hidden: params.size("hidden")?,
            }))
        }),
    }]
}
