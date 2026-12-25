//! Wrong variants of every standard layer, made by machine: each layer with its derivative
//! scaled, negated or cut, with a component or a trainable tensor left out of it, with its
//! values moved or scaled, or wrong only for some batches, calls or sizes of its values.
//! Each variant is checked with its inputs moved by 0, ±1, ±300 and ±10^6 and scaled down
//! to 10^-6, next to the right layer under the same moves. The test counts, per kind of
//! fault and per move, how often the check refuses, accepts only as consistent, or accepts
//! as verified, and holds the counts to what the check promises.
//!
//! A variant accepted as verified is a miss where its fault could show in what the check
//! compared: in a value, in the derivative of an instance that ran before, or in the slopes
//! around a point. A point the check gave up and replaced says nothing about a slope, and
//! neither does a slope that is off by less than the outputs can show in `f32` over the
//! longest way the check moves a number: next to 300, a softmax can leave a weight a
//! derivative of 10^-20. No layer has that excuse with its inputs not moved: there no fault
//! the check promises to catch may be accepted as verified, whether it could show or not.
//!
//! Every layer has a test of its own for every move, so that they run side by side and a
//! part of them can be run by name. Run with `--nocapture` to see the table of each;
//! [`the_whole_table_of_wrong_variants`] makes one of all.

mod common;

use common::say;
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, CheckSettings, Comparison, Expected, Forward,
    Generator, HostTensor, HostValues, Layer, Ops, OpsError, ParamDecl, PortTypes, Registry,
    TensorHandle, Tensors, check_block,
};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{DType, DeviceChoice};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

fn cpu_ops(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    BurnEngine::new().ops(DeviceChoice::Cpu, seed)
}

/// What is wrong with a variant.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fault {
    /// Nothing: the layer as it ships.
    Right,
    /// The derivative times `1 + share`, the values right.
    Slope(f32),
    /// The derivative negated, the values right.
    Flipped,
    /// No derivative at all, the values right.
    Detached,
    /// The first element of the last floating point input left out of the derivative. Of the
    /// first one, the weights of all experts, `std.moe_scale` reads those of one expert only.
    Component,
    /// The first trainable tensor left out of the derivative.
    Param,
    /// Every value moved by a hundredth of its size, and at least 0.01, the derivative right.
    Moved,
    /// Every value and the derivative scaled by 1.01: in itself consistent.
    Scaled,
    /// The derivative half again too large wherever the batch holds more than one row.
    BeyondBatchOne,
    /// The derivative half again too large from the second call of an instance on.
    AfterFirstCall,
    /// The derivative only where the output is below 0.5 in size, none above.
    Truncated,
    /// The derivative half again too large where the output is above 0.5 in size.
    OnlyLarge,
    /// The derivative half again too large where the output is below 0.1 in size.
    OnlySmall,
}

impl Fault {
    /// Whether the check promises to refuse it or to leave its values unverified: every
    /// fault but a slope off by less than the relative tolerance.
    fn promised(self) -> bool {
        match self {
            Fault::Right => false,
            Fault::Slope(share) => share.abs() > 0.02,
            _ => true,
        }
    }

    /// Whether the fault acts only where the outputs have some size: the check sees it only
    /// where a probe point falls there, which it does not promise.
    fn confined(self) -> bool {
        matches!(self, Fault::Truncated | Fault::OnlyLarge | Fault::OnlySmall)
    }

    fn needs_param(self) -> bool {
        self == Fault::Param
    }

    fn needs_float_input(self) -> bool {
        self == Fault::Component
    }

    fn needs_float_output(self) -> bool {
        self != Fault::Right
    }
}

/// How the inputs are moved before the layer sees them.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shift {
    By(f32),
    Scaled(f32),
}

impl Shift {
    fn label(self) -> String {
        match self {
            Shift::By(offset) => format!("{offset:+e}"),
            Shift::Scaled(factor) => format!("x{factor:e}"),
        }
    }

    fn none(self) -> bool {
        self == Shift::By(0.0)
    }

    fn apply(self, ops: &mut dyn Ops, x: TensorHandle) -> Result<TensorHandle, OpsError> {
        match self {
            Shift::By(0.0) => Ok(x),
            Shift::By(offset) => ops.add_scalar(x, offset),
            Shift::Scaled(factor) => ops.mul_scalar(x, factor),
        }
    }

    /// The same move on host values, rounded to `f32` as the operation rounds.
    fn host(self, tensor: &HostTensor) -> HostTensor {
        match tensor.values() {
            HostValues::F32(values) => {
                let moved = values
                    .iter()
                    .map(|value| match self {
                        Shift::By(offset) => value + offset,
                        Shift::Scaled(factor) => value * factor,
                    })
                    .collect();
                HostTensor::f32(tensor.shape().to_vec(), moved).unwrap()
            }
            HostValues::I64(_) => tensor.clone(),
        }
    }
}

const SHIFTS: [Shift; 8] = [
    Shift::By(0.0),
    Shift::By(1.0),
    Shift::By(-1.0),
    Shift::By(300.0),
    Shift::By(-300.0),
    Shift::By(1e6),
    Shift::By(-1e6),
    Shift::Scaled(1e-6),
];

