//! The tensor budget of one call. Every value of every tensor the tensor operations make
//! for the script counts against it, and so does every copy of a state, written or read
//! back. So does the work of every operation. An operation is refused before it runs if the
//! values it would make or the work it would do do not fit, so a refused operation makes
//! nothing and does nothing.
//!
//! Both come from one description of each operation as the steps the tensor operations
//! take for it ([`steps`]): the tensors each step reads and the one it makes, by shape. A
//! composite operation, such as a normalization, is described by every step of its
//! composition in [`Ops`], each with its actual shapes, broadcasting included; the values
//! of its input read to check its sums ([`super::headroom`]) are a step as well. The values
//! of an operation are the values of every tensor its steps make. Its work is, for every
//! step, the walk over every tensor the step reads and makes (the product of its lengths,
//! a length of 0 counted as 1), and for a matrix product its multiplications as well (the
//! product of the batch lengths and of rows, shared length and columns, 0 counted as 1). A
//! count that does not fit in `u64` is no number at all: it never fits, whatever the limit.

use super::{headroom, refused};
use crate::error::Fault;
use crate::protocol::{Halt, Request};
use easylabs_api::shape::broadcast_fixed;
use easylabs_api::{Ops, TensorHandle, element_count};
use easylabs_ir::DType;
use std::collections::BTreeMap;

/// What the budget asks about a tensor before an operation runs. The tensor operations
/// answer it, and so do the tensors a script is computed again on.
pub(crate) trait Shapes {
    /// The length of every axis of the tensor.
    fn shape_of(&self, tensor: TensorHandle) -> Result<Vec<usize>, Halt>;
    /// The type of the elements of the tensor.
    fn dtype_of(&self, tensor: TensorHandle) -> Result<DType, Halt>;
}

impl<T: Ops + ?Sized> Shapes for T {
    fn shape_of(&self, tensor: TensorHandle) -> Result<Vec<usize>, Halt> {
        self.shape(tensor).map_err(refused)
    }

    fn dtype_of(&self, tensor: TensorHandle) -> Result<DType, Halt> {
        self.dtype(tensor).map_err(refused)
    }
}

/// A number of values or of work, or `None` for one too large for `u64`, which never fits.
type Count = Option<u64>;

/// The states the script kept, by key, with their number of values, and the sum their
/// limit is about: every state with its values and one more. It lives as long as the
/// script, so that reading a state kept in an earlier call is counted before the copy is
/// made, and so that a new state is checked against the sum without adding all of them up
/// again.
#[derive(Debug, Default)]
pub(crate) struct KeptSizes {
    sizes: BTreeMap<String, u64>,
    total: u64,
}

impl KeptSizes {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The values of the state kept under `key` and one more, or 0 if there is none. The
    /// sum of these never passed the limit of the states, so this is a number.
    pub(crate) fn weight(&self, key: &str) -> u64 {
        self.sizes.get(key).map_or(0, |values| values + 1)
    }

    /// The values of all states kept, each with one more.
    pub(crate) fn total(&self) -> u64 {
        self.total
    }

    /// Notes that `key` now holds `values` values. The sum follows with [`Self::set_total`]
    /// once every state of a call is kept.
    pub(crate) fn insert(&mut self, key: String, values: u64) {
        self.sizes.insert(key, values);
    }

    /// Notes the sum of all states, which the caller worked out and checked against the
    /// limit as the states were written.
    pub(crate) fn set_total(&mut self, total: u64) {
        self.total = total;
    }
}

/// Counts the tensor values a script creates in one call, and the work of its tensor
/// operations, against their limits.
#[derive(Debug)]
pub(crate) struct TensorBudget {
    used: u64,
    limit: u64,
    work: u64,
    work_limit: u64,
}

/// The values an operation will make, counted from the shapes of its inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Plan {
    /// The values of the tensors it returns.
    pub result: u64,
    /// The values of the intermediate results of a composite operation.
    pub between: u64,
}

impl TensorBudget {
    /// A budget of `limit` values and `work_limit` work.
    pub(crate) fn new(limit: u64, work_limit: u64) -> Self {
        Self {
            used: 0,
            limit,
            work: 0,
            work_limit,
        }
    }

