//! What the operations hold for a step: the handles and the tensors behind them, what the
//! blocks keep beyond the step, the form a tensor takes in the current phase, and the
//! guard that turns a panic inside Burn into an error.

use super::{BurnOps, Control, Kept, control::Recorded, derive};
use crate::tensor::{Budget, Stored, Value};
use burn::tensor::Device;
use easylabs_api::{OpsError, TensorHandle};
use easylabs_ir::DType;
use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

/// The next handle any [`BurnOps`] of this process gives out. Handles are unique across all
/// instances, so a handle of one instance is unknown to every other one and is refused
/// there; and since the number only grows, a handle of an ended step is never given out
/// again.
static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);

impl BurnOps {
    /// Operations on `device` whose random numbers start from `seed` and whose results may
    /// each take as much memory as `budget` allows, counted in the bytes `device` keeps
    /// them in. Derivatives can be asked for until the [`Control`] says otherwise.
    ///
    /// On the processor the operations are recorded from the first starting point of a step
    /// on. With the recording the library sets up a graph for every operation, also for one
    /// that nothing can be derived from, and keeps it until the next derivation: work and
    /// memory for nothing. The numbers are the same without it, see
    /// [`before_recording`](Self::before_recording). On a graphics card, where the engine
    /// does not promise the same bits for two ways to compute, every operation is recorded.
    pub fn new(device: Device, seed: u64, budget: Budget) -> Self {
        let budget = budget.on(&device);
        let recording = device.clone().autodiff();
        let plain = device.without_autodiff();
        let recorded = if plain == Device::flex() {
            Recorded::FromWatch
        } else {
            Recorded::Always
        };
        Self {
            budget,
            recording,
            plain,
            control: Rc::new(Control::new(recorded)),
            seed,
            tensors: HashMap::new(),
            kept: Kept::default(),
            recordings: derive::Recordings::default(),
            watching: false,
        }
    }

    /// The switch board this implementation shares with its session.
    pub fn control(&self) -> Rc<Control> {
        Rc::clone(&self.control)
    }

    /// The device new tensors are made on, without the recording of derivatives.
    pub fn device(&self) -> &Device {
        &self.plain
    }

    /// The most memory a single tensor of this device may take; every tensor the session
    /// makes outside the operations is checked against it before anything is reserved.
    pub fn budget(&self) -> Budget {
        self.budget
    }

    /// Ends the current step: every handle made so far stops being valid, and an
    /// evaluation the optimizer asked for that is still open ends as well.
    pub fn end_step(&mut self) {
        self.tensors.clear();
        self.recordings.clear();
        self.watching = false;
        self.control.end_probe();
    }

    /// What the operations keep beyond a step.
    pub fn kept(&self) -> &Kept {
        &self.kept
    }

    /// Replaces what the operations keep beyond a step: to undo a failed step, or to
    /// continue from a checkpoint.
    pub fn set_kept(&mut self, kept: Kept) {
        self.kept = kept;
    }

    /// Applies `change` to what the operations keep: to the view of an evaluation the
    /// optimizer asked for while one runs, otherwise to their own.
    pub(super) fn with_kept<T>(&mut self, change: impl FnOnce(&mut Kept) -> T) -> T {
        let mut probe = self.control.probe();
        match probe.as_mut() {
            Some(view) => change(view),
            None => change(&mut self.kept),
        }
    }

    /// Gives a tensor the engine holds a handle for the current step.
    pub fn adopt(&mut self, tensor: Stored) -> TensorHandle {
        let raw = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        self.recordings.note(raw, &tensor);
        self.tensors.insert(raw, tensor);
        TensorHandle::from_raw(raw)
    }

    /// The tensor behind a handle, as it is kept.
    pub fn stored(
        &self,
        operation: &'static str,
        tensor: TensorHandle,
    ) -> Result<&Stored, OpsError> {
        self.tensors
            .get(&tensor.raw())
            .ok_or(OpsError::UnknownHandle {
                operation,
                handle: tensor.raw(),
            })
    }

