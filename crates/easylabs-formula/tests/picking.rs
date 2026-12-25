//! `pick` and `log_softmax`: the loss of a model that chooses one of several answers,
//! written as a formula. What they compute, what they refuse, and with which words.

mod common;

use common::{
    assert_close, at, block, check_fully, deriving_ops, floats, narrow_limits, reference_ops,
    refused,
};
use easylabs_api::{
    BlockError, BlockKind, CheckSettings, GradientCheck, HostTensor, Loss, Metric, Ops, PREDICTION,
    RefOps, TARGET, TensorHandle, ValueCheck, check_block,
};
use easylabs_formula::{FormulaBlock, FormulaError, compile};
use easylabs_ir::{DType, Dim, TensorType};
use std::collections::BTreeMap;

const CROSS_ENTROPY: &str = "-mean(pick(log_softmax(pred), target))";

fn loss(source: &str) -> FormulaBlock {
    compile(source, BlockKind::Loss, &narrow_limits())
        .unwrap_or_else(|error| panic!("`{source}`: {error}"))
}

/// What the loss `source` gives for these scores and numbers of answers.
fn loss_of(
    source: &str,
    (shape, scores): (&[usize], &[f32]),
    answers: &[i64],
) -> Result<f32, BlockError> {
    let mut ops = RefOps::new(0);
    let prediction = ops.tensor_f32(shape, scores)?;
    let target = ops.tensor_i64(&shape[..shape.len() - 1], answers)?;
    let result = loss(source).loss(&mut ops, prediction, target)?;
    Ok(ops.item(result)?)
}

/// A tensor type with these named and fixed lengths.
fn tensor_type(dtype: DType, shape: &[&str]) -> TensorType {
    let length = |name: &&str| match name.parse() {
        Ok(length) => Dim::Fixed(length),
        Err(_) => Dim::Symbol((*name).to_owned()),
    };
    TensorType {
        dtype,
        shape: shape.iter().map(length).collect(),
    }
}

#[test]
fn pick_takes_the_value_with_the_number_of_the_target() {
    // Two positions of three values: the numbers 2 and 0 name 30 and 4.
    let values = [10.0, 20.0, 30.0, 4.0, 5.0, 6.0];
    let picked = loss_of("sum(pick(pred, target))", (&[2, 3], &values), &[2, 0]);
    assert_eq!(picked, Ok(34.0));
    // Two rows of two positions of two values: 1, 4, 6 and 7.
    let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let picked = loss_of(
        "sum(pick(pred, target))",
        (&[2, 2, 2], &values),
        &[0, 1, 1, 0],
    );
    assert_eq!(picked, Ok(18.0));
    // The result keeps the last axis: every value less the right one of its position. The
    // first position gives 0 and 1, the second -3 and 0; their sum is -2.
    let less = loss_of(
        "sum(pred - pick(pred, target))",
        (&[2, 2], &[1.0, 2.0, 5.0, 8.0]),
        &[0, 1],
    );
    assert_eq!(less, Ok(-2.0));
}

#[test]
fn log_softmax_gives_the_logarithm_of_each_share() {
    // The exponentials of ln 1, ln 2 and ln 5 are 1, 2 and 5 of 8.
    let scores = [0.0, 2.0f32.ln(), 5.0f32.ln()];
    for (answer, share) in [(0, 1.0 / 8.0), (1, 2.0 / 8.0), (2, 5.0f32 / 8.0)] {
        let found = loss_of(CROSS_ENTROPY, (&[1, 3], &scores), &[answer]).unwrap();
        assert_close(&[found], &[-share.ln()]);
    }
    // A shift of all scores of a position leaves the shares, and no exponential overflows.
    let shifted = loss_of(CROSS_ENTROPY, (&[1, 2], &[1000.0, 1000.0]), &[1]).unwrap();
    assert_close(&[shifted], &[std::f32::consts::LN_2]);
    // It can also be used without `pick`, against a target of shares.
    let mut ops = RefOps::new(0);
    let prediction = ops.tensor_f32(&[1, 2], &[0.0, 0.0]).unwrap();
    let target = ops.tensor_f32(&[1, 2], &[0.25, 0.75]).unwrap();
    let result = loss("-sum(target * log_softmax(pred))")
        .loss(&mut ops, prediction, target)
        .unwrap();
    assert_close(&[ops.item(result).unwrap()], &[std::f32::consts::LN_2]);
}