const FAULTS: [Fault; 18] = [
    Fault::Slope(0.01),
    Fault::Slope(0.025),
    Fault::Slope(0.03),
    Fault::Slope(0.05),
    Fault::Slope(0.1),
    Fault::Slope(0.5),
    Fault::Slope(-0.5),
    Fault::Flipped,
    Fault::Detached,
    Fault::Component,
    Fault::Param,
    Fault::Moved,
    Fault::Scaled,
    Fault::BeyondBatchOne,
    Fault::AfterFirstCall,
    Fault::Truncated,
    Fault::OnlyLarge,
    Fault::OnlySmall,
];

/// The smallest change of a number that counts as one: far below every number the check
/// works with, far above the smallest normal numbers of `f32`.
const SMALLEST_CHANGE: f32 = 1e-30;

/// The most numbers of a point the check moves, each on its own; of a point that holds more
/// it draws as many.
const MOST_MOVED: usize = 256;

/// The longest way over which the check takes a slope: from one side of a number to the
/// other, each 4^5 times the step of its settings away.
const LONGEST_WAY: f64 = 2.0 * 1024.0 * 0.01;

/// What the instances of one variant share: whether the fault could show.
#[derive(Default)]
struct Acting {
    /// Set once the fault could show in what the check compared.
    seen: AtomicBool,
    /// The last point at which the variant was compared with the right layer.
    last: Mutex<Option<Compared>>,
}

/// A point at which a variant was compared with the right layer.
struct Compared {
    point: Point,
    /// Every floating point number of the point.
    numbers: Vec<f32>,
    /// Whether the instance had run before.
    again: bool,
    training: bool,
    /// Whether the fault changes a derivative there.
    slopes: bool,
    /// The numbers the check moved there, each on its own, by their place in `numbers`.
    moved: BTreeSet<usize>,
}

/// Where a call lies, seen from a point.
enum Place {
    At,
    /// Next to it: the number at this place was moved, and no other.
    Beside(usize),
    Elsewhere,
}

impl Compared {
    /// Where a call with `numbers` lies, `again` if its instance ran before.
    fn place_of(&self, numbers: &[f32], again: bool) -> Place {
        if self.again != again || self.numbers.len() != numbers.len() {
            return Place::Elsewhere;
        }
        let mut differing = (0..numbers.len())
            .filter(|place| self.numbers[*place].to_bits() != numbers[*place].to_bits());
        match (differing.next(), differing.next()) {
            (None, _) => Place::At,
            (Some(place), None) => Place::Beside(place),
            _ => Place::Elsewhere,
        }
    }
}

/// The outputs of a layer, one number after the other, and a derivative of them by every
/// floating point number of a point.
struct Numbers {
    values: Vec<f32>,
    slopes: Vec<f32>,
}

/// Whether two rows of numbers differ by more than [`SMALLEST_CHANGE`] anywhere.
fn differ(one: &[f32], other: &[f32]) -> bool {
    one.iter()
        .zip(other)
        .any(|(one, other)| (one - other).abs() > SMALLEST_CHANGE)
}

/// The tensors a layer is called with, in main memory.
struct Point {
    inputs: BTreeMap<String, HostTensor>,
    params: BTreeMap<String, HostTensor>,
}

