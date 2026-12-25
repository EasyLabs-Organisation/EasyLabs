//! Runs the tensor operations a script asks for, on the thread of the caller.

mod budget;
mod headroom;

pub(crate) use budget::{KeptSizes, Shapes, TensorBudget, check_declared};

use crate::ScriptLimits;
use crate::error::Fault;
use crate::protocol::{Halt, Reply, Request, out_of_time};
use easylabs_api::{Ops, OpsError, Reevaluate, TensorHandle};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The halt for an operation the tensor operations refused.
pub(crate) fn refused(error: OpsError) -> Halt {
    Halt::new(
        Fault::Operation,
        format!("a tensor operation was refused: {error}"),
        "check the shapes and element types of the tensors at this place; `shape(x)` and \
         `dtype(x)` tell what a tensor holds",
    )
    .with_detail(format!("{}: {error}", error.code()))
}

/// What one call of a block method may still use, shared by every function of the script
/// it runs: the tensor values and the work, the time and the operations of the script
/// language. And the states it wrote, which are kept only once the whole call succeeded.
#[derive(Debug)]
pub(crate) struct Allowance {
    budget: TensorBudget,
    /// When the time of the call is up.
    pub(crate) deadline: Option<Instant>,
    /// The operations of the script language the call used so far.
    pub(crate) operations: u64,
    max_call_millis: Option<u64>,
    max_state_values: u64,
    /// The states written in this call, by key: the tensor and its number of values.
    pending: BTreeMap<String, (TensorHandle, u64)>,
    /// The values the states of the script would hold together, each counted one more,
    /// once the states written in this call are kept; known from the first write on.
    states: Option<u64>,
}

impl Allowance {
    /// The whole allowance of one call under `limits`; the time starts now.
    pub(crate) fn new(limits: &ScriptLimits) -> Self {
        Self {
            budget: TensorBudget::new(limits.max_tensor_values, limits.max_tensor_work),
            deadline: limits
                .max_call_millis
                .and_then(|millis| Instant::now().checked_add(Duration::from_millis(millis))),
            operations: 0,
            max_call_millis: limits.max_call_millis,
            max_state_values: limits.max_state_values,
            pending: BTreeMap::new(),
            states: None,
        }
    }

    /// The allowance of one call that computes the script once more on the host. A value
    /// takes about eight times the memory there that it takes in a tensor of `f32`, so an
    /// eighth of the values keeps the memory of a call where the limits put it.
    pub(crate) fn for_computing_again(limits: &ScriptLimits) -> Self {
        let values = (limits.max_tensor_values / 8).max(1);
        Self {
            budget: TensorBudget::new(values, limits.max_tensor_work),
            ..Self::new(limits)
        }
    }

    /// Takes the values `request` makes and the work it does from the allowance before it
    /// runs, and refuses once the time is up.
    pub(crate) fn take<S: Shapes + ?Sized>(
        &mut self,
        tensors: &S,
        request: &Request,
    ) -> Result<(), Halt> {
        self.check_time()?;
        self.budget.reserve(tensors, request).map(|_| ())
    }

    /// Refuses to start anything once the time is up.
    fn check_time(&self) -> Result<(), Halt> {
        match self.deadline {
            Some(deadline) if Instant::now() > deadline => {
                Err(out_of_time(self.max_call_millis.unwrap_or_default()))
            }
            _ => Ok(()),
        }
    }

    /// Keeps the states the call wrote, once it succeeded, and notes their sizes in
    /// `kept`. Every tensor is checked first, so a state that cannot be kept for its
    /// tensor fails before any is kept; and no state is kept once the time of the call is
    /// up.
    ///
    /// The tensor operations cannot take back a state once kept. So if the time runs out
    /// or the tensor operations refuse after the first state is kept, the call ends with
    /// [`Fault::PartialCommit`], and the caller must not run the script again.
    pub(crate) fn commit(self, ops: &mut dyn Ops, kept: &mut KeptSizes) -> Result<(), Halt> {
        for (tensor, _) in self.pending.values() {
            ops.shape(*tensor).map_err(refused)?;
        }
        let count = self.pending.len();
        let mut done = 0;
        for (key, (tensor, values)) in &self.pending {
            let outcome = self
                .check_time()
                .and_then(|()| ops.set_state(key, *tensor).map_err(refused));
            match outcome {
                Ok(()) => {
                    kept.insert(key.clone(), *values);
                    done += 1;
                }
                Err(halt) if done == 0 => return Err(halt),
                Err(halt) => return Err(partial(halt, done, count)),
            }
        }
        if let Some(total) = self.states {
            kept.set_total(total);
        }
        Ok(())
    }
}