    /// Reserves the values `request` will make and the work it will do, before it runs;
    /// takes neither if one does not fit.
    pub(crate) fn reserve<S: Shapes + ?Sized>(
        &mut self,
        ops: &S,
        request: &Request,
    ) -> Result<Plan, Halt> {
        let steps = steps(ops, request)?;
        let plan = self.charge(&steps)?;
        if matches!(request, Request::Reevaluate(_)) {
            // Each step of a second look at the loss makes one of the tensors it returns:
            // the loss and the gradients. None of them is an intermediate result.
            return Ok(Plan {
                result: plan.result.saturating_add(plan.between),
                between: 0,
            });
        }
        Ok(plan)
    }

    /// Takes the values and the work of a copy of a tensor of this shape, such as keeping
    /// a state or reading one back: one step that reads the tensor and makes its copy.
    /// Returns the number of values.
    pub(super) fn take_copy(&mut self, shape: &[usize]) -> Result<u64, Halt> {
        let copy = Step {
            reads: vec![shape.to_vec()],
            makes: Some(shape.to_vec()),
            multiplications: Some(0),
        };
        Ok(self.charge(&[copy])?.result)
    }

    /// Takes the work and then the values of `steps`, or refuses without taking either.
    fn charge(&mut self, steps: &[Step]) -> Result<Plan, Halt> {
        let work = work_of(steps).and_then(|work| self.work.checked_add(work));
        if work.is_none_or(|work| work > self.work_limit) {
            return Err(self.too_much_work(work));
        }
        let (result, between) = values_of(steps);
        let used = total(&[result, between]).and_then(|count| self.used.checked_add(count));
        let (Some(result), Some(between), Some(used)) = (result, between, used) else {
            return Err(self.too_many_values(None));
        };
        if used > self.limit {
            return Err(self.too_many_values(Some(used)));
        }
        self.work = work.unwrap_or(self.work);
        self.used = used;
        Ok(Plan { result, between })
    }

    /// The halt for `wanted` work in all, or for more than can be counted.
    fn too_much_work(&self, wanted: Count) -> Halt {
        let wanted = wanted.map_or_else(
            || "more units of work than can be counted".to_owned(),
            |wanted| format!("{wanted} units of work"),
        );
        Halt::new(
            Fault::TensorWork,
            format!(
                "the tensor operations of this call would do {wanted}, the limit is {}",
                self.work_limit
            ),
            "use smaller tensors, especially in `matmul`, and no tensors with huge lengths, \
             even empty ones; the work counts the product of the lengths of every tensor an \
             operation and each of its steps reads or makes, with 0 counted as 1; the limit \
             `max_tensor_work` comes from the safety profile of the project",
        )
    }

    /// The halt for `wanted` values in all, or for more than can be counted.
    fn too_many_values(&self, wanted: Count) -> Halt {
        let wanted = wanted.map_or_else(
            || "more tensor values than can be counted".to_owned(),
            |wanted| format!("{wanted} tensor values"),
        );
        Halt::new(
            Fault::TensorBudget,
            format!(
                "the script would make {wanted} in this call, the limit is {}",
                self.limit
            ),
            "make fewer or smaller tensors in one call, for example by not creating new \
             tensors inside a loop; the limit `max_tensor_values` comes from the safety \
             profile of the project",
        )
    }

    /// Books what the tensors `made` hold beyond the `planned` values of the result, in
    /// case the tensor operations made more than their shapes promised.
    pub(super) fn settle(
        &mut self,
        ops: &dyn Ops,
        planned: u64,
        made: &[TensorHandle],
    ) -> Result<(), Halt> {
        let mut actual: Count = Some(0);
        for tensor in made {
            actual = total(&[actual, size(&ops.shape(*tensor).map_err(refused)?)]);
        }
        let extra = actual.map(|actual| actual.saturating_sub(planned));
        let used = extra.and_then(|extra| self.used.checked_add(extra));
        match used {
            Some(used) if used <= self.limit => {
                self.used = used;
                Ok(())
            }
            wanted => Err(self.too_many_values(wanted)),
        }
    }
}

