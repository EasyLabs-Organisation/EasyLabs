//! The rules the script host keeps, each tried on many cases generated from fixed seeds
//! and on its edge cases one by one.
//!
//! 1. No call holds more tensor values than its budget, whichever way a tensor comes about:
//!    an operation, a number given to a function, a state written, a state read back. The
//!    budget is checked before the values are made, so a refused call has made nothing
//!    beyond it. A state the caller put there, which the script never wrote, is counted
//!    from its size, asked for without a copy, before it is read.
//! 2. `equal` and `greater` of two numbers compare the numbers themselves, exactly, as the
//!    operators of the script language do; a number the `f32` of a tensor cannot hold is
//!    refused as before. A number next to a tensor becomes the `f32` that `tensor` makes of
//!    it, so `equal(tensor([v]), v)` holds.
//! 3. A sum, mean or normalization along lines is refused if the sums of a line of finite
//!    values could leave the range of `f32`; an infinity or "not a number" in one line does
//!    not lift the check for the others.
//! 4. A norm or a normalization of small values is not lost below the range of `f32`.
//! 5. `sigmoid` keeps small values: below -80 it is exp(x) / (1 + exp(x)) to the last step
//!    of `f32`; from -80 on it is bitwise the sigmoid of the tensor operations.
//! 6. A call that takes longer than its time limit gives no result, however its time was
//!    spent, and no tensor operation starts after the time is up.
//! 7. A step count beyond the largest whole number of the script language is refused before
//!    the script runs, whether the script reads it or not, by `learning_rate`, `step` and
//!    `step_all` alike.

mod common;

use common::*;
use easylabs_api::{
    Binary, BlockError, BlockKind, Comparison, Distribution, Evaluation, Loss, Ops, OpsError,
    Optimizer, ParamGroup, ParamStep, Params, Reduction, RefOps, Schedule, SchedulePoint, StepInfo,
    TensorHandle, Unary,
};
use easylabs_ir::DType;
use easylabs_script::{ScriptInstance, ScriptLimits, compile};
use std::cmp::Ordering;

/// A small generator of pseudo-random numbers (SplitMix64), so that a rule can be tried on
/// many cases from a fixed seed without a dependency.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, low: i64, high: i64) -> i64 {
        low + (self.next_u64() % (high - low + 1) as u64) as i64
    }

    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn pick<T: Clone>(&mut self, choices: &[T]) -> T {
        choices[self.range(0, choices.len() as i64 - 1) as usize].clone()
    }
}

/// The reference tensor operations, counting every value they hold for the caller: the
/// values of every tensor they return and of every state they copy.
struct Counting {
    inner: RefOps,
    held: u64,
}

impl Counting {
    fn new() -> Self {
        Self {
            inner: RefOps::new(0),
            held: 0,
        }
    }

    fn size(&self, tensor: TensorHandle) -> u64 {
        self.inner
            .shape(tensor)
            .map_or(0, |shape| shape.iter().product::<usize>() as u64)
    }

    fn made(&mut self, made: Result<TensorHandle, OpsError>) -> Result<TensorHandle, OpsError> {
        if let Ok(tensor) = made {
            self.held += self.size(tensor);
        }
        made
    }
}

