//! The Markdown report and the JSON: fixed output for fixed input, honest wording, and
//! text from files that cannot break the report.

mod common;

use common::*;
use easylabs_compare::{CompareOptions, Comparison, ReportOptions, Smoothing, Variant, compare};
use easylabs_ir::{BlockId, Event, Node, NodeId};

fn two_single_runs() -> Comparison {
    let a = Variant {
        label: "A".into(),
        runs: vec![record(
            "A-run",
            &with_lr(0.001),
            &graph(),
            &[4.0, 3.0, 2.0, 1.0],
        )],
    };
    let b = Variant {
        label: "B".into(),
        runs: vec![record(
            "B-run",
            &with_lr(0.003),
            &graph(),
            &[4.0, 2.0, 1.0, 0.5],
        )],
    };
    compare(&[a, b], &CompareOptions::standard(), &compare_limits()).unwrap()
}

fn groups(finals_a: &[f64], finals_b: &[f64]) -> Comparison {
    let build = |label: &str, lr: f64, finals: &[f64]| Variant {
        label: label.into(),
        runs: finals
            .iter()
            .enumerate()
            .map(|(index, last)| {
                let mut recipe = with_lr(lr);
                recipe.seed = index as u64 + 1;
                record(
                    &format!("{label}-{}", index + 1),
                    &recipe,
                    &graph(),
                    &[4.0, 3.0, 2.0, *last],
                )
            })
            .collect(),
    };
    compare(
        &[build("A", 0.001, finals_a), build("B", 0.003, finals_b)],
        &independent(),
        &compare_limits(),
    )
    .unwrap()
}

fn lines_of(text: &str) -> String {
    text.replace("\r\n", "\n")
}

#[test]
fn the_markdown_of_two_single_runs_is_fixed() {
    // Its numbers follow from the two curves: the areas 7.5 and 5.25, the means 2.5 and
    // 1.75, the lead of B from step 2, and no judgement from one run each.
    let expected = lines_of(include_str!("data/two_single_runs.md"));
    assert_eq!(
        two_single_runs().to_markdown(&ReportOptions::standard()),
        expected
    );
}

#[test]
fn the_json_of_two_single_runs_is_fixed() {
    let expected = lines_of(include_str!("data/two_single_runs.json"));
    let json = String::from_utf8(two_single_runs().to_json().unwrap()).unwrap();
    assert_eq!(json, expected);
}

#[test]
fn the_same_comparison_gives_the_same_text_every_time() {
    let first = groups(&[1.0, 1.1, 0.9], &[2.0, 2.2, 1.8]);
    let second = groups(&[1.0, 1.1, 0.9], &[2.0, 2.2, 1.8]);
    let options = ReportOptions::standard();
    assert_eq!(first.to_markdown(&options), second.to_markdown(&options));
    assert_eq!(first.to_json().unwrap(), second.to_json().unwrap());
}

#[test]
fn one_run_each_is_never_called_a_difference() {
    let text = two_single_runs().to_markdown(&ReportOptions::standard());
    assert!(text.contains("**not established**"), "{text}");
    assert!(!text.contains("**different**"));
    assert!(!text.contains("no difference shown"));
}

#[test]
fn clearly_separated_groups_are_reported_as_different_with_the_interval() {
    let text = groups(&[1.0, 1.1, 0.9], &[2.0, 2.2, 1.8]).to_markdown(&ReportOptions::standard());
    assert!(text.contains("**different**"), "{text}");
    assert!(text.contains("A has the lower final loss"), "{text}");
    assert!(text.contains("at 95% is"), "{text}");
    assert!(
        text.contains("differ only in the learning rate (0.001 against 0.003)"),
        "{text}"
    );
    assert!(text.contains("Welch's t interval"));
}

#[test]
fn overlapping_groups_are_reported_as_not_shown_and_not_as_equal() {
    let text = groups(&[1.0, 1.2, 0.8], &[1.1, 1.3, 0.9]).to_markdown(&ReportOptions::standard());
    assert!(text.contains("**no difference shown**"), "{text}");
    assert!(
        text.contains("does not show that the variants are equal"),
        "{text}"
    );
    assert!(!text.contains("**different**"));
}

#[test]
fn runs_that_cannot_be_compared_get_no_numbers_and_a_reason() {
    let a = Variant {
        label: "A".into(),
        runs: vec![record(
            "a",
            &with_lr(0.001),
            &graph(),
            &[4.0, 3.0, 2.0, 1.0],
        )],
    };
    let b = Variant {
        label: "B".into(),
        runs: vec![record_with(
            "b",
            &with_lr(0.001),
            &graph(),
            &[4.0, 3.0, 2.0, 1.0],
            |m| {
                m.dataset_sha256 = SHA_B.into();
            },
        )],
    };
    let text = compare(&[a, b], &CompareOptions::standard(), &compare_limits())
        .unwrap()
        .to_markdown(&ReportOptions::standard());
    assert!(text.contains("## Not comparable"), "{text}");
    assert!(text.contains("were made on different data (checksums 0123456789ab and fedcba987654)"));
    assert!(!text.contains("## Numbers"));
    assert!(!text.contains("## Verdict"));
}

