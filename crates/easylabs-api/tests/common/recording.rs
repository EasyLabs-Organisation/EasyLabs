//! A test double: the reference implementation plus just enough reverse-mode
//! differentiation to exercise the gradient part of the acceptance check.
//!
//! It records element-wise arithmetic, most unary functions, reductions of a whole tensor,
//! the logarithm of the softmax and the choice of single elements. Every other operation
//! gives a result that gradients do not flow through, so the blocks of these tests use
//! recorded operations only.

use easylabs_api::{
    Binary, Comparison, Distribution, Ops, OpsError, Reduction, RefOps, TensorHandle, Unary,
};
use easylabs_ir::DType;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
enum Record {
    Unary(Unary, TensorHandle),
    Binary(Binary, TensorHandle, TensorHandle),
    ReduceAll(Reduction, TensorHandle),
    LogSoftmax(TensorHandle, usize),
    /// The tensor picked from, the axis and the places.
    Gather(TensorHandle, usize, TensorHandle),
}

/// [`RefOps`] that can answer [`Ops::gradients`] for the operations it records.
pub struct RecordingOps {
    inner: RefOps,
    /// How each recorded tensor was computed. Handles grow with every new tensor, so
    /// walking the map backwards visits every result before its operands.
    tape: BTreeMap<TensorHandle, Record>,
}

impl RecordingOps {
    pub fn new(seed: u64) -> Self {
        Self {
            inner: RefOps::new(seed),
            tape: BTreeMap::new(),
        }
    }

    fn record(&mut self, result: TensorHandle, record: Record) -> TensorHandle {
        self.tape.insert(result, record);
        result
    }

    /// Sums `gradient` over the axes that broadcasting added to an operand of `shape`.
    fn reduce_to(
        &mut self,
        mut gradient: TensorHandle,
        shape: &[usize],
    ) -> Result<TensorHandle, OpsError> {
        let found = self.inner.shape(gradient)?;
        let added = found.len() - shape.len();
        for axis in 0..found.len() {
            let repeated = axis < added || (shape[axis - added] == 1 && found[axis] != 1);
            if repeated {
                gradient = self.inner.sum_axis(gradient, axis)?;
            }
        }
        self.inner.reshape(gradient, shape)
    }

    /// A tensor in the shape of `input` that holds 1 where `input` is above `threshold`
    /// and 0 elsewhere: the slope of a function with a kink there.
    fn share_above(
        ops: &mut RefOps,
        input: TensorHandle,
        threshold: f32,
    ) -> Result<TensorHandle, OpsError> {
        let threshold = ops.scalar(threshold)?;
        let above = ops.compare(Comparison::Greater, input, threshold)?;
        ops.cast(above, DType::F32)
    }

