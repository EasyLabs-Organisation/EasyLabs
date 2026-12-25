//! The tensors a script is computed again on: every element in `f64`, with a bound for how
//! far the computation in `f32` may lie from it ([`Bounded`]).
//!
//! They answer the requests of a script in place of the tensor operations, and share no
//! code with them. A script differs from a formula in what it can decide:
//!
//! - A comparison so close that rounding could turn it is not *sure*. Where it chooses
//!   between two values, their distance is added to the bound of the chosen one. Where it
//!   decides a whole number, such as the place of the largest value, the call is refused.
//! - An element that left the range of `f32` is not refused at once, because the script may
//!   not use it: `choose(greater(x, 0.0), log(x), 0.0)` is right for every `x`. It carries
//!   an unbounded error instead, and is refused where a result depends on it.

use crate::dispatch::{Allowance, Shapes};
use crate::error::Fault;
use crate::protocol::{Halt, Place, Reply, Request};
use easylabs_api::{
    Binary, Comparison, HostTensor, HostValues, Reduction, TensorHandle, Unary,
    bounded::{Bounded, FUNCTION, MARGIN, UNDETERMINED, UNIT, at_most},
    element_count,
    shape::{broadcast_fixed, broadcast_place},
};
use easylabs_ir::DType;
use std::collections::BTreeMap;

/// The smallest normal `f32`.
const SMALLEST: f64 = f32::MIN_POSITIVE as f64;

/// The outcome of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Truth {
    pub holds: bool,
    /// Whether it comes out the same however the values are rounded.
    pub sure: bool,
}

/// The elements of a tensor, outermost axis first.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Elements {
    Numbers(Vec<Bounded>),
    Whole(Vec<i64>),
    Truth(Vec<Truth>),
}

impl Elements {
    fn dtype(&self) -> DType {
        match self {
            Self::Numbers(_) => DType::F32,
            Self::Whole(_) => DType::I64,
            Self::Truth(_) => DType::Bool,
        }
    }

