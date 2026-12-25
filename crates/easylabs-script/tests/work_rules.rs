//! What a call counts and what becomes of its states, each checked against tensor
//! operations that count what they are really asked to do ([`Measured`], over the
//! reference operations).
//!
//! 1. The values a call counts are the values of every tensor the tensor operations make
//!    for it, every intermediate result of a composite operation and every copy of a state
//!    included. Its work is, for every step the tensor operations take, the product of the
//!    lengths (0 counted as 1) of every tensor the step reads and makes, and for a matrix
//!    product its multiplications as well. A call passes at exactly the counted limit and
//!    is refused one below, for values and for work alike. A second look at the loss
//!    (`reevaluate`) counts the loss and each gradient it returns once, and the read of
//!    each tensor the loss is evaluated at.
//! 2. A count beyond `u64` never fits, not even under the limit `u64::MAX`, and nothing
//!    panics on the way.
//! 3. No operation starts and no state is kept once the time of the call is up, also
//!    where an operation or the check of its sums ends after it. A call that kept some
//!    of its states and then could not keep the others ends with `EL-SCRIPT-026`, and the
//!    script refuses every call after it; a call that kept none keeps the script usable.
//! 4. A state read back is copied once: before the copy is counted where the tensor
//!    operations tell its size without one, after it where they cannot.

mod common;

use common::*;
use easylabs_api::{
    Binary, BlockError, BlockKind, Comparison, Distribution, Evaluation, Loss, Ops, OpsError,
    Optimizer, ParamGroup, ParamStep, Params, Reduction, RefOps, StepInfo, TensorHandle, Unary,
};
use easylabs_ir::DType;
use easylabs_script::{ScriptInstance, ScriptLimits, compile};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

/// The walk over a tensor of this shape: the product of its lengths, 0 counted as 1.
fn walk(shape: &[usize]) -> u128 {
    shape.iter().fold(1_u128, |product, length| {
        product.saturating_mul((*length).max(1) as u128)
    })
}

/// The number of values of a tensor of this shape.
fn size(shape: &[usize]) -> u128 {
    shape.iter().fold(1_u128, |product, length| {
        product.saturating_mul(*length as u128)
    })
}

/// The reference operations, counting the work and the values of every operation they
/// are asked for, from the shapes of what they read and make; and, if asked, slow or
/// refusing when they keep a certain state, or unable to tell the size of a state
/// without a copy.
struct Measured {
    inner: RefOps,
    work: u128,
    values: u128,
    /// The values copied when a state is read back.
    copied: u128,
    /// Keeping this state first waits this long.
    slow: Option<(&'static str, Duration)>,
    /// Keeping this state is refused.
    failing: Option<&'static str>,
    /// Whether the size of a state is told without a copy, as the reference does.
    sizes: bool,
    /// Every operation on single values waits this long once it is done.
    slow_unary: Option<Duration>,
    /// Reading the values of a tensor first waits this long.
    slow_read: Option<Duration>,
}

impl Measured {
    fn new() -> Self {
        Self {
            inner: RefOps::new(0),
            work: 0,
            values: 0,
            copied: 0,
            slow: None,
            failing: None,
            sizes: true,
            slow_unary: None,
            slow_read: None,
        }
    }

    fn shape_of(&self, tensor: TensorHandle) -> Vec<usize> {
        self.inner.shape(tensor).expect("a tensor of the call")
    }

    /// Counts an operation that read `inputs` and made `made`.
    fn made(
        &mut self,
        inputs: &[TensorHandle],
        made: Result<TensorHandle, OpsError>,
    ) -> Result<TensorHandle, OpsError> {
        let made = made?;
        for input in inputs {
            self.work += walk(&self.shape_of(*input));
        }
        let shape = self.shape_of(made);
        self.work += walk(&shape);
        self.values += size(&shape);
        Ok(made)
    }