/// The operations of the built-in cross entropy, in its order.
fn cross_entropy_by_hand(
    ops: &mut dyn Ops,
    prediction: TensorHandle,
    target: TensorHandle,
) -> TensorHandle {
    let shares = ops.log_softmax(prediction, 1).unwrap();
    let count = ops.shape(target).unwrap()[0];
    let right = ops.reshape(target, &[count, 1]).unwrap();
    let chosen = ops.gather(shares, 1, right).unwrap();
    let mean = ops.mean(chosen).unwrap();
    ops.neg(mean).unwrap()
}

#[test]
fn the_formula_takes_the_steps_of_the_cross_entropy_bit_for_bit() {
    let scores: Vec<f32> = (0..60u8)
        .map(|place| (f32::from(place) * 1.7).sin() * 9.0)
        .collect();
    let answers: Vec<i64> = (0..12).map(|position| position * 3 % 5).collect();
    let mut ops = RefOps::new(0);
    let prediction = ops.tensor_f32(&[12, 5], &scores).unwrap();
    let target = ops.tensor_i64(&[12], &answers).unwrap();
    let formula = loss(CROSS_ENTROPY)
        .loss(&mut ops, prediction, target)
        .unwrap();
    let by_hand = cross_entropy_by_hand(&mut ops, prediction, target);
    assert_eq!(
        ops.item(formula).unwrap().to_bits(),
        ops.item(by_hand).unwrap().to_bits()
    );
}

#[test]
fn formulas_that_pick_pass_the_acceptance_check_with_their_gradient() {
    for source in [
        CROSS_ENTROPY,
        "mean(pick(pred, target))",
        "sum(square(pred - pick(pred, target)))",
        // A part of the belief is spread over all answers.
        "param smooth = 0.1\n\
         -(1 - smooth) * mean(pick(log_softmax(pred), target)) - smooth * mean(log_softmax(pred))",
        // What the model already knows counts for less.
        "-mean(square(1 - exp(pick(log_softmax(pred), target))) * pick(log_softmax(pred), target))",
    ] {
        let report = check_fully(&block(source, BlockKind::Loss))
            .unwrap_or_else(|error| panic!("`{source}` was refused: {error}"));
        assert_eq!(
            report.gradient,
            GradientCheck::Passed { points: 3 },
            "`{source}`"
        );
        assert_eq!(report.values, ValueCheck::Recomputed, "`{source}`");
    }
    let share = "mean(exp(pick(log_softmax(pred), target)))";
    let report = check_block(
        &block(share, BlockKind::Metric),
        &mut reference_ops,
        &CheckSettings::default(),
    )
    .unwrap();
    assert_eq!(report.gradient, GradientCheck::NotApplicable);
}

/// The slope of the cross entropy with respect to a score is the share of that answer, less
/// 1 for the right one, divided by the number of positions.
#[test]
fn the_gradient_flows_through_the_values_and_not_through_the_target() {
    let mut ops = deriving_ops(0).unwrap();
    // The shares of the first position are 1/8, 2/8 and 5/8, those of the second 1/3 each.
    let scores = [0.0, 2.0f32.ln(), 5.0f32.ln(), 7.0, 7.0, 7.0];
    let prediction = ops.tensor_f32(&[2, 3], &scores).unwrap();
    let prediction = ops.watch(prediction).unwrap();
    let target = ops.tensor_i64(&[2], &[2, 0]).unwrap();
    let result = loss(CROSS_ENTROPY)
        .loss(ops.as_mut(), prediction, target)
        .unwrap();
    let gradients = ops.gradients(result, &[prediction]).unwrap();
    let third = 1.0 / 3.0;
    assert_close(
        &ops.read(gradients[0]).unwrap(),
        &[
            0.125 / 2.0,
            0.25 / 2.0,
            (0.625 - 1.0) / 2.0,
            (third - 1.0) / 2.0,
            third / 2.0,
            third / 2.0,
        ],
    );
}

