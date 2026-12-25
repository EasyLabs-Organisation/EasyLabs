//! The four kinds of block a formula can be: layer, loss, metric and schedule.

mod common;

use common::{
    assert_close, at, block, check_fully, floats, layer_values, narrow_limits, rates,
    reference_ops, refused,
};
use easylabs_api::{
    BlockError, BlockKind, CheckError, CheckSettings, Forward, GradientCheck, InputSource, Layer,
    Loss, Metric, Ops, PortTypes, RefOps, Schedule, SchedulePoint, Source, SourceFault, Tensors,
    check_block,
};
use easylabs_formula::{FormulaError, compile};
use easylabs_ir::{DType, Dim, TensorType};
use std::collections::BTreeMap;

const MEAN_SQUARED_ERROR: &str = "mean(square(pred - target))";

fn tensor_type(dtype: DType, shape: &[Dim]) -> TensorType {
    TensorType {
        dtype,
        shape: shape.to_vec(),
    }
}

fn batch_of(width: usize) -> Vec<Dim> {
    vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(width)]
}

#[test]
fn a_loss_formula_computes_the_mean_squared_error() {
    let block = block(MEAN_SQUARED_ERROR, BlockKind::Loss);
    assert_eq!(block.spec.kind, BlockKind::Loss);
    assert_eq!(
        block.spec.source,
        Source::Formula(MEAN_SQUARED_ERROR.to_owned())
    );
    assert!(block.spec.inputs.is_empty() && block.spec.outputs.is_empty());

    let mut ops = RefOps::new(0);
    let prediction = ops.tensor_f32(&[2, 2], &[1.0, 2.0, 3.0, 4.0]).unwrap();
    let target = ops.tensor_f32(&[2, 2], &[0.0, 2.0, 5.0, 4.0]).unwrap();
    let mut loss = block.build_loss(&BTreeMap::new()).unwrap();
    let result = loss.loss(&mut ops, prediction, target).unwrap();
    assert_eq!(ops.shape(result).unwrap(), Vec::<usize>::new());
    assert_close(&ops.read(result).unwrap(), &[1.25]);
}

#[test]
fn a_loss_formula_passes_the_acceptance_check_with_its_gradient() {
    let report = check_fully(&block(MEAN_SQUARED_ERROR, BlockKind::Loss)).unwrap();
    assert_eq!(report.kind, BlockKind::Loss);
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
}

#[test]
fn a_loss_has_to_be_one_number_that_depends_on_the_prediction() {
    let error = refused(" square(pred - target)", BlockKind::Loss);
    assert_eq!(
        error,
        FormulaError::NotOneNumber {
            position: at(1, 2),
            kind: BlockKind::Loss,
        }
    );
    assert_eq!(
        error.to_string(),
        "line 1, column 2: a loss is a single number, but this formula gives one number per \
         element; put it inside mean(...) or sum(...)"
    );
    assert_eq!(
        refused("mean(pred) + pred", BlockKind::Metric).code(),
        "EL-FORMULA-016"
    );
    assert_eq!(
        refused("mean(square(target))", BlockKind::Loss),
        FormulaError::MissingInput {
            kind: BlockKind::Loss,
            input: "pred",
        }
    );
    assert_eq!(
        refused("1", BlockKind::Metric).to_string(),
        "a formula for a metric has to use the input \"pred\""
    );
}

#[test]
fn a_loss_checks_the_types_it_is_wired_to() {
    let loss = compile(MEAN_SQUARED_ERROR, BlockKind::Loss, &narrow_limits()).unwrap();
    let floats = tensor_type(DType::F32, &batch_of(4));
    let accepts =
        |prediction: &TensorType, target: &TensorType| Loss::accepts(&loss, prediction, target);
    assert_eq!(accepts(&floats, &floats), Ok(()));
    assert_eq!(
        accepts(&floats, &tensor_type(DType::F32, &[Dim::Fixed(1)])),
        Ok(())
    );

    let whole = tensor_type(DType::I64, &batch_of(4));
    let error = accepts(&whole, &floats).unwrap_err();
    assert_eq!(error.code(), "EL-API-103");
    assert_eq!(
        error.to_string(),
        "the input \"prediction\" holds i64 values, a formula computes with f32 values"
    );
    assert_eq!(
        accepts(&floats, &whole).unwrap_err().to_string(),
        "the input \"target\" holds i64 values, a formula computes with f32 values"
    );
    let narrower = tensor_type(DType::F32, &batch_of(3));
    assert_eq!(
        accepts(&floats, &narrower).unwrap_err().code(),
        "EL-API-121"
    );

    let unsupervised = compile("mean(square(pred))", BlockKind::Loss, &narrow_limits()).unwrap();
    assert_eq!(Loss::accepts(&unsupervised, &floats, &whole), Ok(()));
}

