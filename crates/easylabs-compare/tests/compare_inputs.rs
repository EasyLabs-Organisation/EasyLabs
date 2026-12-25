//! What stops a comparison, what is only flagged, and the shape of its output.

mod common;

use common::*;
use easylabs_compare::{
    BlockReason, Caveat, CompareError, CompareOptions, Comparison, RunRecord, Smoothing, Variant,
    compare, compare_runs,
};
use easylabs_ir::{BlockId, Event, ParamValue};
#[test]
fn runs_on_different_data_are_not_comparable() {
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let mut b = single("B", &with_lr(0.003), &[4.0, 2.0, 1.0, 0.5]);
    b.runs[0] = record_with(
        "B-run",
        &with_lr(0.003),
        &graph(),
        &[4.0, 2.0, 1.0, 0.5],
        |m| {
            m.dataset_sha256 = SHA_B.into();
        },
    );
    let comparison = run_compare(&[a, b]);
    assert!(comparison.results.is_none());
    assert_eq!(comparison.blockers.len(), 1);
    assert_eq!(comparison.blockers[0].a, "A");
    assert_eq!(comparison.blockers[0].b.as_deref(), Some("B"));
    assert_eq!(
        comparison.blockers[0].reason,
        BlockReason::DifferentData {
            a_sha256: SHA_A.into(),
            b_sha256: SHA_B.into()
        }
    );
}

#[test]
fn runs_of_a_different_number_of_steps_are_not_comparable() {
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let b = single("B", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0, 0.5]);
    let comparison = run_compare(&[a, b]);
    assert!(comparison.results.is_none());
    assert_eq!(
        comparison.blockers[0].reason,
        BlockReason::DifferentSteps {
            a_steps: 4,
            b_steps: 5
        }
    );
}

#[test]
fn runs_with_a_different_loss_are_not_comparable() {
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let mut other = with_lr(0.001);
    other.loss.id = BlockId::new("my.loss");
    let b = single("B", &other, &[4.0, 3.0, 2.0, 1.0]);
    let c = single(
        "C",
        &{
            let mut changed = with_lr(0.001);
            changed
                .loss
                .params
                .insert("smoothing".into(), ParamValue::Float(0.1));
            changed
        },
        &[4.0, 3.0, 2.0, 1.0],
    );
    let comparison = run_compare(&[a, b, c]);
    assert!(comparison.results.is_none());
    let reasons: Vec<(&str, Option<&str>)> = comparison
        .blockers
        .iter()
        .map(|blocker| (blocker.a.as_str(), blocker.b.as_deref()))
        .collect();
    assert_eq!(
        reasons,
        [("A", Some("B")), ("A", Some("C")), ("B", Some("C"))]
    );
    assert!(
        comparison
            .blockers
            .iter()
            .all(|blocker| matches!(blocker.reason, BlockReason::DifferentLoss { .. }))
    );
}

#[test]
fn a_changed_source_of_the_loss_block_is_a_different_loss() {
    let mut recipe = with_lr(0.001);
    recipe.loss.id = BlockId::new("my.loss");
    let run = |id: &str, sha: &str| {
        record_with(id, &recipe, &graph(), &[4.0, 3.0, 2.0, 1.0], |m| {
            m.blocks = vec![block_source("my.loss", sha)];
        })
    };
    let a = Variant {
        label: "A".into(),
        runs: vec![run("a", SHA_A)],
    };
    let b = Variant {
        label: "B".into(),
        runs: vec![run("b", SHA_B)],
    };
    let comparison = run_compare(&[a, b]);
    assert!(comparison.results.is_none());
    assert!(matches!(
        comparison.blockers[0].reason,
        BlockReason::DifferentLoss { .. }
    ));
}

#[test]
fn runs_with_two_versions_of_a_block_are_no_repeats() {
    let mut recipe = with_lr(0.001);
    recipe.optimizer.id = BlockId::new("my.optimizer");
    let run = |id: &str, seed: u64, sha: &str| {
        let mut recipe = recipe.clone();
        recipe.seed = seed;
        record_with(id, &recipe, &graph(), &[4.0, 3.0, 2.0, 1.0], |m| {
            m.blocks = vec![block_source("my.optimizer", sha)];
        })
    };
    let a = Variant {
        label: "A".into(),
        runs: vec![run("a-1", 1, SHA_A), run("a-2", 2, SHA_B)],
    };
    let b = Variant {
        label: "B".into(),
        runs: vec![run("b-1", 1, SHA_A), run("b-2", 2, SHA_A)],
    };
    let comparison = run_compare(&[a, b]);
    assert!(comparison.results.is_none());
    let [blocker] = comparison.blockers.as_slice() else {
        panic!("one reason, not {:?}", comparison.blockers);
    };
    let BlockReason::InconsistentVariant { run_id, diff } = &blocker.reason else {
        panic!("{:?}", blocker.reason);
    };
    assert_eq!((blocker.a.as_str(), run_id.as_str()), ("A", "a-2"));
    assert!(diff.recipe.is_empty() && diff.graph.is_empty());
    assert_eq!(diff.environment.block_sources[0].block, "my.optimizer");
}

