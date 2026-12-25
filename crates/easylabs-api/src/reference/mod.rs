//! A reference implementation of [`Ops`] on plain `Vec<f32>`.

mod elementwise;
mod exact;
mod layout;
mod matmul;
mod reduce;
mod storage;

pub(crate) use elementwise::gelu_exact;

use crate::{
    Binary, Comparison, Distribution, Generator, Ops, OpsError, Reduction, TensorHandle, Unary,
};
use easylabs_ir::DType;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use storage::{LARGEST_WHOLE_NUMBER, Stored, allocate, count};

/// A reference implementation of [`Ops`] on plain `Vec<f32>` in main memory.
///
/// It exists so that blocks, formulas and the acceptance check can be tested without an
/// engine, and as the plain statement of what each operation means. It is slow and is not
/// used for training.
///
/// Three things set it apart from an engine:
///
/// - It cannot derive: [`Ops::gradients`] answers [`OpsError::Unsupported`]. [`Ops::watch`]
///   and [`Ops::detach`] return plain copies.
/// - Whole numbers are kept as `f32`, exactly up to 2^24 - 1 in either direction, the
///   bound of [`Ops::read_i64`]: 2^24 shares its `f32` with 2^24 + 1. [`Ops::tensor_i64`]
///   and a cast to whole numbers refuse a number beyond that, and [`Ops::argmax`] an axis
///   whose last position lies beyond it, with [`OpsError::Unsupported`]: nothing is
///   rounded, and every operation keeps the same rule.
/// - Sums, means and matrix products add up exactly, softmax totals in `f64`, and sigmoid
///   and GELU are computed in `f64`; each result is rounded to `f32` once, at the end. An
///   engine may round on the way.
///
/// One generator serves all random numbers, and state keys are not separated by block;
/// whoever runs several blocks on one `RefOps` chooses distinct keys.
///
/// A handle names a tensor of the instance and the step that made it, and nothing else:
/// every step of every instance in the process has a generation of its own, and the
/// handle carries it. A copy made with [`Clone`] reads the tensors it copied under their
/// old handles, and gives new tensors handles of its own.
#[derive(Debug)]
pub struct RefOps {
    /// The generation of the current step, unique in the process; `None` once the process
    /// has used up every generation, when no tensor can be made any more.
    generation: Option<u32>,
    /// The generations whose tensors this instance took over when it was copied during
    /// the current step, each with the number of tensors taken over.
    inherited: Vec<(u32, u32)>,
    /// The tensors of the current step.
    tensors: Vec<Stored>,
    /// What blocks keep from step to step.
    states: BTreeMap<String, Stored>,
    generator: Generator,
}

/// The next generation that no step of any instance in this process has had; `None` once
/// all are used up. Generation 0 is never handed out.
fn next_generation() -> Option<u32> {
    // Counted in 64 bits, which no process counts through: once the count passes the
    // largest u32, every later generation is `None`.
    static NEXT: AtomicU64 = AtomicU64::new(1);
    u32::try_from(NEXT.fetch_add(1, Ordering::Relaxed)).ok()
}

impl Clone for RefOps {
    /// A copy with the same tensors, state and random generator. It reads the tensors it
    /// copied under their old handles; its new tensors get a generation of their own, so
    /// that the original and the copy never take each other's new handles.
    fn clone(&self) -> Self {
        let mut inherited = self.inherited.clone();
        if let (Some(generation), Ok(count)) = (self.generation, u32::try_from(self.tensors.len()))
        {
            inherited.push((generation, count));
        }
        Self {
            generation: next_generation(),
            inherited,
            tensors: self.tensors.clone(),
            states: self.states.clone(),
            generator: self.generator.clone(),
        }
    }
}

impl RefOps {
    /// An implementation without tensors whose random numbers start from `seed`.
    pub fn new(seed: u64) -> Self {
        Self {
            generation: next_generation(),
            inherited: Vec::new(),
            tensors: Vec::new(),
            states: BTreeMap::new(),
            generator: Generator::new(seed),
        }
    }

    /// Ends the current step: every handle made so far stops being valid. State and the
    /// random generator carry on.
    pub fn end_step(&mut self) {
        self.tensors.clear();
        self.inherited.clear();
        self.generation = next_generation();
    }

    /// The keys under which state is kept, in order.
    pub fn state_keys(&self) -> impl Iterator<Item = &str> {
        self.states.keys().map(String::as_str)
    }