impl Ops for Counting {
    fn tensor_f32(&mut self, shape: &[usize], values: &[f32]) -> Result<TensorHandle, OpsError> {
        let made = self.inner.tensor_f32(shape, values);
        self.made(made)
    }
    fn tensor_i64(&mut self, shape: &[usize], values: &[i64]) -> Result<TensorHandle, OpsError> {
        let made = self.inner.tensor_i64(shape, values);
        self.made(made)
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
        let made = self.inner.unary(operation, input);
        self.made(made)
    }
    fn binary(
        &mut self,
        operation: Binary,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.binary(operation, left, right);
        self.made(made)
    }
    fn compare(
        &mut self,
        comparison: Comparison,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.compare(comparison, left, right);
        self.made(made)
    }
    fn where_(
        &mut self,
        condition: TensorHandle,
        when_true: TensorHandle,
        when_false: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.where_(condition, when_true, when_false);
        self.made(made)
    }
    fn cast(&mut self, input: TensorHandle, dtype: DType) -> Result<TensorHandle, OpsError> {
        let made = self.inner.cast(input, dtype);
        self.made(made)
    }
    fn matmul(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.matmul(left, right);
        self.made(made)
    }
    fn transpose(
        &mut self,
        input: TensorHandle,
        first: usize,
        second: usize,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.transpose(input, first, second);
        self.made(made)
    }
    fn reshape(&mut self, input: TensorHandle, shape: &[usize]) -> Result<TensorHandle, OpsError> {
        let made = self.inner.reshape(input, shape);
        self.made(made)
    }
    fn slice(
        &mut self,
        input: TensorHandle,
        axis: usize,
        start: usize,
        length: usize,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.slice(input, axis, start, length);
        self.made(made)
    }
    fn select(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.select(input, axis, indices);
        self.made(made)
    }
    fn gather(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.gather(input, axis, indices);
        self.made(made)
    }
    fn reduce(
        &mut self,
        reduction: Reduction,
        input: TensorHandle,
        axis: Option<usize>,
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.reduce(reduction, input, axis);
        self.made(made)
    }
    fn argmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let made = self.inner.argmax(input, axis);
        self.made(made)
    }
    fn softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let made = self.inner.softmax(input, axis);
        self.made(made)
    }
    fn log_softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        let made = self.inner.log_softmax(input, axis);
        self.made(made)
    }
    fn random(
        &mut self,
        distribution: Distribution,
        shape: &[usize],
    ) -> Result<TensorHandle, OpsError> {
        let made = self.inner.random(distribution, shape);
        self.made(made)
    }
    fn detach(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        let made = self.inner.detach(input);
        self.made(made)
    }
    fn watch(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        let made = self.inner.watch(input);
        self.made(made)
    }
    fn gradients(
        &mut self,
        of: TensorHandle,
        with_respect_to: &[TensorHandle],
    ) -> Result<Vec<TensorHandle>, OpsError> {
        self.inner.gradients(of, with_respect_to)
    }
    fn state_shape(&mut self, key: &str) -> Result<Option<Vec<usize>>, OpsError> {
        // The size of a state, asked without a copy.
        self.inner.state_shape(key)
    }
    fn state(&mut self, key: &str) -> Result<Option<TensorHandle>, OpsError> {
        let kept = self.inner.state(key)?;
        if let Some(tensor) = kept {
            self.held += self.size(tensor);
        }
        Ok(kept)
    }
    fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError> {
        self.inner.set_state(key, value)?;
        self.held += self.size(value);
        Ok(())
    }
}

/// Limits with a budget of `budget` tensor values.
fn with_budget(budget: u64) -> ScriptLimits {
    ScriptLimits {
        max_tensor_values: budget,
        ..limits()
    }
}

/// A loss script with this body, under `limits`.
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

/// The code of the error of the last call of `script`.
fn code(script: &ScriptInstance) -> String {
    script.last_error().map_or_else(
        || "no error kept".to_owned(),
        |error| error.code().to_owned(),
    )
}

/// Runs `loss(x, x)` of `script` on `ops` with `x = [[1, 2], [3, 4]]`, made before the
/// count starts, and returns the values or the code, and the values the call held.
fn counted(script: &mut ScriptInstance, ops: &mut Counting) -> (Result<Vec<f32>, String>, u64) {
    let x = tensor(&mut ops.inner, &[2, 2], &[1.0, 2.0, 3.0, 4.0]);
    ops.held = 0;
    let result = script.loss(ops, x, x);
    let held = ops.held;
    let result = match result {
        Ok(value) => Ok(read(&mut ops.inner, value)),
        Err(_) => Err(code(script)),
    };
    (result, held)
}

/// One statement of a generated script; `defined` are the tensors defined so far.
fn statement(rng: &mut Rng, index: usize, defined: &[String]) -> String {
    let name = format!("t{index}");
    let key = format!("k{}", rng.range(0, 3));
    let mut known = defined.to_vec();
    known.push("x".to_owned());
    let some = rng.pick(&known);
    match rng.range(0, 6) {
        0 => format!("let {name} = zeros([{}]);", rng.range(0, 6)),
        1 => format!("let {name} = x + 1.0;"),
        2 => format!("let {name} = norm(x);"),
        3 => format!("set_state(\"{key}\", {some}); let {name} = {some};"),
        4 => format!("let {name} = state(\"{key}\"); if {name} == () {{ {name} = x; }}"),
        5 => format!("let {name} = cast(equal(1.0, 2.0), \"f32\");"),
        _ => format!("let {name} = scale({some}, 2.0);"),
    }
}