/// The halt for a call that kept `done` of its `count` states before `cause` stopped it.
fn partial(cause: Halt, done: usize, count: usize) -> Halt {
    let code = cause.kind.with(Default::default()).code();
    let mut halt = Halt::new(
        Fault::PartialCommit,
        format!(
            "the call kept {done} of the {count} states it wrote, then stopped with {code}: {}",
            cause.what
        ),
        "the states of the script are now partly from this call and partly from before, so \
         the script refuses every further call; load the script again and start from states \
         that belong together",
    );
    halt.detail = cause.detail;
    halt
}

/// The halt for a script that kept only part of the states of a call.
pub(crate) fn broken() -> Halt {
    Halt::new(
        Fault::PartialCommit,
        "an earlier call of this script kept only part of the states it wrote, so the script \
         does not run again",
        "load the script again and start from states that belong together",
    )
}

/// Runs `request`. The values of every tensor it will make, and of every copy of a state,
/// and the work it will do are taken from the allowance before it runs; an operation that
/// does not fit is refused and makes nothing. No operation starts once the time is up. A
/// state written is kept only when the call succeeds ([`Allowance::commit`]); `kept` holds
/// the sizes of the states the script kept in earlier calls. A reduction or normalization
/// whose sums could leave the range of `f32` is refused as well.
pub(crate) fn run(
    ops: &mut dyn Ops,
    reevaluate: Option<&mut Reevaluate<'_>>,
    request: Request,
    allowance: &mut Allowance,
    kept: &KeptSizes,
) -> Result<Reply, Halt> {
    allowance.check_time()?;
    let budget = &mut allowance.budget;
    match request {
        Request::Shape(x) => ops.shape(x).map(Reply::Shape).map_err(refused),
        Request::DType(x) => ops.dtype(x).map(Reply::DType).map_err(refused),
        Request::Item(x) => {
            budget.reserve(ops, &Request::Item(x))?;
            ops.item(x)
                .map(|value| Reply::Number(f64::from(value)))
                .map_err(refused)
        }
        Request::SetState(key, x) => {
            let shape = ops.shape(x).map_err(refused)?;
            let count = budget::values(ops, x)?;
            // The sum of the states after this write: the one before, less what this key
            // held, plus the new values and one more.
            let before = allowance.states.unwrap_or(kept.total());
            let replaced = match allowance.pending.get(&key) {
                Some((_, values)) => values + 1,
                None => kept.weight(&key),
            };
            let total = count
                .checked_add(1)
                .and_then(|weight| (before - replaced).checked_add(weight));
            let Some(total) = total.filter(|total| *total <= allowance.max_state_values) else {
                let total = total.map_or_else(
                    || "more values than can be counted".to_owned(),
                    |total| format!("{total} values"),
                );
                return Err(Halt::new(
                    Fault::StateBudget,
                    format!(
                        "the states the script keeps would hold {total} (each state counts \
                         one more), the limit is {}",
                        allowance.max_state_values
                    ),
                    "keep fewer or smaller states and use the same keys in every step; the \
                     limit `max_state_values` comes from the safety profile of the project",
                ));
            };
            // Keeping a tensor copies its values when the call succeeds: they count now.
            budget.take_copy(&shape)?;
            allowance.states = Some(total);
            allowance.pending.insert(key, (x, count));
            Ok(Reply::Unit)
        }
        Request::State(key) => {
            // A state written in this call is read back as a copy of the tensor written,
            // as a state kept is: it counts before it is made.
            if let Some((written, _)) = allowance.pending.get(&key) {
                let written = *written;
                let count = budget.take_copy(&ops.shape(written).map_err(refused)?)?;
                let copy = ops.detach(written).map_err(refused)?;
                budget.settle(ops, count, &[copy])?;
                return Ok(Reply::MaybeTensor(Some(copy)));
            }
            // Reading a state back copies its values: its size is asked first, without a
            // copy, and counts before the copy is made.
            match ops.state_shape(&key) {
                Ok(None) => Ok(Reply::MaybeTensor(None)),
                Ok(Some(shape)) => {
                    let count = budget.take_copy(&shape)?;
                    let Some(tensor) = ops.state(&key).map_err(refused)? else {
                        return Ok(Reply::MaybeTensor(None));
                    };
                    budget.settle(ops, count, &[tensor])?;
                    Ok(Reply::MaybeTensor(Some(tensor)))
                }
                // Tensor operations that cannot tell the size without the copy: the state is
                // read once and counted then. A copy that does not fit is refused after it
                // was made, and stays outside the budget.
                Err(OpsError::Unsupported { .. }) => {
                    let Some(tensor) = ops.state(&key).map_err(refused)? else {
                        return Ok(Reply::MaybeTensor(None));
                    };
                    budget.take_copy(&ops.shape(tensor).map_err(refused)?)?;
                    Ok(Reply::MaybeTensor(Some(tensor)))
                }
                Err(error) => Err(refused(error)),
            }
        }
        Request::Reevaluate(at) => {
            let Some(reevaluate) = reevaluate else {
                return Err(Halt::new(
                    Fault::NotAvailable,
                    "`reevaluate` is available only inside `step_all`",
                    "move the code that evaluates the loss again into `fn step_all(params, lr)`",
                ));
            };
            let plan = budget.reserve(ops, &Request::Reevaluate(at.clone()))?;
            let evaluation = reevaluate(ops, &at).map_err(|error| {
                Halt::new(
                    Fault::Operation,
                    format!("evaluating the loss again failed: {error}"),
                    "pass one tensor per trainable tensor, in the order of `params`, each with \
                     the shape of that tensor",
                )
                .with_detail(format!("{}: {error}", error.code()))
            })?;
            let mut made = vec![evaluation.loss];
            made.extend_from_slice(&evaluation.gradients);
            budget.settle(ops, plan.result, &made)?;
            Ok(Reply::Evaluation(evaluation.loss, evaluation.gradients))
        }
        other => {
            let plan = budget.reserve(ops, &other)?;
            headroom::check(ops, &other)?;
            // The check above reads the values; the time may be up after it.
            allowance.check_time()?;
            let made = tensor(ops, other).map_err(refused)?;
            allowance.budget.settle(ops, plan.result, &[made])?;
            Ok(Reply::Tensor(made))
        }
    }
}

