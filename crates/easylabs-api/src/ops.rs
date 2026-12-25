//! Tensor operations behind handles: the one vocabulary every block computes with.

use crate::{
    Binary, Comparison, Distribution, HostTensor, HostValues, OpsError, Reduction, TensorHandle,
    Unary, element_count, norms,
};
use easylabs_ir::DType;

/// The tensor operations a block computes with.
///
/// The engine implements this trait once; every block, whether it is native Rust, a formula
/// or a script, is written against it. The trait is therefore the widest thing a block can
/// express and the narrowest thing an engine has to offer.
///
/// # Rules for every implementation
///
/// - Every misuse is an [`OpsError`]. No method panics, whatever handles and shapes it is
///   given.
/// - A handle is valid until the end of the step that made it; afterwards it is refused with
///   [`OpsError::UnknownHandle`]. Tensors are never changed in place: every operation
///   returns a new handle.
/// - Operations on two tensors *broadcast*: shapes are aligned at the last axis, and an
///   axis of length 1, or a missing leading axis, is repeated to the length of the other
///   side. Any other difference in length is an [`OpsError::Shape`].
/// - Arithmetic, reductions and activations need [`DType::F32`]. Indices are
///   [`DType::I64`], conditions are [`DType::Bool`].
/// - Axes are counted from 0 at the outermost axis.
///
/// # Derivatives
///
/// An engine records the operations of a training step and derives the gradients of the
/// loss itself; a block does not write a backward pass. [`Ops::detach`] takes a value out
/// of that recording. [`Ops::watch`] and [`Ops::gradients`] exist for code that needs a
/// derivative of its own, such as the acceptance check. An implementation without
/// derivatives answers [`Ops::gradients`] with [`OpsError::Unsupported`]; so does an engine
/// while an optimizer runs, because an optimizer step is not recorded.
///
/// # State
///
/// [`Ops::state`] and [`Ops::set_state`] keep tensors from one step to the next, for
/// example the velocity of an optimizer. The engine gives every block its own key space,
/// writes the state into checkpoints and restores it from them.
///
/// # Random numbers
///
/// [`Ops::random`] draws from a generator that the engine seeds from the seed of the run
/// and the identity of the calling block. A run with the same seed draws the same numbers.
pub trait Ops {
    /// A new [`DType::F32`] tensor with these values, outermost axis first.
    fn tensor_f32(&mut self, shape: &[usize], values: &[f32]) -> Result<TensorHandle, OpsError>;

    /// A new [`DType::I64`] tensor with these values, outermost axis first.
    fn tensor_i64(&mut self, shape: &[usize], values: &[i64]) -> Result<TensorHandle, OpsError>;

    /// The length of every axis of the tensor.
    fn shape(&self, tensor: TensorHandle) -> Result<Vec<usize>, OpsError>;

    /// The type of the elements of the tensor.
    fn dtype(&self, tensor: TensorHandle) -> Result<DType, OpsError>;

    /// Copies the elements into main memory, outermost axis first. Whole numbers are
    /// converted to `f32`, truth values become 1 and 0.
    ///
    /// This waits for the device and moves data; a block should not call it in the middle
    /// of a computation.
    fn read(&mut self, tensor: TensorHandle) -> Result<Vec<f32>, OpsError>;

    /// Copies the elements of a tensor of whole numbers or truth values into main memory,
    /// outermost axis first, exactly: truth values become 1 and 0. A tensor of floating
    /// point numbers is an [`OpsError::DType`].
    ///
    /// The default reads with [`Ops::read`]. An `f32` holds every whole number below 2^24
    /// exactly, and no larger one rounds below it; a larger number may have been rounded
    /// and is refused. An implementation that keeps larger whole numbers overrides this.
    fn read_i64(&mut self, tensor: TensorHandle) -> Result<Vec<i64>, OpsError> {
        const OPERATION: &str = "read_i64";
        let found = self.dtype(tensor)?;
        if found == DType::F32 {
            return Err(OpsError::DType {
                operation: OPERATION,
                expected: DType::I64,
                found,
            });
        }
        self.read(tensor)?
            .into_iter()
            .map(|value| exact_whole_number(OPERATION, value))
            .collect()
    }

    /// Applies `operation` to every element.
    fn unary(&mut self, operation: Unary, input: TensorHandle) -> Result<TensorHandle, OpsError>;

