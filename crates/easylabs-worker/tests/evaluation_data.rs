//! What an evaluation is measured on: every sequence of a split whatever the batch size of the
//! run, and a word about it where the model knows the data already, also from a run whose
//! weights it goes on from. Data whose numbers stand for something else is refused.

mod common;

use common::{Lab, finished, from_run, plain_steps, write_dataset};
use easylabs_core::{EvaluateOptions, EvaluationReport};
use easylabs_ir::{ClassName, DatasetFormat, DatasetManifest, JsonFile, Recipe};
use std::fs;

/// A short recipe of the template `tiny-bytes`.
fn short(lab: &Lab) -> Recipe {
    let mut recipe = plain_steps(&lab.recipe("recipes/default.json"), 0.05);
    recipe.steps = 4;
    recipe.checkpoint_every = 4;
    recipe
}

fn evaluate(lab: &Lab, run: &str, dataset: &str, split: &str) -> EvaluationReport {
    let options = EvaluateOptions {
        step: None,
        dataset: Some(dataset.to_owned()),
        split: split.to_owned(),
    };
    lab.core.evaluate_run(&lab.project, run, &options).unwrap()
}

/// A run that goes on from the weights of another run knows what that run learned, also if
/// it learns from other data itself.
#[test]
fn data_the_start_weights_were_trained_on_is_data_the_model_knows() {
    let lab = Lab::new("evaluation-known-data");
    let recipe = short(&lab);
    let (first, _) = finished(&lab, &recipe);
    let other = "Another text that the first run has never read, line by line.\n".repeat(8);
    let held_back = "Lines nobody has learned from, kept for the evaluation alone.\n".repeat(4);
    write_dataset(
        &lab,
        "other",
        DatasetFormat::Text,
        &[("train", other), ("validation", held_back)],
    );
    let mut next = from_run(&recipe, &first, None);
    next.data = "data/other.json".to_owned();
    let (second, _) = finished(&lab, &next);

    // The first run learned from one dataset only: its held-out part is new to it, and
    // another dataset may have been made from what it learned.
    assert!(evaluate(&lab, &first, &recipe.data, "train").trained_on);
    let new = evaluate(&lab, &first, &recipe.data, "validation");
    assert!(!new.trained_on && !new.other_data);
    let unknown = evaluate(&lab, &first, "data/other.json", "validation");
    assert!(!unknown.trained_on && unknown.other_data);

    // The second one learned from both, whichever of them it is asked about.
    assert!(
        evaluate(&lab, &second, &recipe.data, "train").trained_on,
        "the weights the run started from learned this very file"
    );
    assert!(evaluate(&lab, &second, "data/other.json", "train").trained_on);
    for dataset in [recipe.data.as_str(), "data/other.json"] {
        let report = evaluate(&lab, &second, dataset, "validation");
        assert!(!report.trained_on && report.other_data, "{dataset}");
    }
}

/// What a run learned from is gone with it. A run that was built on it may still know the data,
/// and nobody can tell any more.
#[test]
fn a_run_built_on_a_deleted_one_may_know_the_data() {
    let lab = Lab::new("evaluation-deleted-start");
    let recipe = short(&lab);
    let (first, _) = finished(&lab, &recipe);
    let (second, _) = finished(&lab, &from_run(&recipe, &first, None));
    let before = evaluate(&lab, &second, &recipe.data, "validation");
    assert!(!before.trained_on && !before.other_data && !before.start_unknown);

    lab.core.remove_run(&lab.project, &first).unwrap();
    let after = evaluate(&lab, &second, &recipe.data, "validation");
    assert!(after.start_unknown, "{after:?}");
    assert!(!after.trained_on && !after.other_data, "{after:?}");
    // What it learned from itself is known as before.
    assert!(evaluate(&lab, &second, &recipe.data, "train").trained_on);
}

/// Runs with other batch sizes are measured on the same sequences, the ones after the last
/// whole batch included.
#[test]
fn every_sequence_is_evaluated_whatever_the_batch_size() {
    let lab = Lab::new("evaluation-all-sequences");
    let mut recipe = short(&lab);
    let mut measured = Vec::new();
    for batch in [8, 32] {
        recipe.batch = batch;
        let (run, _) = finished(&lab, &recipe);
        let report = evaluate(&lab, &run, &recipe.data, "validation");
        assert_ne!(report.sequences % u64::from(batch), 0, "no rest to look at");
        assert_eq!(report.batches, report.sequences.div_ceil(batch.into()));
        assert_eq!(
            report.positions,
            report.sequences * report.sequence_length,
            "a batch of {batch}"
        );
        measured.push((report.sequences, report.positions, report.measure));
    }
    assert_eq!(measured[0], measured[1]);
}