impl Point {
    fn of(ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Self, OpsError> {
        Ok(Self {
            inputs: in_main_memory(ops, call.inputs)?,
            params: in_main_memory(ops, call.params)?,
        })
    }

    /// Every floating point number of the point.
    fn numbers(&self) -> Vec<f32> {
        let mut numbers = Vec::new();
        for tensor in self.inputs.values().chain(self.params.values()) {
            if let HostValues::F32(values) = tensor.values() {
                numbers.extend(values);
            }
        }
        numbers
    }
}

fn in_main_memory(
    ops: &mut dyn Ops,
    tensors: &Tensors,
) -> Result<BTreeMap<String, HostTensor>, OpsError> {
    let mut read = BTreeMap::new();
    for (name, tensor) in tensors.iter() {
        let shape = ops.shape(tensor)?;
        let host = if ops.dtype(tensor)? == DType::F32 {
            HostTensor::f32(shape, ops.read(tensor)?)?
        } else {
            HostTensor::i64(shape, ops.read_i64(tensor)?)?
        };
        read.insert(name.to_owned(), host);
    }
    Ok(read)
}

/// A standard layer with a fault and moved inputs.
struct Variant {
    inner: Box<dyn Layer>,
    fault: Fault,
    shift: Shift,
    calls: usize,
    acting: Arc<Acting>,
}

/// `x` with the derivative times `1 + share`: `x + share (x - detach x)`.
fn skewed(ops: &mut dyn Ops, x: TensorHandle, share: f32) -> Result<TensorHandle, OpsError> {
    let fixed = ops.detach(x)?;
    let zero = ops.sub(x, fixed)?;
    let error = ops.mul_scalar(zero, share)?;
    ops.add(x, error)
}

/// `skewed` where `size(x) > bound` (or below it, if not `above`), `x` elsewhere.
fn skewed_where(
    ops: &mut dyn Ops,
    x: TensorHandle,
    bound: f32,
    above: bool,
) -> Result<TensorHandle, OpsError> {
    let size = ops.abs(x)?;
    let bound = ops.scalar(bound)?;
    let chosen = if above {
        ops.compare(Comparison::Greater, size, bound)?
    } else {
        ops.compare(Comparison::Greater, bound, size)?
    };
    let wrong = skewed(ops, x, 0.5)?;
    ops.where_(chosen, wrong, x)
}

impl Variant {
    /// The output `out` of the right layer with `fault`, for a batch of `batch` rows.
    fn output(
        &self,
        ops: &mut dyn Ops,
        out: TensorHandle,
        batch: usize,
        fault: Fault,
    ) -> Result<TensorHandle, OpsError> {
        if ops.dtype(out)? != DType::F32 {
            return Ok(out);
        }
        match fault {
            Fault::Right | Fault::Component | Fault::Param => Ok(out),
            Fault::Slope(share) => skewed(ops, out, share),
            Fault::Flipped => {
                let fixed = ops.detach(out)?;
                let twice = ops.mul_scalar(fixed, 2.0)?;
                ops.sub(twice, out)
            }
            Fault::Detached => ops.detach(out),
            Fault::Moved => {
                // One hundredth of the size of each value, and at least 0.01.
                let fixed = ops.detach(out)?;
                let size = ops.abs(fixed)?;
                let lifted = ops.add_scalar(size, 1.0)?;
                let moved = ops.mul_scalar(lifted, 0.01)?;
                ops.add(out, moved)
            }
            Fault::Scaled => ops.mul_scalar(out, 1.01),
            Fault::BeyondBatchOne if batch > 1 => skewed(ops, out, 0.5),
            Fault::AfterFirstCall if self.calls > 1 => skewed(ops, out, 0.5),
            Fault::BeyondBatchOne | Fault::AfterFirstCall => Ok(out),
            Fault::Truncated => {
                let size = ops.abs(out)?;
                let bound = ops.scalar(0.5)?;
                let kept = ops.compare(Comparison::Greater, bound, size)?;
                let fixed = ops.detach(out)?;
                ops.where_(kept, out, fixed)
            }
            Fault::OnlyLarge => skewed_where(ops, out, 0.5, true),
            Fault::OnlySmall => skewed_where(ops, out, 0.1, false),
        }
    }

    /// The outputs of the layer for its moved inputs, with `fault`.
    fn outputs(
        &mut self,
        ops: &mut dyn Ops,
        call: &Forward<'_>,
        fault: Fault,
    ) -> Result<Tensors, BlockError> {
        let mut last_float = None;
        for (name, x) in call.inputs.iter() {
            if ops.dtype(x)? == DType::F32 {
                last_float = Some(name);
            }
        }
        let mut inputs = Tensors::new();
        let mut batch = 1;
        for (name, x) in call.inputs.iter() {
            batch = batch.max(ops.shape(x)?.first().copied().unwrap_or(1));
            let mut x = x;
            if ops.dtype(x)? == DType::F32 {
                x = self.shift.apply(ops, x)?;
                if fault == Fault::Component && last_float == Some(name) {
                    x = without_first(ops, x)?;
                }
            }
            inputs.insert(name, x);
        }
        let mut params = Tensors::new();
        for (place, (name, param)) in call.params.iter().enumerate() {
            let param = if fault == Fault::Param && place == 0 {
                ops.detach(param)?
            } else {
                param
            };
            params.insert(name, param);
        }
        let outputs = self.inner.forward(
            ops,
            &Forward {
                inputs: &inputs,
                params: &params,
                training: call.training,
            },
        )?;
        let mut result = Tensors::new();
        for (name, out) in outputs.iter() {
            result.insert(name, self.output(ops, out, batch, fault)?);
        }
        Ok(result)
    }