    /// Whether an operation that runs now is recorded for derivatives.
    fn records(&self) -> bool {
        match self.control.recorded() {
            Recorded::Always => true,
            Recorded::FromWatch => self.watching,
            Recorded::Never => false,
        }
    }

    /// Whether an operation that runs now goes without the recording only because the step
    /// has no starting point yet.
    ///
    /// A block has to give the same numbers, bit for bit, before the first starting point as
    /// after it. The library computes with the recording what it computes without it, but for
    /// the softmax and the largest number of a whole tensor, which have a way of their own
    /// without it; there the operation takes the way of the recording (see `reduce.rs`).
    pub(super) fn before_recording(&self) -> bool {
        self.control.recorded() == Recorded::FromWatch && !self.watching
    }

    /// The device new tensors are made on right now.
    pub(super) fn current_device(&self) -> &Device {
        if self.records() {
            &self.recording
        } else {
            &self.plain
        }
    }

    /// The tensor in the form the current phase computes with: with the recording of
    /// derivatives or without. Burn does not mix the two in one operation.
    pub(super) fn in_phase(&self, mut tensor: Stored) -> Stored {
        let recording = self.records();
        tensor.value = match tensor.value {
            Value::Float(values) if recording => Value::Float(values.autodiff()),
            Value::Float(values) => Value::Float(values.inner()),
            Value::Int(values) if recording => Value::Int(values.autodiff()),
            Value::Int(values) => Value::Int(values.inner()),
            Value::Bool(values) if recording => Value::Bool(values.autodiff()),
            Value::Bool(values) => Value::Bool(values.inner()),
        };
        tensor
    }

    /// The tensor behind a handle, ready for an operation of the current phase. While
    /// derivatives are recorded, a result whose recording a derivation used up is refused.
    pub(super) fn operand(
        &self,
        operation: &'static str,
        tensor: TensorHandle,
    ) -> Result<Stored, OpsError> {
        let stored = self.stored(operation, tensor)?;
        if self.records() {
            self.recordings.check(operation, tensor.raw())?;
        }
        Ok(self.in_phase(stored.clone()))
    }

    /// Requires a result of `shape` with elements of `dtype` to be one the engine keeps and
    /// to fit the budget. Every operation asks this before it makes its result.
    pub(super) fn fits(
        &self,
        operation: &'static str,
        shape: &[usize],
        dtype: DType,
    ) -> Result<(), OpsError> {
        self.budget.check(operation, shape, dtype).map(|_| ())
    }

    /// Runs one operation on Burn tensors and keeps its result.
    ///
    /// Each operation checks the shape of its result against the budget before it computes
    /// it. The result is checked once more here, so that no tensor over the budget is ever
    /// kept or handed out, even by an operation whose check missed it.
    pub(super) fn run(
        &mut self,
        operation: &'static str,
        compute: impl FnOnce() -> Result<Stored, OpsError>,
    ) -> Result<TensorHandle, OpsError> {
        let result = guarded(operation, compute)?;
        self.fits(operation, &result.shape, result.dtype())?;
        Ok(self.adopt(result))
    }
}

/// Runs `compute` and turns a panic inside Burn or a device driver into an error.
pub(crate) fn guarded<T>(
    operation: &'static str,
    compute: impl FnOnce() -> Result<T, OpsError>,
) -> Result<T, OpsError> {
    match catch_unwind(AssertUnwindSafe(compute)) {
        Ok(result) => result,
        Err(payload) => {
            let reason = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| {
                    payload
                        .downcast_ref::<&str>()
                        .map(|text| (*text).to_owned())
                })
                .unwrap_or_else(|| "the library ended the operation without a message".to_owned());
            Err(OpsError::Backend { operation, reason })
        }
    }
}