/// The number of values of a tensor of this shape, if it fits in `u64`: 0 for a shape with
/// a length of 0, whatever the order and the size of the other lengths.
fn size(shape: &[usize]) -> Count {
    if shape.contains(&0) {
        return Some(0);
    }
    element_count(shape).and_then(|count| u64::try_from(count).ok())
}

/// The number of values of `tensor`; a tensor too large to count is refused.
pub(super) fn values(ops: &dyn Ops, tensor: TensorHandle) -> Result<u64, Halt> {
    size(&ops.shape(tensor).map_err(refused)?).ok_or_else(|| {
        Halt::new(
            Fault::TensorBudget,
            "a tensor holds more values than can be counted",
            "make smaller tensors",
        )
    })
}

/// Refuses tensors a script only declares, by name and shape, if they hold more values
/// together than `limit`. The script does not make them: whoever uses the layer fills them
/// as declared, so their size has to be checked before anyone claims memory for them.
pub(crate) fn check_declared<'a>(
    declared: impl Iterator<Item = (&'a str, &'a [usize])>,
    limit: u64,
) -> Result<(), Halt> {
    let mut sum: Count = Some(0);
    for (name, shape) in declared {
        sum = total(&[sum, size(shape)]);
        if sum.is_some_and(|sum| sum <= limit) {
            continue;
        }
        let wanted = sum.map_or_else(
            || "more values than can be counted".to_owned(),
            |sum| format!("{sum} values"),
        );
        return Err(Halt::new(
            Fault::TensorBudget,
            format!(
                "`params` declares trainable tensors with {wanted} together, counted up to \
                 `{name}`; the limit is {limit}"
            ),
            "declare fewer or smaller trainable tensors: all of them together may hold as many \
             values as one call of the script may make; the limit `max_tensor_values` comes from \
             the safety profile of the project",
        ));
    }
    Ok(())
}

/// The steps of a walk over every position of a tensor of this shape, with every length
/// of 0 counted as 1: an operation may loop over a length even where no value lies on it.
fn loops(shape: &[usize]) -> Count {
    shape.iter().try_fold(1, |product: u64, length| {
        product.checked_mul(u64::try_from(*length).ok()?.max(1))
    })
}

/// The sum of the counts, if every one is a number and the sum fits.
fn total(counts: &[Count]) -> Count {
    counts
        .iter()
        .try_fold(0, |sum: u64, count| sum.checked_add((*count)?))
}

/// One step the tensor operations take for an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    /// The shapes of the tensors it reads.
    reads: Vec<Vec<usize>>,
    /// The shape of the tensor it makes; `None` for a step that makes none, such as reading
    /// values into main memory or a step whose shapes do not fit, which the tensor
    /// operations refuse before they allocate.
    makes: Option<Vec<usize>>,
    /// The multiplications of a matrix product; 0 for every other step.
    multiplications: Count,
}

/// The values the steps make: those of the last step, the result of the operation, and
/// those of the steps before it. A last step that makes nothing has no result.
fn values_of(steps: &[Step]) -> (Count, Count) {
    let made = |step: &Step| step.makes.as_deref().map_or(Some(0), size);
    match steps.split_last() {
        None => (Some(0), Some(0)),
        Some((last, before)) => {
            let between: Vec<Count> = before.iter().map(made).collect();
            (made(last), total(&between))
        }
    }
}

/// The work of the steps: every tensor each step reads and makes, walked once, and the
/// multiplications of a matrix product.
fn work_of(steps: &[Step]) -> Count {
    let mut counts: Vec<Count> = Vec::new();
    for step in steps {
        counts.extend(step.reads.iter().map(|shape| loops(shape)));
        counts.extend(step.makes.as_deref().map(loops));
        counts.push(step.multiplications);
    }
    total(&counts)
}

/// The steps of an operation, written down as they happen: each step returns the shape it
/// makes, and `None` where the shapes do not fit, which ends the operation.
#[derive(Debug, Default)]
struct Chain {
    steps: Vec<Step>,
}