#[test]
fn a_variant_whose_runs_differ_in_more_than_the_seed_is_not_a_variant() {
    let mut a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]);
    // The third run of A has another learning rate.
    let mut odd = with_lr(0.5);
    odd.seed = 3;
    a.runs[2] = record("A-3", &odd, &graph(), &[4.0, 3.0, 2.0, 0.9]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    let comparison = run_compare(&[a, b]);
    assert!(comparison.results.is_none());
    assert!(matches!(
        &comparison.blockers[0].reason,
        BlockReason::InconsistentVariant { run_id, .. } if run_id == "A-3"
    ));
    assert_eq!(comparison.blockers[0].a, "A");
    assert_eq!(comparison.blockers[0].b, None);
}

#[test]
fn a_run_without_any_loss_cannot_be_compared() {
    let mut recipe = with_lr(0.001);
    recipe.steps = 4;
    let empty = record_events("a", &recipe, &graph(), vec![started("a", 0)]);
    let a = Variant {
        label: "A".into(),
        runs: vec![empty],
    };
    let b = single("B", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let comparison = run_compare(&[a, b]);
    assert!(comparison.results.is_none());
    assert_eq!(
        comparison.blockers[0].reason,
        BlockReason::NoLossPoints { run_id: "a".into() }
    );
}

#[test]
fn runs_that_do_not_overlap_in_steps_are_not_comparable() {
    let mut recipe = with_lr(0.001);
    recipe.steps = 20;
    let resumed = |run: &str, first: u64| {
        let mut events = vec![started(run, first - 1)];
        events.push(step(first, 1.0, 0.1));
        events
    };
    let a = record_events("a", &recipe, &graph(), resumed("a", 5));
    let b = record_events("b", &recipe, &graph(), resumed("b", 15));
    let comparison = run_compare(&[
        Variant {
            label: "A".into(),
            runs: vec![a],
        },
        Variant {
            label: "B".into(),
            runs: vec![b],
        },
    ]);
    assert!(comparison.results.is_none());
    assert!(matches!(
        comparison.blockers[0].reason,
        BlockReason::NoCommonSteps { .. }
    ));
}

#[test]
fn a_run_that_stopped_early_is_compared_up_to_where_it_stopped_and_flagged() {
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let mut recipe = with_lr(0.003);
    recipe.steps = 4;
    let mut events = vec![started("b", 0)];
    events.extend(steps_from(1, &[4.0, 2.0]));
    events.push(Event::Failed {
        step: 2,
        code: "EL-ENG-404".into(),
        message: "boom".into(),
    });
    let b = Variant {
        label: "B".into(),
        runs: vec![record_events("b", &recipe, &graph(), events)],
    };
    let comparison = run_compare(&[a, b]);
    let results = comparison.results.as_ref().unwrap();
    assert_eq!(
        (results.first_common_step, results.last_common_step),
        (1, 2)
    );
    assert_eq!(
        (results.verdicts[0].mean_a, results.verdicts[0].mean_b),
        (3.0, 2.0)
    );
    assert!(comparison.caveats.iter().any(|caveat| matches!(
        caveat,
        Caveat::RunNotFinished { run_id, steps_done: 2, planned_steps: 4, .. } if run_id == "b"
    )));
}

#[test]
fn other_differences_that_matter_are_flagged_but_do_not_block() {
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let mut other = with_lr(0.001);
    other.batch = 16;
    let b = single("B", &other, &[4.0, 3.0, 2.0, 0.9]);
    let comparison = run_compare(&[a, b]);
    assert!(comparison.results.is_some());
    assert!(comparison.caveats.iter().any(|caveat| matches!(
        caveat,
        Caveat::DifferentBatchSize {
            a_batch: 8,
            b_batch: 16,
            ..
        }
    )));
}

#[test]
fn the_differences_between_variants_are_part_of_the_comparison() {
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    let comparison = run_compare(&[a, b]);
    assert_eq!(comparison.differences.len(), 1);
    let pair = &comparison.differences[0];
    assert_eq!((pair.a.as_str(), pair.b.as_str()), ("A", "B"));
    // The seeds are 1, 2, 3 on both sides and are not a difference between the variants.
    assert!(pair.diff.recipe.settings.is_empty());
    assert_eq!(
        pair.diff
            .describe(&easylabs_compare::ReportOptions::standard()),
        "These two runs differ only in the learning rate (0.001 against 0.003)."
    );
}

#[test]
fn single_runs_keep_their_seed_as_a_difference() {
    let mut recipe_b = with_lr(0.001);
    recipe_b.seed = 7;
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let b = single("B", &recipe_b, &[4.0, 3.0, 2.0, 1.0]);
    let comparison = run_compare(&[a, b]);
    assert_eq!(comparison.differences[0].diff.recipe.settings.len(), 1);
    assert_eq!(
        comparison.differences[0].diff.recipe.settings[0].name,
        "seed"
    );
}

#[test]
fn runs_can_be_compared_one_each() {
    let runs: Vec<RunRecord> = [("r1", 0.001, 1.0), ("r2", 0.002, 0.8), ("r3", 0.003, 0.9)]
        .into_iter()
        .map(|(id, lr, last)| record(id, &with_lr(lr), &graph(), &[4.0, 3.0, 2.0, last]))
        .collect();
    let comparison = compare_runs(runs, &CompareOptions::standard(), &compare_limits()).unwrap();
    let labels: Vec<&str> = comparison
        .variants
        .iter()
        .map(|v| v.label.as_str())
        .collect();
    assert_eq!(labels, ["r1", "r2", "r3"]);
    assert_eq!(comparison.results.as_ref().unwrap().verdicts.len(), 3);
}

#[test]
fn the_order_of_the_runs_inside_a_variant_changes_nothing() {
    let build = |order: [usize; 3]| {
        let mut a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]);
        let runs = std::mem::take(&mut a.runs);
        a.runs = order.iter().map(|index| runs[*index].clone()).collect();
        let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
        run_compare(&[a, b])
    };
    let first = build([0, 1, 2]).to_json().unwrap();
    let second = build([2, 0, 1]).to_json().unwrap();
    assert_eq!(first, second);
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let build = || {
        let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.2, 0.8]);
        let b = variant_ending_at("B", &with_lr(0.003), &[1.1, 1.3, 0.9]);
        run_compare(&[a, b])
    };
    assert_eq!(build().to_json().unwrap(), build().to_json().unwrap());
}

