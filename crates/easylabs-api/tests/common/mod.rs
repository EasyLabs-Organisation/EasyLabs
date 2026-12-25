//! Blocks and helpers shared by the integration tests.
#![allow(dead_code)]

pub mod recording;
pub mod rogues;

use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, ExampleInput, Expected,
    Forward, HostTensor, HostValues, Init, InputSpec, LOGITS, Layer, Loss, Metric, Ops, Optimizer,
    OutputSpec, PARAMETER, PREDICTION, ParamDecl, ParamGroup, ParamKind, ParamSpec, ParamStep,
    Params, PortTypes, Registry, Sampler, Schedule, SchedulePoint, StepInfo, TARGET, TensorHandle,
    Tensors, port_type, shape,
};
use easylabs_ir::{DType, Dim, Hardware, Limits, ParamValue, SafetyProfile, TensorType};
use std::collections::BTreeMap;

/// The limits of the learning profile on a machine with 16 GiB of memory.
pub fn learning_limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
}

/// A named length.
pub fn named(name: &str) -> Dim {
    Dim::Symbol(name.to_owned())
}

/// The type of a tensor of floating point numbers.
pub fn floats(shape: &[Dim]) -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: shape.to_vec(),
    }
}

/// The type of a tensor of whole numbers.
pub fn whole_numbers(shape: &[Dim]) -> TensorType {
    TensorType {
        dtype: DType::I64,
        shape: shape.to_vec(),
    }
}

/// An example tensor with probe values from `low` up to `high`.
pub fn example_input(tensor_type: TensorType, low: f32, high: f32) -> ExampleInput {
    ExampleInput {
        tensor_type,
        low,
        high,
    }
}

/// An example with these tensors, a batch of 3 and a sequence of 2.
pub fn example(inputs: &[(&str, ExampleInput)]) -> CheckCase {
    CheckCase {
        inputs: inputs
            .iter()
            .map(|(name, input)| ((*name).to_owned(), input.clone()))
            .collect(),
        sizes: BTreeMap::from([("batch".to_owned(), 3), ("seq".to_owned(), 2)]),
        steps: 4,
        learning_rate: 0.1,
        ..CheckCase::default()
    }
}

/// Parameter values by name.
pub fn values(pairs: &[(&str, ParamValue)]) -> BTreeMap<String, ParamValue> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect()
}

/// `test.ids`: hands the batch field `ids` into the graph.
pub struct InputIds;

impl Layer for InputIds {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let ids = port_type(inputs, "ids")?;
        if ids.dtype != DType::I64 {
            return Err(BlockError::Input {
                input: "ids".to_owned(),
                reason: format!("holds {} values, token ids are whole numbers", ids.dtype),
            });
        }
        Ok(PortTypes::from([("out".to_owned(), ids.clone())]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, _ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        Ok(Tensors::one("out", call.inputs.get("ids")?))
    }
}

pub fn input_ids_block() -> Block {
    Block {
        spec: BlockSpec {
            inputs: vec![InputSpec::fed("ids", "The token ids of the batch.")],
            outputs: vec![OutputSpec::new("out", "The token ids.")],
            ..BlockSpec::native(
                "test.ids",
                BlockKind::Layer,
                "Token ids",
                "Reads the token ids.",
            )
        },
        example: example(&[(
            "ids",
            example_input(whole_numbers(&[named("batch"), named("seq")]), 0.0, 8.0),
        )]),
        factory: BlockFactory::layer(|_| Ok(Box::new(InputIds))),
    }
}

/// `test.embedding`: one trainable row of `dim` numbers per token id.
pub struct Embedding {
    vocab: usize,
    dim: usize,
}

impl Layer for Embedding {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let ids = port_type(inputs, "ids")?;
        if ids.dtype != DType::I64 {
            return Err(BlockError::Input {
                input: "ids".to_owned(),
                reason: format!("holds {} values, token ids are whole numbers", ids.dtype),
            });
        }
        let mut shape = ids.shape.clone();
        shape.push(Dim::Fixed(self.dim));
        Ok(PortTypes::from([("out".to_owned(), floats(&shape))]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(vec![ParamDecl {
            name: "table".to_owned(),
            shape: vec![self.vocab, self.dim],
            init: Init::Uniform { bound: 0.5 },
            group: ParamGroup::Embedding,
        }])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let ids = call.inputs.get("ids")?;
        let mut shape = ops.shape(ids)?;
        let flat = ops.reshape(ids, &[shape.iter().product()])?;
        let rows = ops.select(call.params.get("table")?, 0, flat)?;
        shape.push(self.dim);
        Ok(Tensors::one("out", ops.reshape(rows, &shape)?))
    }
}

pub fn embedding_block() -> Block {
    Block {
        spec: BlockSpec {
            params: vec![
                ParamSpec::required("vocab", ParamKind::Int, "The number of tokens."),
                ParamSpec::required("dim", ParamKind::Int, "The numbers per token."),
            ],
            inputs: vec![InputSpec::wired("ids", "The token ids.")],
            outputs: vec![OutputSpec::new("out", "One row per token.")],
            ..BlockSpec::native(
                "test.embedding",
                BlockKind::Layer,
                "Embedding",
                "Looks up a trainable row for every token.",
            )
        },
        example: CheckCase {
            params: values(&[("vocab", ParamValue::Int(8)), ("dim", ParamValue::Int(4))]),
            ..example(&[(
                "ids",
                example_input(whole_numbers(&[named("batch"), named("seq")]), 0.0, 8.0),
            )])
        },
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(Embedding {
                vocab: params.size("vocab")?,
                dim: params.size("dim")?,
            }))
        }),
    }
}

