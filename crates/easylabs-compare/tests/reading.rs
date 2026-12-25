//! One rule says how a verdict is told: the report words what [`Comparison::reading`]
//! gives, which is also what the window shows.

mod common;

use common::*;
use easylabs_compare::{
    Comparison, Design, Judgement, NotEstablishedReason, Reading, ReportOptions, compare,
};

/// Twenty final losses, half of them at `base` and half 2 above it: a spread of about 1.03.
fn wide(base: f64) -> Vec<f64> {
    (0..20)
        .map(|index| if index % 2 == 0 { base } else { base + 2.0 })
        .collect()
}

fn of(finals_a: &[f64], finals_b: &[f64]) -> Comparison {
    compare_independent(&[
        variant_ending_at("A", &with_lr(0.001), finals_a),
        variant_ending_at("B", &with_lr(0.003), finals_b),
    ])
}

fn first(comparison: &Comparison) -> Reading {
    comparison.reading(&comparison.results.as_ref().unwrap().verdicts[0])
}

/// The section of the report under `## Verdict`, without the text on the method.
fn verdict_section(comparison: &Comparison) -> String {
    let report = comparison.to_markdown(&ReportOptions::standard());
    let start = report.find("## Verdict").unwrap();
    let end = report.find("\nMethod:").unwrap();
    report[start..end].to_owned()
}

#[test]
fn a_difference_within_the_spread_of_the_seeds_names_no_variant_better() {
    let comparison = of(&wide(0.0), &wide(0.9));
    // The interval alone would name a winner.
    assert!(matches!(
        verdict_of(&comparison, 0),
        Judgement::Different { .. }
    ));
    let Reading::WithinSpread {
        spread: Some(spread),
    } = first(&comparison)
    else {
        panic!("{:?}", first(&comparison));
    };
    // The variance is 20 / 19 for ten values 1 below and ten 1 above their mean.
    close(spread, (20.0_f64 / 19.0).sqrt());
    let text = verdict_section(&comparison);
    assert!(text.contains("**no variant is named better**"), "{text}");
    assert!(text.contains("of a variant (1.02598)"), "{text}");
    assert!(!text.contains("by more than the spread"), "{text}");
}

#[test]
fn a_difference_beyond_the_spread_names_the_better_variant() {
    let comparison = of(&[1.0, 1.1, 0.9], &[2.0, 2.2, 1.8]);
    assert_eq!(
        first(&comparison),
        Reading::Better {
            better: "A".to_owned()
        }
    );
    let text = verdict_section(&comparison);
    assert!(
        text.contains("A has the lower final loss, by more than the spread between seeds"),
        "{text}"
    );
    assert!(!text.contains("no variant is named better"), "{text}");
}

/// The larger spread of the two decides, whichever variant has it.
#[test]
fn the_larger_spread_of_the_two_variants_decides() {
    let narrow: Vec<f64> = (0..20)
        .map(|index| 2.9 + 0.001 * f64::from(index))
        .collect();
    for (a, b) in [(wide(1.0), narrow.clone()), (narrow, wide(1.0))] {
        let comparison = of(&a, &b);
        // The means lie about 0.91 apart, the spreads are about 1.03 and 0.006.
        assert!(
            matches!(first(&comparison), Reading::WithinSpread { .. }),
            "{:?}",
            first(&comparison)
        );
    }
}

/// Read as pairs, the difference within the pairs counts, not that over all runs.
#[test]
fn read_as_pairs_the_difference_within_the_pairs_is_judged() {
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.0, 1.0, 9.0]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    let mut options = independent();
    options.design = Design::PairedBySeed;
    let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
    let pair = &comparison.results.as_ref().unwrap().verdicts[0];
    close(pair.observed_difference, -1.0);
    close(pair.difference_judged(), 1.0);
    // The four runs of A have a spread of 4.
    let Reading::WithinSpread {
        spread: Some(spread),
    } = first(&comparison)
    else {
        panic!("{:?}", first(&comparison));
    };
    close(spread, 4.0);
}