    /// Notes whether the fault could show in this call, against the right layer with the
    /// same moved inputs.
    ///
    /// A value that differs shows at once: the check holds the values of every point to the
    /// reference. So does a derivative that differs only once an instance ran before: the
    /// check holds it to that of a fresh one. Every other fault of the derivative shows in
    /// the slopes the check takes next to a point. It counts once the check moved every
    /// number it moves there, since before that it may still give up the point and replace
    /// it, and only if a value could show it (see [`Variant::shows`]). A fault of the
    /// derivative changes nothing where the right one is 0 itself, as in a router whose best
    /// expert takes the whole weight: there the variant is the right layer.
    fn note(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<(), BlockError> {
        let acting = Arc::clone(&self.acting);
        let point = Point::of(ops, call)?;
        let numbers = point.numbers();
        let again = self.calls > 1;
        let mut last = acting.last.lock().unwrap();
        if let Some(known) = last.as_mut() {
            match known.place_of(&numbers, again) {
                Place::At => return Ok(()),
                Place::Beside(place) => {
                    known.moved.insert(place);
                    let every = known.numbers.len().min(MOST_MOVED);
                    if known.slopes && known.moved.len() >= every {
                        // Looked at once.
                        known.slopes = false;
                        if self.shows(&known.point, known.training)? {
                            acting.seen.store(true, Ordering::Relaxed);
                        }
                    }
                    return Ok(());
                }
                Place::Elsewhere => {}
            }
        }
        let wrong = self.derived(&point, call.training, self.fault, None)?;
        let right = self.derived(&point, call.training, Fault::Right, None)?;
        let slopes = differ(&wrong.slopes, &right.slopes);
        if differ(&wrong.values, &right.values) || slopes && self.fault == Fault::AfterFirstCall {
            acting.seen.store(true, Ordering::Relaxed);
        }
        *last = Some(Compared {
            point,
            numbers,
            again,
            training: call.training,
            slopes,
            moved: BTreeSet::new(),
        });
        Ok(())
    }

    /// Whether a value could show the fault of the derivative at `point`: whether the slope of
    /// an output is off by so much that over the [`LONGEST_WAY`] the output would end at
    /// another number of `f32`.
    fn shows(&mut self, point: &Point, training: bool) -> Result<bool, BlockError> {
        let values = self.derived(point, training, Fault::Right, None)?.values;
        for (place, value) in values.iter().enumerate() {
            let wrong = self.derived(point, training, self.fault, Some(place))?;
            let right = self.derived(point, training, Fault::Right, Some(place))?;
            let off = wrong
                .slopes
                .iter()
                .zip(&right.slopes)
                .map(|(wrong, right)| (f64::from(*wrong) - f64::from(*right)).abs())
                .fold(0.0, f64::max);
            let size = value.abs();
            if off * LONGEST_WAY >= f64::from(size.next_up()) - f64::from(size) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The outputs with `fault` at `point`, on tensor operations of its own, and the
    /// derivative of the output at the place `of`, or of the sum of all outputs with random
    /// weights.
    fn derived(
        &mut self,
        point: &Point,
        training: bool,
        fault: Fault,
        of: Option<usize>,
    ) -> Result<Numbers, BlockError> {
        let mut ops = cpu_ops(0)?;
        let ops = ops.as_mut();
        let mut watched = Vec::new();
        let inputs = watch(ops, &point.inputs, &mut watched)?;
        let params = watch(ops, &point.params, &mut watched)?;
        let call = Forward {
            inputs: &inputs,
            params: &params,
            training,
        };
        let outputs = self.outputs(ops, &call, fault)?;
        let mut generator = Generator::new(17);
        let mut numbers = Numbers {
            values: Vec::new(),
            slopes: Vec::new(),
        };
        let mut total = None;
        for (_, out) in outputs.iter() {
            if ops.dtype(out)? != DType::F32 {
                continue;
            }
            let values = ops.read(out)?;
            let first = numbers.values.len();
            let weights: Vec<f32> = (first..first + values.len())
                .map(|place| match of {
                    None => generator.uniform(-1.0, 1.0),
                    Some(only) if only == place => 1.0,
                    Some(_) => 0.0,
                })
                .collect();
            numbers.values.extend(values);
            let shape = ops.shape(out)?;
            let weights = ops.tensor_f32(&shape, &weights)?;
            let weighted = ops.mul(out, weights)?;
            let term = ops.sum(weighted)?;
            total = Some(match total {
                Some(sum) => ops.add(sum, term)?,
                None => term,
            });
        }
        if let Some(total) = total
            && !watched.is_empty()
        {
            for gradient in ops.gradients(total, &watched)? {
                numbers.slopes.extend(ops.read(gradient)?);
            }
        }
        Ok(numbers)
    }
}

/// Puts `tensors` into `ops`; the floating point ones are watched and added to `watched`.
fn watch(
    ops: &mut dyn Ops,
    tensors: &BTreeMap<String, HostTensor>,
    watched: &mut Vec<TensorHandle>,
) -> Result<Tensors, OpsError> {
    let mut given = Tensors::new();
    for (name, tensor) in tensors {
        let mut handle = ops.tensor(tensor)?;
        if tensor.dtype() == DType::F32 {
            handle = ops.watch(handle)?;
            watched.push(handle);
        }
        given.insert(name, handle);
    }
    Ok(given)
}

/// `x` with its first element left out of the derivative.
fn without_first(ops: &mut dyn Ops, x: TensorHandle) -> Result<TensorHandle, OpsError> {
    let shape = ops.shape(x)?;
    let count: usize = shape.iter().product();
    if count == 0 {
        return Ok(x);
    }
    let mut kept = vec![1.0; count];
    kept[0] = 0.0;
    let left: Vec<f32> = kept.iter().map(|one| 1.0 - one).collect();
    let kept = ops.tensor_f32(&shape, &kept)?;
    let left = ops.tensor_f32(&shape, &left)?;
    let fixed = ops.detach(x)?;
    let watched = ops.mul(x, kept)?;
    let unwatched = ops.mul(fixed, left)?;
    ops.add(watched, unwatched)
}

impl Layer for Variant {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        self.inner.infer(inputs)
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        self.inner.declare_params(inputs)
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        self.calls += 1;
        let result = self.outputs(ops, call, self.fault)?;
        if self.fault != Fault::Right && !self.acting.seen.load(Ordering::Relaxed) {
            self.note(ops, call)?;
        }
        Ok(result)
    }

    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        let moved = inputs
            .iter()
            .map(|(name, tensor)| (name.clone(), self.shift.host(tensor)))
            .collect();
        self.inner.reference(&moved, params)
    }
}

/// The standard layer `id` with `fault` and `shift`.
fn variant(
    registry: &Arc<Registry>,
    original: &Block,
    fault: Fault,
    shift: Shift,
    acting: &Arc<Acting>,
) -> Block {
    let registry = Arc::clone(registry);
    let acting = Arc::clone(acting);
    let id = original.spec.id.clone();
    Block {
        spec: original.spec.clone(),
        example: original.example.clone(),
        factory: BlockFactory::layer(move |params| {
            let BlockFactory::Layer(build) = &registry.get(&id).unwrap().factory else {
                unreachable!("only layers are varied");
            };
            Ok(Box::new(Variant {
                inner: build(params)?,
                fault,
                shift,
                calls: 0,
                acting: Arc::clone(&acting),
            }))
        }),
    }
}

/// How the check ended for a variant.
#[derive(Debug, Clone, PartialEq)]
enum Outcome {
    Refused(&'static str),
    Consistent,
    Verified,
}

struct Job {
    id: String,
    fault: Fault,
    shift: Shift,
    seed: u64,
}

struct Done {
    job: Job,
    outcome: Outcome,
    /// Whether the fault could show in what the check compared.
    active: bool,
    /// How often the check ran the variant.
    runs: usize,
    took: Duration,
}

impl Job {
    /// The variant and the seed of its check, for messages.
    fn label(&self) -> String {
        format!(
            "{} {:?} {} seed {}",
            self.id,
            self.fault,
            self.shift.label(),
            self.seed
        )
    }
}

/// What a standard layer offers to be varied.
struct Offers {
    float_input: bool,
    float_output: bool,
    params: bool,
}

fn offers(block: &Block) -> Offers {
    let BlockFactory::Layer(build) = &block.factory else {
        unreachable!()
    };
    let params = block.spec.resolve_params(&block.example.params).unwrap();
    let layer = build(&params).unwrap();
    let types: PortTypes = block
        .example
        .inputs
        .iter()
        .map(|(name, input)| (name.clone(), input.tensor_type.clone()))
        .collect();
    let float_input = types.values().any(|found| found.dtype == DType::F32);
    let outputs = layer.infer(&types).unwrap();
    let float_output = outputs.values().any(|found| found.dtype == DType::F32);
    let params = !layer.declare_params(&types).unwrap().is_empty();
    Offers {
        float_input,
        float_output,
        params,
    }
}

/// Every variant of every standard layer with these faults and moves, and the right layer
/// under each move with `controls` seeds.
fn jobs(registry: &Registry, shifts: &[Shift], faults: &[Fault], controls: u64) -> Vec<Job> {
    let mut jobs = Vec::new();
    for block in registry.blocks() {
        if block.spec.kind != BlockKind::Layer {
            continue;
        }
        let id = block.spec.id.as_str().to_owned();
        let offered = offers(block);
        for (shift_place, shift) in shifts.iter().copied().enumerate() {
            if !offered.float_input && !shift.none() {
                continue;
            }
            for seed in 0..controls {
                jobs.push(Job {
                    id: id.clone(),
                    fault: Fault::Right,
                    shift,
                    seed: 1000 + shift_place as u64 * 10 + seed,
                });
            }
            for (fault_place, fault) in faults.iter().copied().enumerate() {
                let fits = (!fault.needs_param() || offered.params)
                    && (!fault.needs_float_input() || offered.float_input)
                    && (!fault.needs_float_output() || offered.float_output);
                if fits {
                    jobs.push(Job {
                        id: id.clone(),
                        fault,
                        shift,
                        seed: 2000 + shift_place as u64 * 100 + fault_place as u64,
                    });
                }
            }
        }
    }
    jobs
}

fn run(registry: &Arc<Registry>, job: Job) -> Done {
    let original = registry
        .blocks()
        .find(|block| block.spec.id.as_str() == job.id)
        .unwrap();
    let acting = Arc::new(Acting::default());
    let block = variant(registry, original, job.fault, job.shift, &acting);
    let settings = CheckSettings {
        seed: job.seed,
        ..CheckSettings::default()
    };
    let mut runs = 0usize;
    let mut counted_ops = |seed: u64| {
        runs += 1;
        cpu_ops(seed)
    };
    let started = Instant::now();
    let outcome = match check_block(&block, &mut counted_ops, &settings) {
        Err(error) => Outcome::Refused(error.code()),
        Ok(report) if !report.is_acceptance() => Outcome::Refused("not accepted"),
        Ok(report) if report.is_verified() => Outcome::Verified,
        Ok(_) => Outcome::Consistent,
    };
    let took = started.elapsed();
    if took >= LONG {
        say(&format!(
            "{}: {outcome:?} after {runs} runs in {took:.1?}",
            job.label()
        ));
    }
    Done {
        job,
        outcome,
        active: acting.seen.load(Ordering::Relaxed),
        runs,
        took,
    }
}

/// A single check that takes this long says so when it ends.
const LONG: Duration = Duration::from_secs(20);

/// Runs every job on up to six threads.
fn run_all(registry: &Arc<Registry>, jobs: Vec<Job>) -> (Vec<Done>, Duration, usize) {
    let total = jobs.len();
    let queue = Mutex::new(
        jobs.into_iter()
            .collect::<std::collections::VecDeque<Job>>(),
    );
    let done = Mutex::new(Vec::with_capacity(total));
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .clamp(1, 6);
    let started = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let Some(job) = queue.lock().unwrap().pop_front() else {
                        break;
                    };
                    let result = run(registry, job);
                    done.lock().unwrap().push(result);
                }
            });
        }
    });
    let done = done.into_inner().unwrap();
    assert_eq!(done.len(), total);
    (done, started.elapsed(), workers)
}