    /// Counts a tensor made from values in main memory.
    fn count_from_memory(
        &mut self,
        made: Result<TensorHandle, OpsError>,
    ) -> Result<TensorHandle, OpsError> {
        self.made(&[], made)
    }
}

impl Ops for Measured {
    fn tensor_f32(&mut self, shape: &[usize], values: &[f32]) -> Result<TensorHandle, OpsError> {
        let made = self.inner.tensor_f32(shape, values);
        self.count_from_memory(made)
    }
    fn tensor_i64(&mut self, shape: &[usize], values: &[i64]) -> Result<TensorHandle, OpsError> {
        let made = self.inner.tensor_i64(shape, values);
        self.count_from_memory(made)
    }
    fn shape(&self, tensor: TensorHandle) -> Result<Vec<usize>, OpsError> {
        self.inner.shape(tensor)
    }
    fn dtype(&self, tensor: TensorHandle) -> Result<DType, OpsError> {
        self.inner.dtype(tensor)
    }
    fn read(&mut self, tensor: TensorHandle) -> Result<Vec<f32>, OpsError> {
        if let Some(wait) = self.slow_read {
            std::thread::sleep(wait);
        }
        let values = self.inner.read(tensor)?;
        self.work += walk(&self.shape_of(tensor));
        Ok(values)
    }
    fn unary(&mut self, operation: Unary, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        let made = self.inner.unary(operation, input);
        if let Some(wait) = self.slow_unary {
            std::thread::sleep(wait);
        }
        self.made(&[input], made)
    }
    fn binary(
        &mut self,
        operation: Binary,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.binary(operation, left, right);
        self.made(&[left, right], made)
    }
    fn compare(
        &mut self,
        comparison: Comparison,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.compare(comparison, left, right);
        self.made(&[left, right], made)
    }
    fn where_(
        &mut self,
        condition: TensorHandle,
        when_true: TensorHandle,
        when_false: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.where_(condition, when_true, when_false);
        self.made(&[condition, when_true, when_false], made)
    }
    fn cast(&mut self, input: TensorHandle, dtype: DType) -> Result<TensorHandle, OpsError> {
        let made = self.inner.cast(input, dtype);
        self.made(&[input], made)
    }
    fn matmul(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.matmul(left, right);
        let made = self.made(&[left, right], made)?;
        // The multiplications: every position of the result times the shared length.
        let mut walked = self.shape_of(made);
        let shared = *self.shape_of(left).last().expect("a matrix");
        walked.insert(walked.len() - 1, shared);
        self.work += walk(&walked);
        Ok(made)
    }
    fn transpose(
        &mut self,
        input: TensorHandle,
        first: usize,
        second: usize,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.transpose(input, first, second);
        self.made(&[input], made)
    }
    fn reshape(&mut self, input: TensorHandle, shape: &[usize]) -> Result<TensorHandle, OpsError> {
        let made = self.inner.reshape(input, shape);
        self.made(&[input], made)
    }
    fn slice(
        &mut self,
        input: TensorHandle,
        axis: usize,
        start: usize,
        length: usize,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.slice(input, axis, start, length);
        self.made(&[input], made)
    }
    fn select(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.select(input, axis, indices);
        self.made(&[input, indices], made)
    }
    fn gather(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.gather(input, axis, indices);
        self.made(&[input, indices], made)
    }
    fn reduce(
        &mut self,
        reduction: Reduction,
        input: TensorHandle,
        axis: Option<usize>,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.reduce(reduction, input, axis);
        self.made(&[input], made)
    }
    fn argmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let made = self.inner.argmax(input, axis);
        self.made(&[input], made)
    }
    fn softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let made = self.inner.softmax(input, axis);
        self.made(&[input], made)
    }
    fn log_softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let made = self.inner.log_softmax(input, axis);
        self.made(&[input], made)
    }
    fn random(
        &mut self,
        distribution: Distribution,
        shape: &[usize],
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.random(distribution, shape);
        self.count_from_memory(made)
    }
    fn detach(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        let made = self.inner.detach(input);
        self.made(&[input], made)
    }
    fn watch(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        let made = self.inner.watch(input);
        self.made(&[input], made)
    }
    fn gradients(
        &mut self,
        of: TensorHandle,
        with_respect_to: &[TensorHandle],
    ) -> Result<Vec<TensorHandle>, OpsError> {
        self.inner.gradients(of, with_respect_to)
    }
    fn state_shape(&mut self, key: &str) -> Result<Option<Vec<usize>>, OpsError> {
        if self.sizes {
            self.inner.state_shape(key)
        } else {
            Err(OpsError::Unsupported {
                operation: "state_shape",
                reason: "not without a copy".to_owned(),
            })
        }
    }
    fn state(&mut self, key: &str) -> Result<Option<TensorHandle>, OpsError> {
        // A copy: the state is read and a tensor made.
        let kept = self.inner.state(key)?;
        if let Some(tensor) = kept {
            let shape = self.shape_of(tensor);
            self.work += 2 * walk(&shape);
            self.values += size(&shape);
            self.copied += size(&shape);
        }
        Ok(kept)
    }
    fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError> {
        if let Some((slow, wait)) = self.slow
            && slow == key
        {
            std::thread::sleep(wait);
        }
        if self.failing == Some(key) {
            return Err(OpsError::Unsupported {
                operation: "set_state",
                reason: "this state cannot be kept".to_owned(),
            });
        }
        // A copy: the tensor is read and kept.
        self.inner.set_state(key, value)?;
        let shape = self.shape_of(value);
        self.work += 2 * walk(&shape);
        self.values += size(&shape);
        Ok(())
    }
}