#[test]
fn the_example_gives_numbers_that_fit_the_last_axis() {
    let example = loss(CROSS_ENTROPY).example();
    let scores = &example.inputs[PREDICTION].tensor_type;
    let answers = &example.inputs[TARGET];
    let (last, positions) = scores.shape.split_last().unwrap();
    assert_eq!(answers.tensor_type.dtype, DType::I64);
    assert_eq!(answers.tensor_type.shape, positions);
    let Dim::Symbol(name) = last else {
        panic!("the last axis is {last}");
    };
    // From 0 up to, but not including, the length of the last axis; the check runs both ends.
    assert_eq!(answers.low, 0.0);
    assert_eq!(answers.high, example.sizes[name] as f32);

    // A formula that computes with the target is run with the example it always had.
    let before = loss("mean(square(pred - target))").example();
    assert_eq!(before.inputs[PREDICTION], before.inputs[TARGET]);
    assert_eq!(before.inputs[TARGET].tensor_type.dtype, DType::F32);
}

#[test]
fn a_number_outside_the_last_axis_is_refused_at_its_place() {
    for number in [3, -1] {
        let error = loss_of(CROSS_ENTROPY, (&[1, 3], &[0.0; 3]), &[number]).unwrap_err();
        assert_eq!(error.code(), "EL-API-106", "{error}");
        assert!(
            error.to_string().starts_with("line 1, column 7: "),
            "{error}"
        );
    }
    // The reference of the acceptance check refuses it as well.
    let prediction = HostTensor::f32(vec![1, 3], vec![0.0; 3]).unwrap();
    for number in [3, -1, i64::MAX, i64::MIN] {
        let target = HostTensor::i64(vec![1], vec![number]).unwrap();
        let error = Loss::reference(&loss(CROSS_ENTROPY), &prediction, &target)
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code(), "EL-API-106", "{error}");
        assert_eq!(
            error.to_string(),
            format!(
                "line 1, column 7: the target holds {number} at place 0, but the last axis of \
                 the values has the numbers from 0 to 2"
            )
        );
    }
}

#[test]
fn a_target_read_in_two_ways_is_refused_with_both_places() {
    let cases = [
        // The position of the target that is computed with, and that of the first pick.
        ("mean(pick(pred, target) - target)", 27, 6),
        ("mean(target) + mean(pick(pred, target))", 6, 21),
        ("mean(pick(log_softmax(target * pred), target))", 23, 6),
        (
            "sum(pick(pred - target, target) + pick(pred, target))",
            17,
            5,
        ),
        ("sum(pick(pred, target) + pick(target, target))", 31, 5),
    ];
    for (source, computed, picked) in cases {
        for kind in [BlockKind::Loss, BlockKind::Metric] {
            let error = refused(source, kind);
            assert_eq!(
                error,
                FormulaError::TargetReadTwoWays {
                    position: at(1, computed),
                    picked: at(1, picked),
                },
                "`{source}`"
            );
            assert_eq!(error.code(), "EL-FORMULA-020");
        }
    }
    assert_eq!(
        refused("mean(pick(pred, target) - target)", BlockKind::Loss).to_string(),
        "line 1, column 27: the formula computes with target here, while pick at line 1, \
         column 6 reads target as the number of the right answer; in one formula target can \
         only be one of the two: give it to pick everywhere, as in \
         -mean(pick(log_softmax(pred), target)), or leave pick out"
    );
    // Naming it in several calls of pick is one way of reading it.
    assert!(loss("mean(pick(pred, target) * pick(log_softmax(pred), target))").picks());
    assert!(!loss("mean(square(pred - target))").picks());
}

#[test]
fn pick_takes_the_target_alone_as_its_second_argument() {
    for (source, column) in [
        ("mean(pick(pred, 2))", 17),
        ("mean(pick(pred, pred))", 17),
        ("mean(pick(target, pred))", 19),
        ("mean(pick(pred, target + 1))", 24),
        ("mean(pick(pred, -target))", 17),
        ("param n = 1\nmean(pick(pred, n))", 17),
    ] {
        let error = refused(source, BlockKind::Loss);
        assert_eq!(error.code(), "EL-FORMULA-021", "`{source}`: {error}");
        assert_eq!(
            error.position().map(|position| position.column),
            Some(column),
            "`{source}`"
        );
        assert!(
            error.to_string().contains("write pick(values, target)"),
            "{error}"
        );
    }
    // Brackets around it change nothing.
    assert!(loss("mean(pick(pred, (target)))").picks());
}

