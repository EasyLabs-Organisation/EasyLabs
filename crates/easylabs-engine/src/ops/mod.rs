//! The tensor operations of the engine: [`Ops`] on Burn tensors.

mod control;
mod derive;
mod elementwise;
mod exact;
mod handles;
mod layout;
mod lines;
mod norms;
mod product;
mod random;
mod reduce;
pub(crate) mod transfer;

pub(crate) use control::{Control, Kept};
pub(crate) use handles::guarded;

use crate::tensor::{Budget, Stored};
use burn::tensor::Device;
use easylabs_api::{
    Binary, Comparison, Distribution, Generator, Ops, OpsError, Reduction, TensorHandle, Unary,
    element_count,
};
use easylabs_ir::DType;
use std::{collections::HashMap, rc::Rc};

/// [`Ops`] on Burn tensors, on one device.
///
/// Every operation checks shapes, element types and indices itself and reports a misuse as
/// an [`OpsError`]: Burn would end the program instead. A failure inside Burn or the
/// device is caught and reported as [`OpsError::Backend`].
///
/// Random numbers are drawn in main memory from one [`Generator`] per block, named by the
/// block and seeded from the seed of the run, so they are the same on every device and do
/// not depend on the order in which blocks compute.
#[derive(Debug)]
pub(crate) struct BurnOps {
    /// The device, without the recording of derivatives.
    plain: Device,
    /// The same device with the recording of derivatives.
    recording: Device,
    control: Rc<Control>,
    seed: u64,
    tensors: HashMap<u64, Stored>,
    kept: Kept,
    budget: Budget,
    /// Which results of the current step can still be recorded on.
    recordings: derive::Recordings,
    /// Whether the current step has a starting point of derivatives.
    watching: bool,
}

impl Ops for BurnOps {
    fn tensor_f32(&mut self, shape: &[usize], values: &[f32]) -> Result<TensorHandle, OpsError> {
        self.budget.check("tensor", shape, DType::F32)?;
        let device = self.current_device().clone();
        self.run("tensor", || transfer::float_tensor(&device, shape, values))
    }

    fn tensor_i64(&mut self, shape: &[usize], values: &[i64]) -> Result<TensorHandle, OpsError> {
        self.budget.check("tensor", shape, DType::I64)?;
        let device = self.current_device().clone();
        self.run("tensor", || transfer::int_tensor(&device, shape, values))
    }

    fn shape(&self, tensor: TensorHandle) -> Result<Vec<usize>, OpsError> {
        Ok(self.stored("shape", tensor)?.shape.clone())
    }

    fn dtype(&self, tensor: TensorHandle) -> Result<DType, OpsError> {
        Ok(self.stored("dtype", tensor)?.dtype())
    }

    fn read(&mut self, tensor: TensorHandle) -> Result<Vec<f32>, OpsError> {
        let budget = self.budget;
        let tensor = self.stored("read", tensor)?;
        guarded("read", || transfer::read_f32("read", tensor, budget))
    }

    fn read_i64(&mut self, tensor: TensorHandle) -> Result<Vec<i64>, OpsError> {
        // Whole numbers are exact here, from the copy in main memory where there is one.
        let budget = self.budget;
        let tensor = self.stored("read_i64", tensor)?;
        guarded("read_i64", || {
            transfer::read_i64("read_i64", tensor, budget)
        })
    }

    fn unary(&mut self, operation: Unary, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        let name = operation.name();
        let input = self.operand(name, input)?;
        self.fits(name, &input.shape, DType::F32)?;
        let recorded = derive::derivable(&input);
        self.run(name, || elementwise::unary(operation, &input, recorded))
    }

    fn binary(
        &mut self,
        operation: Binary,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let name = operation.name();
        let (left, right) = (self.operand(name, left)?, self.operand(name, right)?);
        let budget = self.budget;
        let recorded = (derive::derivable(&left), derive::derivable(&right));
        self.run(name, || {
            elementwise::binary(operation, &left, &right, recorded, budget)
        })
    }

    fn compare(
        &mut self,
        comparison: Comparison,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let name = comparison.name();
        let (left, right) = (self.operand(name, left)?, self.operand(name, right)?);
        let budget = self.budget;
        self.run(name, || {
            elementwise::compare(comparison, &left, &right, budget)
        })
    }