/// Counts of the outcomes of a group of runs.
#[derive(Default)]
struct Tally {
    runs: usize,
    refused: usize,
    consistent: usize,
    verified: usize,
    codes: BTreeMap<&'static str, usize>,
}

impl Tally {
    fn add(&mut self, outcome: &Outcome) {
        self.runs += 1;
        match outcome {
            Outcome::Refused(code) => {
                self.refused += 1;
                *self.codes.entry(code).or_default() += 1;
            }
            Outcome::Consistent => self.consistent += 1,
            Outcome::Verified => self.verified += 1,
        }
    }

    fn line(&self) -> String {
        let codes: Vec<String> = self
            .codes
            .iter()
            .map(|(code, count)| format!("{}:{count}", code.trim_start_matches("EL-API-")))
            .collect();
        format!(
            "{:>4} runs {:>4} refused {:>4} consistent only {:>4} verified  [{}]",
            self.runs,
            self.refused,
            self.consistent,
            self.verified,
            codes.join(" ")
        )
    }
}

/// Variants whose fault acts below what the values of `f32` can show at any step the check
/// takes, each with the reason. Their wrong derivative agrees with the values as well as
/// the right one: no output moves by a single bit where the derivatives differ. They are
/// counted apart from the misses, and each has to stay accepted, so that the list stays
/// true.
const BELOW_RESOLUTION: [(&str, Fault, Shift, &str); 1] = [(
    "std.attention",
    Fault::Param,
    Shift::Scaled(1e-6),
    "with the inputs scaled to 10^-6 every score is about 10^-12, which `exp` in `f32` \
     rounds to 1: the softmax is exactly uniform, no output moves with the key weights even \
     at the longest step, and the right layer derives at most 4e-19 for them",
)];