#[test]
fn a_part_without_a_value_for_every_answer_is_refused() {
    let single = "a single number";
    let per_position = "one number per position, as pick gives it";
    for (source, column, function, found) in [
        (
            "mean(pred) + log_softmax(mean(pred))",
            14,
            "log_softmax",
            single,
        ),
        ("mean(pred) + log_softmax(3)", 14, "log_softmax", single),
        ("mean(pick(sum(pred), target))", 6, "pick", single),
        (
            "mean(log_softmax(pick(pred, target)))",
            6,
            "log_softmax",
            per_position,
        ),
        (
            "mean(pick(2 * pick(pred, target), target))",
            6,
            "pick",
            per_position,
        ),
    ] {
        let error = refused(source, BlockKind::Metric);
        assert_eq!(
            error,
            FormulaError::NoLastAxis {
                position: at(1, column),
                function,
                found,
            },
            "`{source}`"
        );
        assert_eq!(error.code(), "EL-FORMULA-022");
    }
}

#[test]
fn a_loss_that_picks_is_still_one_number() {
    let error = refused("-pick(log_softmax(pred), target)", BlockKind::Loss);
    assert_eq!(error.code(), "EL-FORMULA-016", "{error}");
    let error = refused("pick(pred)", BlockKind::Loss);
    assert_eq!(
        error.to_string(),
        "line 1, column 1: the function \"pick\" takes 2 arguments, but the call gives 1"
    );
    // The target alone says nothing about the model.
    let error = refused("mean(pick(target, target))", BlockKind::Loss);
    assert_eq!(error.code(), "EL-FORMULA-020", "{error}");
}

#[test]
fn the_two_functions_are_for_losses_and_metrics() {
    for (source, function, column) in [
        ("log_softmax(x)", "log_softmax", 1),
        ("x + pick(x, x)", "pick", 5),
    ] {
        let error = refused(source, BlockKind::Layer);
        assert_eq!(
            error,
            FormulaError::OnlyInComparisons {
                position: at(1, column),
                function,
                kind: BlockKind::Layer,
            }
        );
        assert_eq!(error.code(), "EL-FORMULA-023");
    }
    assert_eq!(
        refused("lr * log_softmax(step)", BlockKind::Schedule).to_string(),
        "line 1, column 6: \"log_softmax\" is a function for a loss or metric, which compares \
         a prediction with the right answer; a formula for a schedule cannot use it"
    );
    // Without a call it is a name like any other that is not known.
    assert_eq!(
        refused("x + pick", BlockKind::Layer).code(),
        "EL-FORMULA-008"
    );
    // The list of functions names them where they exist.
    let error = refused("mean(softmax(pred))", BlockKind::Loss).to_string();
    assert!(
        error.ends_with("min, max, mean, sum, log_softmax, pick"),
        "{error}"
    );
}

/// Formulas written before there were these functions may call a parameter `pick`.
#[test]
fn a_parameter_called_like_one_of_the_functions_keeps_its_meaning() {
    let source = "param pick = 2\nparam log_softmax = 3\nmean(pick * pred + log_softmax)";
    let block = block(source, BlockKind::Metric);
    let mut ops = RefOps::new(0);
    let prediction = ops.tensor_f32(&[2], &[1.0, 3.0]).unwrap();
    let mut metric = block
        .build_metric(&floats(&[("log_softmax", 5.0)]))
        .unwrap();
    // 2 * 1 + 5 and 2 * 3 + 5: 7 and 11.
    let result = metric.measure(&mut ops, prediction, prediction).unwrap();
    assert_eq!(ops.item(result), Ok(9.0));

    let layer = common::layer_values(
        &common::block("param pick = 2\nx * pick", BlockKind::Layer),
        &BTreeMap::new(),
        &[1.5],
    );
    assert_eq!(layer, Ok(vec![3.0]));
    // There the function is out of reach.
    let error = refused("param pick = 2\nmean(pick(pred, target))", BlockKind::Loss);
    assert_eq!(error.code(), "EL-FORMULA-007", "{error}");
}