#[test]
fn without_a_verdict_the_reading_keeps_the_reason() {
    let comparison = of(&[1.0], &[2.0]);
    assert_eq!(
        first(&comparison),
        Reading::NotEstablished {
            reason: NotEstablishedReason::TooFewRuns { needed: 3 }
        }
    );
    assert_eq!(
        first(&of(&[1.0, 1.2, 0.8], &[1.1, 1.3, 0.9])),
        Reading::NoDifferenceShown
    );
}

/// What a person reads next to a verdict is what it was given on: the difference that was
/// judged, the larger of the two spreads, and how far two runs of the same variant lie apart at
/// most, also where one variant has more runs than the other.
#[test]
fn a_verdict_is_told_with_the_numbers_it_was_given_on() {
    let comparison = of(&[1.0, 1.1, 0.9], &[2.0, 2.4, 1.9, 2.1]);
    let pair = &comparison.results.as_ref().unwrap().verdicts[0];
    assert!(matches!(first(&comparison), Reading::Better { .. }));
    let numbers = comparison.numbers(pair);
    // B ends at 2.1 on average, its runs 0.1, 0.3, 0.2 and 0 away from that.
    close(numbers.gap, 1.1);
    close(numbers.spread.unwrap(), (0.14_f64 / 3.0).sqrt());
    close(numbers.within.unwrap(), 0.5);
    // The same as what the report of the comparison says of its variants.
    let score = comparison.variants[1].score.as_ref().unwrap();
    assert_eq!(numbers.spread, score.std_dev);
    assert_eq!(numbers.within, Some(score.max - score.min));
    assert_eq!(numbers.gap, pair.difference_judged().abs());
}

/// Read as pairs, the gap is the one within the pairs. How far runs of a variant lie apart is
/// said of all of them, also of the one without a partner, as the spread is.
#[test]
fn read_as_pairs_the_numbers_are_those_of_the_pairs() {
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9, 1.5]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.95]);
    let mut options = independent();
    options.design = Design::PairedBySeed;
    let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
    let pair = &comparison.results.as_ref().unwrap().verdicts[0];
    assert!(matches!(first(&comparison), Reading::Better { .. }));
    assert_eq!((pair.pairs, pair.left_out), (Some(3), 1));
    // Over all runs the means lie 0.925 apart, within the pairs 1.05.
    close(pair.observed_difference, 0.925);
    let numbers = comparison.numbers(pair);
    close(numbers.gap, 1.05);
    close(numbers.within.unwrap(), 0.6);
}

/// With many runs a gap can be sure and still smaller than the way between two runs of one
/// variant: then the two numbers do not say why a variant is called better, the spread does.
#[test]
fn runs_of_a_better_variant_can_lie_further_apart_than_the_gap() {
    let comparison = of(&wide(0.0), &wide(1.5));
    assert!(matches!(first(&comparison), Reading::Better { .. }));
    let pair = &comparison.results.as_ref().unwrap().verdicts[0];
    let numbers = comparison.numbers(pair);
    close(numbers.gap, 1.5);
    close(numbers.within.unwrap(), 2.0);
    assert!(numbers.gap > numbers.spread.unwrap());
}

/// The numbers of a pair are about its two variants, whatever a third one does.
#[test]
fn a_third_variant_changes_no_number_of_a_pair() {
    let comparison = compare_independent(&[
        variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]),
        variant_ending_at("B", &with_lr(0.003), &[2.0, 2.1, 1.9]),
        variant_ending_at("C", &with_lr(0.01), &[9.0, 5.0, 7.0]),
    ]);
    let verdicts = &comparison.results.as_ref().unwrap().verdicts;
    let within = |index: usize| comparison.numbers(&verdicts[index]).within.unwrap();
    close(within(0), 0.2);
    close(within(1), 4.0);
    close(within(2), 4.0);
}

/// A single run of each lies apart from nothing: no spread is made up for it.
#[test]
fn single_runs_have_a_gap_and_no_spread() {
    let comparison = of(&[1.0], &[2.0]);
    let pair = &comparison.results.as_ref().unwrap().verdicts[0];
    let numbers = comparison.numbers(pair);
    close(numbers.gap, 1.0);
    assert_eq!((numbers.spread, numbers.within), (None, None));
}