impl Chain {
    fn step(&mut self, reads: &[&[usize]], makes: Option<Vec<usize>>) -> Option<Vec<usize>> {
        self.steps.push(Step {
            reads: reads.iter().map(|shape| shape.to_vec()).collect(),
            makes: makes.clone(),
            multiplications: Some(0),
        });
        makes
    }

    /// Reads the values of a tensor into main memory.
    fn read(&mut self, shape: &[usize]) {
        self.steps.push(Step {
            reads: vec![shape.to_vec()],
            makes: None,
            multiplications: Some(0),
        });
    }

    /// Makes a tensor of this shape from values in main memory.
    fn make(&mut self, shape: &[usize]) -> Option<Vec<usize>> {
        self.step(&[], Some(shape.to_vec()))
    }

    /// Makes a tensor without axes.
    fn scalar(&mut self) -> Option<Vec<usize>> {
        self.make(&[])
    }

    /// Makes a tensor of the shape of its input.
    fn unary(&mut self, x: &[usize]) -> Option<Vec<usize>> {
        self.step(&[x], Some(x.to_vec()))
    }

    /// Makes a tensor of the broadcast shape of two inputs.
    fn binary(&mut self, a: &[usize], b: &[usize]) -> Option<Vec<usize>> {
        self.step(&[a, b], broadcast_fixed(a, b))
    }

    /// Makes a tensor of the broadcast shape of three inputs.
    fn choose(&mut self, condition: &[usize], a: &[usize], b: &[usize]) -> Option<Vec<usize>> {
        let both = broadcast_fixed(condition, a).and_then(|both| broadcast_fixed(&both, b));
        self.step(&[condition, a, b], both)
    }

    /// Reduces all values to one, or one axis to length 1.
    fn reduce(&mut self, x: &[usize], axis: Option<usize>) -> Option<Vec<usize>> {
        let made = match axis {
            None => Some(Vec::new()),
            Some(axis) => with_length(x, axis, 1),
        };
        self.step(&[x], made)
    }

    /// The matrix product over the last two axes, with broadcasting of the leading ones.
    fn matmul(&mut self, a: &[usize], b: &[usize]) -> Option<Vec<usize>> {
        let fitting = matrix_product(a, b);
        let multiplications = fitting.as_ref().map_or(Some(0), |(_, walk)| loops(walk));
        self.steps.push(Step {
            reads: vec![a.to_vec(), b.to_vec()],
            makes: fitting.as_ref().map(|(made, _)| made.clone()),
            multiplications,
        });
        fitting.map(|(made, _)| made)
    }
}

/// The shape of a matrix product of tensors of these shapes and the lengths its
/// multiplications walk over (batch, rows, shared length, columns), or `None` if they do
/// not fit.
fn matrix_product(left: &[usize], right: &[usize]) -> Option<(Vec<usize>, Vec<usize>)> {
    let (left_batch, [rows, shared]) = split_matrix(left)?;
    let (right_batch, [shared_right, columns]) = split_matrix(right)?;
    if shared != shared_right {
        return None;
    }
    let batch = broadcast_fixed(left_batch, right_batch)?;
    let mut made = batch.clone();
    made.extend([rows, columns]);
    let mut walk = batch;
    walk.extend([rows, shared, columns]);
    Some((made, walk))
}

