//! The messages a beginner gets: the cases in which the script language names the right
//! line but the wrong cause, and the other common mistakes. Each message has a code, a
//! position, the line of source, what happened and what to do.

mod common;

use common::*;
use easylabs_api::{BlockKind, Evaluation, Optimizer, ParamGroup, ParamStep, RefOps, StepInfo};
use easylabs_script::ScriptError;

/// Asserts code, position and line of source of an error.
fn assert_at(error: &ScriptError, code: &str, line: u32, source_line: &str) {
    let report = error.report();
    assert_eq!(error.code(), code, "{report}");
    assert_eq!(report.line, Some(line), "{report}");
    assert!(report.column.is_some(), "{report}");
    assert_eq!(report.source_line.as_deref(), Some(source_line), "{report}");
    assert!(
        !report.what.is_empty() && !report.hint.is_empty(),
        "{report}"
    );
}

#[test]
fn a_missing_closing_bracket_is_named_as_such() {
    // Rhai says: Expecting ',' to separate the arguments to function call 'mean'.
    let error = refused(
        "fn loss(prediction, target) {\n    mean(square(prediction - target)\n}",
        BlockKind::Loss,
    );
    assert_at(
        &error,
        "EL-SCRIPT-029",
        2,
        "    mean(square(prediction - target)",
    );
    assert_eq!(error.report().column, Some(37));
    assert!(
        error.report().what.contains("`mean` is not closed"),
        "{}",
        error.report()
    );
    assert!(error.report().hint.contains("closing `)`"));
    assert!(
        error
            .report()
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("Expecting ','")
    );
}

/// Rhai says of the first one that a `;` is missing, on the empty line below the script.
#[test]
fn a_bracket_that_stays_open_is_named_where_the_code_goes_on_without_it() {
    for (body, line, column) in [
        ("mean(square(prediction - target))\n\n", 2, 38),
        ("mean((prediction - target) * target\n", 2, 40),
        ("let a = [1.0, 2.0;\n    mean(prediction)\n}", 2, 22),
        ("mean(prediction target)\n}", 2, 21),
    ] {
        let source = format!("fn loss(prediction, target) {{\n    {body}");
        let error = refused(&source, BlockKind::Loss);
        let report = error.report();
        assert_eq!(error.code(), "EL-SCRIPT-029", "{source}\n{report}");
        let place = (report.line, report.column);
        assert_eq!(place, (Some(line), Some(column)), "{source}\n{report}");
    }
}

/// A script explains itself in comments. A bracket that is put behind one closes nothing.
#[test]
fn a_missing_bracket_belongs_behind_the_code_and_not_behind_a_comment() {
    for (body, line, column) in [
        // Beside the code, and on a line of its own below it.
        (
            "mean(square(prediction - target) // the mean \"square\"\n}",
            2,
            37,
        ),
        (
            "let d = scale(prediction, 2.0\n    // Then the mean.\n    mean(d)\n}",
            2,
            34,
        ),
        // At the end of the script.
        ("mean(prediction) // one number\n// The end.\n", 2, 21),
        ("mean(scale(prediction, \"//\")\r\n// \u{e4}\r\n", 2, 33),
    ] {
        let source = format!("fn loss(prediction, target) {{\n    {body}");
        let error = refused(&source, BlockKind::Loss);
        let report = error.report();
        assert_eq!(error.code(), "EL-SCRIPT-029", "{source}\n{report}");
        let place = (report.line, report.column);
        assert_eq!(place, (Some(line), Some(column)), "{source}\n{report}");
    }
}

/// `net` is one letter away from `let`, and a function returns what stands last in it.
#[test]
fn a_variable_at_the_end_of_a_script_is_no_misspelled_keyword() {
    let error = refused(
        "fn loss(prediction, target) {\n    let net = mean(prediction);\n    net\n",
        BlockKind::Loss,
    );
    assert_at(&error, "EL-SCRIPT-029", 3, "    net");
    assert_eq!(error.report().column, Some(8), "{}", error.report());
    assert!(
        error.report().what.contains("`{` before it is still open"),
        "{}",
        error.report()
    );
}

#[test]
fn a_wrong_number_of_values_is_counted() {
    let own = "fn half(x) { x * 0.5 }\nfn loss(prediction, target) {\n    \
               mean(half(prediction, target))\n}";
    for (source, line, what) in [
        (
            "fn loss(prediction, target) {\n    mean(scale(prediction))\n}",
            2,
            "`scale` takes 2 values, but was called with 1",
        ),
        (
            own,
            3,
            "the function `half` of this script takes 1 value, but was called with 2",
        ),
    ] {
        let error = loss_error(source);
        assert_eq!(error.code(), "EL-SCRIPT-030", "{}", error.report());
        assert_eq!(error.report().line, Some(line), "{}", error.report());
        assert_eq!(error.report().what, what);
    }
}

