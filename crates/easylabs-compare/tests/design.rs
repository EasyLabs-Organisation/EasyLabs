//! How runs enter a verdict: shared seeds, runs that did not finish, logs that contradict
//! themselves, and which variants a reason names.

mod common;

use common::*;
use easylabs_compare::{
    BlockReason, CompareError, CompareOptions, Correction, Design, Estimate, Judgement, Method,
    NotEstablishedReason, RunHistory, ScoreKind, Variant, compare,
};
use easylabs_ir::Event;

#[test]
fn shared_seeds_are_not_silently_counted_as_independent_runs() {
    // Seeds 1, 2, 3 in both variants, final losses A = 1, 2, 3 and B = 6, 5, 4. Read as
    // independent groups (Welch): difference 3, standard error sqrt(2/3), 4 degrees of
    // freedom, interval 3 +- 2.7764451 * 0.8164966 = 0.733 to 5.267, "different". Read as
    // pairs by seed the differences are 5, 3, 1 (mean 3, spread 2) and the interval
    // 3 +- 4.3026527 * 2 / sqrt(3) = -1.968 to 7.968 holds 0 (NIST/SEMATECH e-Handbook of
    // Statistical Methods, 1.3.5.3, on paired and unpaired designs). Which reading is right
    // depends on how the runs were made, which the seeds alone do not tell.
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 2.0, 3.0]);
    let b = variant_ending_at("B", &with_lr(0.003), &[6.0, 5.0, 4.0]);
    let comparison = run_compare(&[a.clone(), b.clone()]);
    let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
    assert_eq!(verdict.shared_seeds, [1, 2, 3]);
    assert_eq!(verdict.design, Design::Unstated);
    assert_eq!(
        verdict.judgement,
        Judgement::NotEstablished {
            reason: NotEstablishedReason::DesignNotStated {
                shared_seeds: vec![1, 2, 3]
            }
        }
    );
    assert_eq!(verdict.observed_difference, 3.0);

    // Stated independent: Welch, with t(0.975, 4) = 2.7764451 (exact form in
    // tests/compare_verdicts.rs).
    let welch = compare_independent(&[a.clone(), b.clone()]);
    let half = 2.7764451 * (2.0_f64 / 3.0).sqrt();
    let Judgement::Different {
        better,
        interval,
        degrees_of_freedom,
        method,
        ..
    } = verdict_of(&welch, 0).clone()
    else {
        panic!("{:?}", verdict_of(&welch, 0));
    };
    assert_eq!(better, "A");
    assert!((degrees_of_freedom - 4.0).abs() < 1e-12);
    assert!((interval.low - (3.0 - half)).abs() < 1e-6, "{interval:?}");
    assert!((interval.high - (3.0 + half)).abs() < 1e-6, "{interval:?}");
    assert_eq!(
        method,
        Method::of(Estimate::WelchDifference, Correction::None)
    );

    // Stated paired: the differences 5, 3, 1, with t(0.975, 2) = 4.3026527 (exact form in
    // tests/compare_verdicts.rs).
    let mut options = CompareOptions::standard();
    options.design = Design::PairedBySeed;
    let pairs = compare(&[a, b], &options, &compare_limits()).unwrap();
    let verdict = &pairs.results.as_ref().unwrap().verdicts[0];
    assert_eq!((verdict.pairs, verdict.left_out), (Some(3), 0));
    let half = 4.3026527 * 2.0 / 3.0_f64.sqrt();
    let Judgement::NoDifferenceShown {
        interval,
        degrees_of_freedom,
        method,
        ..
    } = verdict.judgement.clone()
    else {
        panic!("{:?}", verdict.judgement);
    };
    assert_eq!(degrees_of_freedom, 2.0);
    assert!((interval.low - (3.0 - half)).abs() < 1e-6, "{interval:?}");
    assert!((interval.high - (3.0 + half)).abs() < 1e-6, "{interval:?}");
    assert!(interval.low < 0.0);
    assert_eq!(
        method,
        Method::of(Estimate::PairedDifference, Correction::None)
    );
}

#[test]
fn runs_without_a_partner_are_left_out_and_counted() {
    // A has seeds 1 to 4, B seeds 1 to 3: three pairs, one run of A left out. The
    // differences B - A are 1.0, 1.2 and 0.8 (mean 1, spread 0.2), so the interval is
    // 1 +- 4.3026527 * 0.2 / sqrt(3) and lies above 0: A has the lower loss.
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.0, 1.0, 9.0]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    let mut options = CompareOptions::standard();
    options.design = Design::PairedBySeed;
    let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
    let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
    assert_eq!((verdict.n_a, verdict.n_b), (4, 3));
    assert_eq!((verdict.pairs, verdict.left_out), (Some(3), 1));
    let Judgement::Different {
        better, interval, ..
    } = verdict.judgement.clone()
    else {
        panic!("{:?}", verdict.judgement);
    };
    assert_eq!(better, "A");
    let half = 4.3026527 * 0.2 / 3.0_f64.sqrt();
    assert!((interval.low - (1.0 - half)).abs() < 1e-6, "{interval:?}");
    assert!((interval.high - (1.0 + half)).abs() < 1e-6, "{interval:?}");
}