    fn where_(
        &mut self,
        condition: TensorHandle,
        when_true: TensorHandle,
        when_false: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let condition = self.operand("where", condition)?;
        let when_true = self.operand("where", when_true)?;
        let when_false = self.operand("where", when_false)?;
        let budget = self.budget;
        self.run("where", || {
            elementwise::choose(&condition, &when_true, &when_false, budget)
        })
    }

    fn cast(&mut self, input: TensorHandle, dtype: DType) -> Result<TensorHandle, OpsError> {
        let input = self.operand("cast", input)?;
        self.budget.check("cast", &input.shape, dtype)?;
        self.run("cast", || elementwise::cast(&input, dtype))
    }

    fn matmul(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let (left, right) = (
            self.operand("matmul", left)?,
            self.operand("matmul", right)?,
        );
        let budget = self.budget;
        self.run("matmul", || layout::matmul(&left, &right, budget))
    }

    fn transpose(
        &mut self,
        input: TensorHandle,
        first: usize,
        second: usize,
    ) -> Result<TensorHandle, OpsError> {
        let input = self.operand("transpose", input)?;
        let mut shape = input.shape.clone();
        if first < shape.len() && second < shape.len() {
            shape.swap(first, second);
        }
        self.fits("transpose", &shape, input.dtype())?;
        self.run("transpose", || layout::transpose(&input, first, second))
    }

    fn reshape(&mut self, input: TensorHandle, shape: &[usize]) -> Result<TensorHandle, OpsError> {
        let input = self.operand("reshape", input)?;
        self.fits("reshape", shape, input.dtype())?;
        self.run("reshape", || layout::reshape(&input, shape))
    }

    fn slice(
        &mut self,
        input: TensorHandle,
        axis: usize,
        start: usize,
        length: usize,
    ) -> Result<TensorHandle, OpsError> {
        let input = self.operand("slice", input)?;
        self.fits(
            "slice",
            &with_axis(&input.shape, axis, length),
            input.dtype(),
        )?;
        self.run("slice", || layout::slice(&input, axis, start, length))
    }

    fn select(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let (input, indices) = (
            self.operand("select", input)?,
            self.operand("select", indices)?,
        );
        let budget = self.budget;
        self.run("select", || layout::select(&input, axis, &indices, budget))
    }

    fn gather(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let (input, indices) = (
            self.operand("gather", input)?,
            self.operand("gather", indices)?,
        );
        self.fits("gather", &indices.shape, input.dtype())?;
        self.run("gather", || layout::gather(&input, axis, &indices))
    }

    fn reduce(
        &mut self,
        reduction: Reduction,
        input: TensorHandle,
        axis: Option<usize>,
    ) -> Result<TensorHandle, OpsError> {
        let name = reduction.name();
        let input = self.operand(name, input)?;
        let shape = match axis {
            Some(axis) => with_axis(&input.shape, axis, 1),
            None => Vec::new(),
        };
        self.fits(name, &shape, DType::F32)?;
        let as_recorded = self.before_recording();
        self.run(name, || {
            reduce::reduce(reduction, &input, axis, as_recorded)
        })
    }