#[test]
fn a_fault_while_a_formula_runs_names_the_place_in_the_source() {
    let block = block("mean(\n  pred - target)", BlockKind::Loss);
    let mut ops = RefOps::new(0);
    let prediction = ops.tensor_f32(&[2], &[1.0, 2.0]).unwrap();
    let target = ops.tensor_f32(&[3], &[1.0, 2.0, 3.0]).unwrap();
    let mut loss = block.build_loss(&BTreeMap::new()).unwrap();
    match loss.loss(&mut ops, prediction, target).unwrap_err() {
        BlockError::Source {
            line,
            column,
            message,
            ..
        } => {
            assert_eq!((line, column), (Some(2), Some(8)));
            assert!(message.starts_with("sub: "), "{message}");
        }
        other => panic!("expected a fault with a position, found {other}"),
    }
}

#[test]
fn a_metric_formula_measures_and_passes_the_acceptance_check() {
    let block = block("mean(abs(pred - target))", BlockKind::Metric);
    let mut ops = RefOps::new(0);
    let prediction = ops.tensor_f32(&[3], &[1.0, 2.0, 3.0]).unwrap();
    let target = ops.tensor_f32(&[3], &[2.0, 2.0, 0.0]).unwrap();
    let mut metric = block.build_metric(&BTreeMap::new()).unwrap();
    let result = metric.measure(&mut ops, prediction, target).unwrap();
    assert_close(&ops.read(result).unwrap(), &[4.0 / 3.0]);

    let report = check_block(&block, &mut reference_ops, &CheckSettings::default()).unwrap();
    assert_eq!(report.gradient, GradientCheck::NotApplicable);
}

#[test]
fn a_layer_formula_is_a_node_with_one_input_and_one_output_of_the_same_type() {
    let block = block("x + 0.2 * tanh(x)", BlockKind::Layer);
    let inputs: Vec<_> = block
        .spec
        .inputs
        .iter()
        .map(|input| (input.name.as_str(), input.source))
        .collect();
    assert_eq!(inputs, [("x", InputSource::Node)]);
    let outputs: Vec<&str> = block
        .spec
        .outputs
        .iter()
        .map(|output| output.name.as_str())
        .collect();
    assert_eq!(outputs, ["out"]);

    let layer = block.build_layer(&BTreeMap::new()).unwrap();
    let floats = tensor_type(DType::F32, &batch_of(8));
    let types = PortTypes::from([("x".to_owned(), floats.clone())]);
    assert_eq!(
        layer.infer(&types).unwrap(),
        PortTypes::from([("out".to_owned(), floats)])
    );
    assert_eq!(layer.declare_params(&types).unwrap(), Vec::new());

    let whole = PortTypes::from([("x".to_owned(), tensor_type(DType::I64, &batch_of(8)))]);
    assert_eq!(layer.infer(&whole).unwrap_err().code(), "EL-API-103");
    assert_eq!(
        layer.infer(&PortTypes::new()).unwrap_err().code(),
        "EL-API-102"
    );
}

#[test]
fn a_schedule_formula_gives_the_learning_rate_of_every_step() {
    let constant = block("lr", BlockKind::Schedule);
    let stated = floats(&[("lr", 0.25)]);
    assert_close(&rates(&constant, &stated, 3).unwrap(), &[0.25, 0.25, 0.25]);

    let warmup = block(
        "param warmup = 4  # The number of steps until the full rate is reached.\n\
         lr * min(1, (step + 1) / warmup)",
        BlockKind::Schedule,
    );
    let half = floats(&[("lr", 0.5)]);
    assert_close(
        &rates(&warmup, &half, 6).unwrap(),
        &[0.125, 0.25, 0.375, 0.5, 0.5, 0.5],
    );

    let decay = block("lr * (1 - step / total_steps)", BlockKind::Schedule);
    assert_close(
        &rates(&decay, &half, 4).unwrap(),
        &[0.5, 0.375, 0.25, 0.125],
    );

    let fixed = block("0.001", BlockKind::Schedule);
    assert!(fixed.spec.params.is_empty());
    assert_close(
        &rates(&fixed, &BTreeMap::new(), 2).unwrap(),
        &[0.001, 0.001],
    );
}