/// Limits that every body here fits.
fn wide() -> ScriptLimits {
    ScriptLimits {
        max_tensor_values: u64::MAX,
        max_tensor_work: u64::MAX,
        ..limits()
    }
}

fn loss_script(body: &str, limits: &ScriptLimits) -> ScriptInstance {
    compile(
        &format!("fn loss(x, y) {{\n    {body}\n}}"),
        BlockKind::Loss,
        limits,
    )
    .unwrap_or_else(|error| panic!("{body}: {} {}", error.code(), error.report()))
    .instance(&Params::default())
    .expect("the instance starts")
}

/// What one call did: its values or the code it ended with, and the work, values and
/// copied values the tensor operations counted during the call.
struct Call {
    result: Result<Vec<f32>, String>,
    work: u128,
    values: u128,
    copied: u128,
}

/// Runs `loss(x, y)` of `script` on `ops`, with `x = [[1, 2], [3, 4]]` and
/// `y = [[0.5, -1], [2, 0.25]]` made before the count starts.
fn call(script: &mut ScriptInstance, ops: &mut Measured) -> Call {
    let x = tensor(&mut ops.inner, &[2, 2], &[1.0, 2.0, 3.0, 4.0]);
    let y = tensor(&mut ops.inner, &[2, 2], &[0.5, -1.0, 2.0, 0.25]);
    (ops.work, ops.values, ops.copied) = (0, 0, 0);
    let result = script.loss(ops, x, y);
    let (work, values, copied) = (ops.work, ops.values, ops.copied);
    let result = match result {
        Ok(value) => Ok(read(&mut ops.inner, value)),
        Err(_) => Err(script.last_error().map_or_else(
            || "no error kept".to_owned(),
            |error| error.code().to_owned(),
        )),
    };
    Call {
        result,
        work,
        values,
        copied,
    }
}

/// Runs `body` once under `limits` on fresh operations prepared by `prepare`.
fn once(body: &str, limits: &ScriptLimits, prepare: &dyn Fn(&mut Measured)) -> Call {
    let mut script = loss_script(body, limits);
    let mut ops = Measured::new();
    prepare(&mut ops);
    call(&mut script, &mut ops)
}

/// Measures `body` under wide limits, then checks that it passes at exactly the work and
/// the values measured and is refused one below; returns the work and the values. A
/// limit is at least 1, so a count of 0 or 1 has no limit below it to check.
fn holds_exactly(body: &str, prepare: &dyn Fn(&mut Measured)) -> (u128, u128) {
    let measured = once(body, &wide(), prepare);
    assert!(measured.result.is_ok(), "{body}: {:?}", measured.result);
    let (work, values) = (measured.work, measured.values);
    let as_limit = |count: u128| u64::try_from(count.max(1)).expect("a count that fits");
    let with = |values: u128, work: u128| ScriptLimits {
        max_tensor_values: as_limit(values),
        max_tensor_work: as_limit(work),
        ..limits()
    };
    let at = once(body, &with(values, work), prepare);
    assert_eq!(
        at.result, measured.result,
        "{body} at work {work}, values {values}"
    );
    if work > 1 {
        let below = once(body, &with(u128::from(u64::MAX), work - 1), prepare);
        assert_eq!(
            below.result,
            Err("EL-SCRIPT-024".to_owned()),
            "{body} at work {} (measured {work})",
            work - 1
        );
    }
    if values > 1 {
        let below = once(body, &with(values - 1, u128::from(u64::MAX)), prepare);
        assert_eq!(
            below.result,
            Err("EL-SCRIPT-013".to_owned()),
            "{body} at values {} (measured {values})",
            values - 1
        );
    }
    (work, values)
}

