//! Whether the trainable tensors a script declares follow the rules for its other numbers:
//! how large they may be, and how a start value becomes an `f32`.

mod common;

use common::*;
use easylabs_api::{BlockKind, BlockSpec, Init, InputSpec, Layer, OutputSpec, Params, PortTypes};
use easylabs_ir::Dim;
use easylabs_script::{ScriptError, ScriptInstance, ScriptLimits, compile};
use std::collections::BTreeMap;

/// A layer that returns twice its input and declares the trainable tensors `params`.
fn layer(params: &str) -> String {
    format!(
        "fn infer(inputs) {{ #{{ out: inputs.x }} }}\n\
         fn params(inputs) {{ [{params}] }}\n\
         fn forward(inputs, params) {{ #{{ out: inputs.x * 2.0 }} }}"
    )
}

/// The entry of `params` for a tensor of this shape filled with ones.
fn ones(name: &str, shape: &str) -> String {
    format!("#{{ name: \"{name}\", shape: {shape}, init: \"constant\", value: 1.0 }}")
}

/// The input of the layer.
fn types() -> PortTypes {
    BTreeMap::from([("x".to_owned(), floats(&[Dim::Fixed(4)]))])
}

/// Limits that allow 1000 values.
fn thousand() -> ScriptLimits {
    ScriptLimits {
        max_tensor_values: 1_000,
        ..limits()
    }
}

/// The layer that declares `params`, under limits that allow 1000 values.
fn small_instance(params: &str) -> ScriptInstance {
    compile(&layer(params), BlockKind::Layer, &thousand())
        .expect("the script compiles")
        .instance(&Params::default())
        .expect("the instance starts")
}

/// The error `params` is refused with under limits that allow 1000 values.
fn refusal(params: &str) -> ScriptError {
    let instance = small_instance(params);
    match instance.declare_params(&types()) {
        Ok(decls) => panic!("{params} was accepted: {} tensors", decls.len()),
        Err(_) => instance.last_error().expect("the error is kept"),
    }
}

#[test]
fn declared_tensors_together_are_held_to_the_limit_for_values() {
    // The largest tensors that fit.
    let fits = [ones("a", "[20, 30]"), ones("b", "[400]")].join(", ");
    let instance = small_instance(&fits);
    assert_eq!(
        instance.declare_params(&types()).expect("1000 fit").len(),
        2
    );
    // A tensor without values counts nothing, whatever its other lengths are.
    let empty = ones("a", "[4000000000, 4000000000, 4000000000, 0]");
    let instance = small_instance(&empty);
    assert!(instance.declare_params(&types()).is_ok());

    for (params, name) in [
        (ones("a", "[1001]"), "`a`"),
        (
            [ones("a", "[20, 30]"), ones("b", "[401]")].join(", "),
            "`b`",
        ),
        // 2^64 and more cannot be counted.
        (ones("a", "[4294967296, 4294967296]"), "`a`"),
    ] {
        let error = refusal(&params);
        let report = error.report();
        assert_eq!(error.code(), "EL-SCRIPT-013", "{params}: {report}");
        assert!(report.what.contains(name), "{params}: {report}");
        assert!(report.what.contains("1000"), "{params}: {report}");
        assert!(
            report.hint.contains("max_tensor_values"),
            "{params}: {report}"
        );
    }
}

/// The acceptance check fills the tensors a layer declares, at every probe point and for
/// every step it measures, so it has to meet the limit before that.
#[test]
fn the_acceptance_check_refuses_a_layer_that_declares_too_much() {
    let case = example(
        &[(
            "x",
            input(floats(&[named("batch"), Dim::Fixed(2)]), -1.0, 1.0),
        )],
        &[],
    );
    let mut spec = BlockSpec::native(
        "script.large",
        BlockKind::Layer,
        "Large",
        "A layer with a large tensor.",
    );
    spec.inputs = vec![InputSpec::wired("x", "The values.")];
    spec.outputs = vec![OutputSpec::new("out", "The doubled values.")];
    let source = layer(&ones("w", "[5000]"));
    let block = compile(&source, BlockKind::Layer, &thousand())
        .expect("the script compiles")
        .into_block(spec, case)
        .expect("the script makes a block");
    let error = check(&block).expect_err("1000 values are allowed");
    assert!(error.to_string().contains("EL-SCRIPT-013"), "{error}");
}

#[test]
fn a_start_value_an_f32_cannot_hold_is_refused() {
    // 1e-50 would become 0, 1e39 infinity and 16777217 the whole number before it.
    for (init, field, value) in [
        ("constant", "value", "1e-50"),
        ("constant", "value", "1e39"),
        ("constant", "value", "16777217"),
        ("uniform", "bound", "1e-50"),
        ("normal", "deviation", "1e39"),
    ] {
        let params = format!("#{{ name: \"w\", shape: [4], init: \"{init}\", {field}: {value} }}");
        let error = refusal(&params);
        let report = error.report();
        assert_eq!(error.code(), "EL-SCRIPT-022", "{params}: {report}");
        assert!(report.what.contains(field), "{params}: {report}");
        assert!(report.what.contains("entry 0"), "{params}: {report}");
    }
}

#[test]
fn a_start_value_is_rounded_like_every_other_number() {
    for (value, expected) in [
        ("0.1", 0.1_f32),
        ("-2", -2.0),
        ("16777216", 16_777_216.0),
        ("3.0e38", 3.0e38),
    ] {
        let params = format!("#{{ name: \"w\", shape: [4], init: \"constant\", value: {value} }}");
        let decls = small_instance(&params).declare_params(&types());
        let decls = decls.unwrap_or_else(|error| panic!("{value}: {error}"));
        assert_eq!(decls[0].init, Init::Constant(expected), "{value}");
    }
}
