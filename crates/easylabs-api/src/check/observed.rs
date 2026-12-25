//! Tensor operations that note whether a block drew random numbers or touched its state,
//! and that can hand what it kept on to the next call.
//!
//! A layer that does neither computes the same function whether it is trained or
//! evaluated; the check holds it to that. Every method is handed on unchanged, including
//! the ones the trait provides, so that an engine's own versions are the ones that run.

use super::probe::Read;
use crate::{
    Binary, Comparison, Distribution, HostTensor, Ops, OpsError, Reduction, TensorHandle, Unary,
};
use easylabs_ir::DType;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

/// What the calls of one instance kept with [`Ops::set_state`], by key.
pub(super) type KeptStates = Rc<RefCell<BTreeMap<String, Read>>>;

/// [`Ops`] that hands every call on and notes random numbers and state.
pub(super) struct ObservedOps {
    inner: Box<dyn Ops>,
    stochastic: Rc<Cell<bool>>,
    /// Where every state is noted for the calls that follow, if there are any.
    kept: Option<KeptStates>,
}

impl ObservedOps {
    /// Wraps `inner`; `stochastic` turns true once a random number is drawn or a state is
    /// read or kept.
    pub fn new(inner: Box<dyn Ops>, stochastic: Rc<Cell<bool>>) -> Self {
        Self {
            inner,
            stochastic,
            kept: None,
        }
    }

    /// Wraps `inner`, which starts with the states in `kept`, as if the calls that kept
    /// them had used the same operations. What is kept from now on is noted there as well.
    pub fn carrying(mut inner: Box<dyn Ops>, kept: KeptStates) -> Result<Self, OpsError> {
        for (key, state) in kept.borrow().iter() {
            let tensor = restored(inner.as_mut(), state)?;
            inner.set_state(key, tensor)?;
        }
        Ok(Self {
            inner,
            stochastic: Rc::default(),
            kept: Some(kept),
        })
    }

    fn note(&self) {
        self.stochastic.set(true);
    }
}

impl Ops for ObservedOps {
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
    fn read_i64(&mut self, tensor: TensorHandle) -> Result<Vec<i64>, OpsError> {
        self.inner.read_i64(tensor)
    }
    fn unary(&mut self, operation: Unary, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.unary(operation, input)
    }
    fn binary(
        &mut self,
        operation: Binary,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.binary(operation, left, right)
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
        self.inner.gather(input, axis, indices)
    }
    fn reduce(
        &mut self,
        reduction: Reduction,
        input: TensorHandle,
        axis: Option<usize>,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.reduce(reduction, input, axis)
    }
    fn argmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.argmax(input, axis)
    }
    fn softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.softmax(input, axis)
    }
    fn log_softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.log_softmax(input, axis)
    }
    fn random(
        &mut self,
        distribution: Distribution,
        shape: &[usize],
    ) -> Result<TensorHandle, OpsError> {
        self.note();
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
        self.inner.gradients(of, with_respect_to)
    }
    fn state(&mut self, key: &str) -> Result<Option<TensorHandle>, OpsError> {
        self.note();
        self.inner.state(key)
    }
    fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError> {
        self.note();
        self.inner.set_state(key, value)?;
        if let Some(kept) = &self.kept {
            let state = Read::of(self.inner.as_mut(), value)?;
            kept.borrow_mut().insert(key.to_owned(), state);
        }
        Ok(())
    }
    fn tensor(&mut self, host: &HostTensor) -> Result<TensorHandle, OpsError> {
        self.inner.tensor(host)
    }
    fn scalar(&mut self, value: f32) -> Result<TensorHandle, OpsError> {
        self.inner.scalar(value)
    }
    fn full(&mut self, shape: &[usize], value: f32) -> Result<TensorHandle, OpsError> {
        self.inner.full(shape, value)
    }
    fn zeros_like(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.zeros_like(input)
    }
    fn item(&mut self, tensor: TensorHandle) -> Result<f32, OpsError> {
        self.inner.item(tensor)
    }
    fn add(&mut self, left: TensorHandle, right: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.add(left, right)
    }
    fn sub(&mut self, left: TensorHandle, right: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.sub(left, right)
    }
    fn mul(&mut self, left: TensorHandle, right: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.mul(left, right)
    }
    fn div(&mut self, left: TensorHandle, right: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.div(left, right)
    }
    fn minimum(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.minimum(left, right)
    }
    fn maximum(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.maximum(left, right)
    }
    fn add_scalar(&mut self, input: TensorHandle, value: f32) -> Result<TensorHandle, OpsError> {
        self.inner.add_scalar(input, value)
    }
    fn mul_scalar(&mut self, input: TensorHandle, factor: f32) -> Result<TensorHandle, OpsError> {
        self.inner.mul_scalar(input, factor)
    }
    fn neg(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.neg(input)
    }
    fn abs(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.abs(input)
    }
    fn exp(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.exp(input)
    }
    fn log(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.log(input)
    }
    fn sqrt(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.sqrt(input)
    }
    fn tanh(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.tanh(input)
    }
    fn sigmoid(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.sigmoid(input)
    }
    fn relu(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.relu(input)
    }
    fn gelu(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.gelu(input)
    }
    fn square(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.square(input)
    }
    fn sum(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.sum(input)
    }
    fn mean(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.mean(input)
    }
    fn sum_axis(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.sum_axis(input, axis)
    }
    fn mean_axis(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.mean_axis(input, axis)
    }
    fn max_axis(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.max_axis(input, axis)
    }
    fn norm(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.norm(input)
    }
    fn layer_norm(
        &mut self,
        input: TensorHandle,
        gain: TensorHandle,
        bias: TensorHandle,
        epsilon: f32,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.layer_norm(input, gain, bias, epsilon)
    }
    fn rms_norm(
        &mut self,
        input: TensorHandle,
        gain: TensorHandle,
        epsilon: f32,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.rms_norm(input, gain, epsilon)
    }
    fn state_shape(&mut self, key: &str) -> Result<Option<Vec<usize>>, OpsError> {
        self.note();
        self.inner.state_shape(key)
    }
    fn router_scores(
        &mut self,
        input: TensorHandle,
        weight: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.router_scores(input, weight)
    }
    fn products_keep_zeros(&self) -> bool {
        self.inner.products_keep_zeros()
    }
}