/// The smaller last batch weighs as much as it has sequences: the loss of a text is that of
/// its two halves, however they fall into batches.
#[test]
fn the_smaller_last_batch_weighs_no_more_than_its_share() {
    let lab = Lab::new("evaluation-last-batch");
    let mut recipe = short(&lab);
    recipe.batch = 8;
    let (run, _) = finished(&lab, &recipe);
    let length = evaluate(&lab, &run, &recipe.data, "train").sequence_length as usize;
    let piece = |letters: &str, count: usize| -> String {
        letters.chars().cycle().take(count * (length + 1)).collect()
    };
    // Eight sequences make a whole batch, three a smaller one.
    let (whole, rest) = (piece("The cat sat. ", 8), piece("zq9#", 3));
    let both = format!("{whole}{rest}");
    write_dataset(
        &lab,
        "halves",
        DatasetFormat::Text,
        &[
            ("train", "x".repeat(400)),
            ("whole", whole),
            ("rest", rest),
            ("both", both),
        ],
    );
    let of = |split: &str| evaluate(&lab, &run, "data/halves.json", split);
    let (whole, rest, both) = (of("whole"), of("rest"), of("both"));
    assert_eq!((whole.sequences, whole.batches), (8, 1));
    assert_eq!((rest.sequences, rest.batches), (3, 1));
    assert_eq!((both.sequences, both.batches), (11, 2));
    // The halves differ, so a last batch that counted as much as a whole one would show.
    assert!((whole.loss - rest.loss).abs() > 1e-3);
    let expected = (whole.loss * 8.0 + rest.loss * 3.0) / 11.0;
    assert!(
        (both.loss - expected).abs() <= 1e-12 * expected.abs(),
        "{} instead of {expected}",
        both.loss
    );
    assert_eq!(
        both.correct,
        whole.correct.zip(rest.correct).map(|(a, b)| a + b)
    );
}

/// The same numbers under other names: the model would answer "yes" and be told it said "no",
/// and the share of right guesses would be wrong without a word about it.
#[test]
fn data_whose_numbers_stand_for_something_else_is_refused() {
    let lab = Lab::from_template("evaluation-other-meaning", "signal-classifier");
    let mut recipe = plain_steps(&lab.recipe("recipes/default.json"), 0.01);
    recipe.steps = 2;
    recipe.checkpoint_every = 2;
    let (run, _) = finished(&lab, &recipe);
    let own = fs::read(lab.project.folder.join(&recipe.data)).unwrap();
    let own = DatasetManifest::from_json(&own).unwrap();
    assert!(own.classes.len() > 1 && own.vocabulary.len() > 1, "{own:?}");
    let on = |change: &dyn Fn(&mut DatasetManifest)| {
        let mut other = own.clone();
        other.name = "other".to_owned();
        change(&mut other);
        lab.write("data/other.json", &other.to_json().unwrap());
        let options = EvaluateOptions {
            step: None,
            dataset: Some("data/other.json".to_owned()),
            split: "validation".to_owned(),
        };
        let report = lab.core.evaluate_run(&lab.project, &run, &options);
        report.map_err(|error| error.code().to_owned())
    };
    let same = on(&|_| {}).unwrap();
    // The names in another order, and one more of them.
    assert_eq!(
        on(&|other| other.classes.reverse()).unwrap_err(),
        "EL-CORE-191"
    );
    let more = |other: &mut DatasetManifest| {
        other.classes.push(ClassName {
            en: "maybe".to_owned(),
            de: "vielleicht".to_owned(),
        });
    };
    assert_eq!(on(&more).unwrap_err(), "EL-CORE-191");
    let swapped = |other: &mut DatasetManifest| other.vocabulary.swap(0, 1);
    assert_eq!(on(&swapped).unwrap_err(), "EL-CORE-192");
    // A dataset that names nothing, as every import makes them, says nothing against it.
    let silent = on(&|other| {
        other.classes.clear();
        other.vocabulary.clear();
    });
    assert_eq!(silent.unwrap().loss.to_bits(), same.loss.to_bits());
}
