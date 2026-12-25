//! The rules every call of a block method keeps, each tried on its edge cases one by one
//! and on cases generated from fixed seeds.
//!
//! 1. No script and no input makes the calling thread panic: a call gives its result or an
//!    error with a code of the script host, for empty shapes, lengths of 0, huge lengths
//!    and lengths whose product leaves the range of the machine as well.
//! 2. Every limit holds once per call of a block method, across every function of the
//!    script the call runs, the fallback from `step_all` to `step` for every tensor
//!    included: the tensor values, the work of the tensor operations, the operations of
//!    the script language and the values of the states. The work is counted before an
//!    operation runs, also for an operation that makes no values at all.
//! 3. A call that fails keeps none of the states it wrote, and repeating it costs no more
//!    than the first time: a state too large to read back is refused before it is copied.

mod common;

use common::*;
use easylabs_api::{
    BlockError, BlockKind, Evaluation, Loss, Ops, Optimizer, ParamGroup, ParamStep, Params, RefOps,
    StepInfo, TensorHandle,
};
use easylabs_script::{ScriptInstance, ScriptLimits, compile};
use std::panic::{AssertUnwindSafe, catch_unwind};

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

    fn pick<T: Clone>(&mut self, choices: &[T]) -> T {
        choices[self.range(0, choices.len() as i64 - 1) as usize].clone()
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

/// Runs `loss(x, x)` of `script` on `ops`, with `x = [[1, 2], [3, 4]]` made first, and
/// returns the values or the code of the error.
fn loss_on(script: &mut ScriptInstance, ops: &mut RefOps) -> Result<Vec<f32>, String> {
    let x = tensor(ops, &[2, 2], &[1.0, 2.0, 3.0, 4.0]);
    match script.loss(ops, x, x) {
        Ok(value) => Ok(read(ops, value)),
        Err(_) => Err(script.last_error().map_or_else(
            || "no error kept".to_owned(),
            |error| error.code().to_owned(),
        )),
    }
}

/// The code a call ended with, or the values it gave.
fn code_of(outcome: &Outcome) -> Result<Vec<f32>, String> {
    match &outcome.result {
        Ok(values) => Ok(values.clone()),
        Err(error) => Err(error.code().to_owned()),
    }
}

#[test]
fn an_empty_tensor_with_huge_lengths_is_refused_and_does_not_panic() {
    // A hard case: the shape has no values, but the product of its later lengths is 2^64.
    // Before, the stride of the sum along axis 1 overflowed and the calling thread
    // panicked.
    let body = "sum(zeros([0, 1, 4294967296, 4294967296]), 1)";
    let tight = ScriptLimits {
        max_tensor_values: 1,
        ..limits()
    };
    let outcome = catch_unwind(AssertUnwindSafe(|| loss_outcome(body, &tight)))
        .unwrap_or_else(|_| panic!("{body} panicked in the calling thread"));
    assert_eq!(code_of(&outcome), Err("EL-SCRIPT-024".to_owned()));
    // Nothing was made: the walk over the lengths was refused before the tensor.
    assert_eq!(outcome.next, 1);
}

/// One statement of a generated script that may fail for any reason but must not panic.
fn wild_statement(rng: &mut Rng, index: usize) -> String {
    let lengths = [0_i64, 1, 2, 3, 65_536, 1 << 31, 1 << 32, 1 << 62, i64::MAX];
    let shape = |rng: &mut Rng| {
        let rank = rng.range(0, 4) as usize;
        let lengths: Vec<String> = (0..rank).map(|_| rng.pick(&lengths).to_string()).collect();
        format!("[{}]", lengths.join(", "))
    };
    let some = if index == 0 {
        "x".to_owned()
    } else {
        format!("t{}", rng.range(0, index as i64 - 1))
    };
    let other = if index == 0 {
        "x".to_owned()
    } else {
        format!("t{}", rng.range(0, index as i64 - 1))
    };
    let axis = rng.range(-1, 4);
    let small = rng.range(0, 3);
    let made = match rng.range(0, 21) {
        0 => format!("zeros({})", shape(rng)),
        1 => format!("ones({})", shape(rng)),
        2 => format!("full({}, 1.5)", shape(rng)),
        3 => format!("random_uniform({}, 0.0, 1.0)", shape(rng)),
        4 => format!("tensor({}, [])", shape(rng)),
        5 => format!("reshape({some}, {})", shape(rng)),
        6 => format!("sum({some}, {axis})"),
        7 => format!("mean({some}, {axis})"),
        8 => format!("max_axis({some}, {axis})"),
        9 => format!("argmax({some}, {axis})"),
        10 => format!("softmax({some}, {axis})"),
        11 => format!("log_softmax({some}, {axis})"),
        12 => format!("transpose({some}, {axis}, {small})"),
        13 => format!(
            "slice({some}, {axis}, {}, {})",
            rng.pick(&lengths),
            rng.pick(&lengths)
        ),
        14 => format!("matmul({some}, {other})"),
        15 => format!("norm({some})"),
        16 => format!("layer_norm({some}, ones([{small}]), zeros([{small}]), 0.0)"),
        17 => format!("rms_norm({some}, ones([{small}]), 0.0)"),
        18 => format!("select({some}, {axis}, tensor_int([0, {small}]))"),
        19 => format!("gather({some}, {axis}, tensor_int({}, []))", shape(rng)),
        20 => format!("{some} * {other}"),
        _ => format!("sum({some}) + {other}"),
    };
    format!("let t{index} = {made};")
}

#[test]
fn generated_scripts_with_empty_and_huge_shapes_never_panic() {
    let mut rng = Rng(0x5EED_0101);
    let limits = ScriptLimits {
        max_tensor_values: 10_000,
        max_tensor_work: 1_000_000,
        ..limits()
    };
    let (mut passed, mut refused) = (0, 0);
    for case in 0..500 {
        let count = rng.range(1, 4) as usize;
        let mut lines: Vec<String> = (0..count)
            .map(|index| wild_statement(&mut rng, index))
            .collect();
        lines.push(format!("sum(t{})", count - 1));
        let body = lines.join("\n    ");
        let outcome = catch_unwind(AssertUnwindSafe(|| loss_outcome(&body, &limits)))
            .unwrap_or_else(|_| panic!("case {case} panicked in the calling thread:\n{body}"));
        match outcome.result {
            Ok(_) => passed += 1,
            Err(error) => {
                assert!(
                    error.code().starts_with("EL-SCRIPT-"),
                    "case {case}: {}:\n{body}",
                    error.code()
                );
                refused += 1;
            }
        }
    }
    assert!(
        passed > 50 && refused > 100,
        "{passed} passed, {refused} refused"
    );
}

#[test]
fn a_product_of_empty_matrices_over_a_huge_batch_is_refused_for_its_work() {
    // A hard case: no tensor holds a value, but the matrix product of the reference walks
    // over every one of the million matrices of the batch. Before, nothing bounded that
    // walk; now its work is counted before it runs.
    let body = "matmul(zeros([1000000, 0, 1]), zeros([1, 0]))";
    let small = ScriptLimits {
        max_tensor_values: 1,
        max_tensor_work: 1_500_000,
        ..limits()
    };
    let outcome = loss_outcome(body, &small);
    assert_eq!(code_of(&outcome), Err("EL-SCRIPT-024".to_owned()));
    // Both empty tensors were made, the product was not.
    assert_eq!(outcome.next, 3);
    // A batch of 2^62 is refused under any limit the tests use, at once.
    let body = "matmul(zeros([4611686018427387904, 0, 1]), zeros([1, 0]))";
    assert_eq!(
        code_of(&loss_outcome(body, &limits())),
        Err("EL-SCRIPT-024".to_owned())
    );
    // The work grows with the batch: a smaller one fits the same limit.
    let body = "sum(matmul(zeros([1000, 0, 1]), zeros([1, 0])))";
    assert_eq!(code_of(&loss_outcome(body, &small)), Ok(vec![0.0]));
    // Exactly: the two inputs (1000 + 1), the product (1000 + 1 read, the result [1000,
    // 0, 0] made, 1000 multiplications), the sum (1000 read to check its sums, 1000 read
    // and 1 made). One below, it is refused, so every part counts.
    let exact = |work| ScriptLimits {
        max_tensor_values: 1,
        max_tensor_work: work,
        ..limits()
    };
    assert_eq!(code_of(&loss_outcome(body, &exact(6003))), Ok(vec![0.0]));
    assert_eq!(
        code_of(&loss_outcome(body, &exact(6002))),
        Err("EL-SCRIPT-024".to_owned())
    );
}

#[test]
fn the_multiplications_and_the_result_of_a_product_count_on_their_own() {
    // Two 2x2 matrices made by the caller: reading them costs 4 + 4, the result 4 and the
    // multiplications 8, 20 in all. Without the multiplications it would be 12, without
    // the result 16: the limit 19 tells each of them.
    for (work, expected) in [
        (19, Err("EL-SCRIPT-024".to_owned())),
        (20, Ok(vec![7.0, 10.0, 15.0, 22.0])),
    ] {
        let limits = ScriptLimits {
            max_tensor_work: work,
            ..limits()
        };
        let mut script = loss_script("matmul(x, y)", &limits);
        assert_eq!(
            loss_on(&mut script, &mut RefOps::new(0)),
            expected,
            "{work}"
        );
    }
}

/// The parameters of an optimizer: three tensors of four values each.
fn three_params(ops: &mut RefOps) -> Vec<(String, TensorHandle)> {
    ["a", "b", "c"]
        .into_iter()
        .map(|name| {
            let value = tensor(ops, &[4], &[1.0, 2.0, 3.0, 4.0]);
            (name.to_owned(), value)
        })
        .collect()
}

/// Runs `step_all` of an optimizer that defines only `step` with this body, on three
/// tensors of four values, and returns the code it fails with, if it fails.
fn fallback(body: &str, limits: &ScriptLimits) -> Option<String> {
    let source = format!("fn step(param, grad, lr) {{\n    {body}\n}}");
    let mut optimizer = compile(&source, BlockKind::Optimizer, limits)
        .expect("the optimizer compiles")
        .instance(&Params::default())
        .expect("the instance starts");
    let mut ops = RefOps::new(0);
    let tensors = three_params(&mut ops);
    let params: Vec<ParamStep<'_>> = tensors
        .iter()
        .map(|(name, value)| ParamStep {
            name,
            group: ParamGroup::Weight,
            value: *value,
            gradient: *value,
        })
        .collect();
    let info = StepInfo {
        step: 1,
        learning_rate: 0.1,
    };
    let mut never = |_: &mut dyn Ops, _: &[TensorHandle]| -> Result<Evaluation, BlockError> {
        unreachable!("the loss is not evaluated again")
    };
    match optimizer.step_all(&mut ops, &params, &info, &mut never) {
        Ok(_) => None,
        Err(_) => Some(optimizer.last_error().map_or_else(
            || "no error kept".to_owned(),
            |error| error.code().to_owned(),
        )),
    }
}

#[test]
fn the_fallback_to_step_shares_one_allowance_for_every_tensor() {
    // A hard case: `step` makes four values for each of three tensors. Before, every
    // tensor got a fresh budget of 4 and the call made 12 values.
    let body = "zeros_like(param)";
    let with_budget = |budget| ScriptLimits {
        max_tensor_values: budget,
        ..limits()
    };
    assert_eq!(
        fallback(body, &with_budget(4)).as_deref(),
        Some("EL-SCRIPT-013")
    );
    assert_eq!(
        fallback(body, &with_budget(11)).as_deref(),
        Some("EL-SCRIPT-013")
    );
    assert_eq!(fallback(body, &with_budget(12)), None);
    // The work, too: zeros_like walks over 4 positions per tensor.
    let with_work = |work| ScriptLimits {
        max_tensor_work: work,
        ..limits()
    };
    assert_eq!(
        fallback(body, &with_work(11)).as_deref(),
        Some("EL-SCRIPT-024")
    );
    assert_eq!(fallback(body, &with_work(12)), None);
    // And the operations of the script language: the least that one tensor needs is not
    // enough for three.
    let busy = "let n = 0;\n    for i in 0..200 { n += i; }\n    param";
    let with_operations = |operations| ScriptLimits {
        max_operations: operations,
        ..limits()
    };
    let (mut low, mut high) = (1_u64, 100_000_u64);
    let alone = |operations| {
        let source = format!("fn step(param, grad, lr) {{\n    {busy}\n}}");
        let mut optimizer = compile(&source, BlockKind::Optimizer, &with_operations(operations))
            .expect("the optimizer compiles")
            .instance(&Params::default())
            .expect("the instance starts");
        let mut ops = RefOps::new(0);
        let value = tensor(&mut ops, &[4], &[1.0, 2.0, 3.0, 4.0]);
        let param = ParamStep {
            name: "a",
            group: ParamGroup::Weight,
            value,
            gradient: value,
        };
        let info = StepInfo {
            step: 1,
            learning_rate: 0.1,
        };
        optimizer.step(&mut ops, &param, &info).is_ok()
    };
    assert!(alone(high), "one tensor needs more than {high} operations");
    while low < high {
        let middle = low + (high - low) / 2;
        if alone(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    let least = low;
    assert!(least > 200, "one tensor needs only {least} operations");
    assert_eq!(
        fallback(busy, &with_operations(least)).as_deref(),
        Some("EL-SCRIPT-010")
    );
    assert_eq!(
        fallback(busy, &with_operations(2 * least)).as_deref(),
        Some("EL-SCRIPT-010")
    );
    assert_eq!(fallback(busy, &with_operations(3 * least + 100)), None);
}

#[test]
fn a_failed_call_keeps_no_state_it_wrote() {
    // A hard case: the state was written and the call failed afterwards. Before, the
    // state was kept, and the next call found it.
    let body = "let before = state(\"a\");\n    set_state(\"a\", x);\n    \
                if before == () { throw \"the first call fails\"; }\n    x";
    let mut script = loss_script(body, &limits());
    let mut ops = RefOps::new(0);
    for _ in 0..3 {
        assert_eq!(
            loss_on(&mut script, &mut ops),
            Err("EL-SCRIPT-017".to_owned())
        );
        assert_eq!(ops.state("a").expect("the state is asked for"), None);
    }
    // A call that succeeds keeps what it wrote.
    let body = "set_state(\"a\", x);\n    x";
    let mut script = loss_script(body, &limits());
    assert_eq!(loss_on(&mut script, &mut ops), Ok(vec![1.0, 2.0, 3.0, 4.0]));
    let kept = ops.state("a").expect("the state is asked for");
    assert_eq!(
        kept.map(|kept| read(&mut ops, kept)),
        Some(vec![1.0, 2.0, 3.0, 4.0])
    );
    // Every write of a failed call is dropped, the ones of an operation that was refused
    // later as well.
    let body = "set_state(\"b\", x);\n    set_state(\"c\", x);\n    zeros([1000000000])";
    let mut script = loss_script(body, &limits());
    let mut ops = RefOps::new(0);
    assert_eq!(
        loss_on(&mut script, &mut ops),
        Err("EL-SCRIPT-024".to_owned())
    );
    for key in ["b", "c"] {
        assert_eq!(
            ops.state(key).expect("the state is asked for"),
            None,
            "{key}"
        );
    }
}

#[test]
fn the_states_of_a_script_have_a_limit_in_all() {
    // x holds 4 values; each state counts one more. With a limit of 10, "a" and "b" fit
    // (5 + 5), a third state, even an empty one, does not.
    let body = "if state(\"a\") == () { set_state(\"a\", x); }\n    \
                else if state(\"b\") == () { set_state(\"b\", x); }\n    \
                else { set_state(\"c\", zeros([0])); }\n    x";
    let ten = ScriptLimits {
        max_state_values: 10,
        ..limits()
    };
    let mut script = loss_script(body, &ten);
    let mut ops = RefOps::new(0);
    for _ in 0..2 {
        assert_eq!(loss_on(&mut script, &mut ops), Ok(vec![1.0, 2.0, 3.0, 4.0]));
    }
    for _ in 0..3 {
        assert_eq!(
            loss_on(&mut script, &mut ops),
            Err("EL-SCRIPT-025".to_owned())
        );
        assert_eq!(ops.state("c").expect("the state is asked for"), None);
    }
    // Writing the same key again replaces it, it does not add to it.
    let body = "set_state(\"a\", x);\n    set_state(\"a\", x);\n    x";
    let five = ScriptLimits {
        max_state_values: 5,
        ..limits()
    };
    let mut script = loss_script(body, &five);
    let mut ops = RefOps::new(0);
    for _ in 0..3 {
        assert_eq!(loss_on(&mut script, &mut ops), Ok(vec![1.0, 2.0, 3.0, 4.0]));
    }
    // Many new keys in one call are refused as soon as they do not fit.
    let body = "for i in 0..1000 { set_state(\"k\" + i, x); }\n    x";
    let mut script = loss_script(body, &limits());
    let hundred = ScriptLimits {
        max_state_values: 100,
        ..limits()
    };
    assert_eq!(
        loss_on(&mut script, &mut RefOps::new(0)),
        Ok(vec![1.0, 2.0, 3.0, 4.0])
    );
    let mut script = loss_script(body, &hundred);
    let mut ops = RefOps::new(0);
    assert_eq!(
        loss_on(&mut script, &mut ops),
        Err("EL-SCRIPT-025".to_owned())
    );
    assert_eq!(ops.state("k0").expect("the state is asked for"), None);
}

#[test]
fn a_state_too_large_to_read_is_refused_before_it_is_copied() {
    // A hard case: the caller keeps a state of 262144 values; the budget is 1. Before,
    // every refused call copied the state first, so every repetition held another copy.
    let mut script = loss_script(
        "state(\"a\")",
        &ScriptLimits {
            max_tensor_values: 1,
            ..limits()
        },
    );
    let mut ops = RefOps::new(0);
    let large = ops.full(&[262_144], 0.5).expect("the state is made");
    ops.set_state("a", large).expect("the state is kept");
    for _ in 0..3 {
        let x = tensor(&mut ops, &[2, 2], &[1.0, 2.0, 3.0, 4.0]);
        assert!(script.loss(&mut ops, x, x).is_err());
        let code = script.last_error().map(|error| error.code().to_owned());
        assert_eq!(code.as_deref(), Some("EL-SCRIPT-013"));
        // The next tensor follows x at once: the refused call made no copy.
        let next = ops.scalar(0.0).expect("a scalar is made");
        assert_eq!(next.raw(), x.raw() + 1);
    }
}