/// `test.scale`: multiplies the last axis by a trainable factor per feature and adds a
/// constant offset.
pub struct Scale {
    width: usize,
    offset: f32,
}

impl Scale {
    fn build(params: &Params) -> Result<Box<dyn Layer>, BlockError> {
        Ok(Box::new(Self {
            width: params.size("width")?,
            offset: params.float("offset")? as f32,
        }))
    }
}

impl Layer for Scale {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let x = port_type(inputs, "x")?;
        if x.dtype != DType::F32 || x.shape.last() != Some(&Dim::Fixed(self.width)) {
            return Err(BlockError::Input {
                input: "x".to_owned(),
                reason: format!(
                    "is {x}, its last axis has to hold {} f32 values",
                    self.width
                ),
            });
        }
        Ok(PortTypes::from([("out".to_owned(), x.clone())]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(vec![ParamDecl {
            name: "factor".to_owned(),
            shape: vec![self.width],
            init: Init::Constant(1.0),
            group: ParamGroup::Gain,
        }])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let scaled = ops.mul(call.inputs.get("x")?, call.params.get("factor")?)?;
        Ok(Tensors::one("out", ops.add_scalar(scaled, self.offset)?))
    }
}

pub fn scale_block() -> Block {
    Block {
        spec: BlockSpec {
            params: vec![
                ParamSpec::required("width", ParamKind::Int, "The length of the last axis."),
                ParamSpec::optional(
                    "offset",
                    ParamKind::Float,
                    ParamValue::Float(0.0),
                    "A constant added to every value.",
                )
                .advanced(),
            ],
            inputs: vec![InputSpec::wired("x", "The values to scale.")],
            outputs: vec![OutputSpec::new("out", "The scaled values.")],
            ..BlockSpec::native(
                "test.scale",
                BlockKind::Layer,
                "Scale",
                "Multiplies every feature by a trainable factor.",
            )
        },
        example: CheckCase {
            params: values(&[("width", ParamValue::Int(4))]),
            ..example(&[(
                "x",
                example_input(floats(&[named("batch"), Dim::Fixed(4)]), -1.0, 1.0),
            )])
        },
        factory: BlockFactory::layer(Scale::build),
    }
}

/// `test.add`: the sum of two inputs, with broadcasting.
pub struct Add;

impl Layer for Add {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let (a, b) = (port_type(inputs, "a")?, port_type(inputs, "b")?);
        let combined = shape::broadcast(&a.shape, &b.shape)?;
        Ok(PortTypes::from([("out".to_owned(), floats(&combined))]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let sum = ops.add(call.inputs.get("a")?, call.inputs.get("b")?)?;
        Ok(Tensors::one("out", sum))
    }
}

pub fn add_block() -> Block {
    let operand = || example_input(floats(&[named("batch"), Dim::Fixed(4)]), -1.0, 1.0);
    Block {
        spec: BlockSpec {
            inputs: vec![
                InputSpec::wired("a", "The first summand."),
                InputSpec::wired("b", "The second summand."),
            ],
            outputs: vec![OutputSpec::new("out", "The sum.")],
            ..BlockSpec::native("test.add", BlockKind::Layer, "Add", "Adds two tensors.")
        },
        example: example(&[("a", operand()), ("b", operand())]),
        factory: BlockFactory::layer(|_| Ok(Box::new(Add))),
    }
}

/// What a [`function_block`] computes from its input.
pub type Function = fn(&mut dyn Ops, TensorHandle) -> Result<TensorHandle, BlockError>;

/// A layer without trainable tensors that announces an output of the type of its input
/// and returns whatever its function computes.
struct FunctionLayer(Function);

impl Layer for FunctionLayer {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, "x")?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        Ok(Tensors::one("out", (self.0)(ops, call.inputs.get("x")?)?))
    }
}