/// A plain number of a request as the `f32` of a tensor.
fn single(value: f64) -> f32 {
    value as f32
}

/// Runs a request whose answer is a new tensor.
fn tensor(ops: &mut dyn Ops, request: Request) -> Result<TensorHandle, OpsError> {
    match request {
        Request::TensorF32(shape, values) => {
            let values: Vec<f32> = values.into_iter().map(single).collect();
            ops.tensor_f32(&shape, &values)
        }
        Request::TensorI64(shape, values) => ops.tensor_i64(&shape, &values),
        Request::Scalar(value) => ops.scalar(single(value)),
        Request::Full(shape, value) => ops.full(&shape, single(value)),
        Request::Unary(operation, x) => ops.unary(operation, x),
        Request::Binary(operation, a, b) => ops.binary(operation, a, b),
        Request::Compare(comparison, a, b) => ops.compare(comparison, a, b),
        Request::Where(condition, a, b) => ops.where_(condition, a, b),
        Request::Cast(x, dtype) => ops.cast(x, dtype),
        Request::Matmul(a, b) => ops.matmul(a, b),
        Request::Transpose(x, first, second) => ops.transpose(x, first, second),
        Request::Reshape(x, shape) => ops.reshape(x, &shape),
        Request::Slice(x, axis, start, length) => ops.slice(x, axis, start, length),
        Request::Select(x, axis, indices) => ops.select(x, axis, indices),
        Request::Gather(x, axis, indices) => ops.gather(x, axis, indices),
        Request::Reduce(reduction, x, axis) => ops.reduce(reduction, x, axis),
        Request::Argmax(x, axis) => ops.argmax(x, axis),
        Request::Softmax(x, axis) => ops.softmax(x, axis),
        Request::LogSoftmax(x, axis) => ops.log_softmax(x, axis),
        Request::Random(distribution, shape) => ops.random(distribution, &shape),
        Request::Detach(x) => ops.detach(x),
        Request::Norm(x) => ops.norm(x),
        Request::LayerNorm(x, gain, bias, epsilon) => {
            ops.layer_norm(x, gain, bias, single(epsilon))
        }
        Request::RmsNorm(x, gain, epsilon) => ops.rms_norm(x, gain, single(epsilon)),
        Request::Shape(_)
        | Request::DType(_)
        | Request::Item(_)
        | Request::State(_)
        | Request::SetState(..)
        | Request::Reevaluate(_) => Err(OpsError::Unsupported {
            operation: "script",
            reason: "this request does not make a tensor".to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_api::RefOps;

    fn allowance_limits(values: u64, work: u64) -> ScriptLimits {
        ScriptLimits {
            max_source_bytes: 1,
            max_operations: 1,
            max_call_depth: 1,
            max_expression_depth: 1,
            max_string_bytes: 1,
            max_array_length: 1,
            max_map_entries: 1,
            max_variables: 1,
            max_functions: 1,
            max_tensor_values: values,
            max_tensor_work: work,
            max_state_values: 10,
            max_call_millis: None,
            stack_bytes: 1,
        }
    }

    fn allowance(values: u64, work: u64) -> Allowance {
        Allowance::new(&allowance_limits(values, work))
    }

    #[test]
    fn the_budget_counts_every_new_tensor() {
        let mut ops = RefOps::new(0);
        let mut allowance = allowance(5, u64::MAX);
        let kept = KeptSizes::new();
        let reply = run(
            &mut ops,
            None,
            Request::Full(vec![2, 2], 1.0),
            &mut allowance,
            &kept,
        )
        .unwrap();
        let Reply::Tensor(x) = reply else {
            panic!("expected a tensor, got {reply:?}");
        };
        assert_eq!(
            run(&mut ops, None, Request::Shape(x), &mut allowance, &kept),
            Ok(Reply::Shape(vec![2, 2]))
        );
        let halt = run(
            &mut ops,
            None,
            Request::Unary(easylabs_api::Unary::Exp, x),
            &mut allowance,
            &kept,
        )
        .unwrap_err();
        assert_eq!(halt.kind, Fault::TensorBudget);
    }

    #[test]
    fn a_refused_operation_names_its_code_and_reevaluate_needs_step_all() {
        let mut ops = RefOps::new(0);
        let mut allowance = allowance(100, u64::MAX);
        let kept = KeptSizes::new();
        let halt = run(
            &mut ops,
            None,
            Request::Shape(TensorHandle::from_raw(99)),
            &mut allowance,
            &kept,
        )
        .unwrap_err();
        assert_eq!(halt.kind, Fault::Operation);
        assert!(halt.detail.unwrap().starts_with("EL-API-001"));
        let halt = run(
            &mut ops,
            None,
            Request::Reevaluate(Vec::new()),
            &mut allowance,
            &kept,
        )
        .unwrap_err();
        assert_eq!(halt.kind, Fault::NotAvailable);
    }

    #[test]
    fn empty_tensors_with_huge_lengths_cost_their_work() {
        let mut ops = RefOps::new(0);
        let mut allowance = allowance(100, 1_000_000);
        let kept = KeptSizes::new();
        let huge = 1_usize << 32;
        let halt = run(
            &mut ops,
            None,
            Request::Full(vec![0, 1, huge, huge], 0.0),
            &mut allowance,
            &kept,
        )
        .unwrap_err();
        assert_eq!(halt.kind, Fault::TensorWork);
        // A matrix product of empty tensors walks over its batch.
        let a = ops.full(&[2_000_000, 0, 1], 0.0).unwrap();
        let b = ops.full(&[1, 0], 0.0).unwrap();
        let halt = run(&mut ops, None, Request::Matmul(a, b), &mut allowance, &kept).unwrap_err();
        assert_eq!(halt.kind, Fault::TensorWork);
        // Nothing of either was taken: a small product still fits.
        let small = ops.full(&[2, 2], 1.0).unwrap();
        assert!(
            run(
                &mut ops,
                None,
                Request::Matmul(small, small),
                &mut allowance,
                &kept
            )
            .is_ok()
        );
        // The work of a product is exact, each of its parts shows at the limit one below:
        // the walks over both inputs and over the result, and the multiplications. For
        // [2000000, 0, 1] times [1, 0]: 2000000 + 1 + 2000000 (the result [2000000, 0, 0])
        // + 2000000 (batch, 0 rows, 1 shared, 0 columns) = 6000001.
        for (work, fits) in [(6_000_000, false), (6_000_001, true)] {
            let mut allowance = self::allowance(100, work);
            let reply = run(&mut ops, None, Request::Matmul(a, b), &mut allowance, &kept);
            assert_eq!(
                reply.map_err(|halt| halt.kind).err(),
                (!fits).then_some(Fault::TensorWork),
                "{work}"
            );
        }
        // Two 2x2 matrices: 4 + 4 read, 4 made, 8 multiplications.
        for (work, fits) in [(19, false), (20, true)] {
            let mut allowance = self::allowance(100, work);
            let reply = run(
                &mut ops,
                None,
                Request::Matmul(small, small),
                &mut allowance,
                &kept,
            );
            assert_eq!(
                reply.map_err(|halt| halt.kind).err(),
                (!fits).then_some(Fault::TensorWork),
                "{work}"
            );
        }
    }

    #[test]
    fn no_state_is_kept_once_the_time_of_the_call_is_up() {
        let mut ops = RefOps::new(0);
        let mut kept = KeptSizes::new();
        let mut allowance = Allowance::new(&ScriptLimits {
            max_call_millis: Some(50),
            ..allowance_limits(100, 1_000)
        });
        let x = ops.full(&[2, 2], 1.0).unwrap();
        for key in ["a", "b"] {
            let reply = run(
                &mut ops,
                None,
                Request::SetState(key.to_owned(), x),
                &mut allowance,
                &kept,
            );
            assert_eq!(reply, Ok(Reply::Unit));
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
        let halt = allowance.commit(&mut ops, &mut kept).unwrap_err();
        assert_eq!(halt.kind, Fault::TimeLimit);
        assert_eq!(ops.state_keys().count(), 0);
        assert_eq!(kept.total(), 0);
    }

    #[test]
    fn a_count_beyond_u64_never_fits_not_even_under_the_largest_limit() {
        let mut ops = RefOps::new(0);
        let kept = KeptSizes::new();
        // Work 2^64 for a tensor without values: refused under the limit u64::MAX.
        let huge = 1_usize << 32;
        for request in [
            Request::Full(vec![0, huge, huge], 0.0),
            Request::Full(vec![4, 0, usize::MAX / 2 + 1], 0.0),
        ] {
            let mut allowance = allowance(u64::MAX, u64::MAX);
            let halt = run(&mut ops, None, request.clone(), &mut allowance, &kept).unwrap_err();
            assert_eq!(halt.kind, Fault::TensorWork, "{request:?}");
        }
        // An empty product whose inner length times its batch leaves u64.
        let a = ops.full(&[4, 0, usize::MAX / 2], 0.0).unwrap();
        let b = ops.transpose(a, 1, 2).unwrap();
        let mut allowance = allowance(u64::MAX, u64::MAX);
        let halt = run(&mut ops, None, Request::Matmul(a, b), &mut allowance, &kept).unwrap_err();
        assert_eq!(halt.kind, Fault::TensorWork);
    }
}
