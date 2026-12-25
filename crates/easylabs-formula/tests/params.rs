//! Named scalar parameters: declared in the source, stated by the graph or recipe.

mod common;

use common::{apply, assert_close, at, block, floats, layer_values, refused, rejection};
use easylabs_api::{BlockError, BlockKind, ParamKind, ParamSpec, SourceFault};
use easylabs_formula::FormulaError;
use easylabs_ir::ParamValue;
use std::collections::BTreeMap;

const LEAKY: &str = "param slope = 0.2  # The slope for negative inputs.\n\
                     relu(x) - slope * relu(-x)";

#[test]
fn a_declared_parameter_appears_in_the_description_of_the_block() {
    let block = block(LEAKY, BlockKind::Layer);
    assert_eq!(
        block.spec.params,
        [ParamSpec::optional(
            "slope",
            ParamKind::Float,
            ParamValue::Float(0.2),
            "The slope for negative inputs.",
        )]
    );

    let plain = common::block("param shift = -1.5\nx + shift", BlockKind::Layer);
    assert_eq!(plain.spec.params[0].default, Some(ParamValue::Float(-1.5)));
    assert_eq!(
        plain.spec.params[0].summary,
        "The parameter \"shift\" of the formula."
    );
}

#[test]
fn a_parameter_takes_its_default_or_the_stated_value() {
    let block = block(LEAKY, BlockKind::Layer);
    let input = [-1.0, 2.0];
    assert_close(
        &layer_values(&block, &BTreeMap::new(), &input).unwrap(),
        &[-0.2, 2.0],
    );
    assert_close(
        &layer_values(&block, &floats(&[("slope", 0.5)]), &input).unwrap(),
        &[-0.5, 2.0],
    );
    let whole = BTreeMap::from([("slope".to_owned(), ParamValue::Int(1))]);
    assert_close(&layer_values(&block, &whole, &input).unwrap(), &[-1.0, 2.0]);

    assert_eq!(
        block
            .build_layer(&floats(&[("slop", 0.5)]))
            .err()
            .unwrap()
            .code(),
        "EL-API-213"
    );
}

#[test]
fn several_parameters_are_declared_one_per_line() {
    let source = "param scale = 2\nparam shift = +1\n\n# Scale, then shift.\nscale * x + shift";
    assert_close(&apply(source, &[3.0]), &[7.0]);
    let names: Vec<String> = block(source, BlockKind::Layer)
        .spec
        .params
        .into_iter()
        .map(|param| param.name)
        .collect();
    assert_eq!(names, ["scale", "shift"]);
}

#[test]
fn a_faulty_declaration_is_refused_with_its_position() {
    let parameter = |source: &str| match refused(source, BlockKind::Layer) {
        FormulaError::Parameter {
            position,
            name,
            reason,
        } => (position, name, reason),
        other => panic!("`{source}`: expected a refused parameter, found {other}"),
    };
    assert_eq!(
        parameter("param a = 1\nparam a = 2\nx * a"),
        (at(2, 7), "a".to_owned(), "is declared twice")
    );
    let reserved = "has the name of an input, a function or a word of the language";
    for name in [
        "x",
        "pred",
        "target",
        "step",
        "total_steps",
        "lr",
        "relu",
        "sum",
        "param",
    ] {
        let source = format!("param {name} = 1\nx");
        assert_eq!(parameter(&source), (at(1, 7), name.to_owned(), reserved));
    }

    let syntax = |source: &str| {
        let error = refused(source, BlockKind::Layer);
        assert_eq!(error.code(), "EL-FORMULA-007", "`{source}`: {error}");
        (error.position(), error.to_string())
    };
    let (position, message) = syntax("param a = 1 a * x");
    assert_eq!(position, Some(at(1, 13)));
    assert_eq!(
        message,
        "line 1, column 13: a new line after the declaration of a parameter is expected here, \
         but the name \"a\" was found"
    );
    assert_eq!(syntax("param a 1\nx").0, Some(at(1, 9)));
    assert_eq!(syntax("param = 1\nx").0, Some(at(1, 7)));
    assert_eq!(syntax("param a = x\nx").0, Some(at(1, 11)));
    assert_eq!(syntax("param a = 1").0, Some(at(1, 12)));
    let (position, message) = syntax("x\nparam a = 1");
    assert_eq!(position, Some(at(2, 1)));
    assert!(
        message.contains("parameters are declared before the expression"),
        "{message}"
    );
    assert_eq!(
        refused("param a = 1000\nx * a", BlockKind::Layer).code(),
        "EL-FORMULA-006"
    );
}

#[test]
fn a_stated_value_outside_the_range_of_the_project_is_refused_when_the_block_is_built() {
    let block = block(LEAKY, BlockKind::Layer);
    let error = rejection(block.build_layer(&floats(&[("slope", -100.5)])));
    assert_eq!(error.code(), "EL-API-101");
    assert_eq!(
        error.to_string(),
        "the parameter \"slope\" is -100.5, outside the range from -100 to 100 that this \
         project allows"
    );
    assert!(block.build_layer(&floats(&[("slope", -100.0)])).is_ok());
}

#[test]
fn a_parameter_that_makes_a_divisor_too_small_is_refused_when_the_block_is_built() {
    let block = block("param scale = 2\nx / scale", BlockKind::Layer);
    assert_close(
        &layer_values(&block, &BTreeMap::new(), &[3.0]).unwrap(),
        &[1.5],
    );
    assert_eq!(
        rejection(block.build_layer(&floats(&[("scale", 0.0)]))),
        BlockError::Source {
            line: Some(2),
            column: Some(3),
            message: "the divisor is 0; this project needs a divisor that is at least 0.01 away \
                      from zero"
                .to_owned(),
            fault: Some(Box::new(
                SourceFault::new("EL-FORMULA-013")
                    .with("value", 0)
                    .with("minimum", 0.01)
            )),
        }
    );
    assert!(block.build_layer(&floats(&[("scale", -0.01)])).is_ok());

    let error = refused("param scale = 0\nx / scale", BlockKind::Layer);
    assert_eq!(error.code(), "EL-FORMULA-013");
    assert_eq!(error.position(), Some(at(2, 3)));
}