fn nothing(_: &mut Measured) {}

#[test]
fn every_operation_counts_the_values_and_the_work_it_really_makes_and_does() {
    let bodies = [
        "x",
        "x * y",
        "x + 2.0",
        "x - y",
        "x / y",
        "sub(x, y)",
        "div(x, 2.0)",
        "mul(x, y)",
        "square(x)",
        "full([rank(x), 1], 1.0)",
        "full(shape(x), 2.0)",
        "cast(x, dtype(argmax(x, 1)))",
        "add(x, ones([3, 1, 2]))",
        "maximum(x, y)",
        "minimum(x, scalar(1.5))",
        "choose(greater(x, y), x, y)",
        "equal(x, y)",
        "neg(x)",
        "exp(x)",
        "log(abs(x))",
        "sqrt(abs(y))",
        "tanh(x)",
        "sigmoid(x)",
        "sigmoid(x * -100.0)",
        "relu(y)",
        "gelu(y)",
        "scale(x, 3.0)",
        "matmul(x, y)",
        "matmul(ones([3, 1, 2, 2]), y)",
        "matmul(ones([2, 0]), zeros([0, 3]))",
        "transpose(x, 0, 1)",
        "reshape(x, [4, 1])",
        "slice(x, 1, 1, 1)",
        "select(x, 0, tensor_int([1, 0, 1]))",
        "gather(x, 1, tensor_int([2, 1], [1, 0]))",
        "sum(x)",
        "sum(x, 1)",
        "mean(y)",
        "mean(y, 0)",
        "max(x)",
        "max_axis(x, 0)",
        "argmax(x, 1)",
        "softmax(x, 1)",
        "log_softmax(y, 0)",
        "norm(x)",
        "norm(zeros([0, 3]))",
        "norm(tensor([1e15, 2e15]))",
        "layer_norm(x, ones([2]), zeros([2]), 0.001)",
        "rms_norm(y, ones([2]), 0.001)",
        "rms_norm(ones([256, 1]), ones([1, 256]), 0.1)",
        "layer_norm(ones([256, 1]), ones([1, 256]), zeros([1]), 0.1)",
        "layer_norm(ones([3, 1]), ones([1, 4]), zeros([2, 1, 1]), 0.1)",
        "full([2, 3], 1.5)",
        "zeros([0, 1000000])",
        "zeros_like(x)",
        "ones_like(y)",
        "random_uniform([3], 0.0, 1.0)",
        "random_normal([2, 2], 0.0, 1.0)",
        "tensor([1.0, 2.0, 3.0])",
        "tensor([item(sum(x)), item(mean(y))])",
        "cast(argmax(x, 1), \"f32\")",
        "detach(x)",
        "set_state(\"a\", x); x",
        "set_state(\"a\", x); state(\"a\")",
        "set_state(\"a\", x); set_state(\"b\", y); add(state(\"a\"), state(\"b\"))",
    ];
    for body in bodies {
        holds_exactly(body, &nothing);
    }
    // A state the caller kept, read back.
    let kept = |ops: &mut Measured| {
        let value = ops.inner.full(&[8, 4], 0.5).expect("the state is made");
        ops.inner.set_state("k", value).expect("the state is kept");
    };
    let (work, values) = holds_exactly("state(\"k\")", &kept);
    assert_eq!((work, values), (64, 32));
    // Cases that were once counted too low, with their exact counts: both inputs,
    // the result and the multiplications of a product of two 2x2 matrices.
    assert_eq!(holds_exactly("matmul(x, y)", &nothing), (20, 4));
    // The normalizations of a column with a row broadcast to 256 x 256 values: the
    // product with the gain makes them (rms_norm), and the sum with the bias reads and
    // makes them once more (layer_norm).
    let (work, values) = holds_exactly("rms_norm(ones([256, 1]), ones([1, 256]), 0.1)", &nothing);
    assert!(work > 65_536 && values > 65_536, "{work} {values}");
    let (work, values) = holds_exactly(
        "layer_norm(ones([256, 1]), ones([1, 256]), zeros([1]), 0.1)",
        &nothing,
    );
    assert!(work > 3 * 65_536 && values > 2 * 65_536, "{work} {values}");
}