#[test]
fn pairs_that_differ_by_the_same_amount_get_no_verdict() {
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 2.0, 3.0]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 3.0, 4.0]);
    let mut options = CompareOptions::standard();
    options.design = Design::PairedBySeed;
    let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
    assert_eq!(
        verdict_of(&comparison, 0),
        &Judgement::NotEstablished {
            reason: NotEstablishedReason::NoSpreadOfDifferences
        }
    );
    // Too few pairs: seeds 1 to 3 against seeds 4 to 6 share none.
    let mut c = variant_ending_at("C", &with_lr(0.003), &[2.0, 3.1, 4.2]);
    for run in &mut c.runs {
        let mut recipe = run.recipe().clone();
        recipe.seed += 3;
        *run = record(run.run_id(), &recipe, &graph(), &[4.0, 3.0, 2.0, 1.0]);
    }
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 2.0, 3.0]);
    let comparison = compare(&[a, c], &options, &compare_limits()).unwrap();
    let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
    assert_eq!(
        verdict.judgement,
        Judgement::NotEstablished {
            reason: NotEstablishedReason::TooFewPairs {
                needed: 3,
                pairs: 0
            }
        }
    );
    assert_eq!(verdict.left_out, 6);
}

/// A variant of three runs, the last of which failed after two of its four steps.
fn variant_with_a_failed_run(label: &str, lr: f64) -> Variant {
    let mut variant = variant_ending_at(label, &with_lr(lr), &[1.0, 1.1, 0.9]);
    let mut recipe = with_lr(lr);
    recipe.steps = 4;
    recipe.seed = 3;
    let id = format!("{label}-3");
    let mut events = vec![started(&id, 0)];
    events.extend(steps_from(1, &[4.0, 3.0]));
    events.push(Event::Failed {
        step: 2,
        code: "EL-ENG-404".into(),
        message: "the loss is not finite".into(),
    });
    variant.runs[2] = record_events(&id, &recipe, &graph(), events);
    variant
}

#[test]
fn a_run_that_did_not_finish_stops_the_verdict_but_not_the_numbers() {
    // B's third run stopped at step 2, so the common range ends at step 2, where every run
    // of B has loss 3 and every run of A has loss 3 too. The numbers are shown; a verdict at
    // a step the recipe did not plan to end at is not given.
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]);
    let b = variant_with_a_failed_run("B", 0.003);
    let comparison = run_compare(&[a, b]);
    let results = comparison.results.as_ref().unwrap();
    assert_eq!(results.last_common_step, 2);
    assert_eq!(
        verdict_of(&comparison, 0),
        &Judgement::NotEstablished {
            reason: NotEstablishedReason::RunsNotFinished {
                runs: vec!["B-3".into()]
            }
        }
    );
    assert_eq!(results.verdicts[0].mean_b, 3.0);
}

#[test]
fn an_end_event_that_contradicts_the_last_step_is_refused() {
    // Step 4 logs a loss of 4, the end event of the same step says 0.25. The end event
    // carries the loss of the last step, so both claim to be the same number and one of
    // them is wrong: the log is refused instead of trusting either.
    let mut events = complete_events("a", &[1.0, 2.0, 3.0, 4.0]);
    *events.last_mut().unwrap() = Event::Finished {
        step: 4,
        loss: 0.25,
    };
    let error =
        RunHistory::from_log(&log(events), &manifest("a"), None, &compare_limits()).unwrap_err();
    assert_eq!(
        error,
        CompareError::ConflictingEndLoss {
            event: 7,
            step: 4,
            step_loss: 4.0,
            end_loss: 0.25,
        }
    );
    assert_eq!(error.code(), "EL-CMP-030");
}

#[test]
fn an_end_event_that_repeats_the_last_step_is_no_conflict() {
    let history = RunHistory::from_log(
        &log(complete_events("a", &[1.0, 2.0, 3.0, 4.0])),
        &manifest("a"),
        None,
        &compare_limits(),
    )
    .unwrap();
    assert_eq!(history.summary.last_loss.unwrap().value, 4.0);
}

#[test]
fn a_range_of_one_step_names_both_variants_that_bound_it() {
    // A has losses at steps 1 to 3, B at steps 3 to 5: they share step 3 alone, which has
    // no mean loss. The first common step is B's, the last common step is A's.
    let mut recipe = with_lr(0.001);
    recipe.steps = 5;
    let mut a_events = vec![started("a", 0)];
    a_events.extend(steps_from(1, &[3.0, 2.0, 1.0]));
    let mut b_events = vec![started("b", 2)];
    b_events.extend(steps_from(3, &[3.0, 2.0, 1.0]));
    let mut options = CompareOptions::standard();
    options.score = ScoreKind::MeanLoss;
    let comparison = compare(
        &[
            Variant {
                label: "A".into(),
                runs: vec![record_events("a", &recipe, &graph(), a_events)],
            },
            Variant {
                label: "B".into(),
                runs: vec![record_events("b", &recipe, &graph(), b_events)],
            },
        ],
        &options,
        &compare_limits(),
    )
    .unwrap();
    let blocker = comparison
        .blockers
        .iter()
        .find(|blocker| matches!(blocker.reason, BlockReason::NoCommonSteps { .. }))
        .unwrap();
    assert_eq!(blocker.a, "B");
    assert_eq!(blocker.b.as_deref(), Some("A"));
    assert_eq!(
        blocker.reason,
        BlockReason::NoCommonSteps {
            latest_first_step: 3,
            earliest_last_step: 3
        }
    );
}