/// Whether `job` is one of [`BELOW_RESOLUTION`].
fn below_resolution(job: &Job) -> bool {
    BELOW_RESOLUTION
        .iter()
        .any(|(id, fault, shift, _)| *id == job.id && *fault == job.fault && *shift == job.shift)
}

/// What the runs showed: the variants accepted as verified although their fault could show,
/// and the right layers refused, by move.
struct Findings {
    misses: Vec<String>,
    /// Variants whose inputs are not moved that were accepted as verified, with a fault the
    /// check promises to catch, because it could show nowhere.
    hidden: Vec<String>,
    /// Variants of [`BELOW_RESOLUTION`] and how their check ended.
    below: Vec<(String, Outcome)>,
    /// Faults confined to a size of the outputs that could show and were not seen.
    unseen: Vec<String>,
    refused: Vec<(Shift, String, &'static str)>,
}

/// Prints the table of `done` and returns what has to be held to the promise.
fn report(done: &[Done], elapsed: Duration, workers: usize) -> Findings {
    let mut by_fault: BTreeMap<String, Tally> = BTreeMap::new();
    let mut by_shift: BTreeMap<String, Tally> = BTreeMap::new();
    let mut idle: BTreeMap<String, Tally> = BTreeMap::new();
    let mut controls: BTreeMap<String, Tally> = BTreeMap::new();
    let mut time: BTreeMap<String, (Duration, usize)> = BTreeMap::new();
    let mut findings = Findings {
        misses: Vec::new(),
        hidden: Vec::new(),
        below: Vec::new(),
        unseen: Vec::new(),
        refused: Vec::new(),
    };
    for result in done {
        let job = &result.job;
        let entry = time.entry(job.id.clone()).or_default();
        entry.0 += result.took;
        entry.1 += 1;
        let named = job.label();
        if job.fault == Fault::Right {
            controls
                .entry(format!("{} {}", job.id, job.shift.label()))
                .or_default()
                .add(&result.outcome);
            if let Outcome::Refused(code) = result.outcome {
                findings.refused.push((job.shift, named, code));
            }
            continue;
        }
        if below_resolution(job) {
            findings.below.push((named, result.outcome.clone()));
            continue;
        }
        let promised = job.fault.promised() && !job.fault.confined();
        if result.outcome == Outcome::Verified && !result.active {
            idle.entry(format!("{:?}", job.fault))
                .or_default()
                .add(&result.outcome);
            if promised && job.shift.none() {
                findings.hidden.push(named);
            }
            continue;
        }
        by_fault
            .entry(format!("{:?}", job.fault))
            .or_default()
            .add(&result.outcome);
        if job.fault.confined() && result.outcome == Outcome::Verified {
            findings.unseen.push(named.clone());
        }
        if promised {
            by_shift
                .entry(job.shift.label())
                .or_default()
                .add(&result.outcome);
            if result.outcome == Outcome::Verified {
                findings.misses.push(named);
            }
        }
    }
    eprintln!("{} checks in {elapsed:?} on {workers} threads", done.len());
    eprintln!("-- wrong variants, but for those accepted whose fault could not show, by fault");
    for (fault, tally) in &by_fault {
        eprintln!("{fault:>22}: {}", tally.line());
    }
    eprintln!(
        "-- the same, only the faults the check promises to catch (not those confined to a size \
         of the outputs), by move of the inputs"
    );
    for (shift, tally) in &by_shift {
        eprintln!("{shift:>22}: {}", tally.line());
    }
    eprintln!("-- variants accepted whose fault could not show at the points checked, by fault");
    for (fault, tally) in &idle {
        eprintln!("{fault:>22}: {}", tally.line());
    }
    eprintln!("-- right layers");
    for (control, tally) in &controls {
        eprintln!("{control:>30}: {}", tally.line());
    }
    eprintln!("-- time per check");
    for (id, (took, count)) in &time {
        eprintln!(
            "{id:>18}: {:?} on average over {count}",
            *took / *count as u32
        );
    }
    eprintln!(
        "-- accepted as verified although wrong: {}",
        findings.misses.len()
    );
    for miss in &findings.misses {
        eprintln!("   {miss}");
    }
    eprintln!("-- below the resolution of f32: {}", findings.below.len());
    for (named, outcome) in &findings.below {
        eprintln!("   {named}: {outcome:?}");
    }
    eprintln!(
        "-- faults confined to a size of the outputs, not seen: {}",
        findings.unseen.len()
    );
    for unseen in &findings.unseen {
        eprintln!("   {unseen}");
    }
    eprintln!("-- right layers refused: {}", findings.refused.len());
    for (_, named, code) in &findings.refused {
        eprintln!("   {named}: {code}");
    }
    findings
}

/// Holds the findings to the promise of the check: no variant whose fault could show is
/// accepted as verified, and none at all where the inputs are not moved, but for faults
/// confined to a size of the outputs. A right layer is refused only where `f32` cannot carry
/// the moved inputs: next to 300 and 10^6, where the values of a layer hold only some of the
/// bits of the probe range. There the check may find no slope it can measure (309), and
/// next to 10^6, where an input of the probe range takes only 32 values, the values stay
/// flat over the probe distance while the derived slope is not 0 (306). The same stairs
/// show in attention next to 300: its scores multiply two moved inputs, about 300^2 = 9 *
/// 10^4, where `f32` holds steps of 2^-7, and the outputs do not move over the short
/// steps where the derivative says they would. With its inputs scaled down to 10^-6 the
/// router has no slope to measure either (309): its two weights lie next to 1/2, 10^-7 or
/// less away from it, where `f32` holds steps of 3 * 10^-8, and a step long enough to move
/// them by more changes which experts it chooses. The variants of [`BELOW_RESOLUTION`] stay
/// accepted.
fn assert_promise(findings: &Findings) {
    assert!(
        findings.misses.is_empty(),
        "wrong variants accepted as verified: {:#?}",
        findings.misses
    );
    assert!(
        findings.hidden.is_empty(),
        "wrong variants accepted as verified whose fault could not show, with inputs that are \
         not moved: {:#?}",
        findings.hidden
    );
    let moved: Vec<&(String, Outcome)> = findings
        .below
        .iter()
        .filter(|(_, outcome)| *outcome != Outcome::Verified)
        .collect();
    assert!(
        moved.is_empty(),
        "variants listed as below the resolution of f32 that are no longer accepted: {moved:#?}"
    );
    let unexplained: Vec<&(Shift, String, &'static str)> = findings
        .refused
        .iter()
        .filter(|(shift, named, code)| {
            let coarse = matches!(shift, Shift::By(offset) if offset.abs() >= 300.0);
            let stairs = matches!(shift, Shift::By(offset) if offset.abs() >= 1e6)
                || coarse && named.starts_with("std.attention ");
            let next_to_half =
                matches!(shift, Shift::Scaled(_)) && named.starts_with("std.moe_router ");
            let unmeasurable = coarse || next_to_half;
            !(unmeasurable && *code == "EL-API-309" || stairs && *code == "EL-API-306")
        })
        .collect();
    assert!(
        unexplained.is_empty(),
        "right layers refused: {unexplained:#?}"
    );
}

/// The faults run with every test: the threshold of the slope and one fault of every
/// other kind.
const FAULTS_ALWAYS: [Fault; 13] = [
    Fault::Slope(0.025),
    Fault::Slope(0.5),
    Fault::Flipped,
    Fault::Detached,
    Fault::Component,
    Fault::Param,
    Fault::Moved,
    Fault::Scaled,
    Fault::BeyondBatchOne,
    Fault::AfterFirstCall,
    Fault::Truncated,
    Fault::OnlyLarge,
    Fault::OnlySmall,
];

const SHIFTS_ALWAYS: [Shift; 5] = [
    Shift::By(0.0),
    Shift::By(1.0),
    Shift::By(-300.0),
    Shift::By(1e6),
    Shift::Scaled(1e-6),
];

/// The checks run with every test.
fn jobs_always(registry: &Registry) -> Vec<Job> {
    jobs(registry, &SHIFTS_ALWAYS, &FAULTS_ALWAYS, 2)
}

/// Which of the tests that share the checks of a layer under one move: number `part`,
/// counted from 1, of `parts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Share {
    part: usize,
    parts: usize,
}

/// Runs the checks of the layer `id` under the move `shift` that fall to `share`, and holds
/// them to the promise: every wrong variant is refused or left unverified, and the right
/// layer is accepted.
fn wrong_variants_are_caught(id: &str, shift: Shift, share: Share) {
    let registry = Arc::new(standard_registry().unwrap());
    let started = Instant::now();
    let done: Vec<Done> = jobs_always(&registry)
        .into_iter()
        .filter(|job| job.id == id && job.shift == shift)
        .enumerate()
        .filter(|(place, _)| place % share.parts + 1 == share.part)
        .map(|(_, job)| run(&registry, job))
        .collect();
    let elapsed = started.elapsed();
    assert!(!done.is_empty(), "there is nothing to check");
    say(&format!(
        "{id} {}, part {} of {}: {} variants, {} runs of the layer in {elapsed:.1?}",
        shift.label(),
        share.part,
        share.parts,
        done.len(),
        done.iter().map(|done| done.runs).sum::<usize>()
    ));
    assert_promise(&report(&done, elapsed, 1));
}

/// Makes the module it stands in one of tests: one for every layer that takes numbers, with
/// these moved by `$shift`, and one for each of the layers added. The checks of a layer that
/// take long are shared by several tests. `TESTS` lists them.
macro_rules! layers_moved_by {
    (@tests $shift:expr; $($test:ident: $id:literal, $part:literal of $parts:literal;)+) => {
        use super::{Share, Shift, wrong_variants_are_caught};

        pub(super) const TESTS: &[(&str, Shift, Share)] = &[
            $(($id, $shift, Share { part: $part, parts: $parts })),+
        ];

        $(
            #[test]
            fn $test() {
                wrong_variants_are_caught($id, $shift, Share { part: $part, parts: $parts });
            }
        )+
    };
    ($shift:expr; $($added:tt)*) => {
        layers_moved_by! { @tests $shift;
            add: "std.add", 1 of 1;
            attention: "std.attention", 1 of 1;
            ffn: "std.ffn", 1 of 1;
            gelu: "std.gelu", 1 of 1;
            grouped_attention_1: "std.grouped_attention", 1 of 3;
            grouped_attention_2: "std.grouped_attention", 2 of 3;
            grouped_attention_3: "std.grouped_attention", 3 of 3;
            head: "std.head", 1 of 1;
            layernorm: "std.layernorm", 1 of 1;
            linear: "std.linear", 1 of 1;
            moe_router: "std.moe_router", 1 of 1;
            moe_scale: "std.moe_scale", 1 of 1;
            position: "std.position", 1 of 1;
            rmsnorm: "std.rmsnorm", 1 of 1;
            rope: "std.rope", 1 of 1;
            swiglu: "std.swiglu", 1 of 1;
            tied_head: "std.tied_head", 1 of 1;
            $($added)*
        }
    };
}

mod not_moved {
    // Token ids are not moved: the layers that take nothing else are checked once.
    layers_moved_by! { Shift::By(0.0);
        embedding: "std.embedding", 1 of 1;
        input_ids: "std.input_ids", 1 of 1;
        tied_embedding: "std.tied_embedding", 1 of 1;
    }
}

mod moved_by_1 {
    layers_moved_by! { Shift::By(1.0); }
}

mod moved_by_minus_300 {
    layers_moved_by! { Shift::By(-300.0); }
}

mod moved_by_a_million {
    layers_moved_by! { Shift::By(1e6); }
}

mod scaled_to_a_millionth {
    layers_moved_by! { Shift::Scaled(1e-6); }
}

#[test]
fn every_check_falls_to_one_of_the_tests() {
    let registry = standard_registry().unwrap();
    let tests = [
        not_moved::TESTS,
        moved_by_1::TESTS,
        moved_by_minus_300::TESTS,
        moved_by_a_million::TESTS,
        scaled_to_a_millionth::TESTS,
    ]
    .concat();
    for job in jobs_always(&registry) {
        let mut shares: Vec<Share> = tests
            .iter()
            .filter(|(id, shift, _)| *id == job.id && *shift == job.shift)
            .map(|(_, _, share)| *share)
            .collect();
        shares.sort_unstable();
        let parts = shares.len();
        assert!(parts > 0, "{} falls to no test", job.label());
        let all: Vec<Share> = (1..=parts).map(|part| Share { part, parts }).collect();
        assert_eq!(shares, all, "{}", job.label());
    }
}

/// The whole table: every fault, every move, four seeds for the right layers. It takes
/// about half an hour on six threads; run it with `--ignored --nocapture`.
#[test]
#[ignore]
fn the_whole_table_of_wrong_variants() {
    let registry = Arc::new(standard_registry().unwrap());
    let all = jobs(&registry, &SHIFTS, &FAULTS, 4);
    let (done, elapsed, workers) = run_all(&registry, all);
    assert_promise(&report(&done, elapsed, workers));
}