    fn get(&self, operation: &'static str, tensor: TensorHandle) -> Result<&Stored, OpsError> {
        let raw = tensor.raw();
        let generation = u32::try_from(raw >> 32).ok();
        let index = u32::try_from(raw & u64::from(u32::MAX)).ok();
        let known = |index: u32| {
            (generation.is_some() && generation == self.generation)
                || self
                    .inherited
                    .iter()
                    .any(|(earlier, count)| generation == Some(*earlier) && index < *count)
        };
        index
            .filter(|index| known(*index))
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| self.tensors.get(index))
            .ok_or(OpsError::UnknownHandle {
                operation,
                handle: raw,
            })
    }

    fn put(&mut self, operation: &'static str, tensor: Stored) -> Result<TensorHandle, OpsError> {
        let index = u32::try_from(self.tensors.len()).map_err(|_| OpsError::Unsupported {
            operation,
            reason: "one step cannot hold more than 2^32 tensors".to_owned(),
        })?;
        let generation = self.generation.ok_or_else(|| OpsError::Unsupported {
            operation,
            reason: "this process has used up every generation of handles; each instance \
                     and each step takes one"
                .to_owned(),
        })?;
        self.tensors.push(tensor);
        Ok(TensorHandle::from_raw(
            u64::from(generation) << 32 | u64::from(index),
        ))
    }

    fn copy(
        &mut self,
        operation: &'static str,
        input: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let tensor = self.get(operation, input)?.clone();
        self.put(operation, tensor)
    }

    fn new_tensor(
        &mut self,
        dtype: DType,
        shape: &[usize],
        values: Vec<f32>,
    ) -> Result<TensorHandle, OpsError> {
        let expected = count("tensor", shape)?;
        if expected != values.len() {
            return Err(OpsError::Shape {
                operation: "tensor",
                reason: format!(
                    "the shape {shape:?} holds {expected} values, {} were given",
                    values.len()
                ),
            });
        }
        let tensor = Stored {
            dtype,
            shape: shape.to_vec(),
            values,
        };
        self.put("tensor", tensor)
    }
}

impl Ops for RefOps {
    fn tensor_f32(&mut self, shape: &[usize], values: &[f32]) -> Result<TensorHandle, OpsError> {
        self.new_tensor(DType::F32, shape, values.to_vec())
    }

    fn tensor_i64(&mut self, shape: &[usize], values: &[i64]) -> Result<TensorHandle, OpsError> {
        if let Some(value) = values
            .iter()
            .find(|value| value.unsigned_abs() > LARGEST_WHOLE_NUMBER.unsigned_abs())
        {
            return Err(OpsError::Unsupported {
                operation: "tensor",
                reason: format!(
                    "the reference implementation keeps whole numbers up to \
                     {LARGEST_WHOLE_NUMBER} only, {value} is beyond that"
                ),
            });
        }
        let values = values.iter().map(|value| *value as f32).collect();
        self.new_tensor(DType::I64, shape, values)
    }

    fn shape(&self, tensor: TensorHandle) -> Result<Vec<usize>, OpsError> {
        Ok(self.get("shape", tensor)?.shape.clone())
    }

    fn dtype(&self, tensor: TensorHandle) -> Result<DType, OpsError> {
        Ok(self.get("dtype", tensor)?.dtype)
    }

    fn read(&mut self, tensor: TensorHandle) -> Result<Vec<f32>, OpsError> {
        Ok(self.get("read", tensor)?.values.clone())
    }

    fn unary(&mut self, operation: Unary, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        let name = operation.name();
        let result = elementwise::unary(operation, self.get(name, input)?)?;
        self.put(name, result)
    }

    fn binary(
        &mut self,
        operation: Binary,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let name = operation.name();
        let result = elementwise::binary(operation, self.get(name, left)?, self.get(name, right)?)?;
        self.put(name, result)
    }

    fn compare(
        &mut self,
        comparison: Comparison,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let name = comparison.name();
        let result =
            elementwise::compare(comparison, self.get(name, left)?, self.get(name, right)?)?;
        self.put(name, result)
    }

    fn where_(
        &mut self,
        condition: TensorHandle,
        when_true: TensorHandle,
        when_false: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let result = elementwise::choose(
            self.get("where", condition)?,
            self.get("where", when_true)?,
            self.get("where", when_false)?,
        )?;
        self.put("where", result)
    }

