//! What a block gives on a device, as plain numbers: its outputs and the gradient of their
//! weighted sum, the tensor an optimizer leaves after each step, the learning rates of a
//! schedule. A block that gives the same numbers on two devices computes the same on both.

use easylabs_api::{
    Block, BlockError, BlockFactory, Forward, Generator, HostTensor, Ops, PARAMETER, PREDICTION,
    ParamGroup, ParamStep, PortTypes, SchedulePoint, StepInfo, TARGET, TensorHandle, Tensors,
    shape,
};
use easylabs_ir::DType;
use std::collections::BTreeMap;

/// How far a number may lie from the one of the other device, as a share of the largest
/// number beside it. Rounding makes up about a millionth; the functions of a graphics card,
/// such as the exponential, are a little coarser than those of a processor.
const SHARE: f64 = 1e-4;

/// The numbers of one tensor, under the name a difference is reported with.
#[derive(Debug, Clone, PartialEq)]
struct Numbers {
    name: String,
    /// Whether they are whole numbers or truth values, which have to be the same.
    whole: bool,
    values: Vec<f64>,
}

impl Numbers {
    fn read(name: String, tensor: TensorHandle, ops: &mut dyn Ops) -> Result<Self, BlockError> {
        let whole = ops.dtype(tensor)? != DType::F32;
        let values = if whole {
            let read = ops.read_i64(tensor)?;
            read.into_iter().map(|value| value as f64).collect()
        } else {
            ops.read(tensor)?.into_iter().map(f64::from).collect()
        };
        Ok(Self {
            name,
            whole,
            values,
        })
    }

    /// The largest number, without its sign.
    fn size(&self) -> f64 {
        self.values
            .iter()
            .fold(0.0, |largest: f64, value| largest.max(value.abs()))
    }
}

/// The size of the largest floating point number of all tensors.
fn largest(tensors: &[Numbers]) -> f64 {
    let floating = tensors.iter().filter(|tensor| !tensor.whole);
    floating.map(Numbers::size).fold(0.0, f64::max)
}

/// Everything one run of a block gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    /// The outputs, the tensor after each step, or the learning rates.
    values: Vec<Numbers>,
    /// The gradient for every floating point input and every trainable tensor.
    gradients: Vec<Numbers>,
}

impl Run {
    /// Holds this run to the one of another device: the same tensors with the same number of
    /// values, every whole number the same, and every other one within [`SHARE`] of the
    /// largest of its tensor. A tensor whose numbers cancel out holds little more than
    /// rounding; it is held to a hundredth of the largest number of all tensors.
    ///
    /// Returns the largest difference as such a share, or the first number that is too far off.
    pub fn compare(&self, expected: &Self) -> Result<f64, String> {
        let values = compared(&self.values, &expected.values)?;
        Ok(values.max(compared(&self.gradients, &expected.gradients)?))
    }

    /// How many numbers there are.
    pub fn count(&self) -> usize {
        let numbers = self.values.iter().chain(&self.gradients);
        numbers.map(|tensor| tensor.values.len()).sum()
    }

    /// Moves the number `place`, counted through all tensors, by a hundredth of the largest
    /// one, or a whole number by 1.
    pub fn disturb(&mut self, mut place: usize) {
        for tensors in [&mut self.values, &mut self.gradients] {
            let step = largest(tensors) / 100.0 + f64::MIN_POSITIVE;
            for tensor in tensors {
                if let Some(value) = tensor.values.get_mut(place) {
                    *value += if tensor.whole { 1.0 } else { step };
                    return;
                }
                place -= tensor.values.len();
            }
        }
        panic!("the run holds {place} numbers too few");
    }
}

fn compared(found: &[Numbers], expected: &[Numbers]) -> Result<f64, String> {
    let described = |tensors: &[Numbers]| -> Vec<(String, bool, usize)> {
        let describe = |tensor: &Numbers| (tensor.name.clone(), tensor.whole, tensor.values.len());
        tensors.iter().map(describe).collect()
    };
    if described(found) != described(expected) {
        return Err(format!(
            "it gives {:?} instead of {:?}",
            described(found),
            described(expected)
        ));
    }
    let of_all = largest(expected);
    let mut furthest = 0.0_f64;
    for (found, expected) in found.iter().zip(expected) {
        let scale = expected.size().max(of_all / 100.0);
        let allowed = if expected.whole { 0.0 } else { SHARE * scale };
        for (place, (value, wanted)) in found.values.iter().zip(&expected.values).enumerate() {
            let difference = (value - wanted).abs();
            // What is no number is within no distance.
            let close = difference <= allowed;
            if !close {
                return Err(format!(
                    "{}, element {place}: {value} instead of {wanted}",
                    found.name
                ));
            }
            if scale > 0.0 {
                furthest = furthest.max(difference / scale);
            }
        }
    }
    Ok(furthest)
}