#[test]
fn generated_pairs_of_operations_count_exactly_what_they_make_and_do() {
    let parts = [
        "x * y",
        "exp(x)",
        "matmul(x, y)",
        "matmul(ones([2, 1, 2, 3]), ones([3, 2]))",
        "sum(x, 0)",
        "mean(y)",
        "softmax(y, 0)",
        "norm(y)",
        "layer_norm(x, ones([2]), zeros([2]), 0.01)",
        "rms_norm(ones([3, 1]), ones([1, 5]), 0.1)",
        "transpose(ones([2, 3, 4]), 0, 2)",
        "slice(ones([4, 6]), 1, 2, 3)",
        "select(y, 1, tensor_int([0, 0, 1]))",
        "choose(greater(x, 2.0), x, ones([1, 2]))",
        "full([3, 0, 5], 2.0)",
        "sigmoid(y * -200.0)",
    ];
    let mut checked = 0;
    for (i, first) in parts.iter().enumerate() {
        for second in parts.iter().skip(i) {
            let body = format!("let a = {first};\n    let b = {second};\n    sum(a) + sum(b)");
            holds_exactly(&body, &nothing);
            checked += 1;
        }
    }
    assert_eq!(checked, 16 * 17 / 2);
}

#[test]
fn counts_beyond_u64_never_fit_and_nothing_panics() {
    let body = "let a = zeros([4, 0, 9223372036854775807]);\n    matmul(a, transpose(a, 1, 2))";
    for limits in [wide(), limits()] {
        let outcome = catch_unwind(AssertUnwindSafe(|| once(body, &limits, &nothing)))
            .unwrap_or_else(|_| panic!("{body} panicked in the calling thread"));
        assert_eq!(outcome.result, Err("EL-SCRIPT-024".to_owned()));
    }
    // The inputs made by the caller, the product asked for by the script: refused under the
    // largest limits, before the product runs.
    let mut script = loss_script("matmul(x, y)", &wide());
    let mut ops = Measured::new();
    let a = ops.inner.full(&[4, 0, usize::MAX / 2], 0.0).unwrap();
    let b = ops.inner.transpose(a, 1, 2).unwrap();
    let outcome = catch_unwind(AssertUnwindSafe(|| script.loss(&mut ops, a, b)));
    assert!(outcome.expect("no panic").is_err());
    assert_eq!(
        script.last_error().map(|error| error.code().to_owned()),
        Some("EL-SCRIPT-024".to_owned())
    );
    // An empty tensor whose walk is 2^64.
    let body = "sum(zeros([0, 4294967296, 4294967296]))";
    assert_eq!(
        once(body, &wide(), &nothing).result,
        Err("EL-SCRIPT-024".to_owned())
    );
}

#[test]
fn no_state_is_kept_after_the_time_is_up_and_a_partial_commit_stops_the_script() {
    let quick = ScriptLimits {
        max_call_millis: Some(150),
        ..limits()
    };
    let body = "set_state(\"slow\", x);\n    set_state(\"z2\", x);\n    x";
    let slow = |ops: &mut Measured| ops.slow = Some(("slow", Duration::from_millis(400)));
    let mut script = loss_script(body, &quick);
    let mut ops = Measured::new();
    slow(&mut ops);
    assert_eq!(
        call(&mut script, &mut ops).result,
        Err("EL-SCRIPT-026".to_owned())
    );
    // The first state was kept before the time ran out and cannot be taken back; the
    // second was not kept.
    assert!(ops.inner.state("slow").unwrap().is_some());
    assert_eq!(ops.inner.state("z2").unwrap(), None);
    // The script refuses every call after it, and makes nothing.
    for _ in 0..2 {
        let next = call(&mut script, &mut ops);
        assert_eq!(next.result, Err("EL-SCRIPT-026".to_owned()));
        assert_eq!((next.work, next.values), (0, 0));
    }
    // With time enough both are kept.
    let enough = ScriptLimits {
        max_call_millis: Some(5_000),
        ..limits()
    };
    let mut script = loss_script(body, &enough);
    let mut ops = Measured::new();
    slow(&mut ops);
    assert!(call(&mut script, &mut ops).result.is_ok());
    assert!(ops.inner.state("z2").unwrap().is_some());

    // A state the tensor operations refuse after another one was kept.
    let failing = |ops: &mut Measured| ops.failing = Some("fail");
    let body = "set_state(\"a\", x);\n    set_state(\"fail\", x);\n    x";
    let mut script = loss_script(body, &limits());
    let mut ops = Measured::new();
    failing(&mut ops);
    assert_eq!(
        call(&mut script, &mut ops).result,
        Err("EL-SCRIPT-026".to_owned())
    );
    assert_eq!(
        call(&mut script, &mut ops).result,
        Err("EL-SCRIPT-026".to_owned())
    );
    // Refused as the first state: nothing was kept, and the script stays usable.
    let body = "set_state(\"fail\", x);\n    x";
    let mut script = loss_script(body, &limits());
    let mut ops = Measured::new();
    failing(&mut ops);
    for _ in 0..2 {
        assert_eq!(
            call(&mut script, &mut ops).result,
            Err("EL-SCRIPT-008".to_owned())
        );
    }
    assert!(ops.inner.state_keys().next().is_none());
}

