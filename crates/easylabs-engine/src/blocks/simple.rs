//! `std.gelu` and `std.add`: layers without trainable tensors.

use super::{
    example,
    reference::{self, Bound},
    shapes::{INPUT, OUTPUT, float_input, single_output},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Expected, Forward, HostTensor,
    InputSpec, Layer, Ops, OutputSpec, ParamDecl, PortTypes, Tensors, shape,
};
use easylabs_ir::{DType, TensorType};
use std::collections::BTreeMap;

/// Bends every feature with the Gaussian error linear unit.
struct Gelu;

impl Layer for Gelu {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(single_output(float_input(inputs, INPUT, 0)?.clone()))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        Ok(Tensors::one(OUTPUT, ops.gelu(call.inputs.get(INPUT)?)?))
    }

    /// `x (1 + erf(x / sqrt 2)) / 2` for every element, in `f64`.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        let computed = reference::floats(inputs, INPUT).map(|(_, values)| {
            values
                .iter()
                .map(|x| reference::gelu(Bound::exact(*x)))
                .collect()
        });
        reference::answer(OUTPUT, computed)
    }
}

/// The names of the two inputs of [`Add`].
const TERMS: [&str; 2] = ["a", "b"];

/// Adds two tensors element by element; this is how a residual connection is closed.
struct Add;

impl Layer for Add {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let one = float_input(inputs, TERMS[0], 0)?;
        let other = float_input(inputs, TERMS[1], 0)?;
        Ok(single_output(TensorType {
            dtype: DType::F32,
            shape: shape::broadcast(&one.shape, &other.shape)?,
        }))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let sum = ops.add(call.inputs.get(TERMS[0])?, call.inputs.get(TERMS[1])?)?;
        Ok(Tensors::one(OUTPUT, sum))
    }

    /// The sum of the two tensors, element by element where they broadcast.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        let computed = (|| {
            let (one_shape, one) = reference::floats(inputs, TERMS[0])?;
            let (other_shape, other) = reference::floats(inputs, TERMS[1])?;
            let (_, places) = reference::broadcast(one_shape, other_shape)?;
            reference::sized(TERMS[0], one, one_shape.iter().product())?;
            reference::sized(TERMS[1], other, other_shape.iter().product())?;
            Ok(places
                .iter()
                .map(|(a, b)| Bound::exact(one[*a]).add(Bound::exact(other[*b])))
                .collect())
        })();
        reference::answer(OUTPUT, computed)
    }
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let gelu = Block {
        spec: BlockSpec {
            inputs: vec![InputSpec::wired(INPUT, "Any features.")],
            outputs: vec![OutputSpec::new(OUTPUT, "The bent features, same shape.")],
            ..BlockSpec::native(
                "std.gelu",
                BlockKind::Layer,
                "GELU",
                "A smooth bend: lets positive values through and damps negative ones. \
                 Without such a bend, stacked layers would collapse into one.",
            )
        },
        example: example::case(&[], &[(INPUT, example::features(4))]),
        factory: BlockFactory::layer(|_| Ok(Box::new(Gelu))),
    };
    let add = Block {
        spec: BlockSpec {
            inputs: vec![
                InputSpec::wired(TERMS[0], "The first tensor."),
                InputSpec::wired(
                    TERMS[1],
                    "The second tensor, of a shape that fits the first.",
                ),
            ],
            outputs: vec![OutputSpec::new(OUTPUT, "The sum, element by element.")],
            ..BlockSpec::native(
                "std.add",
                BlockKind::Layer,
                "Add",
                "Adds two tensors. Used to lead the input of a layer around it and add it \
                 back, which keeps deep models trainable.",
            )
        },
        example: example::case(
            &[],
            &[
                (TERMS[0], example::features(4)),
                (TERMS[1], example::features(4)),
            ],
        ),
        factory: BlockFactory::layer(|_| Ok(Box::new(Add))),
    };
    vec![gelu, add]
}