/// The steps the tensor operations take for `request`, from the shapes of its inputs.
///
/// A composite operation takes the steps [`Ops`] takes when it composes the operation from
/// simpler ones (its provided methods, see `easylabs_api::norms`); an implementation that
/// computes it in one piece takes fewer, so the count never falls short.
fn steps<S: Shapes + ?Sized>(ops: &S, request: &Request) -> Result<Vec<Step>, Halt> {
    let shape = |tensor: &TensorHandle| ops.shape_of(*tensor);
    let mut chain = Chain::default();
    if let Some(input) = headroom::reads(ops, request)? {
        chain.read(&shape(&input)?);
    }
    match request {
        Request::Shape(_) | Request::DType(_) | Request::State(_) | Request::SetState(..) => {}
        Request::Item(x) => chain.read(&shape(x)?),
        Request::Scalar(_) => {
            chain.scalar();
        }
        Request::TensorF32(lengths, _)
        | Request::TensorI64(lengths, _)
        | Request::Full(lengths, _)
        | Request::Random(_, lengths) => {
            chain.make(lengths);
        }
        Request::Unary(_, x)
        | Request::Cast(x, _)
        | Request::Transpose(x, ..)
        | Request::Detach(x)
        | Request::Softmax(x, _)
        | Request::LogSoftmax(x, _) => {
            chain.unary(&shape(x)?);
        }
        Request::Reshape(x, lengths) => {
            chain.step(&[&shape(x)?], Some(lengths.clone()));
        }
        Request::Binary(_, a, b) | Request::Compare(_, a, b) => {
            chain.binary(&shape(a)?, &shape(b)?);
        }
        Request::Where(condition, a, b) => {
            chain.choose(&shape(condition)?, &shape(a)?, &shape(b)?);
        }
        Request::Matmul(a, b) => {
            chain.matmul(&shape(a)?, &shape(b)?);
        }
        Request::Slice(x, axis, _, length) => {
            let x = shape(x)?;
            chain.step(&[&x], with_length(&x, *axis, *length));
        }
        Request::Select(x, axis, indices) => {
            let (x, indices) = (shape(x)?, shape(indices)?);
            let count = size(&indices).map_or(usize::MAX, |count| {
                usize::try_from(count).unwrap_or(usize::MAX)
            });
            chain.step(&[&x, &indices], with_length(&x, *axis, count));
        }
        Request::Gather(x, _, indices) => {
            let (x, indices) = (shape(x)?, shape(indices)?);
            chain.step(&[&x, &indices], Some(indices.clone()));
        }
        Request::Reduce(_, x, axis) => {
            chain.reduce(&shape(x)?, *axis);
        }
        Request::Argmax(x, axis) => {
            chain.reduce(&shape(x)?, Some(*axis));
        }
        Request::Norm(x) => {
            norm(&mut chain, &shape(x)?);
        }
        Request::LayerNorm(x, gain, bias, _) => {
            layer_norm(&mut chain, &shape(x)?, &shape(gain)?, &shape(bias)?);
        }
        Request::RmsNorm(x, gain, _) => {
            rms_norm(&mut chain, &shape(x)?, &shape(gain)?);
        }
        Request::Reevaluate(at) => {
            // The loss, a single value, and one gradient per tensor in the shape of it.
            chain.scalar();
            for tensor in at {
                chain.unary(&shape(tensor)?);
            }
        }
    }
    Ok(chain.steps)
}

/// The steps of `easylabs_api::norms::norm`.
fn norm(chain: &mut Chain, x: &[usize]) -> Option<()> {
    if element_count(x) == Some(0) {
        // The sum of nothing, and its root.
        let total = chain.reduce(x, None)?;
        chain.unary(&total)?;
        return Some(());
    }
    // The sizes, the largest of them, the scale, the values divided by it, their squares,
    // the sum, its root, and the root times the scale. A square is the product of the
    // values with themselves (`Ops::square`): a step that reads them twice.
    let magnitude = chain.unary(x)?;
    let largest = chain.reduce(&magnitude, None)?;
    let scale = scale_of(chain, &largest)?;
    let scaled = chain.binary(x, &scale)?;
    let squares = chain.binary(&scaled, &scaled)?;
    let total = chain.reduce(&squares, None)?;
    let root = chain.unary(&total)?;
    chain.binary(&root, &scale)?;
    Some(())
}