#[test]
fn a_state_read_back_is_copied_once() {
    let kept = |sizes: bool| {
        move |ops: &mut Measured| {
            ops.sizes = sizes;
            let value = ops.inner.full(&[32], 0.5).expect("the state is made");
            ops.inner.set_state("z", value).expect("the state is kept");
        }
    };
    let with_budget = |budget| ScriptLimits {
        max_tensor_values: budget,
        ..limits()
    };
    // Tensor operations that tell the size: counted before the copy.
    let told = kept(true);
    let refused = once("state(\"z\")", &with_budget(31), &told);
    assert_eq!(refused.result, Err("EL-SCRIPT-013".to_owned()));
    assert_eq!(refused.copied, 0);
    let passed = once("state(\"z\")", &with_budget(32), &told);
    assert!(passed.result.is_ok());
    assert_eq!(passed.copied, 32);
    // Tensor operations that cannot tell it: read once, counted after the copy. Before,
    // the size was asked with a copy of its own, and a call that passed copied 64 values.
    let untold = kept(false);
    let refused = once("state(\"z\")", &with_budget(31), &untold);
    assert_eq!(refused.result, Err("EL-SCRIPT-013".to_owned()));
    assert_eq!(refused.copied, 32);
    let passed = once("state(\"z\")", &with_budget(32), &untold);
    assert!(passed.result.is_ok());
    assert_eq!(passed.copied, 32);
}

/// An optimizer whose `step_all` evaluates the loss again at the current values and
/// returns the gradients it gets there: it makes no tensor of its own.
const SECOND_LOOK: &str = "
fn step(param, grad, lr) { param }
fn step_all(params, lr) {
    let values = [];
    for p in params { values.push(p.value); }
    let again = reevaluate(values);
    again.gradients
}";

/// Runs `step_all` of [`SECOND_LOOK`] under `limits` on trainable tensors of these shapes,
/// made before the count starts. The loss is evaluated again with exactly the steps
/// `reevaluate` is counted with: it makes the loss, one value, and each gradient with one
/// operation that reads the tensor it is evaluated at.
fn second_look(shapes: &[&[usize]], limits: &ScriptLimits) -> Call {
    let mut script = compile(SECOND_LOOK, BlockKind::Optimizer, limits)
        .unwrap_or_else(|error| panic!("{} {}", error.code(), error.report()))
        .instance(&Params::default())
        .expect("the instance starts");
    let mut ops = Measured::new();
    let names: Vec<String> = (0..shapes.len()).map(|i| format!("w{i}")).collect();
    let mut params = Vec::new();
    for (name, shape) in names.iter().zip(shapes) {
        let count = shape.iter().product::<usize>();
        let value = tensor(&mut ops.inner, shape, &vec![1.5; count]);
        params.push(ParamStep {
            name,
            group: ParamGroup::Weight,
            value,
            gradient: value,
        });
    }
    (ops.work, ops.values, ops.copied) = (0, 0, 0);
    let mut reevaluate =
        |ops: &mut dyn Ops, at: &[TensorHandle]| -> Result<Evaluation, BlockError> {
            let loss = ops.scalar(0.0)?;
            let gradients = at
                .iter()
                .map(|value| ops.unary(Unary::Neg, *value))
                .collect::<Result<_, _>>()?;
            Ok(Evaluation { loss, gradients })
        };
    let info = StepInfo {
        step: 0,
        learning_rate: 0.1,
    };
    let result = script.step_all(&mut ops, &params, &info, &mut reevaluate);
    let (work, values, copied) = (ops.work, ops.values, ops.copied);
    let result = match result {
        Ok(made) => Ok(made
            .into_iter()
            .flat_map(|tensor| read(&mut ops.inner, tensor))
            .collect()),
        Err(_) => Err(script.last_error().map_or_else(
            || "no error kept".to_owned(),
            |error| error.code().to_owned(),
        )),
    };
    Call {
        result,
        work,
        values,
        copied,
    }
}