#[test]
fn a_learning_rate_an_f32_would_change_by_more_than_a_rounding_is_refused() {
    let rate = block("lr", BlockKind::Schedule);
    let exact = 2f64.powi(-149);
    assert_eq!(
        rates(&rate, &floats(&[("lr", exact)]), 1).unwrap(),
        [2f32.powi(-149)]
    );
    let smallest_normal = f64::from(f32::MIN_POSITIVE);
    assert_eq!(
        rates(&rate, &floats(&[("lr", smallest_normal)]), 1).unwrap(),
        [f32::MIN_POSITIVE]
    );
    // Below the normal range and not exact: the f32 would not be 0, but lose digits.
    let error = rates(&rate, &floats(&[("lr", 1e-40)]), 1).unwrap_err();
    assert_eq!(
        error,
        BlockError::Source {
            line: Some(1),
            column: Some(1),
            message: "this part of the formula gives a number too close to zero for an f32, \
                      which would lose digits or become 0"
                .to_owned(),
            fault: None,
        },
    );
    // So small that the f32 would be 0: refused as a number that vanishes.
    for tiny in [1e-300, -1e-300] {
        let error = rates(&rate, &floats(&[("lr", tiny)]), 1).unwrap_err();
        let BlockError::Source {
            line: Some(1),
            column: Some(1),
            message,
            ..
        } = &error
        else {
            panic!("{tiny}: {error:?}");
        };
        assert!(
            message.contains(&format!("{tiny:e}"))
                && message.contains("which is not 0 but becomes 0 as an f32"),
            "{tiny}: {message}"
        );
    }
    // The same rules hold where a number meets a tensor: one that loses digits is refused
    // when the layer computes, at its place in the source.
    let scaled = block("param s = 1\nx * s", BlockKind::Layer);
    let error = layer_values(&scaled, &floats(&[("s", 1e-40)]), &[1.0]).unwrap_err();
    assert_eq!(error.code(), "EL-API-106", "{error}");
    assert!(
        error.to_string().starts_with("line 2, column 3: ")
            && error.to_string().contains("too close to zero for an f32"),
        "{error}"
    );
    // One that becomes 0 is already refused when the layer is built with that value, at
    // the same place.
    let Err(error) = scaled.build_layer(&floats(&[("s", 1e-300)])) else {
        panic!("a layer that scales by 1e-300 was built");
    };
    assert!(
        error.to_string().contains("line 2, column 3")
            && error
                .to_string()
                .contains("which is not 0 but becomes 0 as an f32"),
        "{error}"
    );
}

#[test]
fn a_schedule_is_given_step_counts_up_to_the_largest_one() {
    let mut schedule =
        compile("step / total_steps", BlockKind::Schedule, &narrow_limits()).unwrap();
    let largest = SchedulePoint::MAX_COUNT;
    let mut ops = RefOps::new(0);
    let at = |step, total_steps| SchedulePoint { step, total_steps };
    // A count the formula reads is computed with up to 2^53, which f64 holds exactly.
    let exact = 1 << 53;
    assert_eq!(schedule.learning_rate(&mut ops, &at(exact, exact)), Ok(1.0));
    // Beyond it, up to the largest count, the formula refuses a count it reads, rather than
    // compute with a count that is not exact.
    for point in [
        at(exact + 1, exact + 1),
        at(largest, largest),
        at(1, largest),
    ] {
        let error = schedule.learning_rate(&mut ops, &point).unwrap_err();
        assert_eq!(error.code(), "EL-API-104", "{error}");
        assert!(
            error.to_string().contains("holds exactly"),
            "{point:?}: {error}"
        );
    }
    // A count the formula does not read is given up to the largest one.
    let mut constant = block("lr", BlockKind::Schedule)
        .build_schedule(&floats(&[("lr", 0.5)]))
        .unwrap();
    assert_eq!(
        constant.learning_rate(&mut ops, &at(largest, largest)),
        Ok(0.5)
    );
    for point in [
        at(largest + 1, largest),
        at(0, largest + 1),
        at(u64::MAX, u64::MAX),
    ] {
        let error = schedule.learning_rate(&mut ops, &point).unwrap_err();
        assert_eq!(error.code(), "EL-API-104", "{error}");
        assert!(error.to_string().contains("9223372036854775807"), "{error}");
    }
}

#[test]
fn a_schedule_formula_passes_the_acceptance_check() {
    let warmup = block(
        "param warmup = 4\nlr * min(1, (step + 1) / warmup)",
        BlockKind::Schedule,
    );
    let report = check_block(&warmup, &mut reference_ops, &CheckSettings::default()).unwrap();
    assert_eq!(report.kind, BlockKind::Schedule);
    assert_eq!(report.gradient, GradientCheck::NotApplicable);
}