/// A generated body of statements that can only fail for the budget.
fn generated_body(rng: &mut Rng) -> String {
    let count = rng.range(1, 8) as usize;
    let mut defined = Vec::new();
    let mut lines = Vec::new();
    for index in 0..count {
        lines.push(statement(rng, index, &defined));
        defined.push(format!("t{index}"));
    }
    lines.push("x".to_owned());
    lines.join("\n    ")
}

#[test]
fn a_call_never_holds_more_values_than_its_budget() {
    // Hard cases: x holds 4 values, the budget is 1. Before, two copies into the
    // state passed unbooked, and reading a state made its copy before it was counted.
    for body in [
        "set_state(\"a\", x); set_state(\"b\", x); x",
        "set_state(\"a\", x); state(\"a\")",
    ] {
        let mut script = loss_script(body, &with_budget(1));
        let mut ops = Counting::new();
        let (result, held) = counted(&mut script, &mut ops);
        assert_eq!(result, Err("EL-SCRIPT-013".to_owned()), "{body}");
        assert_eq!(held, 0, "{body}");
    }
    // Writing 4 values and reading them back holds 8.
    let body = "set_state(\"a\", x); state(\"a\")";
    for (budget, expected) in [
        (8, Ok(vec![1.0, 2.0, 3.0, 4.0])),
        (7, Err("EL-SCRIPT-013".to_owned())),
    ] {
        let mut script = loss_script(body, &with_budget(budget));
        let (result, held) = counted(&mut script, &mut Counting::new());
        assert_eq!(result, expected, "budget {budget}");
        assert!(held <= budget, "budget {budget}: held {held}");
    }
}

#[test]
fn generated_scripts_never_hold_more_values_than_their_budget() {
    let mut rng = Rng(0x5EED_0001);
    let (mut passed, mut refused) = (0, 0);
    for case in 0..400 {
        let body = generated_body(&mut rng);
        let budget = rng.range(1, 80) as u64;
        let mut script = loss_script(&body, &with_budget(budget));
        let (result, held) = counted(&mut script, &mut Counting::new());
        assert!(
            held <= budget,
            "case {case}, budget {budget}, held {held}:\n{body}"
        );
        match result {
            Ok(_) => passed += 1,
            Err(code) => {
                assert_eq!(code, "EL-SCRIPT-013", "case {case}:\n{body}");
                refused += 1;
            }
        }
    }
    assert!(
        passed > 50 && refused > 50,
        "{passed} passed, {refused} refused"
    );
}

#[test]
fn a_state_kept_in_an_earlier_call_is_counted_before_it_is_read() {
    let mut rng = Rng(0x5EED_0002);
    let (mut passed, mut refused) = (0, 0);
    for case in 0..200 {
        let first = generated_body(&mut rng);
        let second = generated_body(&mut rng);
        let budget = rng.range(1, 60) as u64;
        let source = "fn loss(x, y) {\n    if state(\"calls\") == () {\n        \
                      set_state(\"calls\", zeros([1]));\n        FIRST\n    } else {\n        \
                      SECOND\n    }\n}"
            .replace("FIRST", &first)
            .replace("SECOND", &second);
        let mut script = compile(&source, BlockKind::Loss, &with_budget(budget))
            .expect("the script compiles")
            .instance(&Params::default())
            .expect("the instance starts");
        let mut ops = Counting::new();
        let (result, held) = counted(&mut script, &mut ops);
        assert!(
            held <= budget,
            "case {case}, first call, held {held}:\n{source}"
        );
        if result.is_err() {
            continue;
        }
        let (result, held) = counted(&mut script, &mut ops);
        assert!(
            held <= budget,
            "case {case}, second call, held {held}:\n{source}"
        );
        match result {
            Ok(_) => passed += 1,
            Err(code) => {
                assert_eq!(code, "EL-SCRIPT-013", "case {case}:\n{source}");
                refused += 1;
            }
        }
    }
    assert!(
        passed > 20 && refused > 20,
        "{passed} passed, {refused} refused"
    );
    // By hand: the first call reads "done" (nothing yet), makes 1 value and keeps it (2),
    // makes 8 and keeps them under "a" (16): 18 of 20. The second reads "done" (1), makes
    // 15 (16 in all) and then reads "a": 24 of 20, refused before the copy is made.
    let source = "fn loss(x, y) {\n    if state(\"done\") == () {\n        \
                  set_state(\"done\", zeros([1]));\n        \
                  set_state(\"a\", zeros([8]));\n        x\n    } else {\n        \
                  let b = zeros([15]);\n        state(\"a\")\n    }\n}";
    let mut script = compile(source, BlockKind::Loss, &with_budget(20))
        .expect("the script compiles")
        .instance(&Params::default())
        .expect("the instance starts");
    let mut ops = Counting::new();
    assert_eq!(
        counted(&mut script, &mut ops),
        (Ok(vec![1.0, 2.0, 3.0, 4.0]), 18)
    );
    assert_eq!(
        counted(&mut script, &mut ops),
        (Err("EL-SCRIPT-013".to_owned()), 16)
    );
}