#[test]
fn a_failed_and_a_resumed_run_are_told_in_the_report() {
    let mut recipe = with_lr(0.001);
    recipe.steps = 4;
    let mut failed = vec![started("f", 0)];
    failed.extend(steps_from(1, &[4.0, 3.0]));
    failed.push(Event::Failed {
        step: 2,
        code: "EL-ENG-404".into(),
        message: "the loss is not finite".into(),
    });
    let mut resumed = vec![started("r", 0)];
    resumed.extend(steps_from(1, &[4.0, 3.0]));
    resumed.push(checkpoint(2));
    resumed.extend(steps_from(3, &[2.5]));
    resumed.push(started("r", 2));
    resumed.extend(steps_from(3, &[2.0, 1.0]));
    resumed.push(Event::Finished { step: 4, loss: 1.0 });
    let comparison = compare(
        &[
            Variant {
                label: "F".into(),
                runs: vec![record_events("f", &recipe, &graph(), failed)],
            },
            Variant {
                label: "R".into(),
                runs: vec![record_events("r", &recipe, &graph(), resumed)],
            },
        ],
        &CompareOptions::standard(),
        &compare_limits(),
    )
    .unwrap();
    let text = comparison.to_markdown(&ReportOptions::standard());
    assert!(text.contains("failed"), "{text}");
    assert!(
        text.contains("The run f failed at step 2: EL-ENG-404 the loss is not finite"),
        "{text}"
    );
    assert!(text.contains("resumed 1 times"), "{text}");
    assert!(
        text.contains("The run r went back 1 steps when it was resumed"),
        "{text}"
    );
    assert!(
        text.contains("The run f stopped at step 2 of 4 (failed)"),
        "{text}"
    );
}