/// A layer block `id` with one input `x` of shape `[batch, 4]` and one output `out`.
pub fn function_block(id: &str, function: Function) -> Block {
    Block {
        spec: BlockSpec {
            inputs: vec![InputSpec::wired("x", "The input.")],
            outputs: vec![OutputSpec::new("out", "The result.")],
            ..BlockSpec::native(id, BlockKind::Layer, "Function", "Applies a function.")
        },
        example: example(&[(
            "x",
            example_input(floats(&[named("batch"), Dim::Fixed(4)]), -1.0, 1.0),
        )]),
        factory: BlockFactory::layer(move |_| Ok(Box::new(FunctionLayer(function)))),
    }
}

/// `test.mse`: the mean of the squared differences.
pub struct MeanSquaredError;

impl Loss for MeanSquaredError {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        if prediction != target {
            return Err(BlockError::Invalid {
                reason: format!("the prediction is {prediction}, the target is {target}"),
            });
        }
        Ok(())
    }

    fn loss(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        let difference = ops.sub(prediction, target)?;
        let squares = ops.square(difference)?;
        Ok(ops.mean(squares)?)
    }

    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        Some(Ok(mean_of_terms(prediction, target, |one, other| {
            (one - other) * (one - other)
        })))
    }
}

/// The example of a block that compares a prediction of shape `[batch, 4]` to a target.
pub fn comparison_example() -> CheckCase {
    let operand = || example_input(floats(&[named("batch"), Dim::Fixed(4)]), -1.0, 1.0);
    example(&[(PREDICTION, operand()), (TARGET, operand())])
}

pub fn mse_block() -> Block {
    Block {
        spec: BlockSpec::native(
            "test.mse",
            BlockKind::Loss,
            "Mean squared error",
            "The mean of the squared differences.",
        ),
        example: comparison_example(),
        factory: BlockFactory::loss(|_| Ok(Box::new(MeanSquaredError))),
    }
}

/// `test.mean_abs`: the mean distance between prediction and target.
pub struct MeanAbsoluteError;

impl Metric for MeanAbsoluteError {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        MeanSquaredError.accepts(prediction, target)
    }

    fn measure(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        let difference = ops.sub(prediction, target)?;
        let distance = ops.abs(difference)?;
        Ok(ops.mean(distance)?)
    }

    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        Some(Ok(mean_of_terms(prediction, target, |one, other| {
            (one - other).abs()
        })))
    }
}

pub fn mean_abs_block() -> Block {
    Block {
        spec: BlockSpec::native(
            "test.mean_abs",
            BlockKind::Metric,
            "Mean absolute error",
            "The mean distance between prediction and target.",
        ),
        example: comparison_example(),
        factory: BlockFactory::metric(|_| Ok(Box::new(MeanAbsoluteError))),
    }
}

/// `test.momentum`: gradient descent with a velocity it keeps from step to step.
pub struct Momentum {
    momentum: f32,
}

impl Optimizer for Momentum {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        let key = format!("{}/velocity", param.name);
        let velocity = match ops.state(&key)? {
            Some(velocity) => {
                let kept = ops.mul_scalar(velocity, self.momentum)?;
                ops.add(kept, param.gradient)?
            }
            None => param.gradient,
        };
        ops.set_state(&key, velocity)?;
        let change = ops.mul_scalar(velocity, info.learning_rate)?;
        Ok(ops.sub(param.value, change)?)
    }
}

/// The example of an optimizer: a tensor of shape `[2, 3]`, 4 steps at a rate of 0.1.
pub fn optimizer_example() -> CheckCase {
    example(&[(
        PARAMETER,
        example_input(floats(&[Dim::Fixed(2), Dim::Fixed(3)]), -1.0, 1.0),
    )])
}

pub fn momentum_block() -> Block {
    Block {
        spec: BlockSpec {
            params: vec![ParamSpec::optional(
                "momentum",
                ParamKind::Float,
                ParamValue::Float(0.9),
                "How much of the velocity is kept.",
            )],
            ..BlockSpec::native(
                "test.momentum",
                BlockKind::Optimizer,
                "Momentum",
                "Gradient descent with a velocity.",
            )
        },
        example: optimizer_example(),
        factory: BlockFactory::optimizer(|params| {
            let momentum = params.float("momentum")? as f32;
            if !(0.0..1.0).contains(&momentum) {
                return Err(BlockError::Param {
                    param: "momentum".to_owned(),
                    reason: format!("is {momentum}, a number from 0 up to 1 is needed"),
                });
            }
            Ok(Box::new(Momentum { momentum }))
        }),
    }
}

