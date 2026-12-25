//! What every part of the acceptance check shares: the block under test, fresh tensor
//! operations, probe tensors and the errors of the check.

use super::{CheckError, CheckSettings, MakeOps};
use crate::{Block, BlockError, Generator, HostTensor, Ops, OpsError, TensorHandle, shape};
use easylabs_ir::DType;
use std::collections::BTreeMap;

/// One run of the acceptance check.
pub(super) struct Probe<'a, 'b> {
    /// The block under test.
    pub block: &'a Block,
    /// Where fresh tensor operations come from.
    pub make_ops: &'a mut MakeOps<'b>,
    /// How strict and how thorough the check is.
    pub settings: &'a CheckSettings,
}

impl Probe<'_, '_> {
    /// Fresh tensor operations whose random numbers are seeded with `seed`.
    pub fn fresh_ops(&mut self, seed: u64) -> Result<Box<dyn Ops>, CheckError> {
        (self.make_ops)(seed).map_err(|source| ops_failed(self.block, source))
    }
}

/// The error for an example that cannot be run.
pub(super) fn example(block: &Block, reason: impl Into<String>) -> CheckError {
    CheckError::Example {
        block: block.spec.id.clone(),
        reason: reason.into(),
    }
}

/// The error for a result that differs from what was announced.
pub(super) fn wrong_shape(block: &Block, reason: impl Into<String>) -> CheckError {
    CheckError::Shape {
        block: block.spec.id.clone(),
        reason: reason.into(),
    }
}

/// The error for a result that is infinite or not a number.
pub(super) fn not_finite(block: &Block, what: impl Into<String>) -> CheckError {
    CheckError::NotFinite {
        block: block.spec.id.clone(),
        what: what.into(),
    }
}

/// The error for a result that differs between two runs.
pub(super) fn not_deterministic(block: &Block, what: impl Into<String>) -> CheckError {
    CheckError::NotDeterministic {
        block: block.spec.id.clone(),
        what: what.into(),
    }
}

/// The error for a block that failed while its example ran.
pub(super) fn block_failed(block: &Block, source: BlockError) -> CheckError {
    CheckError::Block {
        block: block.spec.id.clone(),
        source,
    }
}

/// The error for an operation of the check itself that was refused.
pub(super) fn ops_failed(block: &Block, source: OpsError) -> CheckError {
    CheckError::Ops {
        block: block.spec.id.clone(),
        source,
    }
}

/// One tensor of the example with every length known.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Concrete {
    /// The name of the tensor in the example.
    pub name: String,
    /// The type of the elements.
    pub dtype: DType,
    /// The length of every axis.
    pub shape: Vec<usize>,
    low: f32,
    high: f32,
}

impl Concrete {
    /// The tensor called `name` of the block's example, with named lengths replaced by
    /// their values.
    pub fn of(
        block: &Block,
        name: &str,
        sizes: &BTreeMap<String, usize>,
    ) -> Result<Self, CheckError> {
        let case = &block.example;
        let input = case
            .inputs
            .get(name)
            .ok_or_else(|| example(block, format!("it does not state the tensor \"{name}\"")))?;
        let shape = shape::resolve(&input.tensor_type.shape, sizes)
            .map_err(|fault| example(block, format!("the tensor \"{name}\": {fault}")))?;
        let dtype = input.tensor_type.dtype;
        let ordered = input.low.is_finite() && input.high.is_finite() && input.low < input.high;
        let holds_whole_number = dtype != DType::I64 || input.low.ceil() < input.high.ceil();
        if dtype == DType::Bool {
            let reason =
                format!("the tensor \"{name}\" holds truth values, which cannot be probed");
            return Err(example(block, reason));
        }
        if !ordered || !holds_whole_number {
            let reason = format!(
                "the range of the tensor \"{name}\", from {} to {}, holds no value",
                input.low, input.high
            );
            return Err(example(block, reason));
        }
        Ok(Self {
            name: name.to_owned(),
            dtype,
            shape,
            low: input.low,
            high: input.high,
        })
    }

    /// The share of the probe distance of the settings a difference moves this tensor by:
    /// half the width of its range, at most 1. A range narrower than the distance would
    /// otherwise be left by every difference.
    pub fn step_scale(&self) -> f32 {
        ((self.high - self.low) / 2.0).min(1.0)
    }

    /// Probe values for this tensor from `generator`, at random in the range.
    pub fn sample(&self, generator: &mut Generator) -> Result<HostTensor, OpsError> {
        self.sample_at(generator, Place::Random, Lane::ONLY)
    }

    /// Probe values for this tensor from `generator`, at the place `place` of the range,
    /// as the input `lane`. Whole numbers are drawn at random, except at [`Place::Edges`]:
    /// there they are the first and the last one of the range by turns, so that a block that
    /// picks by a number is run with both, however few numbers the example holds.
    pub fn sample_at(
        &self,
        generator: &mut Generator,
        place: Place,
        lane: Lane,
    ) -> Result<HostTensor, OpsError> {
        let count = crate::element_count(&self.shape).ok_or_else(|| OpsError::Shape {
            operation: "tensor",
            reason: format!(
                "the shape {:?} holds more values than this machine can count",
                self.shape
            ),
        })?;
        if self.dtype == DType::I64 {
            let first = self.low.ceil() as i64;
            let span = (self.high.ceil() as i64).abs_diff(first).max(1);
            let values = (0..count)
                .map(|index| {
                    let drawn = generator.next_u64() % span;
                    first.saturating_add_unsigned(match place {
                        Place::Edges if index.is_multiple_of(2) => span - 1,
                        Place::Edges => 0,
                        Place::Random | Place::NearZero => drawn,
                    })
                })
                .collect();
            HostTensor::i64(self.shape.clone(), values)
        } else {
            let values = (0..count)
                .map(|_| place.value(generator, self.low, self.high, lane))
                .collect();
            HostTensor::f32(self.shape.clone(), values)
        }
    }
}