#[test]
fn the_base_learning_rate_is_a_parameter_the_recipe_has_to_state() {
    let block = block("lr * 0.5", BlockKind::Schedule);
    let names: Vec<&str> = block
        .spec
        .params
        .iter()
        .map(|param| param.name.as_str())
        .collect();
    assert_eq!(names, ["lr"]);
    assert_eq!(block.spec.params[0].default, None);
    assert_eq!(
        block.build_schedule(&BTreeMap::new()).err().unwrap().code(),
        "EL-API-214"
    );

    let mut unbound = compile("lr * 0.5", BlockKind::Schedule, &narrow_limits()).unwrap();
    let point = SchedulePoint {
        step: 0,
        total_steps: 1,
    };
    let error = unbound
        .learning_rate(&mut RefOps::new(0), &point)
        .unwrap_err();
    assert_eq!(error.code(), "EL-API-101");
    assert_eq!(
        error.to_string(),
        "the parameter \"lr\" has no value; build the block with its parameters first"
    );
}

#[test]
fn a_schedule_that_divides_by_zero_at_some_step_is_refused_by_the_acceptance_check() {
    let block = block("lr / step", BlockKind::Schedule);
    let error = check_block(&block, &mut reference_ops, &CheckSettings::default()).unwrap_err();
    assert_eq!(error.code(), "EL-API-307");
    match error {
        CheckError::Block { source, .. } => {
            assert_eq!(
                source,
                BlockError::Source {
                    line: Some(1),
                    column: Some(4),
                    message: "the divisor is 0; this project needs a divisor that is at least \
                              0.01 away from zero"
                        .to_owned(),
                    fault: Some(Box::new(
                        SourceFault::new("EL-FORMULA-013")
                            .with("value", 0)
                            .with("minimum", 0.01)
                    )),
                }
            );
        }
        other => panic!("expected the fault of the block, found {other}"),
    }
}

#[test]
fn a_formula_of_one_kind_cannot_be_used_as_another() {
    let mut loss = compile(MEAN_SQUARED_ERROR, BlockKind::Loss, &narrow_limits()).unwrap();
    assert_eq!(loss.kind(), BlockKind::Loss);
    assert_eq!(loss.source(), MEAN_SQUARED_ERROR);

    let mut ops = RefOps::new(0);
    let x = ops.tensor_f32(&[1], &[1.0]).unwrap();
    let inputs = Tensors::one("x", x);
    let call = Forward {
        inputs: &inputs,
        params: &Tensors::new(),
        training: false,
    };
    let error = Layer::forward(&mut loss, &mut ops, &call).unwrap_err();
    assert_eq!(error.code(), "EL-API-104");
    assert_eq!(
        error.to_string(),
        "this formula describes a loss and cannot be used as a layer"
    );
    let point = SchedulePoint {
        step: 0,
        total_steps: 1,
    };
    assert_eq!(
        loss.learning_rate(&mut ops, &point).unwrap_err().code(),
        "EL-API-104"
    );
    assert_eq!(
        loss.measure(&mut ops, x, x).unwrap_err().code(),
        "EL-API-104"
    );

    let mut layer = compile("x", BlockKind::Layer, &narrow_limits()).unwrap();
    assert_eq!(layer.loss(&mut ops, x, x).unwrap_err().code(), "EL-API-104");
}

#[test]
fn shapes_are_checked_where_the_formula_combines_them() {
    let fixed = |lengths: &[usize]| {
        let shape: Vec<Dim> = lengths.iter().map(|length| Dim::Fixed(*length)).collect();
        tensor_type(DType::F32, &shape)
    };
    // Each mean is a single number: the subtraction never sees lengths 2 and 3.
    let means = compile(
        "mean(pred) - mean(target)",
        BlockKind::Loss,
        &narrow_limits(),
    )
    .unwrap();
    assert_eq!(Loss::accepts(&means, &fixed(&[2]), &fixed(&[3])), Ok(()));

    // [2, 1] against [2] would compare every prediction with every target: four squares
    // instead of two.
    let loss = compile(MEAN_SQUARED_ERROR, BlockKind::Loss, &narrow_limits()).unwrap();
    let error = Loss::accepts(&loss, &fixed(&[2, 1]), &fixed(&[2])).unwrap_err();
    assert_eq!(error.code(), "EL-API-106", "{error}");
    assert!(
        error.to_string().contains("[2, 1]") && error.to_string().contains("[2, 2]"),
        "{error}"
    );
    // Lengths that fit no rule are still refused as before.
    assert_eq!(
        Loss::accepts(&loss, &fixed(&[2]), &fixed(&[3]))
            .unwrap_err()
            .code(),
        "EL-API-121"
    );
    // A single number against a tensor, and a row against every row, stay allowed.
    assert_eq!(Loss::accepts(&loss, &fixed(&[2, 4]), &fixed(&[4])), Ok(()));
    assert_eq!(Loss::accepts(&loss, &fixed(&[2, 4]), &fixed(&[])), Ok(()));
}
