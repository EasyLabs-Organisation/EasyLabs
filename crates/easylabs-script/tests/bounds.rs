//! Whether the limits of a script hold for every value it can make and for every step of
//! reading it: also for functions used as values, for constants worked out from other
//! constants, and for expressions that are long instead of deep.

mod common;

use common::*;
use easylabs_api::{BlockKind, RefOps, Schedule, SchedulePoint};
use easylabs_script::{STACK_BYTES_PER_CALL_LEVEL, ScriptError, ScriptLimits, compile};
use std::process::Command;
use std::time::{Duration, Instant};

/// The rate a schedule gives at step 0 of 1 under `limits`, or the error it is refused
/// with, be it while it is compiled or while it runs.
fn rate_under(source: &str, limits: &ScriptLimits) -> Result<f32, ScriptError> {
    let script = compile(source, BlockKind::Schedule, limits)?;
    let mut schedule = script.instance(&easylabs_api::Params::default())?;
    let at = SchedulePoint {
        step: 0,
        total_steps: 1,
    };
    schedule
        .learning_rate(&mut RefOps::new(0), &at)
        .map_err(|_| schedule.last_error().expect("the error is kept"))
}

/// The rate of a schedule under the limits of the tests.
fn rate(source: &str) -> Result<f32, ScriptError> {
    rate_under(source, &limits())
}

#[test]
fn a_function_value_that_holds_itself_twice_over_is_refused() {
    // `curry` stores its arguments in the function value. Every round stores a copy of all
    // earlier ones, so 18 rounds hold 2^18 values, 262 times the limit of a list.
    let source = "fn g() { 0 }\n\
                  fn learning_rate(step, total_steps) {\n    \
                  let f = Fn(\"g\");\n    \
                  for i in 0..18 { f = f.curry(f); }\n    \
                  0.5\n}";
    let error = rate(source).expect_err("the value is refused");
    assert_eq!(error.code(), "EL-SCRIPT-015", "{}", error.report());
    assert_eq!(error.report().line, Some(3), "{}", error.report());
}

#[test]
fn a_function_cannot_become_a_value_that_holds_others() {
    // The name of a function defined above is a value; what could put others into it is not
    // there, however it is called.
    for (statement, word) in [
        ("let f = Fn(\"g\");", "`Fn`"),
        ("let f = g; f.curry(1);", "`curry`"),
        ("let f = g; f = curry(f, 1);", "`curry`"),
        ("let f = |x| x + 1;", "`|x| ...`"),
        ("let f = || 1;", "`|x| ...`"),
        ("let l = [1, 2]; l.map(|x| x + 1);", "`|x| ...`"),
        ("let n = 1; let f = |x| x + n;", "`|x| ...`"),
    ] {
        let source = format!(
            "fn g(x) {{ x }}\nfn learning_rate(step, total_steps) {{\n{statement}\n0.5\n}}"
        );
        let error = rate(&source).expect_err(statement);
        let report = error.report();
        assert_eq!(error.code(), "EL-SCRIPT-015", "{statement}: {report}");
        assert_eq!(report.line, Some(3), "{statement}: {report}");
        assert!(report.what.contains(word), "{statement}: {report}");
        assert!(
            report.hint.contains("`fn double(x)"),
            "{statement}: {report}"
        );
    }
}

#[test]
fn the_name_of_a_function_stays_usable_as_a_value() {
    let source = "fn double(x) { x * 2 }\n\
                  fn small(x) { x < 5 }\n\
                  fn plus(sum, x) { sum + x }\n\
                  fn learning_rate(step, total_steps) {\n    \
                  let doubled = [1, 2, 3].map(double);\n    \
                  let kept = doubled.filter(small);\n    \
                  let sum = kept.reduce(plus, 0);\n    \
                  let f = double;\n    \
                  (sum + f.call(1)) / 8.0\n}";
    // 2 + 4 are kept of 2, 4 and 6; `f.call(1)` adds 2.
    assert_eq!(rate(source), Ok(1.0));
}