    /// The elements at these places, in this order; `None` if one is not there.
    fn at(&self, mut places: impl Iterator<Item = usize>) -> Option<Self> {
        fn pick<T: Copy>(from: &[T], places: &mut dyn Iterator<Item = usize>) -> Option<Vec<T>> {
            places.map(|place| from.get(place).copied()).collect()
        }
        Some(match self {
            Self::Numbers(list) => Self::Numbers(pick(list, &mut places)?),
            Self::Whole(list) => Self::Whole(pick(list, &mut places)?),
            Self::Truth(list) => Self::Truth(pick(list, &mut places)?),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Tensor {
    shape: Vec<usize>,
    elements: Elements,
}

/// Why an element is not what its value says, noted for the step that did it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Cause {
    /// The step gives a value that is infinite, not a number or too close to the largest
    /// `f32`.
    Beyond(f64),
    /// The step gives a value below the smallest normal `f32`.
    Below,
    /// The step chooses by a comparison that rounding may turn.
    Undecided,
    /// The step takes away the digits that told the values apart.
    Cancelled,
}

/// How `item` answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Items {
    /// With the number as it was computed.
    AsComputed,
    /// With the number moved to an end of its bounds, up or down at random from this seed.
    Moved(u64),
}

/// Every tensor of one call.
#[derive(Debug)]
pub(super) struct Tensors {
    made: Vec<Tensor>,
    states: BTreeMap<String, TensorHandle>,
    /// The place in the source of every step, by its number.
    places: Vec<Place>,
    causes: BTreeMap<usize, Cause>,
    items: Items,
    /// The place of the first `item` that read a number which is not exact.
    uncertain_item: Option<Place>,
    /// The largest number the script was given.
    scale: f64,
}

impl Shapes for Tensors {
    fn shape_of(&self, tensor: TensorHandle) -> Result<Vec<usize>, Halt> {
        self.get(tensor).map(|tensor| tensor.shape.clone())
    }

    fn dtype_of(&self, tensor: TensorHandle) -> Result<DType, Halt> {
        self.get(tensor).map(|tensor| tensor.elements.dtype())
    }
}

/// The halt for a request that does not fit its tensors. The tensor operations refused it
/// before, unless the script decided otherwise this time.
fn misfit(operation: &str) -> Halt {
    Halt::new(
        Fault::Operation,
        format!(
            "`{operation}` was given tensors that do not fit when the script was computed again"
        ),
        "check the shapes and element types of the tensors at this place; `shape(x)` and \
         `dtype(x)` tell what a tensor holds",
    )
}

/// The halt for a whole number that rounding decides.
fn undecided(what: String) -> Halt {
    Halt::new(
        Fault::Undetermined,
        what,
        "a result must not hang on a rounding: choose the inputs of the example so that they \
         differ more, or compute this place from values that are not rounded",
    )
}

/// The lines of a tensor along one axis: the lines before and after it, and its length.
#[derive(Debug, Clone, Copy)]
struct Lines {
    outer: usize,
    length: usize,
    inner: usize,
}

impl Lines {
    fn along(shape: &[usize], axis: usize) -> Option<Self> {
        Some(Self {
            length: *shape.get(axis)?,
            outer: element_count(shape.get(..axis)?)?,
            inner: element_count(shape.get(axis + 1..)?)?,
        })
    }

    fn place(self, outer: usize, position: usize, inner: usize) -> usize {
        (outer * self.length + position) * self.inner + inner
    }

    /// Every line, as its number before and after the axis.
    fn each(self) -> impl Iterator<Item = (usize, usize)> {
        (0..self.outer).flat_map(move |outer| (0..self.inner).map(move |inner| (outer, inner)))
    }

    /// The elements of one line.
    fn of(self, elements: &[Bounded], (outer, inner): (usize, usize)) -> Vec<Bounded> {
        (0..self.length)
            .filter_map(|position| elements.get(self.place(outer, position, inner)))
            .copied()
            .collect()
    }
}

impl Tensors {
    pub(super) fn new(items: Items) -> Self {
        Self {
            made: Vec::new(),
            states: BTreeMap::new(),
            places: Vec::new(),
            causes: BTreeMap::new(),
            items,
            uncertain_item: None,
            scale: 0.0,
        }
    }

    /// Takes in a tensor the script is called with.
    pub(super) fn give(&mut self, tensor: &HostTensor) -> TensorHandle {
        let elements = match tensor.values() {
            HostValues::F32(values) => {
                self.scale = values
                    .iter()
                    .fold(self.scale, |most, value| most.max(f64::from(value.abs())));
                Elements::Numbers(
                    values
                        .iter()
                        .map(|value| Bounded::exact(f64::from(*value)))
                        .collect(),
                )
            }
            HostValues::I64(values) => Elements::Whole(values.clone()),
        };
        self.keep(tensor.shape().to_vec(), elements)
    }

    /// The largest number the script was given.
    pub(super) fn scale(&self) -> f64 {
        self.scale
    }

    /// The elements of a tensor.
    pub(super) fn elements(&self, tensor: TensorHandle) -> Result<&Elements, Halt> {
        self.get(tensor).map(|tensor| &tensor.elements)
    }

    /// Where and how an element first stopped being what its value says.
    pub(super) fn cause(&self, element: &Bounded) -> Option<(Place, Cause)> {
        let step = element.origin?;
        let cause = self.causes.get(&step).copied().unwrap_or(Cause::Below);
        Some((self.places.get(step).copied().unwrap_or_default(), cause))
    }

    /// The place of the first `item` that read a number which is not exact.
    pub(super) fn uncertain_item(&self) -> Option<Place> {
        self.uncertain_item
    }

    fn get(&self, tensor: TensorHandle) -> Result<&Tensor, Halt> {
        usize::try_from(tensor.raw())
            .ok()
            .and_then(|place| self.made.get(place))
            .ok_or_else(|| misfit("tensor"))
    }

    fn keep(&mut self, shape: Vec<usize>, elements: Elements) -> TensorHandle {
        self.made.push(Tensor { shape, elements });
        TensorHandle::from_raw(self.made.len() as u64 - 1)
    }

    fn numbers(
        &self,
        tensor: TensorHandle,
        operation: &str,
    ) -> Result<(&[usize], &[Bounded]), Halt> {
        let tensor = self.get(tensor)?;
        match &tensor.elements {
            Elements::Numbers(numbers) => Ok((&tensor.shape, numbers)),
            _ => Err(misfit(operation)),
        }
    }

    fn whole(&self, tensor: TensorHandle, operation: &str) -> Result<(&[usize], &[i64]), Halt> {
        let tensor = self.get(tensor)?;
        match &tensor.elements {
            Elements::Whole(whole) => Ok((&tensor.shape, whole)),
            _ => Err(misfit(operation)),
        }
    }

    /// Keeps the numbers step `at` computed, each held to the range of `f32`.
    fn settle(&mut self, at: usize, shape: Vec<usize>, mut numbers: Vec<Bounded>) -> TensorHandle {
        for number in &mut numbers {
            let cause = number.origin.and_then(|step| self.causes.get(&step));
            if !number.stays_finite() {
                if !matches!(cause, Some(Cause::Beyond(_))) {
                    self.causes.insert(at, Cause::Beyond(number.value));
                    number.origin = Some(at);
                }
                number.rounding = f64::INFINITY;
                continue;
            }
            if matches!(cause, Some(Cause::Cancelled)) && number.value.abs() < SMALLEST {
                number.origin = None;
            }
            *number = number.settled(at);
        }
        self.keep(shape, Elements::Numbers(numbers))
    }

    /// Answers `request`, which the script sent from `place`, taking from `allowance`.
    pub(super) fn answer(
        &mut self,
        request: Request,
        place: Place,
        allowance: &mut Allowance,
    ) -> Result<Reply, Halt> {
        allowance.take(self, &request)?;
        let at = self.places.len();
        self.places.push(place);
        let made = match request {
            Request::Shape(x) => return self.shape_of(x).map(Reply::Shape),
            Request::DType(x) => return self.dtype_of(x).map(Reply::DType),
            Request::Item(x) => return self.item(x, place).map(Reply::Number),
            Request::State(key) => {
                return Ok(Reply::MaybeTensor(self.states.get(&key).copied()));
            }
            Request::SetState(key, x) => {
                self.get(x)?;
                self.states.insert(key, x);
                return Ok(Reply::Unit);
            }
            Request::Random(..) => {
                return Err(Halt::new(
                    Fault::Unrepeatable,
                    "this draws random numbers, so the result cannot be computed a second time \
                     and compared",
                    "a loss, a metric and a schedule have to depend on their inputs only: use \
                     fixed numbers instead, or move the random part into a layer or a sampler",
                ));
            }
            Request::Reevaluate(_) => {
                return Err(Halt::new(
                    Fault::NotAvailable,
                    "`reevaluate` is available only inside `step_all`",
                    "move the code that evaluates the loss again into `fn step_all(params, lr)`",
                ));
            }
            Request::Scalar(value) => {
                self.keep(Vec::new(), Elements::Numbers(vec![entered(value)]))
            }
            Request::Full(shape, value) => {
                let count = element_count(&shape).ok_or_else(|| misfit("full"))?;
                self.keep(shape, Elements::Numbers(vec![entered(value); count]))
            }
            Request::TensorF32(shape, values) => {
                if element_count(&shape) != Some(values.len()) {
                    return Err(misfit("tensor"));
                }
                let numbers = values.into_iter().map(entered).collect();
                self.keep(shape, Elements::Numbers(numbers))
            }
            Request::TensorI64(shape, values) => {
                if element_count(&shape) != Some(values.len()) {
                    return Err(misfit("tensor_int"));
                }
                self.keep(shape, Elements::Whole(values))
            }
            Request::Unary(function, x) => {
                let (shape, numbers) = self.numbers(x, function.name())?;
                let made = numbers.iter().map(|x| x.unary(function, at)).collect();
                let shape = shape.to_vec();
                self.settle(at, shape, made)
            }
            Request::Binary(operator, a, b) => self.binary(at, operator, a, b)?,
            Request::Compare(comparison, a, b) => self.compare(comparison, a, b)?,
            Request::Where(condition, a, b) => self.choose(at, condition, a, b)?,
            Request::Cast(x, dtype) => self.cast(at, x, dtype)?,
            Request::Matmul(a, b) => self.matmul(at, a, b)?,
            Request::Detach(x) => {
                let tensor = self.get(x)?.clone();
                self.keep(tensor.shape, tensor.elements)
            }
            Request::Transpose(..)
            | Request::Reshape(..)
            | Request::Slice(..)
            | Request::Select(..)
            | Request::Gather(..) => self.moved(&request)?,
            Request::Reduce(reduction, x, axis) => self.reduce(at, reduction, x, axis)?,
            Request::Argmax(x, axis) => self.argmax(x, axis)?,
            Request::Softmax(x, axis) => self.softmax(at, x, axis, false)?,
            Request::LogSoftmax(x, axis) => self.softmax(at, x, axis, true)?,
            Request::Norm(x) => {
                let (_, numbers) = self.numbers(x, "norm")?;
                let norm = euclidean(numbers);
                self.settle(at, Vec::new(), vec![norm])
            }
            Request::LayerNorm(x, gain, bias, epsilon) => {
                let (shape, lines) = self.normalized(x, "layer_norm", |line| {
                    centered_and_scaled(line, entered(epsilon), at)
                })?;
                let (gain_shape, gain) = self.numbers(gain, "layer_norm")?;
                let (shape, scaled) =
                    combined(Binary::Multiply, (&shape, &lines), (gain_shape, gain))
                        .ok_or_else(|| misfit("layer_norm"))?;
                let (bias_shape, bias) = self.numbers(bias, "layer_norm")?;
                let (shape, made) = combined(Binary::Add, (&shape, &scaled), (bias_shape, bias))
                    .ok_or_else(|| misfit("layer_norm"))?;
                self.settle(at, shape, made)
            }
            Request::RmsNorm(x, gain, epsilon) => {
                let (shape, lines) = self.normalized(x, "rms_norm", |line| {
                    divided_by_size(line.to_vec(), entered(epsilon), at)
                })?;
                let (gain_shape, gain) = self.numbers(gain, "rms_norm")?;
                let (shape, made) =
                    combined(Binary::Multiply, (&shape, &lines), (gain_shape, gain))
                        .ok_or_else(|| misfit("rms_norm"))?;
                self.settle(at, shape, made)
            }
        };
        Ok(Reply::Tensor(made))
    }

    /// The single number of a tensor, as a plain number of the script. Its bound does not
    /// cross with it, so whether it has one is noted.
    fn item(&mut self, x: TensorHandle, place: Place) -> Result<f64, Halt> {
        let (value, error) = match &self.get(x)?.elements {
            Elements::Numbers(numbers) => match numbers.as_slice() {
                [number] => (number.value, number.error()),
                _ => return Err(misfit("item")),
            },
            Elements::Whole(whole) => match whole.as_slice() {
                [whole] => (*whole as f64, 0.0),
                _ => return Err(misfit("item")),
            },
            Elements::Truth(truths) => match truths.as_slice() {
                [truth] if truth.sure => (f64::from(u8::from(truth.holds)), 0.0),
                [_] => {
                    return Err(undecided(
                        "`item` reads the outcome of a comparison that is so close that rounding \
                         may turn it"
                            .to_owned(),
                    ));
                }
                _ => return Err(misfit("item")),
            },
        };
        if error == 0.0 {
            return Ok(value);
        }
        if !error.is_finite() {
            return Err(undecided(format!(
                "`item` reads {value:e}, which left the range of f32 on the way: computed in f32 \
                 it may be infinite or not a number"
            )));
        }
        self.uncertain_item.get_or_insert(place);
        Ok(match &mut self.items {
            Items::AsComputed => value,
            Items::Moved(state) => {
                // The generator of the script's thread is another one; here a step of an
                // odd multiplier, whose highest bit is well mixed, is enough.
                *state = state
                    .wrapping_mul(0x5851_F42D_4C95_7F2D)
                    .wrapping_add(0x1405_7B7E_F767_814F);
                if *state >> 63 == 0 {
                    value + error
                } else {
                    value - error
                }
            }
        })
    }

    fn binary(
        &mut self,
        at: usize,
        operator: Binary,
        a: TensorHandle,
        b: TensorHandle,
    ) -> Result<TensorHandle, Halt> {
        let name = operator.name();
        let (left, right) = (self.numbers(a, name)?, self.numbers(b, name)?);
        // `x * x` moves with `x` once, not as two values that are off on their own.
        let (shape, mut made) = if operator == Binary::Multiply && a == b {
            let squares = left.1.iter().map(|x| x.square()).collect();
            (left.0.to_vec(), squares)
        } else {
            combined(operator, left, right).ok_or_else(|| misfit(name))?
        };
        if matches!(operator, Binary::Add | Binary::Subtract) {
            // Digits lost here for good: noted, so that a message can name the place.
            let floor = UNDETERMINED * UNDETERMINED * self.scale;
            for number in &mut made {
                let error = number.error();
                let lost = number.origin.is_none()
                    && error > floor
                    && !at_most(error, UNDETERMINED * number.value.abs());
                if lost {
                    self.causes.entry(at).or_insert(Cause::Cancelled);
                    number.origin = Some(at);
                }
            }
        }
        Ok(self.settle(at, shape, made))
    }

    fn compare(
        &mut self,
        comparison: Comparison,
        a: TensorHandle,
        b: TensorHandle,
    ) -> Result<TensorHandle, Halt> {
        let name = comparison.name();
        let (left, right) = (self.get(a)?, self.get(b)?);
        let (shape, places) = pairs(&left.shape, &right.shape).ok_or_else(|| misfit(name))?;
        let sure = |holds: bool| Truth { holds, sure: true };
        let truths: Option<Vec<Truth>> = match (&left.elements, &right.elements) {
            (Elements::Numbers(a), Elements::Numbers(b)) => places
                .iter()
                .map(|(one, other)| Some(compared(comparison, a.get(*one)?, b.get(*other)?)))
                .collect(),
            (Elements::Whole(a), Elements::Whole(b)) => places
                .iter()
                .map(|(one, other)| {
                    let (one, other) = (a.get(*one)?, b.get(*other)?);
                    Some(sure(match comparison {
                        Comparison::Greater => one > other,
                        Comparison::Equal => one == other,
                    }))
                })
                .collect(),
            (Elements::Truth(a), Elements::Truth(b)) => places
                .iter()
                .map(|(one, other)| {
                    let (one, other) = (a.get(*one)?, b.get(*other)?);
                    Some(Truth {
                        holds: match comparison {
                            Comparison::Greater => one.holds && !other.holds,
                            Comparison::Equal => one.holds == other.holds,
                        },
                        sure: one.sure && other.sure,
                    })
                })
                .collect(),
            _ => None,
        };
        let truths = truths.ok_or_else(|| misfit(name))?;
        Ok(self.keep(shape, Elements::Truth(truths)))
    }

    fn choose(
        &mut self,
        at: usize,
        condition: TensorHandle,
        when_true: TensorHandle,
        when_false: TensorHandle,
    ) -> Result<TensorHandle, Halt> {
        let fail = || misfit("choose");
        let (condition, yes, no) = (
            self.get(condition)?,
            self.get(when_true)?,
            self.get(when_false)?,
        );
        let Elements::Truth(truths) = &condition.elements else {
            return Err(fail());
        };
        let shape = broadcast_fixed(&yes.shape, &no.shape)
            .and_then(|sources| broadcast_fixed(&condition.shape, &sources))
            .ok_or_else(fail)?;
        let count = element_count(&shape).ok_or_else(fail)?;
        let spread = |tensor: &Tensor| {
            tensor
                .elements
                .at((0..count).map(|place| broadcast_place(place, &shape, &tensor.shape)))
        };
        let truths: Vec<Truth> = (0..count)
            .map(|place| {
                truths
                    .get(broadcast_place(place, &shape, &condition.shape))
                    .copied()
            })
            .collect::<Option<_>>()
            .ok_or_else(fail)?;
        let (yes, no) = (spread(yes).ok_or_else(fail)?, spread(no).ok_or_else(fail)?);
        let mut hangs = false;
        let elements = match (yes, no) {
            (Elements::Numbers(yes), Elements::Numbers(no)) => {
                let chosen = truths.iter().zip(yes.iter().zip(&no));
                Elements::Numbers(
                    chosen
                        .map(|(truth, (yes, no))| {
                            let chosen = if truth.holds { yes } else { no };
                            if truth.sure || yes.value == no.value && yes.error() == no.error() {
                                return *chosen;
                            }
                            hangs = true;
                            let gap = (yes.value - no.value).abs();
                            let gap = if gap.is_nan() { f64::INFINITY } else { gap };
                            Bounded {
                                value: chosen.value,
                                rounding: yes.rounding.max(no.rounding) + gap,
                                range: yes.range.max(no.range),
                                origin: yes.origin.or(no.origin).or(Some(at)),
                            }
                        })
                        .collect(),
                )
            }
            (Elements::Whole(yes), Elements::Whole(no)) => {
                let chosen = truths.iter().zip(yes.iter().zip(&no));
                Elements::Whole(
                    chosen
                        .map(|(truth, (yes, no))| {
                            if !truth.sure && yes != no {
                                return Err(undecided(
                                    "`choose` takes a whole number by a comparison that is so \
                                     close that rounding may turn it"
                                        .to_owned(),
                                ));
                            }
                            Ok(if truth.holds { *yes } else { *no })
                        })
                        .collect::<Result<_, _>>()?,
                )
            }
            (Elements::Truth(yes), Elements::Truth(no)) => {
                let chosen = truths.iter().zip(yes.iter().zip(&no));
                Elements::Truth(
                    chosen
                        .map(|(truth, (yes, no))| {
                            let chosen = if truth.holds { yes } else { no };
                            Truth {
                                holds: chosen.holds,
                                sure: chosen.sure
                                    && (truth.sure
                                        || (yes.holds == no.holds && yes.sure && no.sure)),
                            }
                        })
                        .collect(),
                )
            }
            _ => return Err(fail()),
        };
        if hangs {
            self.causes.insert(at, Cause::Undecided);
        }
        Ok(self.keep(shape, elements))
    }

    fn cast(&mut self, at: usize, x: TensorHandle, dtype: DType) -> Result<TensorHandle, Halt> {
        let tensor = self.get(x)?;
        let shape = tensor.shape.clone();
        let hangs = match &tensor.elements {
            Elements::Truth(truths) => {
                dtype == DType::F32 && truths.iter().any(|truth| !truth.sure)
            }
            _ => false,
        };
        let elements = match (&tensor.elements, dtype) {
            (Elements::Numbers(_), DType::F32)
            | (Elements::Whole(_), DType::I64)
            | (Elements::Truth(_), DType::Bool) => tensor.elements.clone(),
            (Elements::Numbers(numbers), DType::Bool) => Elements::Truth(
                numbers
                    .iter()
                    .map(|x| {
                        let equal = compared(Comparison::Equal, x, &Bounded::exact(0.0));
                        Truth {
                            holds: !equal.holds,
                            ..equal
                        }
                    })
                    .collect(),
            ),
            (Elements::Numbers(numbers), DType::I64) => {
                Elements::Whole(numbers.iter().map(whole_part).collect::<Result<_, _>>()?)
            }
            (Elements::Whole(whole), DType::F32) => Elements::Numbers(
                whole
                    .iter()
                    .map(|whole| {
                        let off = (*whole as f32) as i128 - i128::from(*whole);
                        Bounded {
                            rounding: off.unsigned_abs() as f64,
                            ..Bounded::exact(*whole as f64)
                        }
                    })
                    .collect(),
            ),
            (Elements::Whole(whole), DType::Bool) => Elements::Truth(
                whole
                    .iter()
                    .map(|whole| Truth {
                        holds: *whole != 0,
                        sure: true,
                    })
                    .collect(),
            ),
            (Elements::Truth(truths), DType::F32) => Elements::Numbers(
                truths
                    .iter()
                    .map(|truth| Bounded {
                        rounding: if truth.sure { 0.0 } else { 1.0 },
                        origin: (!truth.sure).then_some(at),
                        ..Bounded::exact(f64::from(u8::from(truth.holds)))
                    })
                    .collect(),
            ),
            (Elements::Truth(truths), DType::I64) => Elements::Whole(
                truths
                    .iter()
                    .map(|truth| {
                        if truth.sure {
                            Ok(i64::from(truth.holds))
                        } else {
                            Err(undecided(
                                "`cast` turns the outcome of a comparison into a whole number, \
                                 and the comparison is so close that rounding may turn it"
                                    .to_owned(),
                            ))
                        }
                    })
                    .collect::<Result<_, _>>()?,
            ),
        };
        if hangs {
            self.causes.insert(at, Cause::Undecided);
        }
        Ok(self.keep(shape, elements))
    }

    fn matmul(
        &mut self,
        at: usize,
        a: TensorHandle,
        b: TensorHandle,
    ) -> Result<TensorHandle, Halt> {
        let fail = || misfit("matmul");
        let ((left_shape, left), (right_shape, right)) =
            (self.numbers(a, "matmul")?, self.numbers(b, "matmul")?);
        let split = |shape: &[usize]| -> Option<(Vec<usize>, usize, usize)> {
            let (batch, matrix) = shape.split_at_checked(shape.len().checked_sub(2)?)?;
            Some((batch.to_vec(), *matrix.first()?, *matrix.last()?))
        };
        let (left_batch, rows, shared) = split(left_shape).ok_or_else(fail)?;
        let (right_batch, shared_right, columns) = split(right_shape).ok_or_else(fail)?;
        let batch = broadcast_fixed(&left_batch, &right_batch)
            .filter(|_| shared == shared_right)
            .ok_or_else(fail)?;
        let mut shape = batch.clone();
        shape.extend([rows, columns]);
        let count = element_count(&shape).ok_or_else(fail)?;
        let mut made = Vec::with_capacity(count);
        for place in 0..count {
            let (cell, index) = (place % (rows * columns), place / (rows * columns));
            let (row, column) = (cell / columns, cell % columns);
            let left_start = broadcast_place(index, &batch, &left_batch) * rows * shared;
            let right_start = broadcast_place(index, &batch, &right_batch) * shared * columns;
            let products: Vec<Bounded> = (0..shared)
                .map(|inner| {
                    let one = left.get(left_start + row * shared + inner)?;
                    let other = right.get(right_start + inner * columns + column)?;
                    Some(one.binary(Binary::Multiply, *other))
                })
                .collect::<Option<_>>()
                .ok_or_else(fail)?;
            made.push(summed(&products));
        }
        Ok(self.settle(at, shape, made))
    }

    /// The requests that move elements without computing with them.
    fn moved(&mut self, request: &Request) -> Result<TensorHandle, Halt> {
        let fail = || misfit("a change of shape");
        let (x, shape, places): (TensorHandle, Vec<usize>, Vec<usize>) = match request {
            Request::Reshape(x, shape) => {
                let count = element_count(&self.get(*x)?.shape);
                if count.is_none() || element_count(shape) != count {
                    return Err(misfit("reshape"));
                }
                (*x, shape.clone(), (0..count.unwrap_or_default()).collect())
            }
            Request::Transpose(x, first, second) => {
                let from = &self.get(*x)?.shape;
                if *first.max(second) >= from.len() {
                    return Err(misfit("transpose"));
                }
                let mut shape = from.clone();
                shape.swap(*first, *second);
                let count = element_count(&shape).ok_or_else(fail)?;
                let places = (0..count)
                    .map(|place| {
                        let mut positions = positions(place, &shape);
                        positions.swap(*first, *second);
                        positions
                            .iter()
                            .zip(from)
                            .fold(0, |place, (position, length)| place * length + position)
                    })
                    .collect();
                (*x, shape, places)
            }
            Request::Slice(x, axis, start, length) => {
                let chosen: Vec<usize> = (0..*length).map(|step| start + step).collect();
                let (shape, places) = self.along(*x, *axis, chosen.len(), |_, step, _| {
                    chosen.get(step).copied()
                })?;
                (*x, shape, places)
            }
            Request::Select(x, axis, indices) => {
                let (_, chosen) = self.whole(*indices, "select")?;
                let (shape, places) = self.along(*x, *axis, chosen.len(), |_, step, _| {
                    chosen
                        .get(step)
                        .and_then(|index| usize::try_from(*index).ok())
                })?;
                (*x, shape, places)
            }
            Request::Gather(x, axis, indices) => {
                let (index_shape, chosen) = self.whole(*indices, "gather")?;
                let lines = Lines::along(index_shape, *axis).ok_or_else(fail)?;
                let (shape, places) =
                    self.along(*x, *axis, lines.length, |outer, step, inner| {
                        chosen
                            .get(lines.place(outer, step, inner))
                            .and_then(|index| usize::try_from(*index).ok())
                    })?;
                if shape != index_shape {
                    return Err(misfit("gather"));
                }
                (*x, shape, places)
            }
            _ => return Err(fail()),
        };
        let elements = self
            .get(x)?
            .elements
            .at(places.into_iter())
            .ok_or_else(fail)?;
        Ok(self.keep(shape, elements))
    }

    /// The shape of `x` with `length` positions along `axis`, and for every element the
    /// place it is taken from: the position `pick` names along the axis.
    fn along(
        &self,
        x: TensorHandle,
        axis: usize,
        length: usize,
        pick: impl Fn(usize, usize, usize) -> Option<usize>,
    ) -> Result<(Vec<usize>, Vec<usize>), Halt> {
        let fail = || misfit("a choice along an axis");
        let mut shape = self.get(x)?.shape.clone();
        let from = Lines::along(&shape, axis).ok_or_else(fail)?;
        shape[axis] = length;
        let count = element_count(&shape).ok_or_else(fail)?;
        let mut places = Vec::with_capacity(count);
        if count > 0 {
            for outer in 0..from.outer {
                for step in 0..length {
                    for inner in 0..from.inner {
                        let position = pick(outer, step, inner)
                            .filter(|position| *position < from.length)
                            .ok_or_else(fail)?;
                        places.push(from.place(outer, position, inner));
                    }
                }
            }
        }
        Ok((shape, places))
    }

    fn reduce(
        &mut self,
        at: usize,
        reduction: Reduction,
        x: TensorHandle,
        axis: Option<usize>,
    ) -> Result<TensorHandle, Halt> {
        let fail = || misfit(reduction.name());
        let (shape, numbers) = self.numbers(x, reduction.name())?;
        let fold = |line: &[Bounded]| match reduction {
            Reduction::Sum => Some(summed(line)),
            _ => Bounded::fold(reduction, line),
        };
        let (shape, made) = match axis {
            None => (Vec::new(), vec![fold(numbers).ok_or_else(fail)?]),
            Some(axis) => {
                let lines = Lines::along(shape, axis).ok_or_else(fail)?;
                let made: Option<Vec<Bounded>> = lines
                    .each()
                    .map(|line| fold(&lines.of(numbers, line)))
                    .collect();
                let mut shape = shape.to_vec();
                shape[axis] = 1;
                (shape, made.ok_or_else(fail)?)
            }
        };
        Ok(self.settle(at, shape, made))
    }

    fn argmax(&mut self, x: TensorHandle, axis: usize) -> Result<TensorHandle, Halt> {
        let fail = || misfit("argmax");
        let (shape, numbers) = self.numbers(x, "argmax")?;
        let lines = Lines::along(shape, axis).ok_or_else(fail)?;
        let mut chosen = Vec::new();
        for line in lines.each() {
            let line = lines.of(numbers, line);
            let mut best = 0;
            for (place, number) in line.iter().enumerate() {
                if number.value > line[best].value {
                    best = place;
                }
            }
            let largest = line.get(best).ok_or_else(fail)?;
            let close = line.iter().enumerate().find(|(place, number)| {
                *place != best && !compared(Comparison::Greater, largest, number).sure
            });
            if let Some((_, other)) = close {
                return Err(undecided(format!(
                    "`argmax` chooses between {:e} and {:e}, which are so close that rounding \
                     may turn the order",
                    largest.value, other.value
                )));
            }
            chosen.push(best as i64);
        }
        let mut shape = shape.to_vec();
        shape[axis] = 1;
        Ok(self.keep(shape, Elements::Whole(chosen)))
    }

    fn softmax(
        &mut self,
        at: usize,
        x: TensorHandle,
        axis: usize,
        logarithm: bool,
    ) -> Result<TensorHandle, Halt> {
        let (shape, numbers) = self.numbers(x, "softmax")?;
        let lines = Lines::along(shape, axis).ok_or_else(|| misfit("softmax"))?;
        let mut made = numbers.to_vec();
        for line in lines.each() {
            let shares = shares(&lines.of(numbers, line), logarithm);
            for (position, share) in shares.into_iter().enumerate() {
                if let Some(place) = made.get_mut(lines.place(line.0, position, line.1)) {
                    *place = share;
                }
            }
        }
        let shape = shape.to_vec();
        Ok(self.settle(at, shape, made))
    }

    /// The numbers of `x` with `normalize` applied to every line along the last axis.
    fn normalized(
        &self,
        x: TensorHandle,
        operation: &str,
        normalize: impl Fn(&[Bounded]) -> Vec<Bounded>,
    ) -> Result<(Vec<usize>, Vec<Bounded>), Halt> {
        let (shape, numbers) = self.numbers(x, operation)?;
        let length = *shape.last().ok_or_else(|| misfit(operation))?;
        let made = numbers.chunks(length.max(1)).flat_map(normalize).collect();
        Ok((shape.to_vec(), made))
    }
}

/// A plain number of the script as the element it becomes. An infinity a script writes, as
/// a mask of scores does, is exact.
fn entered(value: f64) -> Bounded {
    if value.is_finite() {
        Bounded::of_number(value, value as f32, 0.0)
    } else {
        Bounded::exact(value)
    }
}

/// The position along every axis of the element at `place`.
fn positions(place: usize, shape: &[usize]) -> Vec<usize> {
    let mut rest = place;
    let mut positions = vec![0; shape.len()];
    for (position, length) in positions.iter_mut().zip(shape).rev() {
        *position = rest % length;
        rest /= length;
    }
    positions
}

/// A shape, and for every element of it its places in the two tensors that broadcast to it.
type Paired = (Vec<usize>, Vec<(usize, usize)>);

/// The shape two shapes broadcast to, and for every element its places in the two.
fn pairs(left: &[usize], right: &[usize]) -> Option<Paired> {
    let shape = broadcast_fixed(left, right)?;
    let places = (0..element_count(&shape)?)
        .map(|place| {
            (
                broadcast_place(place, &shape, left),
                broadcast_place(place, &shape, right),
            )
        })
        .collect();
    Some((shape, places))
}

/// `operator` on matching elements of two tensors, with broadcasting.
fn combined(
    operator: Binary,
    (left_shape, left): (&[usize], &[Bounded]),
    (right_shape, right): (&[usize], &[Bounded]),
) -> Option<(Vec<usize>, Vec<Bounded>)> {
    let (shape, places) = pairs(left_shape, right_shape)?;
    let made: Option<Vec<Bounded>> = places
        .into_iter()
        .map(|(one, other)| Some(left.get(one)?.binary(operator, *right.get(other)?)))
        .collect();
    Some((shape, made?))
}

/// The sum of a line; the sum of nothing is 0.
fn summed(line: &[Bounded]) -> Bounded {
    Bounded::fold(Reduction::Sum, line).unwrap_or(Bounded::exact(0.0))
}

/// How two elements compare, and whether they compare so however they are rounded.
fn compared(comparison: Comparison, left: &Bounded, right: &Bounded) -> Truth {
    let (a, b) = (left.value, right.value);
    let exact = left.error() + right.error() == 0.0;
    Truth {
        holds: match comparison {
            Comparison::Greater => a > b,
            Comparison::Equal => a == b,
        },
        sure: exact || left.apart_from(right),
    }
}

/// The whole number an element becomes when its fraction is cut off.
fn whole_part(x: &Bounded) -> Result<i64, Halt> {
    let room = MARGIN * x.error();
    let (low, high) = ((x.value - room).trunc(), (x.value + room).trunc());
    if low == high && low.abs() < 9_223_372_036_854_775_808.0 {
        return Ok(low as i64);
    }
    Err(undecided(format!(
        "`cast` cuts {:e} to a whole number, and rounding may move it past the next one",
        x.value
    )))
}

/// The Euclidean norm of `line`, which the tensor operations scale before they square, so
/// that no square leaves the range.
fn euclidean(line: &[Bounded]) -> Bounded {
    let root = |field: fn(&Bounded) -> f64| -> f64 {
        line.iter().map(|x| field(x) * field(x)).sum::<f64>().sqrt()
    };
    let value = root(|x| x.value);
    Bounded {
        value,
        rounding: root(|x| x.rounding) + (line.len() + 8) as f64 * UNIT * value,
        range: root(|x| x.range),
        origin: line.iter().find_map(|x| x.origin),
    }
}

/// The softmax of a line, or its logarithm, for which [`Bounded::log_softmax`] states the
/// bound. A common shift of all scores leaves the shares as they are, so what moves a share
/// is how far each score is off on its own. A share is never 0 in exact arithmetic, but next
/// to the others one below the smallest normal `f32` counts as rounding, not as a value that
/// is lost.
fn shares(line: &[Bounded], logarithm: bool) -> Vec<Bounded> {
    if logarithm {
        return Bounded::log_softmax(line);
    }
    let largest = line
        .iter()
        .map(|x| x.value)
        .fold(f64::NEG_INFINITY, f64::max);
    let worst = line.iter().map(Bounded::error).fold(0.0, f64::max);
    let total: f64 = line.iter().map(|x| (x.value - largest).exp()).sum();
    let count = line.len() as f64;
    line.iter()
        .map(|x| {
            let distance = largest - x.value;
            if distance == f64::INFINITY && x.error() == 0.0 {
                // Minus infinity masks a score: its share is exactly 0.
                return Bounded::exact(0.0);
            }
            // The rounding of the difference to the largest score and of the sum.
            let shifted = x.error() + worst + 2.0 * UNIT * distance;
            let value = (-distance).exp() / total;
            let factor = 2.0 * shifted + 4.0 * FUNCTION + count * UNIT;
            let rounding = value * factor.exp_m1() + SMALLEST;
            Bounded {
                value,
                rounding: if rounding.is_nan() {
                    f64::INFINITY
                } else {
                    rounding
                },
                range: 0.0,
                origin: x.origin,
            }
        })
        .collect()
}

/// A line minus its mean, divided by its standard deviation with `epsilon` added to the
/// variance. The smallest value is taken away first, as the tensor operations do, so that
/// the bounds follow the spread of the line and not its distance from zero.
fn centered_and_scaled(line: &[Bounded], epsilon: Bounded, at: usize) -> Vec<Bounded> {
    let smallest = line
        .iter()
        .copied()
        .reduce(|least, x| if x.value < least.value { x } else { least })
        .unwrap_or(Bounded::exact(0.0));
    let lifted: Vec<Bounded> = line
        .iter()
        .map(|x| x.binary(Binary::Subtract, smallest))
        .collect();
    let mean = Bounded::fold(Reduction::Mean, &lifted).unwrap_or(Bounded::exact(0.0));
    let centered = lifted
        .iter()
        .map(|x| x.binary(Binary::Subtract, mean))
        .collect();
    divided_by_size(centered, epsilon, at)
}

/// A line divided by the root of the mean of its squares plus `epsilon`. A line of zeros
/// stays one.
fn divided_by_size(line: Vec<Bounded>, epsilon: Bounded, at: usize) -> Vec<Bounded> {
    let squares: Vec<Bounded> = line.iter().map(|x| x.square()).collect();
    let mean = Bounded::fold(Reduction::Mean, &squares).unwrap_or(Bounded::exact(0.0));
    let size = mean.binary(Binary::Add, epsilon).unary(Unary::Sqrt, at);
    if size.value == 0.0 && size.error() == 0.0 {
        return line;
    }
    line.iter()
        .map(|x| x.binary(Binary::Divide, size))
        .collect()
}