#[test]
fn a_loss_that_picks_is_wired_to_numbers_of_answers_only() {
    let loss = loss(CROSS_ENTROPY);
    let accepts = |prediction: &TensorType, target: &TensorType| {
        let accepted = Loss::accepts(&loss, prediction, target);
        accepted.map_err(|error| (error.code(), error.to_string()))
    };
    let scores = tensor_type(DType::F32, &["batch", "seq", "50"]);
    let answers = tensor_type(DType::I64, &["batch", "seq"]);
    assert_eq!(accepts(&scores, &answers), Ok(()));
    assert_eq!(
        accepts(&scores, &scores),
        Err((
            "EL-API-103",
            "the input \"target\" holds f32 values, but pick(values, target) needs the number \
             of the right answer at every position, as i64 values; to compute with the values \
             of the target, leave pick out"
                .to_owned()
        ))
    );
    assert_eq!(
        accepts(&scores, &tensor_type(DType::I64, &["batch"])),
        Err((
            "EL-API-103",
            "the input \"target\" has the shape [batch], but pick(values, target) needs one \
             number for every position of the prediction: its shape [batch, seq, 50] without \
             the last axis"
                .to_owned()
        ))
    );
    let (code, _) = accepts(&answers, &answers).unwrap_err();
    assert_eq!(code, "EL-API-103");
    let number = tensor_type(DType::F32, &[]);
    let (code, message) = accepts(&number, &answers).unwrap_err();
    assert_eq!(code, "EL-API-103");
    assert!(message.contains("is a single number"), "{message}");

    // Values of every position beside the one that is picked fit it.
    let centered = compile(
        "mean(square(pred - pick(pred, target)))",
        BlockKind::Metric,
        &narrow_limits(),
    )
    .unwrap();
    assert_eq!(Metric::accepts(&centered, &scores, &answers), Ok(()));
}

#[test]
fn a_loss_that_computes_with_token_numbers_says_how_to_read_them() {
    let loss = loss("mean(square(pred - target))");
    let scores = tensor_type(DType::F32, &["batch", "seq", "50"]);
    let answers = tensor_type(DType::I64, &["batch", "seq"]);
    assert_eq!(
        Loss::accepts(&loss, &scores, &answers)
            .unwrap_err()
            .to_string(),
        "the input \"target\" holds i64 values, a formula computes with f32 values; the target \
         is the number of the right answer at every position, such as the next token: read it \
         with pick(values, target), as in -mean(pick(log_softmax(pred), target))"
    );
    // Whole numbers in another shape are not numbers of answers; the advice would mislead.
    let whole = tensor_type(DType::I64, &["batch", "seq", "50"]);
    assert_eq!(
        Loss::accepts(&loss, &scores, &whole)
            .unwrap_err()
            .to_string(),
        "the input \"target\" holds i64 values, a formula computes with f32 values"
    );
    // log_softmax needs an axis, here only the types tell.
    let number = tensor_type(DType::F32, &[]);
    let distribution = compile(
        "-mean(target * log_softmax(pred))",
        BlockKind::Loss,
        &narrow_limits(),
    )
    .unwrap();
    let error = Loss::accepts(&distribution, &number, &number).unwrap_err();
    assert_eq!(error.code(), "EL-API-106", "{error}");
    assert!(
        error.to_string().starts_with("line 1, column 16: "),
        "{error}"
    );
}

/// The reference follows the values a formula is given to the ends of the range of `f32`:
/// scores far apart, nearly equal ones and very small ones.
#[test]
fn the_reference_holds_the_result_for_extreme_scores() {
    let lines: [[f32; 3]; 6] = [
        [1.0e30, 0.0, -1.0e30],
        [1000.0, 1000.0_f32.next_up(), 999.0],
        [1.0e-30, -1.0e-30, 0.0],
        [0.0, -200.0, -1.0e6],
        [88.0, 0.0, -88.0],
        [50.0, 0.0, 0.0],
    ];
    for line in lines {
        for answer in 0..3 {
            let found = f64::from(loss_of(CROSS_ENTROPY, (&[1, 3], &line), &[answer]).unwrap());
            let prediction = HostTensor::f32(vec![1, 3], line.to_vec()).unwrap();
            let target = HostTensor::i64(vec![1], vec![answer]).unwrap();
            let expected = Loss::reference(&loss(CROSS_ENTROPY), &prediction, &target)
                .unwrap()
                .unwrap_or_else(|error| panic!("{line:?} at {answer}: {error}"));
            let off = (found - expected.values[0]).abs();
            assert!(
                off <= expected.allowance[0],
                "{line:?} at {answer}: {found:e} is off by {off:e}, allowed is {:e}",
                expected.allowance[0]
            );
        }
    }
}