/// The steps of `easylabs_api::norms::layer_norm`.
fn layer_norm(chain: &mut Chain, x: &[usize], gain: &[usize], bias: &[usize]) -> Option<()> {
    let axis = x.len().checked_sub(1)?;
    let zero = chain.scalar()?;
    let one = chain.scalar()?;
    // Halving the lines beyond 2^126: the input without derivative, its sizes, their
    // largest per line, the limit, whether a line lies beyond it, one half, the factor of
    // each line and the input times it.
    let plain = chain.unary(x)?;
    let magnitude = chain.unary(&plain)?;
    let largest = chain.reduce(&magnitude, Some(axis))?;
    let limit = chain.scalar()?;
    let huge = chain.binary(&largest, &limit)?;
    let half = chain.scalar()?;
    let factor = chain.choose(&huge, &half, &one)?;
    let halved = chain.binary(x, &factor)?;
    // The smallest number of each line taken away: the halved lines without derivative,
    // negated, their largest per line, negated back, and the lines minus it.
    let plain = chain.unary(&halved)?;
    let flipped = chain.unary(&plain)?;
    let flipped = chain.reduce(&flipped, Some(axis))?;
    let smallest = chain.unary(&flipped)?;
    let lifted = chain.binary(&halved, &smallest)?;
    // The size of each line: the root of epsilon, it times the factor, the lifted lines
    // without derivative, their largest per line, the larger of that and the root, whether
    // it is above 0, and it or 1.
    let root = chain.scalar()?;
    let root = chain.binary(&root, &factor)?;
    let plain = chain.unary(&lifted)?;
    let spread = chain.reduce(&plain, Some(axis))?;
    let size = chain.binary(&spread, &root)?;
    let positive = chain.binary(&size, &zero)?;
    let size = chain.choose(&positive, &size, &one)?;
    // The lines divided by it, their means, the lines minus them, the root divided by the
    // size and its square (the share of epsilon), the squares of the centered lines (each
    // a product of the values with themselves) and their means, the variances.
    let unit = chain.binary(&lifted, &size)?;
    let mean = chain.reduce(&unit, Some(axis))?;
    let centered = chain.binary(&unit, &mean)?;
    let fraction = chain.binary(&root, &size)?;
    let share = chain.binary(&fraction, &fraction)?;
    let squares = chain.binary(&centered, &centered)?;
    let variance = chain.reduce(&squares, Some(axis))?;
    let normalized = divided_by_root(chain, &centered, &variance, &share)?;
    // The product with the gain and the sum with the bias.
    let scaled = chain.binary(&normalized, gain)?;
    chain.binary(&scaled, bias)?;
    Some(())
}

/// The steps of `easylabs_api::norms::rms_norm`.
fn rms_norm(chain: &mut Chain, x: &[usize], gain: &[usize]) -> Option<()> {
    let axis = x.len().checked_sub(1)?;
    let (scaled, share) = scaled_lines(chain, x, axis)?;
    // The squares (each a product of the values with themselves), their row means, the
    // lines divided by the root of mean plus epsilon, and the product with the gain.
    let squares = chain.binary(&scaled, &scaled)?;
    let mean = chain.reduce(&squares, Some(axis))?;
    let normalized = divided_by_root(chain, &scaled, &mean, &share)?;
    chain.binary(&normalized, gain)?;
    Some(())
}

/// The steps of `easylabs_api::norms::divided_by_root`: mean plus share, its root, 0 and 1,
/// whether the root is above 0, the root or 1, and the values divided by it. Returns the
/// shape of the quotients.
fn divided_by_root(
    chain: &mut Chain,
    values: &[usize],
    mean: &[usize],
    share: &[usize],
) -> Option<Vec<usize>> {
    let shifted = chain.binary(mean, share)?;
    let size = chain.unary(&shifted)?;
    let zero = chain.scalar()?;
    let one = chain.scalar()?;
    let positive = chain.binary(&size, &zero)?;
    let size = chain.choose(&positive, &size, &one)?;
    chain.binary(values, &size)
}