#[test]
fn a_second_look_at_the_loss_counts_the_loss_and_each_gradient_once() {
    let cases: [&[&[usize]]; 6] = [
        &[&[3], &[2, 4]],
        &[&[1], &[0, 5]],
        &[&[], &[2]],
        &[&[0]],
        &[&[7]],
        &[&[2, 3], &[4], &[1, 1, 5]],
    ];
    let as_limit = |count: u128| u64::try_from(count.max(1)).expect("a count that fits");
    let with = |values: u128, work: u128| ScriptLimits {
        max_tensor_values: as_limit(values),
        max_tensor_work: as_limit(work),
        ..limits()
    };
    for shapes in cases {
        let measured = second_look(shapes, &wide());
        let expected: Vec<f32> = shapes
            .iter()
            .flat_map(|shape| vec![-1.5; shape.iter().product::<usize>()])
            .collect();
        assert_eq!(measured.result, Ok(expected), "{shapes:?}");
        // The loss and, for each tensor, its read and its gradient.
        let work = 1 + shapes.iter().map(|shape| 2 * walk(shape)).sum::<u128>();
        let values = 1 + shapes.iter().map(|shape| size(shape)).sum::<u128>();
        assert_eq!(
            (measured.work, measured.values),
            (work, values),
            "{shapes:?}"
        );
        let at = second_look(shapes, &with(values, work));
        assert_eq!(
            at.result, measured.result,
            "{shapes:?} at work {work}, values {values}"
        );
        let below = second_look(shapes, &with(u128::from(u64::MAX), work - 1));
        assert_eq!(below.result, Err("EL-SCRIPT-024".to_owned()), "{shapes:?}");
        if values > 1 {
            let below = second_look(shapes, &with(values - 1, u128::from(u64::MAX)));
            assert_eq!(below.result, Err("EL-SCRIPT-013".to_owned()), "{shapes:?}");
        }
    }
}

#[test]
fn no_operation_starts_once_the_time_is_up() {
    let quick = ScriptLimits {
        max_call_millis: Some(300),
        ..limits()
    };
    let enough = ScriptLimits {
        max_call_millis: Some(10_000),
        ..limits()
    };
    // `exp` ends after the time is up: the value `item` would read is not read.
    let body = "let s = scalar(2.0);\n    let a = exp(x);\n    let n = item(s);\n    a";
    let slow_unary = |ops: &mut Measured| ops.slow_unary = Some(Duration::from_millis(600));
    let ended = once(body, &quick, &slow_unary);
    assert_eq!(ended.result, Err("EL-SCRIPT-014".to_owned()));
    // The scalar and `exp`: 1 + (4 + 4) work, 1 + 4 values; nothing of `item`.
    assert_eq!((ended.work, ended.values), (9, 5));
    assert!(once(body, &enough, &slow_unary).result.is_ok());
    // Reading the values to check the sums of a normalization takes until after the time
    // is up: the normalization does not start.
    let slow_read = |ops: &mut Measured| ops.slow_read = Some(Duration::from_millis(600));
    let ended = once("norm(x)", &quick, &slow_read);
    assert_eq!(ended.result, Err("EL-SCRIPT-014".to_owned()));
    assert_eq!((ended.work, ended.values), (4, 0));
    assert!(once("norm(x)", &enough, &slow_read).result.is_ok());
}