    fn argmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let input = self.operand("argmax", input)?;
        // The positions are whole numbers, twice as wide as the numbers they come from.
        self.fits("argmax", &with_axis(&input.shape, axis, 1), DType::I64)?;
        self.run("argmax", || reduce::argmax(&input, axis))
    }

    fn softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let input = self.operand("softmax", input)?;
        self.fits("softmax", &input.shape, DType::F32)?;
        let as_recorded = self.before_recording();
        self.run("softmax", || reduce::softmax(&input, axis, as_recorded))
    }

    fn log_softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let input = self.operand("log_softmax", input)?;
        self.fits("log_softmax", &input.shape, DType::F32)?;
        self.run("log_softmax", || reduce::log_softmax(&input, axis))
    }

    fn random(
        &mut self,
        distribution: Distribution,
        shape: &[usize],
    ) -> Result<TensorHandle, OpsError> {
        const OPERATION: &str = "random";
        self.budget.check(OPERATION, shape, DType::F32)?;
        random::check(distribution)?;
        let count = element_count(shape).unwrap_or_default();
        let (seed, block) = (self.seed, self.control.block());
        let values = self.with_kept(|kept| {
            let generator = kept
                .generators
                .entry(block)
                .or_insert_with_key(|block| Generator::for_name(seed, block));
            random::draw(generator, distribution, count)
        })?;
        let device = self.current_device().clone();
        self.run(OPERATION, || {
            transfer::float_tensor(&device, shape, &values)
        })
    }

    fn full(&mut self, shape: &[usize], value: f32) -> Result<TensorHandle, OpsError> {
        const OPERATION: &str = "full";
        // Checked before anything is reserved for it.
        self.budget.check(OPERATION, shape, DType::F32)?;
        let count = element_count(shape).unwrap_or_default();
        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|error| OpsError::Shape {
                operation: OPERATION,
                reason: format!("a result of {count} values does not fit in memory: {error}"),
            })?;
        values.resize(count, value);
        let device = self.current_device().clone();
        self.run(OPERATION, || {
            transfer::float_tensor(&device, shape, &values)
        })
    }

    fn detach(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        // Taking values out of the recording does not walk it back: allowed even when used up.
        let input = self.in_phase(self.stored("detach", input)?.clone());
        self.fits("detach", &input.shape, input.dtype())?;
        self.run("detach", || Ok(derive::detach(&input)))
    }

    fn watch(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        if !self.control.recording() {
            return Err(derive::not_recording("watch"));
        }
        let input = self.operand("watch", input)?;
        self.fits("watch", &input.shape, DType::F32)?;
        let start = self.run("watch", || derive::watch(&input))?;
        self.watching = true;
        Ok(start)
    }

    fn gradients(
        &mut self,
        of: TensorHandle,
        with_respect_to: &[TensorHandle],
    ) -> Result<Vec<TensorHandle>, OpsError> {
        const OPERATION: &str = "gradients";
        let of = self.operand(OPERATION, of)?;
        let variables = with_respect_to
            .iter()
            .map(|tensor| self.operand(OPERATION, *tensor))
            .collect::<Result<Vec<_>, _>>()?;
        if !self.control.recording() {
            return Err(derive::not_recording(OPERATION));
        }
        for variable in &variables {
            self.fits(OPERATION, &variable.shape, DType::F32)?;
        }
        // Only a derivation that can run walks the recording back and uses it up.
        derive::ready(&of, &variables)?;
        self.recordings.derive(&of);
        let gradients = guarded(OPERATION, || derive::gradients(&of, &variables))?;
        Ok(gradients
            .into_iter()
            .map(|gradient| self.adopt(gradient))
            .collect())
    }

    fn layer_norm(
        &mut self,
        input: TensorHandle,
        gain: TensorHandle,
        bias: TensorHandle,
        epsilon: f32,
    ) -> Result<TensorHandle, OpsError> {
        norms::layer_norm(self, input, gain, bias, epsilon)
    }

    fn rms_norm(
        &mut self,
        input: TensorHandle,
        gain: TensorHandle,
        epsilon: f32,
    ) -> Result<TensorHandle, OpsError> {
        norms::rms_norm(self, input, gain, epsilon)
    }

    fn router_scores(
        &mut self,
        input: TensorHandle,
        weight: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        const OPERATION: &str = "router_scores";
        let (input, weight) = (
            self.operand(OPERATION, input)?,
            self.operand(OPERATION, weight)?,
        );
        let budget = self.budget;
        self.run(OPERATION, || layout::router_scores(&input, &weight, budget))
    }

    /// On the processor, where the engine computes both products of a derivative itself.
    fn products_keep_zeros(&self) -> bool {
        self.plain == Device::flex()
    }

    fn state(&mut self, key: &str) -> Result<Option<TensorHandle>, OpsError> {
        let place = (self.control.block(), key.to_owned());
        let kept = self.with_kept(|kept| kept.states.get(&place).cloned());
        match kept {
            Some(tensor) => {
                self.fits("state", &tensor.shape, tensor.dtype())?;
                Ok(Some(self.adopt(tensor)))
            }
            None => Ok(None),
        }
    }

    fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError> {
        let value = self.stored("set_state", value)?.clone();
        // A state is kept beyond the step and written to checkpoints: one over the budget
        // would be refused when the checkpoint is read again.
        self.fits("set_state", &value.shape, value.dtype())?;
        let kept = guarded("set_state", || Ok(derive::detach(&value)))?;
        let place = (self.control.block(), key.to_owned());
        self.with_kept(|own| own.states.insert(place, kept));
        Ok(())
    }
}

/// `shape` with the axis `axis` set to `length`; `shape` itself for an axis it does not
/// have, which the operation then refuses.
fn with_axis(shape: &[usize], axis: usize, length: usize) -> Vec<usize> {
    let mut shape = shape.to_vec();
    if let Some(place) = shape.get_mut(axis) {
        *place = length;
    }
    shape
}

#[cfg(test)]
mod tests;