    fn cast(&mut self, input: TensorHandle, dtype: DType) -> Result<TensorHandle, OpsError> {
        let result = elementwise::cast(self.get("cast", input)?, dtype)?;
        self.put("cast", result)
    }

    fn matmul(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let result = matmul::matmul(self.get("matmul", left)?, self.get("matmul", right)?)?;
        self.put("matmul", result)
    }

    fn transpose(
        &mut self,
        input: TensorHandle,
        first: usize,
        second: usize,
    ) -> Result<TensorHandle, OpsError> {
        let result = layout::transpose(self.get("transpose", input)?, first, second)?;
        self.put("transpose", result)
    }

    fn reshape(&mut self, input: TensorHandle, shape: &[usize]) -> Result<TensorHandle, OpsError> {
        let result = layout::reshape(self.get("reshape", input)?, shape)?;
        self.put("reshape", result)
    }

    fn slice(
        &mut self,
        input: TensorHandle,
        axis: usize,
        start: usize,
        length: usize,
    ) -> Result<TensorHandle, OpsError> {
        let result = layout::slice(self.get("slice", input)?, axis, start, length)?;
        self.put("slice", result)
    }

    fn select(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let result = layout::select(
            self.get("select", input)?,
            axis,
            self.get("select", indices)?,
        )?;
        self.put("select", result)
    }

    fn gather(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let result = layout::gather(
            self.get("gather", input)?,
            axis,
            self.get("gather", indices)?,
        )?;
        self.put("gather", result)
    }

    fn reduce(
        &mut self,
        reduction: Reduction,
        input: TensorHandle,
        axis: Option<usize>,
    ) -> Result<TensorHandle, OpsError> {
        let name = reduction.name();
        let result = reduce::reduce(reduction, self.get(name, input)?, axis)?;
        self.put(name, result)
    }

    fn argmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let result = reduce::argmax(self.get("argmax", input)?, axis)?;
        self.put("argmax", result)
    }

    fn softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let result = reduce::softmax(self.get("softmax", input)?, axis, false)?;
        self.put("softmax", result)
    }

    fn log_softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let result = reduce::softmax(self.get("log_softmax", input)?, axis, true)?;
        self.put("log_softmax", result)
    }

    fn random(
        &mut self,
        distribution: Distribution,
        shape: &[usize],
    ) -> Result<TensorHandle, OpsError> {
        let refused = |reason: String| OpsError::Argument {
            operation: "random",
            reason,
        };
        if let Some(fault) = distribution.fault() {
            return Err(refused(fault));
        }
        let elements = count("random", shape)?;
        // Reserved first: a shape too large for memory is an error, not the end of the
        // process.
        let mut values = allocate("random", elements)?;
        let generator = &mut self.generator;
        match distribution {
            Distribution::Uniform { low, high } => {
                values.extend((0..elements).map(|_| generator.uniform(low, high)));
            }
            Distribution::Normal { mean, deviation } => {
                values.extend((0..elements).map(|_| generator.normal(mean, deviation)));
            }
        }
        if let Some(value) = values.iter().find(|value| !value.is_finite()) {
            return Err(refused(format!(
                "{distribution:?} drew {value}: the distribution reaches beyond the range of f32"
            )));
        }
        self.put("random", Stored::float(shape.to_vec(), values))
    }

    fn detach(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.copy("detach", input)
    }

    fn watch(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.copy("watch", input)
    }

    fn gradients(
        &mut self,
        of: TensorHandle,
        with_respect_to: &[TensorHandle],
    ) -> Result<Vec<TensorHandle>, OpsError> {
        self.get("gradients", of)?;
        for tensor in with_respect_to {
            self.get("gradients", *tensor)?;
        }
        Err(OpsError::Unsupported {
            operation: "gradients",
            reason: "the reference implementation computes values only, no derivatives".to_owned(),
        })
    }

    fn state(&mut self, key: &str) -> Result<Option<TensorHandle>, OpsError> {
        match self.states.get(key).cloned() {
            Some(kept) => self.put("state", kept).map(Some),
            None => Ok(None),
        }
    }

    fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError> {
        let kept = self.get("set_state", value)?.clone();
        self.states.insert(key.to_owned(), kept);
        Ok(())
    }

    fn state_shape(&mut self, key: &str) -> Result<Option<Vec<usize>>, OpsError> {
        Ok(self.states.get(key).map(|kept| kept.shape.clone()))
    }
}