/// The steps of `easylabs_api::norms::scaled_lines` and of the share of epsilon that
/// `easylabs_api::norms::rms_norm` makes right after it: the sizes, the largest size of
/// each line, its scale, the lines divided by it, epsilon, and epsilon divided twice by the
/// scale. Returns the shapes of the scaled lines and of the share of epsilon.
fn scaled_lines(chain: &mut Chain, x: &[usize], axis: usize) -> Option<(Vec<usize>, Vec<usize>)> {
    let magnitude = chain.unary(x)?;
    let largest = chain.reduce(&magnitude, Some(axis))?;
    let scale = scale_of(chain, &largest)?;
    let scaled = chain.binary(x, &scale)?;
    let epsilon = chain.scalar()?;
    let once = chain.binary(&epsilon, &scale)?;
    let share = chain.binary(&once, &scale)?;
    Some((scaled, share))
}

/// The steps of `easylabs_api::norms::scale_of`: the largest sizes without derivative, the
/// two ends of the range squared as it is, whether a line lies above or below it, the
/// floor, the largest sizes raised to it, 1, the scale inside the range and the scale.
fn scale_of(chain: &mut Chain, largest: &[usize]) -> Option<Vec<usize>> {
    let largest = chain.unary(largest)?;
    let high = chain.scalar()?;
    let low = chain.scalar()?;
    let above = chain.binary(&largest, &high)?;
    let below = chain.binary(&low, &largest)?;
    let floor = chain.scalar()?;
    let lifted = chain.binary(&largest, &floor)?;
    let one = chain.scalar()?;
    let inside = chain.choose(&below, &lifted, &one)?;
    chain.choose(&above, &largest, &inside)
}

/// `shape` with the length of `axis` replaced, or `None` if it has no such axis.
fn with_length(shape: &[usize], axis: usize, length: usize) -> Option<Vec<usize>> {
    let mut shape = shape.to_vec();
    *shape.get_mut(axis)? = length;
    Some(shape)
}

/// The leading axes of a shape and the lengths of its last two, if it has two.
fn split_matrix(shape: &[usize]) -> Option<(&[usize], [usize; 2])> {
    let (batch, matrix) = shape.split_at(shape.len().checked_sub(2)?);
    Some((batch, <[usize; 2]>::try_from(matrix).ok()?))
}