/// A schedule that calls the function `inner`, defined in `functions`, 60 times 60 times:
/// `map`, a function of the language, calls `row` for each of 60 values, and `row` calls
/// `inner` the same way. A function has to stand above the place that uses its name.
fn nested(functions: &str) -> String {
    format!(
        "fn many(n) {{ let l = []; l.pad(n, 1); l }}\n\
         {functions}\n\
         fn row(x) {{ many(60).map(inner).len() }}\n\
         fn learning_rate(step, total_steps) {{ many(60).map(row).len() / 120.0 }}"
    )
}

#[test]
fn operations_count_in_functions_that_a_function_of_the_language_calls() {
    let source = nested("fn inner(x) { x + 1 }");
    assert_eq!(rate(&source), Ok(0.5));
    // 3600 calls of `inner` need at least 3600 operations.
    let few = ScriptLimits {
        max_operations: 3_000,
        ..limits()
    };
    let error = rate_under(&source, &few).expect_err("the operations are counted");
    assert_eq!(error.code(), "EL-SCRIPT-010", "{}", error.report());
}

#[test]
fn the_time_limit_holds_in_functions_that_a_function_of_the_language_calls() {
    // Every function here ends long before the clock is read once, but there are 36 million
    // calls of `leaf`.
    let source = nested(
        "fn leaf(x) { x }\n\
         fn branch(x) { many(100).map(leaf).len() }\n\
         fn inner(x) { many(100).map(branch).len() }",
    );
    let short = ScriptLimits {
        max_operations: u64::MAX,
        max_call_millis: Some(50),
        ..limits()
    };
    let error = rate_under(&source, &short).expect_err("the time is limited");
    assert_eq!(error.code(), "EL-SCRIPT-014", "{}", error.report());
}

/// A schedule whose body defines the constant `a0` as `first` and `rounds` further
/// constants, each made of the one before by `next`, and then returns `last`.
fn doubling(first: &str, next: impl Fn(usize) -> String, rounds: usize, last: &str) -> String {
    let mut body = format!("const a0 = {first};\n");
    for round in 1..=rounds {
        body.push_str(&format!("const a{round} = {};\n", next(round - 1)));
    }
    format!("fn learning_rate(step, total_steps) {{\n{body}{last}\n}}")
}

#[test]
fn a_text_made_of_constants_is_bounded() {
    // 16 letters doubled 16 times: 1 MiB, 256 times the limit of a text.
    let source = doubling(
        "\"0123456789abcdef\"",
        |before| format!("`${{a{before}}}${{a{before}}}`"),
        16,
        "a16.len()",
    );
    let error = rate(&source).expect_err("the text is refused");
    assert_eq!(error.code(), "EL-SCRIPT-012", "{}", error.report());
}

#[test]
fn a_list_made_of_constants_is_bounded_and_compiling_works_nothing_out() {
    let source = doubling(
        "[1, 2, 3, 4]",
        |before| format!("[a{before}, a{before}]"),
        20,
        "0.5",
    );
    // The script has fewer than 600 bytes. Reading it needs a moment; the 4 million values
    // of its last constant would need seconds.
    let start = Instant::now();
    compiled(&source, BlockKind::Schedule);
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "compiling took {:?}",
        start.elapsed()
    );
    let error = rate(&source).expect_err("the list is refused");
    assert_eq!(error.code(), "EL-SCRIPT-012", "{}", error.report());
    // The same on the top level, which runs while the script is loaded.
    let statements: String = source
        .lines()
        .filter(|line| line.contains("const"))
        .collect();
    let error = refused(
        &format!("{statements}\nfn learning_rate(step, total_steps) {{ 0.5 }}"),
        BlockKind::Schedule,
    );
    assert_eq!(error.code(), "EL-SCRIPT-012", "{}", error.report());
}