/// The named lengths of the block's example, and each of them once at 1 and once at one more,
/// one name at a time.
pub fn lengths(block: &Block) -> Vec<BTreeMap<String, usize>> {
    let example = &block.example.sizes;
    let mut all = vec![example.clone()];
    for (name, length) in example {
        for other in [1, length + 1] {
            if other != *length {
                let mut sizes = example.clone();
                sizes.insert(name.clone(), other);
                all.push(sizes);
            }
        }
    }
    all
}

/// Runs `block` with the parameters of its example, at the named lengths `sizes` and with
/// numbers drawn from `seed`, with `ops`.
pub fn run_block(
    block: &Block,
    sizes: &BTreeMap<String, usize>,
    seed: u64,
    ops: &mut dyn Ops,
) -> Result<Run, BlockError> {
    let inputs = drawn_inputs(block, sizes, seed);
    match &block.factory {
        BlockFactory::Layer(_) => layer(block, &inputs, seed, ops),
        BlockFactory::Loss(_) => loss(block, &inputs, ops),
        BlockFactory::Optimizer(_) => optimizer(block, &inputs, ops),
        BlockFactory::Schedule(_) => schedule(block, ops),
        BlockFactory::Metric(_) | BlockFactory::Sampler(_) => {
            panic!("{}: this kind of block is not compared yet", block.spec.id)
        }
    }
}

/// Values for every tensor of the example, from the range it states.
fn drawn_inputs(
    block: &Block,
    sizes: &BTreeMap<String, usize>,
    seed: u64,
) -> BTreeMap<String, HostTensor> {
    let drawn = block.example.inputs.iter().map(|(name, input)| {
        let shape = shape::resolve(&input.tensor_type.shape, sizes).unwrap();
        let count: usize = shape.iter().product();
        let mut generator = Generator::for_name(seed, &format!("{}/{name}", block.spec.id));
        let tensor = match input.tensor_type.dtype {
            DType::F32 => {
                let values = (0..count).map(|_| generator.uniform(input.low, input.high));
                HostTensor::f32(shape, values.collect())
            }
            DType::I64 => {
                let first = input.low.ceil() as i64;
                let span = (input.high.ceil() as i64).abs_diff(first).max(1);
                let values =
                    (0..count).map(|_| first.saturating_add_unsigned(generator.next_u64() % span));
                HostTensor::i64(shape, values.collect())
            }
            DType::Bool => panic!("{}: truth values are not drawn yet", block.spec.id),
        };
        (name.clone(), tensor.unwrap())
    });
    drawn.collect()
}

/// The tensors a run is derived by, each with the name of its gradient.
#[derive(Default)]
struct Watched(Vec<(String, TensorHandle)>);

impl Watched {
    /// Hands `tensor` to `ops`, as a starting point for derivatives if it holds floating point
    /// numbers.
    fn hand_over(
        &mut self,
        name: &str,
        tensor: &HostTensor,
        ops: &mut dyn Ops,
    ) -> Result<TensorHandle, BlockError> {
        let given = ops.tensor(tensor)?;
        if tensor.dtype() != DType::F32 {
            return Ok(given);
        }
        let watched = ops.watch(given)?;
        self.0
            .push((format!("the gradient for \"{name}\""), watched));
        Ok(watched)
    }

    /// The gradients of `of`.
    fn gradients(self, of: TensorHandle, ops: &mut dyn Ops) -> Result<Vec<Numbers>, BlockError> {
        if self.0.is_empty() {
            return Ok(Vec::new());
        }
        let tensors: Vec<TensorHandle> = self.0.iter().map(|(_, tensor)| *tensor).collect();
        let gradients = ops.gradients(of, &tensors)?;
        let named = self.0.into_iter().zip(gradients);
        named
            .map(|((name, _), gradient)| Numbers::read(name, gradient, ops))
            .collect()
    }
}