/// A user interface explains the code of an error in the language of the person, and the
/// explanation speaks of this case by its values.
#[test]
fn an_error_has_the_values_its_explanation_names() {
    let loss = |body: &str| format!("fn loss(prediction, target) {{\n    {body}\n}}");
    for (error, expected) in [
        (
            refused(
                "fn lost(prediction, target) { prediction }",
                BlockKind::Loss,
            ),
            "EL-SCRIPT-003 function=fn loss(prediction, target)",
        ),
        (
            loss_error(&loss("mean(scal(prediction - target, 2.0))")),
            "EL-SCRIPT-004 name=scal similar=scale",
        ),
        (
            loss_error(&loss("mean(entirely_unknown(prediction))")),
            "EL-SCRIPT-004 name=entirely_unknown",
        ),
        (
            refused(&loss("mean(prediction - targt)"), BlockKind::Loss),
            "EL-SCRIPT-006 name=targt similar=target",
        ),
        (
            loss_error(&loss("let m = #{mean: 1.0};\n    scalar(m.maen)")),
            "EL-SCRIPT-007 name=maen similar=mean",
        ),
        (
            loss_error(&loss("mean(scale(prediction))")),
            "EL-SCRIPT-030 expected=2 found=1 name=scale",
        ),
    ] {
        let fault = error.fault();
        let mut found = fault.code.clone();
        for (name, value) in &fault.values {
            found.push_str(&format!(" {name}={value}"));
        }
        assert_eq!(found, expected, "{}", error.report());
        for name in error.value_names() {
            assert!(fault.values.contains_key(*name), "{found} lacks {name}");
        }
    }
}

#[test]
fn a_misspelled_fn_is_named_as_such() {
    // Rhai says: Expecting ';' to terminate this statement, or names an unknown variable.
    let error = refused(
        "fm loss(prediction, target) {\n    mean(square(prediction - target))\n}",
        BlockKind::Loss,
    );
    assert_at(&error, "EL-SCRIPT-002", 1, "fm loss(prediction, target) {");
    assert_eq!(error.report().hint, "did you mean `fn`?");
}

#[test]
fn an_unknown_function_gets_a_suggestion() {
    let error =
        loss_error("fn loss(prediction, target) {\n    mean(scal(prediction - target, 2.0))\n}");
    assert_at(
        &error,
        "EL-SCRIPT-004",
        2,
        "    mean(scal(prediction - target, 2.0))",
    );
    assert_eq!(error.report().what, "there is no function `scal`");
    assert_eq!(error.report().hint, "did you mean `scale`?");
}

#[test]
fn a_tensor_where_a_number_belongs_is_named_as_such() {
    // Rhai would say: Function not found: scale (Tensor, Tensor).
    let error = loss_error("fn loss(prediction, target) {\n    mean(scale(prediction, target))\n}");
    assert_at(
        &error,
        "EL-SCRIPT-005",
        2,
        "    mean(scale(prediction, target))",
    );
    assert_eq!(
        error.report().what,
        "`scale` needs a number as its second value, but it was given a tensor"
    );
    assert!(
        error.report().hint.contains("`+ - * /`"),
        "{}",
        error.report()
    );
}

#[test]
fn text_where_a_number_belongs_is_named_without_rust_words() {
    // Rhai would say: Function not found: scale (Tensor, &str | ImmutableString | String).
    let error = loss_error("fn loss(prediction, target) {\n    mean(scale(prediction, \"2\"))\n}");
    assert_at(
        &error,
        "EL-SCRIPT-005",
        2,
        "    mean(scale(prediction, \"2\"))",
    );
    assert_eq!(
        error.report().what,
        "`scale` needs a number as its second value, but it was given text"
    );
    assert!(error.report().hint.contains("scale(tensor, number)"));
    assert!(!error.report().render(true).contains("ImmutableString"));
}

#[test]
fn a_misspelled_field_is_named_with_the_right_one() {
    let source = "fn step_all(params, lr) {\n    let result = [];\n    for p in params {\n        \
                  result.push(p.value - p.gradeint * lr);\n    }\n    result\n}";
    let mut script = instance(source, BlockKind::Optimizer);
    let mut ops = RefOps::new(0);
    let value = tensor(&mut ops, &[2], &[1.0, 2.0]);
    let params = [ParamStep {
        name: "w",
        group: ParamGroup::Weight,
        value,
        gradient: value,
    }];
    let info = StepInfo {
        step: 0,
        learning_rate: 0.1,
    };
    let mut no_second_look = |_: &mut dyn easylabs_api::Ops, _: &[easylabs_api::TensorHandle]| {
        Err::<Evaluation, _>(easylabs_api::BlockError::Unsupported {
            what: "a second look".to_owned(),
        })
    };
    assert!(
        script
            .step_all(&mut ops, &params, &info, &mut no_second_look)
            .is_err()
    );
    let error = script.last_error().expect("the error is kept");
    assert_at(
        &error,
        "EL-SCRIPT-007",
        4,
        "        result.push(p.value - p.gradeint * lr);",
    );
    assert_eq!(error.report().what, "the map has no field `gradeint`");
    assert_eq!(error.report().hint, "did you mean `gradient`?");
}