#[test]
fn loading_counts_its_operations_and_its_time() {
    let endless = "let n = 0;\nloop { n += 1; }\nfn learning_rate(step, total_steps) { 0.5 }";
    let error = refused(endless, BlockKind::Schedule);
    assert_eq!(error.code(), "EL-SCRIPT-010", "{}", error.report());
    let short = ScriptLimits {
        max_operations: u64::MAX,
        max_call_millis: Some(50),
        ..limits()
    };
    let error = compile(endless, BlockKind::Schedule, &short).expect_err("the time is limited");
    assert_eq!(error.code(), "EL-SCRIPT-014", "{}", error.report());
}

#[test]
fn constants_give_the_results_they_always_gave() {
    for (body, expected) in [
        ("const a = 3; const b = a * 2; b / 4.0", 1.5),
        ("const list = [1, 2, 3]; list[1] / 4.0", 0.5),
        ("const list = [1, 2, 3]; list.len() / 4.0", 0.75),
        ("const map = #{ rate: 0.25 }; map.rate", 0.25),
        ("const text = \"abc\"; (text + \"d\").len() / 8.0", 0.5),
        ("const warm = true; if warm { 0.5 } else { 0.25 }", 0.5),
        (
            "const kind = \"b\"; switch kind { \"a\" => 0.5, \"b\" => 0.25, _ => 1.0 }",
            0.25,
        ),
        ("const a = 1; { let a = 2; } a / 2.0", 0.5),
        ("let n = 1; n = n + 1; n = n * 3; n = n - 2; n / 8.0", 0.5),
        ("let n = 1.0; n = n / 2; n = n + 1; n", 1.5),
        (
            "let text = \"ab\"; text = text + 1; text = text + \"c\"; text.len() / 8.0",
            0.5,
        ),
        (
            "let map = #{ a: 1 }; map = map + #{ b: 2 }; map.b / 4.0",
            0.5,
        ),
        (
            "let rate = 0.5; if true && step == 0 { rate = 0.25; } rate",
            0.25,
        ),
        (
            "let sum = 0; for i in [1, 2, 3] { sum = sum + i; } sum / 8.0",
            0.75,
        ),
    ] {
        let source = format!("fn learning_rate(step, total_steps) {{ {body} }}");
        assert_eq!(rate(&source), Ok(expected), "{body}");
    }
}

#[test]
fn a_list_plus_a_value_holds_the_value_at_its_end() {
    for (body, expected) in [
        (
            "let l = [1]; l = l + 2; l = l + 3.5; (l.len() + l[1]) / 10.0",
            0.5,
        ),
        (
            "let l = [1]; l += 2; l += 3.5; (l.len() + l[1]) / 10.0",
            0.5,
        ),
        (
            "let l = []; for i in 0..4 { l = l + i; } l.len() / 8.0",
            0.5,
        ),
        ("let l = [1]; l = l + (); l.len() / 4.0", 0.5),
        ("let l = [1]; l = l + #{ a: 0.25 }; l[1].a", 0.25),
        ("let l = [1]; let m = l + 2; (l.len() + m.len()) / 6.0", 0.5),
        // Two lists are joined.
        ("let l = [1]; l = l + [2, 3]; l.len() / 4.0", 0.75),
        ("let l = [1]; l += [2, 3]; l.len() / 4.0", 0.75),
        // What a text does stays as it is where only one meaning exists.
        ("let l = [1]; l += \"ab\"; l.len() / 4.0", 0.5),
        ("let l = [1]; (\"ab\" + l).len() / 10.0", 0.5),
    ] {
        let source = format!("fn learning_rate(step, total_steps) {{ {body} }}");
        assert_eq!(rate(&source), Ok(expected), "{body}");
    }
    // Tensors as well: a script collects its results this way.
    let sum = loss_values(
        "let parts = []; for i in 0..3 { parts = parts + x; } sum(parts[0] + parts[2])",
    );
    assert_eq!(sum, [20.0]);
    // The length of a list is limited here too.
    let error = rate("fn learning_rate(s, t) { let l = []; loop { l = l + 1; } }");
    let error = error.expect_err("the list is refused");
    assert_eq!(error.code(), "EL-SCRIPT-012", "{}", error.report());
}