/// A layer, evaluated and trained, and the gradients of the sum of its outputs, each number
/// weighted at random so that none can stand in for another.
fn layer(
    block: &Block,
    inputs: &BTreeMap<String, HostTensor>,
    seed: u64,
    ops: &mut dyn Ops,
) -> Result<Run, BlockError> {
    let stated = block.example.inputs.iter();
    let types: PortTypes = stated
        .map(|(name, input)| (name.clone(), input.tensor_type.clone()))
        .collect();
    let mut layer = block.build_layer(&block.example.params).unwrap();
    let outputs = layer.infer(&types)?;
    let mut watched = Watched::default();
    let mut given = Tensors::new();
    for (name, tensor) in inputs {
        given.insert(name, watched.hand_over(name, tensor, ops)?);
    }
    let mut trainable = Tensors::new();
    for declared in layer.declare_params(&types)? {
        // Beside its initial values, where a tensor of zeros would hide what it is used for.
        let name = &declared.name;
        let mut noise = Generator::for_name(seed, &format!("{}/{name}/noise", block.spec.id));
        let mut values = declared.initial_values(seed, name)?;
        for value in &mut values {
            *value += noise.uniform(-0.1, 0.1);
        }
        let tensor = HostTensor::f32(declared.shape.clone(), values)?;
        trainable.insert(name, watched.hand_over(name, &tensor, ops)?);
    }

    let mut run = Run::default();
    let mut total = ops.scalar(0.0)?;
    for (training, mode) in [(false, "evaluated"), (true, "trained")] {
        let call = Forward {
            inputs: &given,
            params: &trainable,
            training,
        };
        let produced = layer.forward(ops, &call)?;
        for name in outputs.keys() {
            let output = produced.get(name)?;
            let reported = format!("the output \"{name}\" when {mode}");
            run.values.push(Numbers::read(reported, output, ops)?);
            if training && ops.dtype(output)? == DType::F32 {
                let shape = ops.shape(output)?;
                let count: usize = shape.iter().product();
                let mut generator = Generator::for_name(seed, &format!("{name}/weights"));
                let weights: Vec<f32> = (0..count).map(|_| generator.uniform(-1.0, 1.0)).collect();
                let weights = ops.tensor_f32(&shape, &weights)?;
                let weighted = ops.mul(output, weights)?;
                let sum = ops.sum(weighted)?;
                total = ops.add(total, sum)?;
            }
        }
    }
    run.gradients = watched.gradients(total, ops)?;
    Ok(run)
}

/// A loss and its gradients.
fn loss(
    block: &Block,
    inputs: &BTreeMap<String, HostTensor>,
    ops: &mut dyn Ops,
) -> Result<Run, BlockError> {
    let mut loss = block.build_loss(&block.example.params).unwrap();
    let mut watched = Watched::default();
    let prediction = watched.hand_over(PREDICTION, &inputs[PREDICTION], ops)?;
    let target = watched.hand_over(TARGET, &inputs[TARGET], ops)?;
    let value = loss.loss(ops, prediction, target)?;
    Ok(Run {
        values: vec![Numbers::read("the loss".to_owned(), value, ops)?],
        gradients: watched.gradients(value, ops)?,
    })
}

/// The tensor of the example after each step of an optimizer, once as a matrix and once as a
/// bias, which some rules treat differently. What is made small is half the sum of the
/// squares, so the gradient is the tensor itself.
fn optimizer(
    block: &Block,
    inputs: &BTreeMap<String, HostTensor>,
    ops: &mut dyn Ops,
) -> Result<Run, BlockError> {
    let mut optimizer = block.build_optimizer(&block.example.params).unwrap();
    let start = ops.tensor(&inputs[PARAMETER])?;
    let mut tensors = vec![start; 2];
    let mut run = Run::default();
    for step in 0..block.example.steps {
        let info = StepInfo {
            step,
            learning_rate: block.example.learning_rate,
        };
        let uses = [("weight", ParamGroup::Weight), ("bias", ParamGroup::Bias)];
        let steps: Vec<ParamStep<'_>> = uses
            .iter()
            .zip(&tensors)
            .map(|((name, group), tensor)| ParamStep {
                name,
                group: *group,
                value: *tensor,
                gradient: *tensor,
            })
            .collect();
        tensors = optimizer.step_all(ops, &steps, &info, &mut |_, _| {
            Err(BlockError::Unsupported {
                what: "a second evaluation of the loss".to_owned(),
            })
        })?;
        for ((name, _), tensor) in uses.iter().zip(&tensors) {
            let reported = format!("the {name} after step {step}");
            run.values.push(Numbers::read(reported, *tensor, ops)?);
        }
    }
    Ok(run)
}

/// The learning rates of a run as long as the example.
fn schedule(block: &Block, ops: &mut dyn Ops) -> Result<Run, BlockError> {
    let mut schedule = block.build_schedule(&block.example.params).unwrap();
    let total_steps = block.example.steps;
    let mut values = Vec::new();
    for step in 0..total_steps {
        let at = SchedulePoint { step, total_steps };
        values.push(f64::from(schedule.learning_rate(ops, &at)?));
    }
    Ok(Run {
        values: vec![Numbers {
            name: "the learning rate".to_owned(),
            whole: false,
            values,
        }],
        gradients: Vec::new(),
    })
}