#[test]
fn nothing_from_a_misspelled_state_key_is_explained() {
    // Rhai would say: Function not found: scale ((), f64).
    let source = "fn step(param, grad, lr) {\n    let v = state(\"velocty\");\n    \
                  param - scale(v, 0.9)\n}";
    let mut script = instance(source, BlockKind::Optimizer);
    let mut ops = RefOps::new(0);
    let value = tensor(&mut ops, &[2], &[1.0, 2.0]);
    let param = ParamStep {
        name: "w",
        group: ParamGroup::Weight,
        value,
        gradient: value,
    };
    let info = StepInfo {
        step: 0,
        learning_rate: 0.1,
    };
    assert!(script.step(&mut ops, &param, &info).is_err());
    let error = script.last_error().expect("the error is kept");
    assert_at(&error, "EL-SCRIPT-005", 3, "    param - scale(v, 0.9)");
    assert!(
        error.report().what.contains("nothing (`()`)"),
        "{}",
        error.report()
    );
    assert!(
        error
            .report()
            .hint
            .contains("misspelled name in `state(...)`")
    );
}

#[test]
fn a_misspelled_variable_gets_a_suggestion() {
    let error = refused(
        "fn step(param, grad, lr) {\n    param - grd * lr\n}",
        BlockKind::Optimizer,
    );
    assert_at(&error, "EL-SCRIPT-006", 2, "    param - grd * lr");
    assert_eq!(
        error.report().what,
        "the variable `grd` is not defined here"
    );
    assert_eq!(error.report().hint, "did you mean `grad`?");
}

#[test]
fn an_endless_loop_is_stopped_with_a_place_and_a_reason() {
    let error = loss_error(
        "fn loss(prediction, target) {\n    let n = 0;\n    loop {\n        n += 1;\n    }\n}",
    );
    assert_eq!(error.code(), "EL-SCRIPT-010", "{}", error.report());
    assert!(
        error.report().what.contains("200000 operations"),
        "{}",
        error.report()
    );
    assert!(error.report().hint.contains("endless loop"));
    // Rhai replaces the position of this error with that of the outermost call, which the
    // host makes without one; so the report has no line, but names the function.
    assert!(
        error.report().what.ends_with("while `loss` ran"),
        "{}",
        error.report()
    );
}

#[test]
fn a_growing_list_is_stopped() {
    let error = loss_error(
        "fn loss(prediction, target) {\n    let a = [];\n    loop {\n        a.push(1);\n    }\n}",
    );
    assert_eq!(error.code(), "EL-SCRIPT-012", "{}", error.report());
    assert!(error.report().hint.contains("max_array_length"));
}

#[test]
fn import_is_refused_as_not_allowed() {
    let error = refused(
        "import \"other\" as other;\nfn loss(prediction, target) { prediction }",
        BlockKind::Loss,
    );
    assert_at(&error, "EL-SCRIPT-015", 1, "import \"other\" as other;");
    assert!(
        error.report().what.contains("not allowed"),
        "{}",
        error.report()
    );
}

#[test]
fn a_block_error_carries_the_position_and_the_code() {
    let source = "fn loss(prediction, target) {\n    mean(scal(prediction - target, 2.0))\n}";
    let mut script = instance(source, BlockKind::Loss);
    let mut ops = RefOps::new(0);
    let x = tensor(&mut ops, &[1], &[1.0]);
    let error = easylabs_api::Loss::loss(&mut script, &mut ops, x, x).unwrap_err();
    let text = error.to_string();
    assert!(text.starts_with("line 2, column "), "{text}");
    assert!(
        text.contains("EL-SCRIPT-004: there is no function `scal`"),
        "{text}"
    );
    assert!(
        text.contains(" 2 |     mean(scal(prediction - target, 2.0))"),
        "{text}"
    );
    assert!(text.contains("hint: did you mean `scale`?"), "{text}");
}

/// Some editors and tools of Windows put a mark of the encoding in front of a text. Nobody sees
/// it, and a script that was refused for it could not be put right.
#[test]
fn a_mark_of_the_encoding_in_front_is_no_part_of_the_script() {
    let source = "\u{feff}fn loss(prediction, target) { mean(square(prediction - target)) }";
    let mut script = instance(source, BlockKind::Loss);
    let mut ops = RefOps::new(0);
    let x = tensor(&mut ops, &[2], &[1.0, 3.0]);
    let y = tensor(&mut ops, &[2], &[1.0, 1.0]);
    let loss = easylabs_api::Loss::loss(&mut script, &mut ops, x, y).unwrap();
    assert_eq!(read(&mut ops, loss), [2.0]);

    let error = refused(
        "\u{feff}fn loss(prediction, target) { predicton }",
        BlockKind::Loss,
    );
    let line = "fn loss(prediction, target) { predicton }";
    assert_at(&error, "EL-SCRIPT-006", 1, line);
}
