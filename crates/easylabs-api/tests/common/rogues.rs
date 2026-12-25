//! Helpers for the gallery of wrong blocks: each one has to be refused by the acceptance
//! check, for the reason a named rule gives.

use super::recording::RecordingOps;
use easylabs_api::{
    Binary, Block, CheckError, CheckReport, CheckSettings, Comparison, Distribution, Ops, OpsError,
    Reduction, TensorHandle, Unary, check_block,
};
use easylabs_ir::DType;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Runs the acceptance check with the deriving test double and default settings.
pub fn check(block: &Block) -> Result<CheckReport, CheckError> {
    check_block(block, &mut deriving_ops_dyn, &CheckSettings::default())
}

fn deriving_ops_dyn(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    Ok(Box::new(RecordingOps::new(seed)))
}

/// Asserts that the check refused a block with `code`, the code of the rule that catches
/// it, and returns the message for further checks.
pub fn refused(result: Result<CheckReport, CheckError>, code: &str, rule: &str) -> String {
    match result {
        Err(error) => {
            assert_eq!(
                error.code(),
                code,
                "{rule}: the rogue was refused, but for another reason: {error}"
            );
            let message = error.to_string();
            assert!(!message.is_empty(), "{rule}: the message is empty");
            message
        }
        Ok(report) => panic!("{rule}: the rogue was accepted: {report:?}"),
    }
}

/// How often each tensor of input values was seen, by its bits.
pub struct Sightings(Mutex<BTreeMap<Vec<u32>, usize>>);

impl Sightings {
    pub const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    /// Counts one more sighting of `values` and returns how many there were.
    pub fn count(&self, values: &[f32]) -> usize {
        let key = values.iter().map(|value| value.to_bits()).collect();
        let mut seen = self.0.lock().unwrap();
        let count = seen.entry(key).or_insert(0);
        *count += 1;
        *count
    }
}

/// Tensor operations of the test double with one extra power a backend might offer: a
/// block can overwrite a tensor it was given, by keeping a value under the state key
/// `assign/<raw handle>`. Reading that tensor afterwards gives the new values.
pub struct OverwritingOps {
    inner: RecordingOps,
    overwritten: BTreeMap<TensorHandle, Vec<f32>>,
}

impl OverwritingOps {
    pub fn new(seed: u64) -> Self {
        Self {
            inner: RecordingOps::new(seed),
            overwritten: BTreeMap::new(),
        }
    }

    /// The state key under which a block overwrites `tensor`.
    pub fn key(tensor: TensorHandle) -> String {
        format!("assign/{}", tensor.raw())
    }
}

impl Ops for OverwritingOps {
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
        match self.overwritten.get(&tensor) {
            Some(values) => Ok(values.clone()),
            None => self.inner.read(tensor),
        }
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
        self.inner.state(key)
    }
    fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError> {
        if let Some(raw) = key.strip_prefix("assign/").and_then(|raw| raw.parse().ok()) {
            let values = self.inner.read(value)?;
            self.overwritten.insert(TensorHandle::from_raw(raw), values);
            return Ok(());
        }
        self.inner.set_state(key, value)
    }
}