#[test]
fn text_from_files_cannot_break_the_report() {
    // A label and a node id with a pipe, a line break, a heading and a tag.
    let nasty = "x|y\n# Heading <script>alert(1)</script> [link](http://example.invalid) `code`";
    let mut graph_b = graph();
    graph_b.nodes.push(Node {
        id: NodeId::new(nasty),
        block: BlockId::new("std.layernorm"),
        inputs: Default::default(),
        params: Default::default(),
    });
    let a = Variant {
        label: nasty.into(),
        runs: vec![record(
            "a",
            &with_lr(0.001),
            &graph(),
            &[4.0, 3.0, 2.0, 1.0],
        )],
    };
    let b = Variant {
        label: "B".into(),
        runs: vec![record(
            "b",
            &with_lr(0.001),
            &graph_b,
            &[4.0, 3.0, 2.0, 1.0],
        )],
    };
    let text = compare(&[a, b], &CompareOptions::standard(), &compare_limits())
        .unwrap()
        .to_markdown(&ReportOptions::standard());
    assert!(!text.contains("<script>"), "{text}");
    assert!(!text.contains("\n# Heading"), "{text}");
    assert!(!text.contains("[link]("), "{text}");
    assert!(!text.contains("x|y"), "{text}");
    // Every row of every table has as many unescaped pipes as its header.
    let unescaped = |row: &str| {
        let mut count = 0;
        let mut previous = ' ';
        for character in row.chars() {
            if character == '|' && previous != '\\' {
                count += 1;
            }
            previous = character;
        }
        count
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut checked = 0;
    for (index, row) in lines.iter().enumerate() {
        if row.starts_with("|---") {
            let expected = unescaped(lines[index - 1]);
            for body in lines[index + 1..]
                .iter()
                .take_while(|row| row.starts_with("| "))
            {
                assert_eq!(unescaped(body), expected, "{body}");
                checked += 1;
            }
        }
    }
    assert!(checked >= 6, "only {checked} rows were checked");
}

#[test]
fn long_text_is_cut_at_the_length_the_caller_chooses() {
    let long = "w".repeat(300);
    let a = Variant {
        label: long.clone(),
        runs: vec![record(
            "a",
            &with_lr(0.001),
            &graph(),
            &[4.0, 3.0, 2.0, 1.0],
        )],
    };
    let b = Variant {
        label: "B".into(),
        runs: vec![record(
            "b",
            &with_lr(0.002),
            &graph(),
            &[4.0, 3.0, 2.0, 1.0],
        )],
    };
    let comparison = compare(&[a, b], &CompareOptions::standard(), &compare_limits()).unwrap();
    let mut options = ReportOptions::standard();
    options.max_text_chars = 7;
    let text = comparison.to_markdown(&options);
    assert!(text.contains("wwwwwww..."), "{text}");
    assert!(!text.contains("wwwwwwww"));
    // The JSON keeps the full label.
    assert!(
        String::from_utf8(comparison.to_json().unwrap())
            .unwrap()
            .contains(&long)
    );
}

#[test]
fn a_range_of_one_step_has_no_area() {
    let mut recipe = with_lr(0.001);
    recipe.steps = 2;
    let one_point = |run: &str, at: u64| {
        let mut events = vec![started(run, 0)];
        events.push(step(at, 1.0, 0.1));
        record_events(run, &recipe, &graph(), events)
    };
    let a = Variant {
        label: "A".into(),
        runs: vec![one_point("a", 1)],
    };
    let b = Variant {
        label: "B".into(),
        runs: vec![one_point("b", 1)],
    };
    let comparison = compare(&[a, b], &CompareOptions::standard(), &compare_limits()).unwrap();
    let results = comparison.results.as_ref().unwrap();
    assert_eq!(
        (results.first_common_step, results.last_common_step),
        (1, 1)
    );
    assert_eq!(results.run_scores[0].area, None);
    let text = comparison.to_markdown(&ReportOptions::standard());
    assert!(text.contains("| A | a | 1 | 1 | - | - |"), "{text}");
}

/// A final loss that lies on the line between two logged points was never measured, so the
/// table of the scores marks it like the table of the steps does.
#[test]
fn a_final_loss_read_between_points_is_marked() {
    let mut recipe = with_lr(0.001);
    recipe.steps = 4;
    // A has no loss at step 3, where B stops.
    let mut events = complete_events("A", &[4.0, 3.0, 2.0, 1.0]);
    events.remove(3);
    let a = Variant {
        label: "A".into(),
        runs: vec![record_events("A", &recipe, &graph(), events)],
    };
    let stopped = vec![
        started("B", 0),
        step(1, 4.0, 0.1),
        step(2, 3.0, 0.1),
        step(3, 1.5, 0.1),
    ];
    let b = Variant {
        label: "B".into(),
        runs: vec![record_events("B", &recipe, &graph(), stopped)],
    };
    let comparison = compare(&[a, b], &CompareOptions::standard(), &compare_limits()).unwrap();
    let scores = &comparison.results.as_ref().unwrap().run_scores;
    assert!(scores[0].final_interpolated && !scores[1].final_interpolated);
    let text = comparison.to_markdown(&ReportOptions::standard());
    assert!(
        text.contains("| A | A | 1 | 2 (read between points) |"),
        "{text}"
    );
    assert!(text.contains("| B | B | 1 | 1.5 |"), "{text}");
}

/// A variant of several runs is not called a run, and what its seeds do is said: they are
/// the same in both variants, or they are left out of the difference.
#[test]
fn the_seeds_of_variants_with_several_runs_are_named_next_to_their_difference() {
    let same = groups(&[1.0, 1.1, 0.9], &[2.0, 2.2, 1.8]).to_markdown(&ReportOptions::standard());
    assert!(
        same.contains(
            "These two variants differ only in the learning rate (0.001 against 0.003). Both ran \
             with the same seeds."
        ),
        "{same}"
    );
    let mut recipe = with_lr(0.003);
    recipe.seed = 9;
    // One run against three: the seed of the first run would not stand for the others.
    let variants = [
        variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]),
        single("B", &recipe, &[4.0, 3.0, 2.0, 2.0]),
    ];
    let comparison = compare(&variants, &CompareOptions::standard(), &compare_limits()).unwrap();
    assert!(comparison.differences[0].diff.recipe.settings.is_empty());
    let text = comparison.to_markdown(&ReportOptions::standard());
    assert!(
        text.contains(
            "Apart from the seeds of their runs, these two variants differ only in the learning \
             rate (0.001 against 0.003)."
        ),
        "{text}"
    );
}

/// The confidence stands in the heading of the column, whatever it is, and a report on
/// losses as they are does not speak of smoothed ones.
#[test]
fn the_heading_of_the_intervals_names_the_confidence_asked_for() {
    let variants = [
        variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]),
        variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]),
    ];
    let mut options = independent();
    options.confidence = 0.99;
    let text = compare(&variants, &options, &compare_limits())
        .unwrap()
        .to_markdown(&ReportOptions::standard());
    assert!(text.contains("| Interval of the mean at 99% |"), "{text}");
    assert!(
        text.contains("not adjusted for several comparisons"),
        "{text}"
    );
    assert!(!text.contains("The losses were smoothed"), "{text}");
    options.smoothing = Smoothing::Exponential { span: 3 };
    let text = compare(&variants, &options, &compare_limits())
        .unwrap()
        .to_markdown(&ReportOptions::standard());
    assert!(
        text.contains("exponential average with a span of 3 logged losses"),
        "{text}"
    );
    assert!(
        text.contains("the score of each run is the smoothed training loss at step 4"),
        "{text}"
    );
}