    /// The gradients a recorded operation passes to its operands.
    fn backward(
        &mut self,
        result: TensorHandle,
        record: Record,
        upstream: TensorHandle,
    ) -> Result<Vec<(TensorHandle, TensorHandle)>, OpsError> {
        let ops = &mut self.inner;
        let not_recorded = |operation: &'static str| OpsError::Backend {
            operation,
            reason: "the test double has no derivative for this operation".to_owned(),
        };
        Ok(match record {
            Record::Unary(operation, input) => {
                let slope = match operation {
                    Unary::Neg => ops.neg(upstream)?,
                    Unary::Exp => ops.mul(upstream, result)?,
                    Unary::Log => ops.div(upstream, input)?,
                    Unary::Tanh => {
                        let squared = ops.square(result)?;
                        let negated = ops.neg(squared)?;
                        let local = ops.add_scalar(negated, 1.0)?;
                        ops.mul(upstream, local)?
                    }
                    Unary::Sigmoid => {
                        let negated = ops.neg(result)?;
                        let rest = ops.add_scalar(negated, 1.0)?;
                        let local = ops.mul(result, rest)?;
                        ops.mul(upstream, local)?
                    }
                    Unary::Sqrt => {
                        let doubled = ops.mul_scalar(result, 2.0)?;
                        ops.div(upstream, doubled)?
                    }
                    Unary::Relu => {
                        let positive = Self::share_above(ops, input, 0.0)?;
                        ops.mul(upstream, positive)?
                    }
                    Unary::Abs => {
                        let positive = Self::share_above(ops, input, 0.0)?;
                        let doubled = ops.mul_scalar(positive, 2.0)?;
                        let sign = ops.add_scalar(doubled, -1.0)?;
                        ops.mul(upstream, sign)?
                    }
                    other => return Err(not_recorded(other.name())),
                };
                vec![(input, slope)]
            }
            Record::Binary(operation, left, right) => {
                let (to_left, to_right) = match operation {
                    Binary::Add => (upstream, upstream),
                    Binary::Subtract => (upstream, ops.neg(upstream)?),
                    Binary::Multiply => (ops.mul(upstream, right)?, ops.mul(upstream, left)?),
                    Binary::Divide => {
                        let to_left = ops.div(upstream, right)?;
                        let share = ops.div(result, right)?;
                        let flow = ops.mul(upstream, share)?;
                        (to_left, ops.neg(flow)?)
                    }
                    Binary::Minimum | Binary::Maximum => {
                        let difference = ops.sub(left, right)?;
                        let left_larger = Self::share_above(ops, difference, 0.0)?;
                        let negated = ops.neg(left_larger)?;
                        let right_larger = ops.add_scalar(negated, 1.0)?;
                        let (left_wins, right_wins) = match operation {
                            Binary::Maximum => (left_larger, right_larger),
                            _ => (right_larger, left_larger),
                        };
                        (
                            ops.mul(upstream, left_wins)?,
                            ops.mul(upstream, right_wins)?,
                        )
                    }
                };
                let (left_shape, right_shape) = (ops.shape(left)?, ops.shape(right)?);
                vec![
                    (left, self.reduce_to(to_left, &left_shape)?),
                    (right, self.reduce_to(to_right, &right_shape)?),
                ]
            }
            Record::ReduceAll(reduction, input) => {
                let shape = ops.shape(input)?;
                let share = match reduction {
                    Reduction::Sum => 1.0,
                    Reduction::Mean => 1.0 / shape.iter().product::<usize>() as f32,
                    Reduction::Max => return Err(not_recorded("max")),
                };
                let spread = ops.full(&shape, share)?;
                vec![(input, ops.mul(spread, upstream)?)]
            }
            // The slope of `y_i` with respect to `x_j` is 1 where `i = j`, less the share of `j`.
            Record::LogSoftmax(input, axis) => {
                let shares = ops.softmax(input, axis)?;
                let total = ops.sum_axis(upstream, axis)?;
                let taken = ops.mul(shares, total)?;
                vec![(input, ops.sub(upstream, taken)?)]
            }
            // Every picked element passes its gradient to the one it was taken from.
            Record::Gather(input, axis, indices) => {
                let (shape, picked) = (ops.shape(input)?, ops.shape(indices)?);
                let (flows, places) = (ops.read(upstream)?, ops.read_i64(indices)?);
                let inner: usize = shape[axis + 1..].iter().product();
                let mut gradient = vec![0.0; shape.iter().product()];
                for (index, (flow, place)) in flows.iter().zip(&places).enumerate() {
                    let outer = index / (picked[axis] * inner);
                    let start = (outer * shape[axis] + *place as usize) * inner;
                    gradient[start + index % inner] += flow;
                }
                vec![(input, ops.tensor_f32(&shape, &gradient)?)]
            }
        })
    }
}

impl Ops for RecordingOps {
    fn tensor_f32(&mut self, shape: &[usize], values: &[f32]) -> Result<TensorHandle, OpsError> {
        self.inner.tensor_f32(shape, values)
    }

    fn tensor_i64(&mut self, shape: &[usize], values: &[i64]) -> Result<TensorHandle, OpsError> {
        self.inner.tensor_i64(shape, values)
    }

    fn shape(&self, tensor: TensorHandle) -> Result<Vec<usize>, OpsError> {
        self.inner.shape(tensor)
    }