#[test]
fn a_list_plus_a_text_is_refused_because_it_can_mean_two_things() {
    for statement in ["l = l + \"a\";", "let t = l + \"a\";"] {
        let error = loss_failure(&format!("let l = [1];\n    {statement}\n    sum(x)"));
        let report = error.report();
        assert_eq!(error.code(), "EL-SCRIPT-023", "{statement}: {report}");
        assert_eq!(report.line, Some(3), "{statement}: {report}");
        assert!(
            report.hint.contains("`list += text`"),
            "{statement}: {report}"
        );
    }
}

/// The variable that names the case this program compiles when it is started again.
const CASE: &str = "EASYLABS_LONG_SOURCE_CASE";

/// Sources whose expressions are long, not deep, each about as long as a source may be.
fn long_sources() -> Vec<(&'static str, String)> {
    let body = |text: String| format!("fn learning_rate(step, total_steps) {{ {text} }}");
    let many = |text: &str, bytes: usize| text.repeat(bytes / text.len());
    let room = 16_000;
    vec![
        (
            "dots",
            body(format!("let a = #{{}}; a{}", many(".a", room))),
        ),
        (
            "indices",
            body(format!("let a = []; a{}", many("[0]", room))),
        ),
        (
            "safe dots",
            body(format!("let a = #{{}}; a{}", many("?.a", room))),
        ),
        ("calls", body(format!("step{}", many(".abs()", room)))),
        ("sums", body(format!("step{}", many("+1", room)))),
        ("ands", body(format!("true{}", many("&&true", room)))),
        ("negations", body(format!("{}step", many("-", room)))),
        ("nots", body(format!("{}true", many("!", room)))),
        (
            "else ifs",
            body(format!("if step==1{{}}{}", many("else if step==1{}", room))),
        ),
        ("brackets", body(format!("{}1", many("(", room)))),
        ("lists", body(format!("{}1", many("[", room)))),
        ("blocks", body(format!("{}1", many("{", room)))),
        ("maps", body(format!("{}1", many("#{a:", room)))),
        ("closures", body(format!("{}1", many("|a|", room)))),
        ("texts", body(format!("{}1", many("`${", room)))),
        ("comments", body(format!("{}1", many("/*", room)))),
        ("semicolons", body(format!("{}1", many(";", room)))),
        ("elvis", body(format!("step{}", many("??1", room)))),
        ("members", body(format!("1{}", many(" in 1", room)))),
        ("powers", body(format!("2{}", many("**2", room)))),
    ]
}

/// Started again by the test below with a case in [`CASE`]: compiles and runs that case.
#[test]
fn compile_the_case_of_the_environment() {
    let Ok(case) = std::env::var(CASE) else {
        return;
    };
    let limits = ScriptLimits {
        // The smallest stack the limits allow for 24 call levels.
        stack_bytes: 25 * STACK_BYTES_PER_CALL_LEVEL,
        ..limits()
    };
    let (_, source) = long_sources()
        .into_iter()
        .find(|(name, _)| *name == case)
        .expect("the case exists");
    assert!(source.len() <= limits.max_source_bytes);
    // Whether it gives a rate or an error does not matter, only that the program goes on.
    let outcome = rate_under(&source, &limits).map_err(|error| error.code());
    println!("CASE {case}: {outcome:?}");
}

#[test]
fn no_source_ends_the_program() {
    let program = std::env::current_exe().expect("the test program has a path");
    let mut ended = Vec::new();
    for (case, _) in long_sources() {
        let output = Command::new(&program)
            .args([
                "compile_the_case_of_the_environment",
                "--exact",
                "--nocapture",
            ])
            .env(CASE, case)
            .output()
            .expect("the test program starts");
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        for line in text.lines().filter(|line| line.contains("CASE")) {
            println!("{line}");
        }
        if !output.status.success() {
            let errors = String::from_utf8_lossy(&output.stderr).into_owned();
            let first = errors.lines().find(|line| !line.trim().is_empty());
            ended.push(format!("{case}: {} {first:?}", output.status));
        }
    }
    assert!(ended.is_empty(), "{ended:#?}");
}