/// `test.constant`: the same learning rate at every step.
pub struct Constant {
    rate: f32,
}

impl Schedule for Constant {
    fn learning_rate(
        &mut self,
        _ops: &mut dyn Ops,
        _at: &SchedulePoint,
    ) -> Result<f32, BlockError> {
        Ok(self.rate)
    }

    fn reference(&self, _at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        Some(Ok(Expected::single(f64::from(self.rate), 0.0)))
    }
}

pub fn constant_block() -> Block {
    Block {
        spec: BlockSpec {
            params: vec![ParamSpec::required(
                "rate",
                ParamKind::Float,
                "The learning rate.",
            )],
            ..BlockSpec::native(
                "test.constant",
                BlockKind::Schedule,
                "Constant",
                "The same learning rate at every step.",
            )
        },
        example: CheckCase {
            params: values(&[("rate", ParamValue::Float(0.5))]),
            ..example(&[])
        },
        factory: BlockFactory::schedule(|params| {
            Ok(Box::new(Constant {
                rate: params.float("rate")? as f32,
            }))
        }),
    }
}

/// `test.greedy`: the token with the highest score.
pub struct Greedy;

impl Sampler for Greedy {
    fn sample(
        &mut self,
        ops: &mut dyn Ops,
        logits: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        let mut shape = ops.shape(logits)?;
        let Some(_vocabulary) = shape.pop() else {
            return Err(BlockError::Invalid {
                reason: "the scores have no axis".to_owned(),
            });
        };
        let best = ops.argmax(logits, shape.len())?;
        Ok(ops.reshape(best, &shape)?)
    }
}

/// The example of a sampler: scores of shape `[batch, 5]`.
pub fn sampler_example() -> CheckCase {
    example(&[(
        LOGITS,
        example_input(floats(&[named("batch"), Dim::Fixed(5)]), -2.0, 2.0),
    )])
}

pub fn greedy_block() -> Block {
    Block {
        spec: BlockSpec::native(
            "test.greedy",
            BlockKind::Sampler,
            "Greedy",
            "Chooses the token with the highest score.",
        ),
        example: sampler_example(),
        factory: BlockFactory::sampler(|_| Ok(Box::new(Greedy))),
    }
}

/// A registry with one sound block of every kind.
pub fn registry() -> Registry {
    let mut registry = Registry::new();
    for block in [
        input_ids_block(),
        embedding_block(),
        scale_block(),
        add_block(),
        mse_block(),
        mean_abs_block(),
        momentum_block(),
        constant_block(),
        greedy_block(),
    ] {
        registry.register(block).unwrap();
    }
    registry
}

/// Fresh reference tensor operations, which cannot derive.
pub fn reference_ops(seed: u64) -> Result<Box<dyn Ops>, easylabs_api::OpsError> {
    Ok(Box::new(easylabs_api::RefOps::new(seed)))
}

/// Fresh tensor operations of the test double, which can derive.
pub fn deriving_ops(seed: u64) -> Result<Box<dyn Ops>, easylabs_api::OpsError> {
    Ok(Box::new(recording::RecordingOps::new(seed)))
}

/// The elements of a host tensor as `f64`.
pub fn host_values(tensor: &HostTensor) -> Vec<f64> {
    match tensor.values() {
        HostValues::F32(values) => values.iter().map(|value| f64::from(*value)).collect(),
        HostValues::I64(values) => values.iter().map(|value| *value as f64).collect(),
    }
}

/// The reference of a loss or metric that claims the mean of `term` over the elements of
/// prediction and target, computed in `f64`. The allowance covers the rounding of `f32`:
/// a few roundings per term and one per term of the sum, relative to the mean size of the
/// terms, and the smallest normal `f32` for a mean of 0.
pub fn mean_of_terms(
    prediction: &HostTensor,
    target: &HostTensor,
    term: impl Fn(f64, f64) -> f64,
) -> Expected {
    let terms: Vec<f64> = host_values(prediction)
        .into_iter()
        .zip(host_values(target))
        .map(|(one, other)| term(one, other))
        .collect();
    let count = terms.len() as f64;
    let mean = terms.iter().sum::<f64>() / count;
    let size = terms.iter().map(|term| term.abs()).sum::<f64>() / count;
    let rounding = (count + 8.0) * f64::from(f32::EPSILON);
    Expected::single(mean, rounding * size + f64::from(f32::MIN_POSITIVE))
}
