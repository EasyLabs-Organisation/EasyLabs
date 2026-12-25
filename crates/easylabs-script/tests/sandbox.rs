//! What a script cannot do: reach outside the sandbox, run without end, or grow without
//! bound. Every refusal is a coded error, never a crash.

mod common;

use common::*;
use easylabs_api::{BlockKind, CheckError, RefOps, Schedule, SchedulePoint};
use easylabs_script::{STACK_BYTES_PER_CALL_LEVEL, ScriptLimits, compile};

/// Compiles a loss whose top-level statements contain `statement`, and returns the error.
fn top_level(statement: &str) -> easylabs_script::ScriptError {
    refused(
        &format!("{statement}\nfn loss(prediction, target) {{ prediction }}"),
        BlockKind::Loss,
    )
}

#[test]
fn files_network_programs_and_the_clock_are_out_of_reach() {
    for statement in [
        "let t = timestamp();",
        "sleep(1);",
        "exit();",
        "let f = open(\"secret.txt\");",
        "let r = read_file(\"secret.txt\");",
        "system(\"calc\");",
        "fetch(\"http://example.org\");",
        "let x = rand();",
        "eval(\"40 + 2\");",
        "\"40 + 2\".eval();",
        "import \"secret\" as secret;",
    ] {
        let error = top_level(statement);
        assert_eq!(
            error.code(),
            "EL-SCRIPT-015",
            "{statement}: {}",
            error.report()
        );
        assert_eq!(
            error.report().line,
            Some(1),
            "{statement}: {}",
            error.report()
        );
        assert!(
            error.report().hint.contains("can only compute"),
            "{statement}"
        );
    }
}

#[test]
fn functions_of_the_language_that_reach_outside_are_absent() {
    for statement in ["let j = parse_json(\"{}\");", "let b = blob(4);"] {
        let error = top_level(statement);
        assert_eq!(
            error.code(),
            "EL-SCRIPT-004",
            "{statement}: {}",
            error.report()
        );
    }
    // Output goes nowhere, so it is harmless and allowed.
    compiled(
        "print(\"hello\");\ndebug(1);\nfn loss(prediction, target) { prediction }",
        BlockKind::Loss,
    );
}

#[test]
fn tensors_are_not_available_while_the_script_loads() {
    let error = top_level("let x = zeros([2, 2]);");
    assert_eq!(error.code(), "EL-SCRIPT-021", "{}", error.report());
    assert_eq!(error.report().line, Some(1));
}

#[test]
fn endless_recursion_is_stopped() {
    let error = loss_error(
        "fn deeper(n) {\n    deeper(n + 1)\n}\nfn loss(prediction, target) {\n    deeper(0)\n}",
    );
    assert_eq!(error.code(), "EL-SCRIPT-011", "{}", error.report());
    assert!(
        error.report().what.contains("24 levels"),
        "{}",
        error.report()
    );
    assert!(error.report().hint.contains("endless recursion"));
}

#[test]
fn a_call_that_takes_too_long_is_stopped() {
    let source =
        "fn loss(prediction, target) {\n    let n = 0;\n    loop {\n        n += 1;\n    }\n}";
    let limits = ScriptLimits {
        max_operations: u64::MAX,
        max_call_millis: Some(50),
        ..limits()
    };
    let script = compile(source, BlockKind::Loss, &limits).expect("the script compiles");
    let mut loss = script
        .instance(&easylabs_api::Params::default())
        .expect("the instance starts");
    let mut ops = RefOps::new(0);
    let x = tensor(&mut ops, &[1], &[1.0]);
    assert!(easylabs_api::Loss::loss(&mut loss, &mut ops, x, x).is_err());
    let error = loss.last_error().expect("the error is kept");
    assert_eq!(error.code(), "EL-SCRIPT-014", "{}", error.report());
    assert!(error.report().what.contains("50 ms"), "{}", error.report());
}

#[test]
fn tensors_beyond_the_budget_are_refused() {
    let source = "fn loss(prediction, target) {\n    let big = zeros([1000, 1000]);\n    \
                  let more = big + 1.0;\n    mean(more)\n}";
    let error = loss_error(source);
    assert_eq!(error.code(), "EL-SCRIPT-013", "{}", error.report());
    assert_eq!(error.report().line, Some(3), "{}", error.report());
    assert!(error.report().hint.contains("max_tensor_values"));
}

#[test]
fn a_wrong_shape_is_reported_by_the_tensor_operations() {
    let error = loss_error(
        "fn loss(prediction, target) {\n    mean(matmul(prediction, reshape(target, [4])))\n}",
    );
    assert_eq!(error.code(), "EL-SCRIPT-008", "{}", error.report());
    assert_eq!(error.report().line, Some(2));
    assert!(
        error.report().what.contains("refused"),
        "{}",
        error.report()
    );
    assert!(
        error
            .report()
            .detail
            .as_deref()
            .unwrap_or_default()
            .starts_with("EL-API-")
    );
}