    fn dtype(&self, tensor: TensorHandle) -> Result<DType, OpsError> {
        self.inner.dtype(tensor)
    }

    fn read(&mut self, tensor: TensorHandle) -> Result<Vec<f32>, OpsError> {
        self.inner.read(tensor)
    }

    fn unary(&mut self, operation: Unary, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        let result = self.inner.unary(operation, input)?;
        Ok(self.record(result, Record::Unary(operation, input)))
    }

    fn binary(
        &mut self,
        operation: Binary,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let result = self.inner.binary(operation, left, right)?;
        Ok(self.record(result, Record::Binary(operation, left, right)))
    }

    fn compare(
        &mut self,
        comparison: Comparison,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.compare(comparison, left, right)
    }

    fn where_(
        &mut self,
        condition: TensorHandle,
        when_true: TensorHandle,
        when_false: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.where_(condition, when_true, when_false)
    }

    fn cast(&mut self, input: TensorHandle, dtype: DType) -> Result<TensorHandle, OpsError> {
        self.inner.cast(input, dtype)
    }

    fn matmul(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.matmul(left, right)
    }

    fn transpose(
        &mut self,
        input: TensorHandle,
        first: usize,
        second: usize,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.transpose(input, first, second)
    }

    fn reshape(&mut self, input: TensorHandle, shape: &[usize]) -> Result<TensorHandle, OpsError> {
        self.inner.reshape(input, shape)
    }

    fn slice(
        &mut self,
        input: TensorHandle,
        axis: usize,
        start: usize,
        length: usize,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.slice(input, axis, start, length)
    }

    fn select(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.select(input, axis, indices)
    }

    fn gather(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let result = self.inner.gather(input, axis, indices)?;
        Ok(self.record(result, Record::Gather(input, axis, indices)))
    }

    fn reduce(
        &mut self,
        reduction: Reduction,
        input: TensorHandle,
        axis: Option<usize>,
    ) -> Result<TensorHandle, OpsError> {
        let result = self.inner.reduce(reduction, input, axis)?;
        if axis.is_none() {
            self.record(result, Record::ReduceAll(reduction, input));
        }
        Ok(result)
    }

    fn argmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.argmax(input, axis)
    }

    fn softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.softmax(input, axis)
    }

    fn log_softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let result = self.inner.log_softmax(input, axis)?;
        Ok(self.record(result, Record::LogSoftmax(input, axis)))
    }

    fn random(
        &mut self,
        distribution: Distribution,
        shape: &[usize],
    ) -> Result<TensorHandle, OpsError> {
        self.inner.random(distribution, shape)
    }

    fn detach(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.detach(input)
    }

    fn watch(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.watch(input)
    }

    fn gradients(
        &mut self,
        of: TensorHandle,
        with_respect_to: &[TensorHandle],
    ) -> Result<Vec<TensorHandle>, OpsError> {
        self.inner.item(of)?;
        let mut gradients = BTreeMap::new();
        gradients.insert(of, self.inner.full(&self.inner.shape(of)?, 1.0)?);
        let recorded: Vec<(TensorHandle, Record)> = self
            .tape
            .iter()
            .rev()
            .map(|(result, record)| (*result, *record))
            .collect();
        for (result, record) in recorded {
            let Some(upstream) = gradients.get(&result).copied() else {
                continue;
            };
            for (operand, flow) in self.backward(result, record, upstream)? {
                let total = match gradients.get(&operand) {
                    Some(so_far) => self.inner.add(*so_far, flow)?,
                    None => flow,
                };
                gradients.insert(operand, total);
            }
        }
        with_respect_to
            .iter()
            .map(|tensor| match gradients.get(tensor) {
                Some(gradient) => Ok(*gradient),
                None => self.inner.zeros_like(*tensor),
            })
            .collect()
    }

    fn state(&mut self, key: &str) -> Result<Option<TensorHandle>, OpsError> {
        self.inner.state(key)
    }

    fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError> {
        self.inner.set_state(key, value)
    }
}