#[test]
fn a_state_the_caller_put_there_counts_when_it_is_read() {
    let mut script = loss_script("state(\"a\")", &with_budget(10));
    let mut ops = Counting::new();
    let kept = tensor(&mut ops.inner, &[20], &[0.5; 20]);
    ops.inner.set_state("a", kept).expect("the state is kept");
    let (result, _) = counted(&mut script, &mut ops);
    assert_eq!(result, Err("EL-SCRIPT-013".to_owned()));
}

/// A number of the script language.
#[derive(Debug, Clone, Copy)]
enum Number {
    Whole(i64),
    Point(f64),
}

impl Number {
    /// As the script writes it.
    fn literal(self) -> String {
        match self {
            Number::Whole(whole) if whole < 0 => format!("({whole})"),
            Number::Whole(whole) => whole.to_string(),
            Number::Point(point) if point.is_nan() => "(0.0 / 0.0)".to_owned(),
            Number::Point(point) if point == f64::INFINITY => "(1.0 / 0.0)".to_owned(),
            Number::Point(point) if point == f64::NEG_INFINITY => "(-1.0 / 0.0)".to_owned(),
            Number::Point(point) if point.is_sign_negative() => format!("(-{:?})", -point),
            Number::Point(point) => format!("{point:?}"),
        }
    }

    /// Whether a tensor can take the number: an `f32` holds it exactly, or rounds it to a
    /// normal number, or it is an infinity or "not a number".
    fn fits_f32(self) -> bool {
        match self {
            Number::Whole(whole) => (whole as f32) as i128 == i128::from(whole),
            Number::Point(point) => {
                let single = point as f32;
                point.is_nan() || f64::from(single) == point || single.is_normal()
            }
        }
    }

    /// How two numbers compare, exactly.
    fn compare(self, other: Number) -> Option<Ordering> {
        match (self, other) {
            (Number::Whole(a), Number::Whole(b)) => Some(a.cmp(&b)),
            (Number::Point(a), Number::Point(b)) => a.partial_cmp(&b),
            (Number::Whole(a), Number::Point(b)) => whole_with_point(a, b),
            (Number::Point(a), Number::Whole(b)) => whole_with_point(b, a).map(Ordering::reverse),
        }
    }
}