#[test]
fn a_learning_rate_that_is_not_finite_is_refused() {
    let mut schedule = instance(
        "fn learning_rate(step, total_steps) {\n    1.0 / 0.0\n}",
        BlockKind::Schedule,
    );
    let mut ops = RefOps::new(0);
    let at = SchedulePoint {
        step: 0,
        total_steps: 1,
    };
    assert!(schedule.learning_rate(&mut ops, &at).is_err());
    let error = schedule.last_error().expect("the error is kept");
    assert_eq!(error.code(), "EL-SCRIPT-016", "{}", error.report());
    assert!(error.report().what.contains("inf"), "{}", error.report());
}

#[test]
fn a_loss_that_is_not_finite_fails_the_acceptance_check() {
    let block = block(
        "log_of_negative",
        BlockKind::Loss,
        "fn loss(prediction, target) {\n    mean(log(prediction - target - 10.0))\n}",
        Vec::new(),
        comparison_example(&[]),
    );
    let error = check(&block).unwrap_err();
    assert!(matches!(error, CheckError::NotFinite { .. }), "{error}");
}

#[test]
fn a_result_of_the_wrong_kind_is_named() {
    let error = loss_error("fn loss(prediction, target) {\n    42\n}");
    assert_eq!(error.code(), "EL-SCRIPT-009", "{}", error.report());
    assert!(
        error.report().what.contains("a whole number"),
        "{}",
        error.report()
    );
}

#[test]
fn an_error_thrown_by_the_script_is_reported() {
    let error = loss_error("fn loss(prediction, target) {\n    throw \"not yet\";\n}");
    assert_eq!(error.code(), "EL-SCRIPT-017", "{}", error.report());
    assert!(error.report().what.contains("not yet"));
    assert_eq!(error.report().line, Some(2));
}

#[test]
fn a_halt_cannot_be_caught_by_the_script() {
    let source = "fn loss(prediction, target) {\n    try {\n        \
                  return mean(scale(prediction, target));\n    } catch (e) {\n        \
                  return mean(prediction);\n    }\n}";
    let error = loss_error(source);
    assert_eq!(error.code(), "EL-SCRIPT-005", "{}", error.report());
}

#[test]
fn too_long_a_source_is_refused_before_it_is_read() {
    let limits = ScriptLimits {
        max_source_bytes: 10,
        ..limits()
    };
    let error = compile("fn loss(p, t) { p }", BlockKind::Loss, &limits).unwrap_err();
    assert_eq!(error.code(), "EL-SCRIPT-001");
    assert!(error.report().what.contains("the limit is 10"));
}

#[test]
fn unusable_limits_are_refused() {
    let small_stack = ScriptLimits {
        stack_bytes: STACK_BYTES_PER_CALL_LEVEL,
        ..limits()
    };
    let error = compile("fn loss(p, t) { p }", BlockKind::Loss, &small_stack).unwrap_err();
    assert_eq!(error.code(), "EL-SCRIPT-019");
    let no_operations = ScriptLimits {
        max_operations: 0,
        ..limits()
    };
    assert_eq!(
        compile("fn loss(p, t) { p }", BlockKind::Loss, &no_operations)
            .unwrap_err()
            .code(),
        "EL-SCRIPT-019"
    );
}

#[test]
fn limits_are_read_strictly_from_json() {
    let text = serde_json::to_string(&limits()).expect("the limits are written");
    let back: ScriptLimits = serde_json::from_str(&text).expect("the limits are read");
    assert_eq!(back, limits());
    let unknown = text.replacen('{', "{\"max_memory\":1,", 1);
    assert!(serde_json::from_str::<ScriptLimits>(&unknown).is_err());
    let missing = text.replacen("\"max_operations\":200000,", "", 1);
    assert_ne!(missing, text);
    assert!(serde_json::from_str::<ScriptLimits>(&missing).is_err());
}

#[test]
fn every_function_of_the_reference_exists() {
    // Each function listed for scripts is callable: a wrong call names the function's
    // signature instead of saying it does not exist.
    for entry in easylabs_script::SCRIPT_FUNCTIONS {
        let source = format!(
            "fn loss(prediction, target) {{\n    {}(#{{}}, #{{}}, #{{}}, #{{}}, #{{}})\n}}",
            entry.name
        );
        let error = loss_error(&source);
        // Five values are too many for each of them. The message counts where it can say how
        // many the function takes.
        let counted = error.report().what.ends_with(", but was called with 5");
        assert_eq!(
            error.code(),
            if counted {
                "EL-SCRIPT-030"
            } else {
                "EL-SCRIPT-005"
            },
            "{}: {}",
            entry.name,
            error.report()
        );
        assert!(
            error.report().hint.contains(entry.signature),
            "{}: {}",
            entry.name,
            error.report()
        );
    }
}