/// A new tensor of `ops` with the type, shape and values of `state`.
fn restored(ops: &mut dyn Ops, state: &Read) -> Result<TensorHandle, OpsError> {
    match state.dtype {
        DType::F32 => ops.tensor_f32(&state.shape, &state.values),
        DType::I64 => ops.tensor_i64(&state.shape, &state.whole),
        DType::Bool => {
            let whole = ops.tensor_i64(&state.shape, &state.whole)?;
            ops.cast(whole, DType::Bool)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KeptStates, ObservedOps, Read};
    use crate::{
        Binary, Comparison, Distribution, HostTensor, Ops, OpsError, Reduction, RefOps,
        TensorHandle, Unary,
    };
    use easylabs_ir::DType;
    use std::{cell::Cell, rc::Rc};

    /// The reference operations with versions of their own of methods the trait provides,
    /// so that a wrapper that falls back to the provided versions is seen.
    struct Own(RefOps);

    /// What [`Own`] answers for the scores of a router.
    const OWN_SCORES: &str = "the scores of a router of these operations";

    impl Ops for Own {
        fn tensor_f32(
            &mut self,
            shape: &[usize],
            values: &[f32],
        ) -> Result<TensorHandle, OpsError> {
            self.0.tensor_f32(shape, values)
        }
        fn tensor_i64(
            &mut self,
            shape: &[usize],
            values: &[i64],
        ) -> Result<TensorHandle, OpsError> {
            self.0.tensor_i64(shape, values)
        }
        fn shape(&self, tensor: TensorHandle) -> Result<Vec<usize>, OpsError> {
            self.0.shape(tensor)
        }
        fn dtype(&self, tensor: TensorHandle) -> Result<DType, OpsError> {
            self.0.dtype(tensor)
        }
        fn read(&mut self, tensor: TensorHandle) -> Result<Vec<f32>, OpsError> {
            self.0.read(tensor)
        }
        fn read_i64(&mut self, tensor: TensorHandle) -> Result<Vec<i64>, OpsError> {
            self.0.read_i64(tensor)
        }
        fn unary(
            &mut self,
            operation: Unary,
            input: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.unary(operation, input)
        }
        fn binary(
            &mut self,
            operation: Binary,
            left: TensorHandle,
            right: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.binary(operation, left, right)
        }
        fn compare(
            &mut self,
            comparison: Comparison,
            left: TensorHandle,
            right: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.compare(comparison, left, right)
        }
        fn where_(
            &mut self,
            condition: TensorHandle,
            when_true: TensorHandle,
            when_false: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.where_(condition, when_true, when_false)
        }
        fn cast(&mut self, input: TensorHandle, dtype: DType) -> Result<TensorHandle, OpsError> {
            self.0.cast(input, dtype)
        }
        fn matmul(
            &mut self,
            left: TensorHandle,
            right: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.matmul(left, right)
        }
        fn transpose(
            &mut self,
            input: TensorHandle,
            first: usize,
            second: usize,
        ) -> Result<TensorHandle, OpsError> {
            self.0.transpose(input, first, second)
        }
        fn reshape(
            &mut self,
            input: TensorHandle,
            shape: &[usize],
        ) -> Result<TensorHandle, OpsError> {
            self.0.reshape(input, shape)
        }
        fn slice(
            &mut self,
            input: TensorHandle,
            axis: usize,
            start: usize,
            length: usize,
        ) -> Result<TensorHandle, OpsError> {
            self.0.slice(input, axis, start, length)
        }
        fn select(
            &mut self,
            input: TensorHandle,
            axis: usize,
            indices: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.select(input, axis, indices)
        }
        fn gather(
            &mut self,
            input: TensorHandle,
            axis: usize,
            indices: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.gather(input, axis, indices)
        }
        fn reduce(
            &mut self,
            reduction: Reduction,
            input: TensorHandle,
            axis: Option<usize>,
        ) -> Result<TensorHandle, OpsError> {
            self.0.reduce(reduction, input, axis)
        }
        fn argmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
            self.0.argmax(input, axis)
        }
        fn softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
            self.0.softmax(input, axis)
        }
        fn log_softmax(
            &mut self,
            input: TensorHandle,
            axis: usize,
        ) -> Result<TensorHandle, OpsError> {
            self.0.log_softmax(input, axis)
        }
        fn random(
            &mut self,
            distribution: Distribution,
            shape: &[usize],
        ) -> Result<TensorHandle, OpsError> {
            self.0.random(distribution, shape)
        }
        fn detach(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.detach(input)
        }
        fn watch(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.watch(input)
        }
        fn gradients(
            &mut self,
            of: TensorHandle,
            with_respect_to: &[TensorHandle],
        ) -> Result<Vec<TensorHandle>, OpsError> {
            self.0.gradients(of, with_respect_to)
        }
        fn state(&mut self, key: &str) -> Result<Option<TensorHandle>, OpsError> {
            self.0.state(key)
        }
        fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError> {
            self.0.set_state(key, value)
        }
        fn tensor(&mut self, host: &HostTensor) -> Result<TensorHandle, OpsError> {
            self.0.tensor(host)
        }
        fn scalar(&mut self, value: f32) -> Result<TensorHandle, OpsError> {
            self.0.scalar(value)
        }
        fn full(&mut self, shape: &[usize], value: f32) -> Result<TensorHandle, OpsError> {
            self.0.full(shape, value)
        }
        fn zeros_like(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.zeros_like(input)
        }
        fn item(&mut self, tensor: TensorHandle) -> Result<f32, OpsError> {
            self.0.item(tensor)
        }
        fn add(
            &mut self,
            left: TensorHandle,
            right: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.add(left, right)
        }
        fn sub(
            &mut self,
            left: TensorHandle,
            right: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.sub(left, right)
        }
        fn mul(
            &mut self,
            left: TensorHandle,
            right: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.mul(left, right)
        }
        fn div(
            &mut self,
            left: TensorHandle,
            right: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.div(left, right)
        }
        fn minimum(
            &mut self,
            left: TensorHandle,
            right: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.minimum(left, right)
        }
        fn maximum(
            &mut self,
            left: TensorHandle,
            right: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            self.0.maximum(left, right)
        }
        fn add_scalar(
            &mut self,
            input: TensorHandle,
            value: f32,
        ) -> Result<TensorHandle, OpsError> {
            self.0.add_scalar(input, value)
        }
        fn mul_scalar(
            &mut self,
            input: TensorHandle,
            factor: f32,
        ) -> Result<TensorHandle, OpsError> {
            self.0.mul_scalar(input, factor)
        }
        fn neg(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.neg(input)
        }
        fn abs(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.abs(input)
        }
        fn exp(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.exp(input)
        }
        fn log(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.log(input)
        }
        fn sqrt(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.sqrt(input)
        }
        fn tanh(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.tanh(input)
        }
        fn sigmoid(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.sigmoid(input)
        }
        fn relu(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.relu(input)
        }
        fn gelu(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.gelu(input)
        }
        fn square(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.square(input)
        }
        fn sum(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.sum(input)
        }
        fn mean(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.mean(input)
        }
        fn sum_axis(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
            self.0.sum_axis(input, axis)
        }
        fn mean_axis(
            &mut self,
            input: TensorHandle,
            axis: usize,
        ) -> Result<TensorHandle, OpsError> {
            self.0.mean_axis(input, axis)
        }
        fn max_axis(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
            self.0.max_axis(input, axis)
        }
        fn norm(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
            self.0.norm(input)
        }
        fn layer_norm(
            &mut self,
            input: TensorHandle,
            gain: TensorHandle,
            bias: TensorHandle,
            epsilon: f32,
        ) -> Result<TensorHandle, OpsError> {
            self.0.layer_norm(input, gain, bias, epsilon)
        }
        fn rms_norm(
            &mut self,
            input: TensorHandle,
            gain: TensorHandle,
            epsilon: f32,
        ) -> Result<TensorHandle, OpsError> {
            self.0.rms_norm(input, gain, epsilon)
        }
        fn state_shape(&mut self, key: &str) -> Result<Option<Vec<usize>>, OpsError> {
            self.0.state_shape(key)
        }
        fn router_scores(
            &mut self,
            input: TensorHandle,
            weight: TensorHandle,
        ) -> Result<TensorHandle, OpsError> {
            let _ = (input, weight);
            Err(OpsError::Unsupported {
                operation: "router_scores",
                reason: OWN_SCORES.to_owned(),
            })
        }
        fn products_keep_zeros(&self) -> bool {
            true
        }
    }

    #[test]
    fn every_method_the_trait_provides_is_handed_on() {
        let noted = Rc::new(Cell::new(false));
        let mut ops = ObservedOps::new(Box::new(Own(RefOps::new(0))), noted.clone());
        assert!(ops.products_keep_zeros());
        let input = ops.tensor_f32(&[1, 2], &[1.0, 2.0]).unwrap();
        let weight = ops.tensor_f32(&[2, 3], &[0.5; 6]).unwrap();
        match ops.router_scores(input, weight) {
            Err(OpsError::Unsupported { reason, .. }) => assert_eq!(reason, OWN_SCORES),
            other => panic!("the router scores were not handed on: {other:?}"),
        }
        assert!(!noted.get());
        // Asking for the shape of a state looks at the state.
        assert_eq!(ops.state_shape("velocity"), Ok(None));
        assert!(noted.get());
    }

    #[test]
    fn what_one_call_kept_is_there_at_the_next_one() {
        let kept = KeptStates::default();
        let mut first = ObservedOps::carrying(Box::new(RefOps::new(0)), kept.clone()).unwrap();
        assert_eq!(first.state("numbers"), Ok(None));
        let earlier = first.tensor_f32(&[1], &[9.0]).unwrap();
        let numbers = first.tensor_f32(&[2], &[1.5, -0.0]).unwrap();
        // The second number is the largest the reference keeps.
        let ids = first.tensor_i64(&[1, 2], &[7, 16_777_215]).unwrap();
        let bits = first.tensor_i64(&[2], &[0, 1]).unwrap();
        let mask = first.cast(bits, DType::Bool).unwrap();
        let states = [("numbers", numbers), ("ids", ids), ("mask", mask)];
        first.set_state("numbers", earlier).unwrap();
        for (key, tensor) in states {
            first.set_state(key, tensor).unwrap();
        }

        let mut second = ObservedOps::carrying(Box::new(RefOps::new(1)), kept).unwrap();
        for (key, tensor) in states {
            let given = Read::of(&mut first, tensor).unwrap();
            let carried = second.state(key).unwrap().expect(key);
            let carried = Read::of(&mut second, carried).unwrap();
            assert!(carried.same_bits(&given), "{key}: {carried:?}, {given:?}");
        }
        assert_eq!(second.state("other"), Ok(None));
    }
}