/// How a whole number compares with a number with a point, by the digits of both.
fn whole_with_point(whole: i64, point: f64) -> Option<Ordering> {
    if point.is_nan() {
        return None;
    }
    if point.is_infinite() {
        return Some(if point > 0.0 {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    }
    // A finite f64 is m * 2^e with an odd or zero m; compare whole * 2^-e with m.
    let floor = point.floor();
    if floor.abs() >= 2.0_f64.powi(100) {
        return Some(if point > 0.0 {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    }
    let floor_whole = floor as i128;
    match i128::from(whole).cmp(&floor_whole) {
        Ordering::Equal if point > floor => Some(Ordering::Less),
        other => Some(other),
    }
}

/// Two numbers that are hard to tell apart, or special.
fn number_pair(rng: &mut Rng) -> (Number, Number) {
    let point = |rng: &mut Rng| {
        let exponent = rng.range(-60, 60) as i32;
        let value = (1.0 + rng.unit()) * 2.0_f64.powi(exponent);
        if rng.range(0, 1) == 0 { value } else { -value }
    };
    match rng.range(0, 4) {
        0 => {
            let a = point(rng);
            let b = rng.pick(&[a, a.next_up(), a.next_down(), a * 2.0]);
            (Number::Point(a), Number::Point(b))
        }
        1 => {
            let k = rng.range(-3, 3);
            let a = 16_777_216.0 + k as f64 + rng.pick(&[0.0, 0.5, -0.5]);
            let near = 16_777_216 + rng.range(-2, 2);
            let b = rng.pick(&[
                Number::Point(16_777_216.0),
                Number::Point(16_777_217.0),
                Number::Whole(near),
            ]);
            (Number::Point(a), b)
        }
        2 => {
            let whole = rng.range(-16_777_216, 16_777_216);
            let off = rng.pick(&[0.0, 0.5, -0.5, 2.0_f64.powi(-30), -(2.0_f64.powi(-30))]);
            (Number::Whole(whole), Number::Point(whole as f64 + off))
        }
        3 => {
            let a = rng.range(-16_777_216, 16_777_216);
            (Number::Whole(a), Number::Whole(a + rng.range(-1, 1)))
        }
        _ => {
            let specials = [
                Number::Point(f64::NAN),
                Number::Point(f64::INFINITY),
                Number::Point(f64::NEG_INFINITY),
                Number::Point(0.0),
                Number::Point(-0.0),
                Number::Whole(0),
                Number::Point(f64::from(f32::MAX)),
                Number::Point(f64::from(f32::MAX).next_up()),
                Number::Point(f64::from(f32::MIN_POSITIVE)),
                Number::Point(2.0_f64.powi(-149)),
                Number::Point(1e-40),
                Number::Point(1e39),
                Number::Whole(16_777_217),
                Number::Whole(1 << 25),
            ];
            (rng.pick(&specials), rng.pick(&specials))
        }
    }
}

#[test]
fn two_numbers_compare_exactly() {
    // A hard case: 16777216 and 16777217 are different numbers; as f32 both are
    // 16777216, and `equal` said they were equal.
    assert_eq!(
        loss_values("cast(equal(16777216.0, 16777217.0), \"f32\")"),
        [0.0]
    );
    assert_eq!(
        loss_values("cast(greater(16777217.0, 16777216.0), \"f32\")"),
        [1.0]
    );
    assert_eq!(
        loss_failure("equal(16777216, 16777217)").code(),
        "EL-SCRIPT-022"
    );
    let mut rng = Rng(0x5EED_0003);
    let (mut fitting, mut refusing) = (Vec::new(), Vec::new());
    while fitting.len() < 2000 {
        let (a, b) = number_pair(&mut rng);
        if a.fits_f32() && b.fits_f32() {
            fitting.push((a, b));
        } else if refusing.len() < 60 {
            refusing.push((a, b));
        }
    }
    let (mut equal, mut greater) = (0, 0);
    for chunk in fitting.chunks(50) {
        let mut body = String::from("let r = [];\n");
        for (a, b) in chunk {
            let (a, b) = (a.literal(), b.literal());
            body.push_str(&format!(
                "    r.push(item(cast(equal({a}, {b}), \"f32\")));\n    \
                 r.push(item(cast(greater({a}, {b}), \"f32\")));\n"
            ));
        }
        body.push_str("    tensor(r)");
        let values = loss_values(&body);
        for (index, (a, b)) in chunk.iter().enumerate() {
            let ordering = a.compare(*b);
            let expected = [
                f32::from(u8::from(ordering == Some(Ordering::Equal))),
                f32::from(u8::from(ordering == Some(Ordering::Greater))),
            ];
            assert_eq!(
                values[2 * index..2 * index + 2],
                expected,
                "{} against {}",
                a.literal(),
                b.literal()
            );
            equal += usize::from(expected[0] == 1.0);
            greater += usize::from(expected[1] == 1.0);
        }
    }
    assert!(
        equal > 200 && greater > 200,
        "{equal} equal, {greater} greater"
    );
    for (a, b) in refusing {
        let body = format!("equal({}, {})", a.literal(), b.literal());
        assert_eq!(loss_failure(&body).code(), "EL-SCRIPT-022", "{body}");
    }
}

#[test]
fn a_number_next_to_a_tensor_becomes_the_f32_a_tensor_makes_of_it() {
    let mut rng = Rng(0x5EED_0004);
    let mut numbers = Vec::new();
    while numbers.len() < 500 {
        let (a, _) = number_pair(&mut rng);
        if let Number::Point(point) = a
            && a.fits_f32()
            && point.is_finite()
        {
            numbers.push(a);
        }
    }
    for chunk in numbers.chunks(50) {
        let mut body = String::from("let r = [];\n");
        for number in chunk {
            let v = number.literal();
            body.push_str(&format!(
                "    r.push(item(cast(equal(tensor([{v}]), {v}), \"f32\")));\n    \
                 r.push(item(cast(greater(tensor([{v}]), {v}), \"f32\")));\n"
            ));
        }
        body.push_str("    tensor(r)");
        let values = loss_values(&body);
        for (index, number) in chunk.iter().enumerate() {
            assert_eq!(
                values[2 * index..2 * index + 2],
                [1.0, 0.0],
                "{}",
                number.literal()
            );
        }
    }
}

/// The kind of a line of a generated tensor.
#[derive(Debug, Clone, Copy, PartialEq)]
enum LineKind {
    /// Small values, nowhere near the range of f32.
    Ordinary,
    /// Finite values whose sums leave the range of f32 for the operation.
    Overflowing,
    /// A line with an infinity or "not a number".
    NotFinite,
}

/// A line of `length` values of `kind` for `operation`.
fn line(rng: &mut Rng, kind: LineKind, operation: &str, length: usize) -> Vec<String> {
    (0..length)
        .map(|index| match kind {
            LineKind::Ordinary => format!("{:?}", (rng.unit() * 200.0 - 100.0) as f32),
            LineKind::Overflowing => match operation {
                // 2e38 + 2e38 is beyond f32::MAX; a line of one value cannot overflow a
                // sum, so the operation is only used with lines of at least two values.
                "sum" | "mean" => "2e38".to_owned(),
                // The square of 3e19 is 9e38; for layer_norm the values are spread around
                // a mean of 0.
                "rms_norm" => "3e19".to_owned(),
                _ if index % 2 == 0 => "2e19".to_owned(),
                _ => "(-2e19)".to_owned(),
            },
            LineKind::NotFinite if index == 0 => rng
                .pick(&["(1.0 / 0.0)", "(-1.0 / 0.0)", "(0.0 / 0.0)"])
                .to_owned(),
            LineKind::NotFinite => "1.0".to_owned(),
        })
        .collect()
}

#[test]
fn a_line_that_is_not_finite_does_not_lift_the_check_of_the_others() {
    // Hard cases: the first row overflows on the way, the second holds an
    // infinity. Before, the infinity switched the check off and the first row became 0.
    for body in [
        "sum(slice(rms_norm(tensor([2, 2], [3e19, 3e19, 1.0 / 0.0, 1.0]), ones([2]), 0.0), 0, 0, 1))",
        "mean(tensor([2, 2], [2e38, 2e38, 1.0 / 0.0, 1.0]), 1)",
    ] {
        assert_eq!(loss_failure(body).code(), "EL-SCRIPT-022", "{body}");
    }
    let mut rng = Rng(0x5EED_0005);
    let (mut passed, mut refused) = (0, 0);
    for case in 0..600 {
        let operation = rng.pick(&["sum", "mean", "rms_norm", "layer_norm"]);
        let rows = rng.range(1, 4) as usize;
        let columns = rng.range(2, 4) as usize;
        let kinds: Vec<LineKind> = (0..rows)
            .map(|_| {
                rng.pick(&[
                    LineKind::Ordinary,
                    LineKind::Overflowing,
                    LineKind::NotFinite,
                ])
            })
            .collect();
        let values: Vec<String> = kinds
            .iter()
            .flat_map(|kind| line(&mut rng, *kind, operation, columns))
            .collect();
        let made = format!("tensor([{rows}, {columns}], [{}])", values.join(", "));
        let body = match operation {
            "sum" | "mean" => format!("{operation}({made}, 1)"),
            "rms_norm" => format!("rms_norm({made}, ones([{columns}]), 0.0)"),
            _ => format!("layer_norm({made}, ones([{columns}]), zeros([{columns}]), 0.0)"),
        };
        let outcome = loss_outcome(&body, &limits());
        let overflowing = kinds.contains(&LineKind::Overflowing);
        match outcome.result {
            Ok(result) => {
                assert!(!overflowing, "case {case}: {body} gave {result:?}");
                // Every line of ordinary values gives finite values.
                let per_line = result.len() / rows;
                for (row, kind) in kinds.iter().enumerate() {
                    if *kind == LineKind::Ordinary {
                        let part = &result[row * per_line..(row + 1) * per_line];
                        assert!(
                            part.iter().all(|value| value.is_finite()),
                            "case {case}: {body} gave {result:?}"
                        );
                    }
                }
                passed += 1;
            }
            Err(error) => {
                assert!(overflowing, "case {case}: {body}: {}", error.report());
                assert_eq!(error.code(), "EL-SCRIPT-022", "case {case}: {body}");
                refused += 1;
            }
        }
    }
    assert!(
        passed > 100 && refused > 100,
        "{passed} passed, {refused} refused"
    );
}

/// Whether `value` is within one step of `f32` of `expected`.
fn within_a_step(value: f32, expected: f64) -> bool {
    let step = (expected.abs() * f64::from(f32::EPSILON)).max(2.0_f64.powi(-149));
    (f64::from(value) - expected).abs() <= step
}

#[test]
fn norms_of_small_values_are_not_lost() {
    // A hard case: the square of 1e-30 is 1e-60, far below the smallest f32, and
    // the norm became 0.
    let values = loss_values("norm(tensor([1e-30]))");
    assert!(within_a_step(values[0], f64::from(1e-30_f32)), "{values:?}");
    let mut rng = Rng(0x5EED_0006);
    for _ in 0..300 {
        // Up to about 2^60: the square of a larger single value leaves f32, which is refused.
        let exponent = rng.range(-149, 60) as i32;
        let value = ((1.0 + rng.unit()) * 2.0_f64.powi(exponent)) as f32;
        let sign = rng.pick(&[1.0_f32, -1.0]);
        let v = value * sign;
        let literal = Number::Point(f64::from(v)).literal();
        let norm = loss_values(&format!("norm(tensor([{literal}]))"));
        assert!(
            within_a_step(norm[0], f64::from(value)),
            "norm of {v:e}: {norm:?}"
        );
        if value.is_normal() && value < 1e18 {
            let rms = loss_values(&format!(
                "rms_norm(tensor([1, 2], [{literal}, {literal}]), ones([2]), 0.0)"
            ));
            let layer = loss_values(&format!(
                "layer_norm(tensor([1, 2], [{literal}, -{literal}]), ones([2]), zeros([2]), 0.0)"
            ));
            for (got, wanted) in rms.iter().zip([sign, sign]) {
                assert!(
                    (got - wanted).abs() <= 4.0 * f32::EPSILON,
                    "rms_norm of {v:e}: {rms:?}"
                );
            }
            for (got, wanted) in layer.iter().zip([sign, -sign]) {
                assert!(
                    (got - wanted).abs() <= 4.0 * f32::EPSILON,
                    "layer_norm of {v:e}: {layer:?}"
                );
            }
        }
    }
}

#[test]
fn the_sigmoid_keeps_small_values_and_does_not_change_the_others() {
    let mut rng = Rng(0x5EED_0007);
    let mut inputs: Vec<f32> = (0..2000)
        .map(|_| match rng.range(0, 2) {
            0 => (rng.unit() * 140.0 - 110.0) as f32,
            1 => (rng.unit() * 10.0 - 85.0) as f32,
            _ => (rng.unit() * 60.0 - 30.0) as f32,
        })
        .collect();
    inputs.extend([
        -80.0,
        (-80.0_f32).next_down(),
        (-80.0_f32).next_up(),
        -90.0,
        -103.0,
        -104.0,
        -0.0,
        0.0,
        f32::MIN,
        f32::MAX,
    ]);
    let mut ops = RefOps::new(0);
    let x = tensor(&mut ops, &[inputs.len()], &inputs);
    let direct = ops.unary(Unary::Sigmoid, x).expect("the sigmoid runs");
    let direct = read(&mut ops, direct);
    // The inputs are written into the source, which has to be longer than usual.
    let long = ScriptLimits {
        max_source_bytes: 1 << 20,
        ..limits()
    };
    let mut values = Vec::new();
    for chunk in inputs.chunks(400) {
        let literals: Vec<String> = chunk
            .iter()
            .map(|value| Number::Point(f64::from(*value)).literal())
            .collect();
        let body = format!("sigmoid(tensor([{}]))", literals.join(", "));
        match loss_outcome(&body, &long).result {
            Ok(part) => values.extend(part),
            Err(error) => panic!("{}: {}", error.code(), error.report()),
        }
    }
    for ((input, value), direct) in inputs.iter().zip(&values).zip(&direct) {
        if *input >= -80.0 {
            assert_eq!(value.to_bits(), direct.to_bits(), "sigmoid({input})");
        } else {
            let e = f64::from(*input).exp();
            let expected = e / (1.0 + e);
            assert!(
                within_a_step(*value, expected),
                "sigmoid({input}) = {value:e}"
            );
        }
    }
    // Special values: an infinity on either side, and "not a number".
    let values = loss_values("sigmoid(tensor([-1.0 / 0.0, 1.0 / 0.0, 0.0 / 0.0]))");
    assert_eq!(values[..2], [0.0, 1.0]);
    assert!(values[2].is_nan(), "{values:?}");
}

#[test]
fn a_call_past_its_time_limit_gives_no_result() {
    // A hard case: one matrix product took much longer than the limit, and its result was
    // returned. The limit holds for loading the script as well, so it leaves a busy computer time
    // to read these few lines; the 134 million multiplications of 512 x 512 take a fast one far
    // longer than that.
    let body = |size: usize| {
        format!(
            "let a = matmul(ones([{size}, {size}]), ones([{size}, {size}]));\n    \
             let b = matmul(a, a);\n    sum(b)"
        )
    };
    let short = ScriptLimits {
        max_call_millis: Some(25),
        max_tensor_values: 4_000_000,
        max_tensor_work: 1_000_000_000,
        ..limits()
    };
    let mut script = loss_script(&body(512), &short);
    let mut ops = Counting::new();
    let (result, held) = counted(&mut script, &mut ops);
    assert_eq!(result, Err("EL-SCRIPT-014".to_owned()));
    // Only the first product, and the two tensors of ones before it, can have run.
    assert!(held <= 3 * 512 * 512, "held {held}");
    // With time enough, such a script gives its result.
    let mut script = loss_script(&body(256), &limits());
    let (result, _) = counted(&mut script, &mut Counting::new());
    assert_eq!(result, Ok(vec![256.0_f32.powi(5)]));
}

/// The code `step` of an optimizer with this body gives at `step`, or `None` if it runs.
fn optimizer_step(body: &str, step: u64, all: bool) -> Option<String> {
    let source = if all {
        format!("fn step_all(params, lr) {{\n    {body}\n    [params[0].value]\n}}")
    } else {
        format!("fn step(param, grad, lr) {{\n    {body}\n    param\n}}")
    };
    let mut optimizer = instance(&source, BlockKind::Optimizer);
    let mut ops = RefOps::new(0);
    let value = tensor(&mut ops, &[1], &[1.0]);
    let param = ParamStep {
        name: "w",
        group: ParamGroup::Weight,
        value,
        gradient: value,
    };
    let info = StepInfo {
        step,
        learning_rate: 0.1,
    };
    let result = if all {
        let mut never = |_: &mut dyn Ops, _: &[TensorHandle]| -> Result<Evaluation, BlockError> {
            unreachable!("the loss is not evaluated again")
        };
        optimizer
            .step_all(&mut ops, std::slice::from_ref(&param), &info, &mut never)
            .map(|_| ())
    } else {
        optimizer.step(&mut ops, &param, &info).map(|_| ())
    };
    result.err().map(|_| {
        optimizer.last_error().map_or_else(
            || "no error kept".to_owned(),
            |error| error.code().to_owned(),
        )
    })
}

#[test]
fn a_step_count_beyond_the_script_language_is_refused_before_the_script_runs() {
    let largest = i64::MAX as u64;
    for all in [false, true] {
        for body in ["", "let n = step_number();"] {
            for (step, expected) in [
                (largest, None),
                (largest + 1, Some("EL-SCRIPT-022")),
                (u64::MAX, Some("EL-SCRIPT-022")),
                (0, None),
            ] {
                assert_eq!(
                    optimizer_step(body, step, all).as_deref(),
                    expected,
                    "step_all {all}, body {body:?}, step {step}"
                );
            }
        }
    }
    let mut schedule = instance(
        "fn learning_rate(step, total_steps) { 1.0 }",
        BlockKind::Schedule,
    );
    for (step, total_steps, refused) in [
        (1, 1 << 63, true),
        (1 << 63, u64::MAX, true),
        (largest, largest, false),
        (1, 1, false),
    ] {
        let at = SchedulePoint { step, total_steps };
        let result = schedule.learning_rate(&mut RefOps::new(0), &at);
        assert_eq!(result.is_err(), refused, "{step} of {total_steps}");
        if refused {
            assert_eq!(code(&schedule), "EL-SCRIPT-022");
        }
    }
}
