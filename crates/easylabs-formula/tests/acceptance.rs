//! A formula goes through the same acceptance check as every other block: one that gives
//! values that are not finite, or whose gradient does not hold, is refused when it is
//! checked, not while a model trains.

mod common;

use common::{block, block_within, check_fully, deriving_ops, limits_of, reference_ops};
use easylabs_api::{
    BlockKind, CheckError, CheckSettings, ExampleInput, GradientCheck, PREDICTION, Registry,
    TARGET, ValueCheck, check_block,
};
use easylabs_ir::{BlockId, ParamValue, SafetyProfile};

#[test]
fn a_formula_that_is_not_finite_on_ordinary_inputs_is_refused() {
    for source in [
        "log(x)",
        "sqrt(x)",
        "exp(100 * x)",
        "x * exp(square(10 * x))",
    ] {
        let error = check_fully(&block(source, BlockKind::Layer)).unwrap_err();
        assert_eq!(error.code(), "EL-API-304", "`{source}`: {error}");
    }
    let error = check_fully(&block("mean(log(pred))", BlockKind::Loss)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the block \"test.formula\" gives a value that is not finite: the output \"result\""
    );
    let reference = check_block(
        &block("log(x)", BlockKind::Layer),
        &mut reference_ops,
        &CheckSettings::default(),
    );
    assert_eq!(reference.unwrap_err().code(), "EL-API-304");
}

#[test]
fn a_formula_whose_derived_slope_does_not_hold_is_refused() {
    // The sum with 100 keeps about seven digits of `x / 10000`: the result moves in steps
    // of about 0.08. Around a probe point it does not move at all, while the slope that
    // is derived from the formula is 1 for every element.
    let learning = limits_of(SafetyProfile::Learning);
    let block = block_within(
        "(x / 10000 + 100 - 100) * 10000",
        BlockKind::Layer,
        &learning,
    );
    match check_fully(&block).unwrap_err() {
        CheckError::Gradient {
            variable, measured, ..
        } => {
            assert_eq!(variable, "the input \"x\"");
            assert_eq!(measured, 0.0);
        }
        other => panic!("expected a refused gradient, found {other}"),
    }
}

#[test]
fn a_kink_where_a_check_could_probe_does_not_refuse_a_valid_formula() {
    // A check that always probes at the same points refuses a valid formula whose kink lies
    // at one of them; this check draws its points.
    for source in [
        "relu(x - 0.4)",
        "abs(x + 0.6)",
        "max(x, 1.6)",
        "min(x, -1.25) + relu(x + 2.1)",
    ] {
        let report = check_fully(&block(source, BlockKind::Layer))
            .unwrap_or_else(|error| panic!("`{source}` was refused: {error}"));
        assert_eq!(
            report.gradient,
            GradientCheck::Passed { points: 3 },
            "{source}"
        );
    }
}

#[test]
fn the_example_of_a_block_can_be_fitted_to_the_inputs_the_formula_is_meant_for() {
    let mut cross_entropy = block("-mean(target * log(pred))", BlockKind::Loss);
    assert_eq!(
        check_fully(&cross_entropy).unwrap_err().code(),
        "EL-API-304"
    );

    for name in [PREDICTION, TARGET] {
        let shares = cross_entropy.example.inputs.get_mut(name).unwrap();
        *shares = ExampleInput {
            low: 0.1,
            high: 0.9,
            ..shares.clone()
        };
    }
    let report = check_fully(&cross_entropy).unwrap();
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
}

#[test]
fn the_example_states_what_the_check_of_each_kind_needs() {
    let layer = block("x", BlockKind::Layer);
    assert_eq!(layer.example.inputs.keys().collect::<Vec<_>>(), ["x"]);

    let loss = block("mean(pred - target)", BlockKind::Loss);
    assert_eq!(
        loss.example.inputs.keys().collect::<Vec<_>>(),
        [PREDICTION, TARGET]
    );

    let schedule = block(
        "param floor = 0.5\nlr * max(floor, 1 - step / total_steps)",
        BlockKind::Schedule,
    );
    assert!(schedule.example.inputs.is_empty());
    assert!(schedule.example.steps > 1);
    assert_eq!(
        schedule.example.params.keys().collect::<Vec<_>>(),
        ["lr"],
        "the example states only what has no default"
    );
    assert!(matches!(
        schedule.example.params.get("lr"),
        Some(ParamValue::Float(rate)) if *rate > 0.0
    ));
}

#[test]
fn formula_blocks_are_registered_like_every_other_block() {
    let mut registry = Registry::new();
    let mut variant = block("mean(abs(pred - target))", BlockKind::Loss);
    variant.spec.origin = Some(BlockId::new("std.mse"));
    registry.register(variant).unwrap();
    assert_eq!(
        registry
            .register(block("mean(pred)", BlockKind::Loss))
            .unwrap_err()
            .code(),
        "EL-API-201"
    );
    let found = registry.get(&BlockId::new("test.formula")).unwrap();
    assert_eq!(found.spec.title, "Formula");
    assert_eq!(found.spec.summary, "A formula under test.");
    assert_eq!(found.spec.origin, Some(BlockId::new("std.mse")));
    assert!(check_fully(found).is_ok());
}

/// The formula `source` has kinks; it passes whatever points the check draws. Every formula is
/// a test of its own, so that they run beside each other.
fn assert_passes_at_every_draw(source: &str, kind: BlockKind) {
    let block = block(source, kind);
    for seed in 0..400 {
        let settings = CheckSettings {
            seed,
            ..CheckSettings::default()
        };
        let report = check_block(&block, &mut deriving_ops, &settings)
            .unwrap_or_else(|error| panic!("`{source}` with seed {seed} was refused: {error}"));
        assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
    }
}

#[test]
fn formulas_with_kinks_pass_whatever_points_the_check_draws_relu() {
    assert_passes_at_every_draw("relu(x)", BlockKind::Layer);
}

#[test]
fn formulas_with_kinks_pass_whatever_points_the_check_draws_abs() {
    assert_passes_at_every_draw("abs(x)", BlockKind::Layer);
}

#[test]
fn formulas_with_kinks_pass_whatever_points_the_check_draws_max_and_min() {
    assert_passes_at_every_draw("max(x, 0.5) - min(x, -0.5)", BlockKind::Layer);
}

#[test]
fn formulas_with_kinks_pass_whatever_points_the_check_draws_in_a_loss() {
    assert_passes_at_every_draw("mean(abs(pred - target))", BlockKind::Loss);
}

/// EasyLabs has nothing but the text of a formula to compute it again from, as with a script
/// that states no reference: a wrong sign in it agrees with itself. No formula is shown as
/// compared with a computation of its own.
#[test]
fn a_formula_is_held_to_its_own_source_whatever_its_kind() {
    for (source, kind) in [
        ("x + 0.2 * tanh(x)", BlockKind::Layer),
        ("mean(square(pred - target))", BlockKind::Loss),
        ("mean(abs(pred - target))", BlockKind::Metric),
        ("lr", BlockKind::Schedule),
    ] {
        let report =
            check_fully(&block(source, kind)).unwrap_or_else(|error| panic!("`{source}`: {error}"));
        assert_eq!(report.values, ValueCheck::Recomputed, "`{source}`");
        assert!(report.is_acceptance(), "`{source}`");
        assert!(!report.is_verified(), "`{source}`");
    }
}