#[test]
fn the_comparison_reads_back_from_its_json() {
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    let comparison = run_compare(&[a, b]);
    let json = comparison.to_json().unwrap();
    let again: Comparison = serde_json::from_slice(&json).unwrap();
    assert_eq!(again.to_json().unwrap(), json);
    assert!(
        String::from_utf8(json.clone())
            .unwrap()
            .contains("\"schema_version\": 1")
    );
    let mut broken: serde_json::Value = serde_json::from_slice(&json).unwrap();
    broken["extra"] = 1.into();
    assert!(serde_json::from_value::<Comparison>(broken).is_err());
}

#[test]
fn a_sum_that_overflows_is_an_error() {
    let big = f64::MAX / 2.0;
    let a = single("A", &with_lr(0.001), &[big, big, big, big]);
    let b = single("B", &with_lr(0.003), &[1.0, 1.0, 1.0, 1.0]);
    let error = compare(&[a, b], &CompareOptions::standard(), &compare_limits()).unwrap_err();
    assert_eq!(error.code(), "EL-CMP-024");
}

#[test]
fn bad_options_and_bad_inputs_are_refused_with_a_code() {
    let a = || single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let b = || single("B", &with_lr(0.003), &[4.0, 3.0, 2.0, 0.5]);
    let run = |variants: &[Variant], options: &CompareOptions, limits| {
        compare(variants, options, limits).unwrap_err()
    };
    let standard = CompareOptions::standard();
    let limits = compare_limits();
    for confidence in [0.0, 1.0, -1.0, f64::NAN] {
        let mut options = standard.clone();
        options.confidence = confidence;
        assert_eq!(run(&[a(), b()], &options, &limits).code(), "EL-CMP-017");
    }
    let mut options = standard.clone();
    options.min_runs_per_variant = 1;
    assert_eq!(run(&[a(), b()], &options, &limits).code(), "EL-CMP-017");
    let mut options = standard.clone();
    options.smoothing = Smoothing::Exponential { span: 0 };
    assert_eq!(run(&[a(), b()], &options, &limits).code(), "EL-CMP-014");

    assert_eq!(
        run(&[a()], &standard, &limits),
        CompareError::TooFewVariants { found: 1 }
    );
    assert_eq!(run(&[], &standard, &limits).code(), "EL-CMP-018");

    let mut empty = a();
    empty.runs.clear();
    assert_eq!(run(&[empty, b()], &standard, &limits).code(), "EL-CMP-021");

    let mut same_label = b();
    same_label.label = "A".into();
    assert_eq!(
        run(&[a(), same_label], &standard, &limits).code(),
        "EL-CMP-022"
    );
    let mut no_label = b();
    no_label.label = String::new();
    assert_eq!(
        run(&[a(), no_label], &standard, &limits).code(),
        "EL-CMP-022"
    );

    // The same run twice, in two variants or in one.
    let twin = Variant {
        label: "B".into(),
        runs: a().runs,
    };
    assert_eq!(run(&[a(), twin], &standard, &limits).code(), "EL-CMP-023");
    let mut doubled = a();
    doubled.runs.push(doubled.runs[0].clone());
    assert_eq!(
        run(&[doubled, b()], &standard, &limits).code(),
        "EL-CMP-023"
    );

    let mut few = limits;
    few.max_variants = 1;
    assert_eq!(run(&[a(), b()], &standard, &few).code(), "EL-CMP-019");
    let mut few = limits;
    few.max_runs = 1;
    assert_eq!(run(&[a(), b()], &standard, &few).code(), "EL-CMP-020");
}