/// A tensor read back into main memory.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Read {
    /// The type of the elements.
    pub dtype: DType,
    /// The length of every axis.
    pub shape: Vec<usize>,
    /// The elements of a tensor of floating point numbers; empty for any other type.
    pub values: Vec<f32>,
    /// The elements of a tensor of whole numbers or truth values, exactly; empty for
    /// floating point numbers. Token ids beyond 2^24 have no exact `f32`.
    pub whole: Vec<i64>,
}

impl Read {
    /// Reads `tensor` back: floating point numbers with [`Ops::read`], whole numbers and
    /// truth values exactly with [`Ops::read_i64`].
    pub fn of(ops: &mut dyn Ops, tensor: TensorHandle) -> Result<Self, OpsError> {
        let dtype = ops.dtype(tensor)?;
        let shape = ops.shape(tensor)?;
        let (values, whole) = if dtype == DType::F32 {
            (ops.read(tensor)?, Vec::new())
        } else {
            (Vec::new(), ops.read_i64(tensor)?)
        };
        Ok(Self {
            dtype,
            shape,
            values,
            whole,
        })
    }

    /// Whether every element is a finite number.
    pub fn is_finite(&self) -> bool {
        self.values.iter().all(|value| value.is_finite())
    }

    /// Whether `other` has the same type, shape and bits.
    pub fn same_bits(&self, other: &Self) -> bool {
        self.dtype == other.dtype
            && self.shape == other.shape
            && same_bits(&self.values, &other.values)
            && self.whole == other.whole
    }
}

/// Whether two lists of numbers agree bit for bit.
pub(super) fn same_bits(left: &[f32], right: &[f32]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(one, other)| one.to_bits() == other.to_bits())
}

/// Where in the range of an example tensor a probe point lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// Anywhere, uniformly.
    Random,
    /// Close to either end of the range: within a 256th of its width, at a distance of its
    /// own for every input (see [`Lane`]).
    Edges,
    /// Close to 0, or to the end of the range nearest to 0: within a 256th of the width of
    /// the range, at a distance of its own for every input (see [`Lane`]).
    NearZero,
}

/// Which of the inputs of a probe point a tensor is, and of how many.
///
/// At the special places the values of all inputs crowd into a narrow band. There a kink
/// where two inputs are equal, as of `abs(pred - target)`, would lie within the step of a
/// difference for many elements at once, and none of them could be measured. So the band
/// is split: the input with `index` keeps to the share `(2 index + 1 .. 2 index + 2) / (2
/// count)` of it, apart from every other input and from the anchor by at least a share
/// `1 / (2 count)`, and a difference there steps by less than that (see
/// [`Place::step_share`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Lane {
    /// Which input, from 0.
    pub index: usize,
    /// How many inputs the point has, at least 1.
    pub count: usize,
}

impl Lane {
    /// The lane of the only input.
    pub const ONLY: Self = Self { index: 0, count: 1 };

    /// The distance from the anchor of a value in this lane of a band of `width`.
    fn distance(self, generator: &mut Generator, width: f32) -> f32 {
        let count = self.count.max(1) as f32;
        let start = 2.0 * self.index as f32 + 1.0;
        width * (start + generator.uniform(0.0, 1.0)) / (2.0 * count)
    }
}

impl Place {
    /// The share of the width of the range that the values of [`Place::Edges`] and
    /// [`Place::NearZero`] keep to their anchor.
    const CLOSE: f32 = 1.0 / 256.0;

    /// The share of the step of a difference used at this place for a point of `inputs`
    /// inputs. At the special places a difference steps by an eighth of that, divided by
    /// the number of inputs: with the settings' own step, less than a third of the
    /// distance between the bands of two inputs and of the distance to 0, so that a kink
    /// at 0, as of `relu`, or where two inputs are equal lies outside the step.
    pub fn step_share(self, inputs: usize) -> f32 {
        match self {
            Self::Random => 1.0,
            Self::Edges | Self::NearZero => 1.0 / (8.0 * inputs.max(1) as f32),
        }
    }

    /// One value from `[low, high)` at this place, for the input `lane`.
    fn value(self, generator: &mut Generator, low: f32, high: f32, lane: Lane) -> f32 {
        let anywhere = generator.uniform(low, high);
        let band = (high - low) * Self::CLOSE;
        let value = match self {
            Self::Random => anywhere,
            Self::Edges => {
                let inside = lane.distance(generator, band);
                if generator.next_u64() & 1 == 0 {
                    low + inside
                } else {
                    high - inside
                }
            }
            Self::NearZero => {
                let anchor = 0.0f32.clamp(low, high);
                let distance = lane.distance(generator, band);
                if anywhere < anchor {
                    anchor - distance
                } else {
                    anchor + distance
                }
            }
        };
        // Rounding must not carry a value out of the range of the example.
        if value < low {
            low
        } else if value >= high {
            high.next_down().max(low)
        } else {
            value
        }
    }
}