    /// Applies `operation` to matching elements of two tensors, with broadcasting.
    fn binary(
        &mut self,
        operation: Binary,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError>;

    /// Tests matching elements of two tensors of the same element type, with broadcasting.
    /// The result is a [`DType::Bool`] tensor.
    fn compare(
        &mut self,
        comparison: Comparison,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError>;

    /// Takes each element from `when_true` where `condition` holds and from `when_false`
    /// elsewhere. The three tensors broadcast; the two sources have the same element type.
    fn where_(
        &mut self,
        condition: TensorHandle,
        when_true: TensorHandle,
        when_false: TensorHandle,
    ) -> Result<TensorHandle, OpsError>;

    /// Converts the elements to `dtype`. A fraction is cut off towards zero; a truth value
    /// becomes 1 or 0; every number other than zero becomes true. A number whose whole part
    /// no `i64` holds, or that is not finite, has no whole number: converting it is an
    /// [`OpsError::Argument`].
    fn cast(&mut self, input: TensorHandle, dtype: DType) -> Result<TensorHandle, OpsError>;

    /// The matrix product over the last two axes: `[.., n, m]` times `[.., m, p]` gives
    /// `[.., n, p]`. Both sides have at least two axes; the leading axes broadcast.
    fn matmul(&mut self, left: TensorHandle, right: TensorHandle)
    -> Result<TensorHandle, OpsError>;

    /// Swaps two axes.
    fn transpose(
        &mut self,
        input: TensorHandle,
        first: usize,
        second: usize,
    ) -> Result<TensorHandle, OpsError>;

    /// The same elements in the same order under another shape with the same number of
    /// elements.
    fn reshape(&mut self, input: TensorHandle, shape: &[usize]) -> Result<TensorHandle, OpsError>;

    /// The part of the tensor from position `start` on along `axis`, `length` positions
    /// long.
    fn slice(
        &mut self,
        input: TensorHandle,
        axis: usize,
        start: usize,
        length: usize,
    ) -> Result<TensorHandle, OpsError>;

    /// Picks whole positions along `axis`: the result has, along `axis`, one position per
    /// entry of `indices`, a [`DType::I64`] tensor with one axis. This is the lookup of an
    /// embedding table.
    fn select(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError>;

    /// Picks single elements along `axis`: `indices` is a [`DType::I64`] tensor with the
    /// rank of `input` and its lengths on every other axis; the result has the shape of
    /// `indices`, and each element is the one of `input` at that index along `axis`. This
    /// picks the score of the right answer in a cross entropy.
    fn gather(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError>;

    /// Folds the elements. Without an axis the whole tensor becomes a tensor without axes;
    /// with an axis, that axis is kept with length 1.
    fn reduce(
        &mut self,
        reduction: Reduction,
        input: TensorHandle,
        axis: Option<usize>,
    ) -> Result<TensorHandle, OpsError>;

    /// The position of the largest element along `axis`, as a [`DType::I64`] tensor in
    /// which that axis has length 1. Of equal elements the first one counts.
    fn argmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError>;

    /// Turns the scores along `axis` into shares that are positive and sum to 1. A line
    /// whose scores are all minus infinity has no shares; it gives NaN.
    fn softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError>;

    /// The logarithm of [`Ops::softmax`], computed without leaving the range of `f32`. A
    /// line whose scores are all minus infinity gives NaN.
    fn log_softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError>;

    /// A new [`DType::F32`] tensor of random numbers from the seeded generator of the
    /// calling block. A distribution from which no number can be drawn, and a draw that
    /// leaves the range of `f32`, are an [`OpsError::Argument`].
    fn random(
        &mut self,
        distribution: Distribution,
        shape: &[usize],
    ) -> Result<TensorHandle, OpsError>;

    /// The same values as a constant: no gradient flows back through the result.
    fn detach(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError>;

    /// The same values as a starting point for derivatives: [`Ops::gradients`] can be asked
    /// for the gradient with respect to the result. No gradient flows on into `input`.
    fn watch(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError>;

    /// The gradients of `of`, a tensor with a single element, with respect to each tensor
    /// of `with_respect_to`, in that order. Each of those has to come from [`Ops::watch`].
    /// A tensor that `of` does not depend on has a gradient of zeros.
    ///
    /// A derivation may use up the recording it walks back: an implementation may refuse,
    /// with [`OpsError::Unsupported`], a later derivation of a result computed before it and
    /// any recorded operation on such a result. So ask for every gradient of one result in
    /// a single call, and for a further derivation compute again from watched tensors. The
    /// values of such a result can still be read, and tensors from [`Ops::watch`] stay
    /// usable.
    fn gradients(
        &mut self,
        of: TensorHandle,
        with_respect_to: &[TensorHandle],
    ) -> Result<Vec<TensorHandle>, OpsError>;

    /// The tensor that an earlier step kept under `key`, or `None` if there is none.
    fn state(&mut self, key: &str) -> Result<Option<TensorHandle>, OpsError>;

    /// Keeps the values of `value` under `key` beyond the end of the step.
    fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError>;

    /// The shape of the tensor kept under `key`, or `None` if there is none, without a
    /// copy of its values. A caller that counts what a copy of a state costs asks this
    /// before it copies the state with [`Ops::state`]. The default refuses with
    /// [`OpsError::Unsupported`]: it cannot tell the shape without the copy, and a caller
    /// then knows the size only after [`Ops::state`]. An implementation that keeps the
    /// shapes of its states overrides it.
    fn state_shape(&mut self, key: &str) -> Result<Option<Vec<usize>>, OpsError> {
        let _ = key;
        Err(OpsError::Unsupported {
            operation: "state_shape",
            reason: "these tensor operations tell the shape of a state only with a copy of it"
                .to_owned(),
        })
    }

    /// A new tensor with the values of a tensor in main memory.
    fn tensor(&mut self, host: &HostTensor) -> Result<TensorHandle, OpsError> {
        match host.values() {
            HostValues::F32(values) => self.tensor_f32(host.shape(), values),
            HostValues::I64(values) => self.tensor_i64(host.shape(), values),
        }
    }

    /// A new [`DType::F32`] tensor without axes that holds `value`.
    fn scalar(&mut self, value: f32) -> Result<TensorHandle, OpsError> {
        self.tensor_f32(&[], &[value])
    }

    /// A new [`DType::F32`] tensor in which every element is `value`.
    fn full(&mut self, shape: &[usize], value: f32) -> Result<TensorHandle, OpsError> {
        let count = element_count(shape).ok_or_else(|| OpsError::Shape {
            operation: "full",
            reason: format!("the shape {shape:?} holds more values than this machine can count"),
        })?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|error| OpsError::Shape {
                operation: "full",
                reason: format!("a result of {count} values does not fit in memory: {error}"),
            })?;
        values.resize(count, value);
        self.tensor_f32(shape, &values)
    }

    /// A new [`DType::F32`] tensor of zeros with the shape of `input`.
    fn zeros_like(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        let shape = self.shape(input)?;
        self.full(&shape, 0.0)
    }

    /// The single element of a tensor, read into main memory like [`Ops::read`].
    fn item(&mut self, tensor: TensorHandle) -> Result<f32, OpsError> {
        let values = self.read(tensor)?;
        match values.as_slice() {
            [value] => Ok(*value),
            _ => Err(OpsError::Shape {
                operation: "item",
                reason: format!(
                    "the tensor holds {} values, exactly one is needed",
                    values.len()
                ),
            }),
        }
    }

    /// `left + right`, with broadcasting.
    fn add(&mut self, left: TensorHandle, right: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.binary(Binary::Add, left, right)
    }

    /// `left - right`, with broadcasting.
    fn sub(&mut self, left: TensorHandle, right: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.binary(Binary::Subtract, left, right)
    }

    /// `left * right` element by element, with broadcasting.
    fn mul(&mut self, left: TensorHandle, right: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.binary(Binary::Multiply, left, right)
    }

    /// `left / right` element by element, with broadcasting.
    fn div(&mut self, left: TensorHandle, right: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.binary(Binary::Divide, left, right)
    }

    /// The smaller of matching elements, with broadcasting.
    fn minimum(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.binary(Binary::Minimum, left, right)
    }

    /// The larger of matching elements, with broadcasting.
    fn maximum(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.binary(Binary::Maximum, left, right)
    }

    /// Every element plus `value`.
    fn add_scalar(&mut self, input: TensorHandle, value: f32) -> Result<TensorHandle, OpsError> {
        let value = self.scalar(value)?;
        self.add(input, value)
    }

    /// Every element times `factor`.
    fn mul_scalar(&mut self, input: TensorHandle, factor: f32) -> Result<TensorHandle, OpsError> {
        let factor = self.scalar(factor)?;
        self.mul(input, factor)
    }

    /// `-x` for every element.
    fn neg(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.unary(Unary::Neg, input)
    }

    /// The distance from zero of every element.
    fn abs(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.unary(Unary::Abs, input)
    }

    /// `e` to the power of every element.
    fn exp(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.unary(Unary::Exp, input)
    }

    /// The natural logarithm of every element.
    fn log(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.unary(Unary::Log, input)
    }

    /// The square root of every element.
    fn sqrt(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.unary(Unary::Sqrt, input)
    }

    /// The hyperbolic tangent of every element.
    fn tanh(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.unary(Unary::Tanh, input)
    }

    /// `1 / (1 + exp(-x))` for every element.
    fn sigmoid(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.unary(Unary::Sigmoid, input)
    }

    /// `max(x, 0)` for every element.
    fn relu(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.unary(Unary::Relu, input)
    }

    /// The Gaussian error linear unit of every element.
    fn gelu(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.unary(Unary::Gelu, input)
    }

    /// Every element times itself.
    fn square(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.mul(input, input)
    }

    /// The sum of all elements, as a tensor without axes.
    fn sum(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.reduce(Reduction::Sum, input, None)
    }

    /// The mean of all elements, as a tensor without axes.
    fn mean(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.reduce(Reduction::Mean, input, None)
    }

    /// The sum along `axis`; the axis is kept with length 1.
    fn sum_axis(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.reduce(Reduction::Sum, input, Some(axis))
    }

    /// The mean along `axis`; the axis is kept with length 1.
    fn mean_axis(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.reduce(Reduction::Mean, input, Some(axis))
    }

    /// The largest element along `axis`; the axis is kept with length 1.
    fn max_axis(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.reduce(Reduction::Max, input, Some(axis))
    }

    /// The Euclidean norm of the whole tensor: the square root of the sum of its squares,
    /// as a tensor without axes. Very large and very small values are scaled before they
    /// are squared, so that their squares stay within the range of `f32`.
    fn norm(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        norms::norm(self, input)
    }

    /// Layer normalization over the last axis: subtracts the mean, divides by the standard
    /// deviation (with `epsilon` added to the variance), then scales by `gain` and shifts
    /// by `bias`, which have the length of the last axis.
    /// A line of very large or very small values is scaled first, as with [`Ops::norm`].
    fn layer_norm(
        &mut self,
        input: TensorHandle,
        gain: TensorHandle,
        bias: TensorHandle,
        epsilon: f32,
    ) -> Result<TensorHandle, OpsError> {
        norms::layer_norm(self, input, gain, bias, epsilon)
    }

    /// Root mean square normalization over the last axis: divides by the square root of
    /// the mean of the squares (with `epsilon` added), then scales by `gain`, which has the
    /// length of the last axis.
    /// A line of very large or very small values is scaled first, as with [`Ops::norm`].
    fn rms_norm(
        &mut self,
        input: TensorHandle,
        gain: TensorHandle,
        epsilon: f32,
    ) -> Result<TensorHandle, OpsError> {
        norms::rms_norm(self, input, gain, epsilon)
    }

    /// The scores of a router that weighs experts by the differences of their scores:
    /// `input` `[rows, width]` times `weight` `[width, experts]`, the plain matrix product.
    ///
    /// Its gradient with respect to `weight` is that of the product. Its gradient with
    /// respect to `input` relies on what holds for such a router: the gradient that
    /// reaches the scores of a row adds up to zero, because only their differences count.
    /// It is taken relative to the column of the largest score of the row, as
    /// `sum_m (W_im - W_it) g_m`, which is the same in exact arithmetic and keeps its
    /// digits where the columns that count lie far from zero but close to each other. A
    /// column whose gradient is zero adds nothing, whatever it holds. This default is the
    /// plain product with its plain gradient.
    fn router_scores(
        &mut self,
        input: TensorHandle,
        weight: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.matmul(input, weight)
    }

    /// Whether the derivatives of [`Ops::matmul`] and [`Ops::router_scores`] keep zeros:
    /// whether a term of their sums whose factor from the gradient is zero counts as
    /// exactly zero, whatever the other factor holds. Plain arithmetic does not, because
    /// zero times infinity or NaN is NaN.
    ///
    /// Where they keep zeros, a position whose gradient is zero adds exactly zero to the
    /// gradient of a matrix that every position shares, even if it holds infinity, NaN or
    /// a number whose product leaves the range of `f32`; a block that computes every
    /// position on its own needs no guard of its own for that. The default is `false`.
    fn products_keep_zeros(&self) -> bool {
        false
    }
}

/// The whole number an `f32` read from a tensor of whole numbers stands for, if the `f32`
/// holds it exactly: if it lies below 2^24 in size.
fn exact_whole_number(operation: &'static str, value: f32) -> Result<i64, OpsError> {
    /// 2^24: every whole number of smaller size has an exact `f32`.
    const EXACT_BELOW: f32 = 16_777_216.0;
    if value.abs() < EXACT_BELOW {
        // A whole number below 2^24 converts without loss.
        Ok(value as i64)
    } else {
        Err(OpsError::Unsupported {
            operation,
            reason: format!(
                "the whole number {value} may have been rounded on its way to main memory; \
                 this implementation reads whole numbers below 2^24 exactly"
            ),
        })
    }
}