/// The values the tensor operations make for `request`, from the shapes of its inputs.
#[cfg(test)]
fn plan(ops: &dyn Ops, request: &Request) -> Result<Plan, Halt> {
    let (result, between) = values_of(&steps(ops, request)?);
    Ok(Plan {
        result: result.unwrap_or(u64::MAX),
        between: between.unwrap_or(u64::MAX),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_api::{Binary, Comparison, Distribution, Reduction, RefOps, Unary};
    use easylabs_ir::DType;

    #[test]
    fn the_plan_of_every_operation_matches_what_the_reference_makes() {
        let mut ops = RefOps::new(0);
        let mut made = |shape: &[usize]| {
            let values = vec![1.0; element_count(shape).unwrap_or_default()];
            ops.tensor_f32(shape, &values).unwrap()
        };
        let (x, column, row) = (made(&[2, 3]), made(&[2, 1]), made(&[1, 3]));
        let (matrix, batch, gain) = (made(&[3, 4]), made(&[5, 1, 2, 3]), made(&[3]));
        let indices = ops.tensor_i64(&[4], &[0, 1, 1, 0]).unwrap();
        let picks = ops.tensor_i64(&[2, 2], &[0, 2, 1, 0]).unwrap();
        let mask = ops.compare(Comparison::Greater, x, column).unwrap();
        let uniform = Distribution::Uniform {
            low: 0.0,
            high: 1.0,
        };
        let requests = [
            Request::TensorF32(vec![2, 2], vec![0.0; 4]),
            Request::TensorI64(vec![3], vec![1, 2, 3]),
            Request::Scalar(1.0),
            Request::Full(vec![4, 5], 2.0),
            Request::Random(uniform, vec![7]),
            Request::Unary(Unary::Exp, x),
            Request::Binary(Binary::Add, column, row),
            Request::Compare(Comparison::Equal, column, row),
            Request::Where(mask, column, row),
            Request::Cast(x, DType::I64),
            Request::Matmul(x, matrix),
            Request::Matmul(batch, matrix),
            Request::Transpose(x, 0, 1),
            Request::Reshape(x, vec![3, 2]),
            Request::Slice(x, 1, 1, 2),
            Request::Select(x, 1, indices),
            Request::Gather(x, 1, picks),
            Request::Reduce(Reduction::Sum, x, None),
            Request::Reduce(Reduction::Mean, x, Some(0)),
            Request::Argmax(x, 1),
            Request::Softmax(x, 1),
            Request::LogSoftmax(x, 0),
            Request::Detach(x),
            Request::Norm(x),
            Request::LayerNorm(x, gain, gain, 1e-5),
            Request::RmsNorm(x, gain, 1e-5),
        ];
        for request in requests {
            let planned = plan(&ops, &request).unwrap();
            let before = ops.scalar(0.0).unwrap().raw();
            let result = super::super::tensor(&mut ops, request.clone()).unwrap();
            assert_eq!(planned.result, values(&ops, result).unwrap(), "{request:?}");
            // Every tensor the request made, the intermediate ones included, is planned.
            let made: u64 = (before + 1..=result.raw())
                .map(|raw| values(&ops, TensorHandle::from_raw(raw)).unwrap())
                .sum();
            assert_eq!(planned.result + planned.between, made, "{request:?}");
        }
    }

    #[test]
    fn the_plan_of_a_norm_of_nothing_matches_what_the_reference_makes() {
        let mut ops = RefOps::new(0);
        let empty = ops.tensor_f32(&[0, 3], &[]).unwrap();
        let request = Request::Norm(empty);
        let planned = plan(&ops, &request).unwrap();
        let before = ops.scalar(0.0).unwrap().raw();
        let result = super::super::tensor(&mut ops, request).unwrap();
        let made: u64 = (before + 1..=result.raw())
            .map(|raw| values(&ops, TensorHandle::from_raw(raw)).unwrap())
            .sum();
        assert_eq!(planned.result + planned.between, made);
    }

    #[test]
    fn shapes_that_do_not_fit_plan_nothing_and_huge_ones_never_fit() {
        let mut ops = RefOps::new(0);
        let a = ops.tensor_f32(&[2, 3], &[0.0; 6]).unwrap();
        let b = ops.tensor_f32(&[4], &[0.0; 4]).unwrap();
        let mismatch = Request::Binary(Binary::Add, a, b);
        assert_eq!(plan(&ops, &mismatch).unwrap(), Plan::default());
        let huge = Request::Full(vec![usize::MAX, 2], 0.0);
        // Its values and its work do not fit in u64: refused under every limit, the largest
        // included, for its work, which is checked first. Before, the work was saturated
        // to the largest number and passed the limit u64::MAX.
        for (values, work) in [(u64::MAX - 1, u64::MAX), (u64::MAX, u64::MAX)] {
            let mut budget = TensorBudget::new(values, work);
            assert_eq!(
                budget.reserve(&ops, &huge).map_err(|halt| halt.kind),
                Err(Fault::TensorWork)
            );
            assert_eq!((budget.used, budget.work), (0, 0));
        }
        // The work of a step is never below its values, so values beyond u64 come only
        // from what the tensor operations made beyond the plan: refused, and nothing taken.
        let mut budget = TensorBudget::new(u64::MAX, u64::MAX);
        budget.used = u64::MAX - 1;
        let big = ops.tensor_f32(&[2], &[0.0; 2]).unwrap();
        assert_eq!(
            budget.settle(&ops, 0, &[big]).map_err(|halt| halt.kind),
            Err(Fault::TensorBudget)
        );
        assert_eq!(budget.used, u64::MAX - 1);
    }

    #[test]
    fn a_shape_with_a_length_of_0_holds_no_values_in_any_order() {
        let huge = usize::MAX / 2;
        for shape in [
            vec![0],
            vec![4, 0, huge],
            vec![4, huge, 0],
            vec![huge, huge, 0],
            vec![0, usize::MAX, usize::MAX],
        ] {
            assert_eq!(size(&shape), Some(0), "{shape:?}");
        }
        assert_eq!(size(&[]), Some(1));
        assert_eq!(size(&[huge, 3]), None);
        assert_eq!(size(&[3, 5, 7]), Some(105));
    }
}
