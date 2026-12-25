//! Training on preference pairs in a recipe: recipes without it read and write exactly as
//! before, and its value is checked.

mod common;

use common::learning_limits;
use easylabs_ir::{FileKind, FormatError, JsonFile, PreferenceSpec, Recipe};

/// A recipe as it was written before recipes could ask for training on preference pairs.
const RECIPE: &str = r#"{
  "schema_version": 1,
  "graph": "graphs/tiny-transformer.json",
  "data": "data/tiny-text.json",
  "loss": { "id": "std.cross_entropy" },
  "optimizer": { "id": "std.adamw", "params": { "lr": 0.004 } },
  "schedule": { "id": "std.constant", "params": { "lr": 0.004 } },
  "steps": 30,
  "batch": 12,
  "seed": 17,
  "device": "cpu",
  "checkpoint_every": 10
}"#;

/// The fingerprint of [`RECIPE`], taken before recipes could have an adapter or ask for
/// training on preference pairs.
const RECIPE_FINGERPRINT: &str = "9b27d1e5044905559ac6f8a742e7719cfaa50eba98cb346a55d85fc0cf7429da";

/// The same recipe with training on preference pairs, and with an adapter as well.
fn with_preference(adapter: bool) -> String {
    let adapter = match adapter {
        true => {
            r#",
  "adapter": { "rank": 2, "alpha": 4.0, "targets": [ { "tensor": "*/query" } ] }"#
        }
        false => "",
    };
    RECIPE.replace(
        "\"checkpoint_every\": 10",
        &format!("\"checkpoint_every\": 10,\n  \"start\": {{ \"from\": \"run\", \"run\": \"run-0001\" }},\n  \
              \"preference\": {{ \"beta\": 0.1 }}{adapter}"),
    )
}

#[test]
fn a_recipe_without_preference_pairs_reads_and_writes_as_before() {
    let recipe = Recipe::from_json(RECIPE.as_bytes()).unwrap();
    assert_eq!(recipe.preference, None);
    recipe.check(&learning_limits()).unwrap();
    let written = String::from_utf8(recipe.to_json().unwrap()).unwrap();
    assert!(!written.contains("preference"), "{written}");
    assert_eq!(Recipe::from_json(written.as_bytes()).unwrap(), recipe);
    assert_eq!(recipe.fingerprint().unwrap(), RECIPE_FINGERPRINT);
}

#[test]
fn a_recipe_with_preference_pairs_reads_checks_and_writes_them() {
    for adapter in [false, true] {
        let recipe = Recipe::from_json(with_preference(adapter).as_bytes()).unwrap();
        assert_eq!(recipe.preference, Some(PreferenceSpec { beta: 0.1 }));
        assert_eq!(recipe.adapter.is_some(), adapter);
        recipe.check(&learning_limits()).unwrap();
        let written = recipe.to_json().unwrap();
        assert_eq!(Recipe::from_json(&written).unwrap(), recipe);
        assert_ne!(recipe.fingerprint().unwrap(), RECIPE_FINGERPRINT);
    }
}

#[test]
fn an_unknown_or_missing_field_of_the_preference_is_refused() {
    for (from, to) in [
        (
            "{ \"beta\": 0.1 }",
            "{ \"beta\": 0.1, \"method\": \"ipo\" }",
        ),
        ("{ \"beta\": 0.1 }", "{ }"),
        ("{ \"beta\": 0.1 }", "{ \"beta\": \"0.1\" }"),
        ("{ \"beta\": 0.1 }", "0.1"),
    ] {
        let text = with_preference(false).replace(from, to);
        assert_ne!(text, with_preference(false));
        let error = Recipe::from_json(text.as_bytes()).unwrap_err();
        assert_eq!(error.code(), "EL-IR-202", "{to}: {error}");
    }
}

#[test]
fn a_beta_that_is_no_finite_number_above_zero_is_refused_and_named() {
    let limits = learning_limits();
    for beta in [0.0, -0.0, -0.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut recipe = Recipe::from_json(with_preference(true).as_bytes()).unwrap();
        recipe.preference = Some(PreferenceSpec { beta });
        let error = recipe.check(&limits).unwrap_err();
        match &error {
            FormatError::Invalid {
                file: FileKind::Recipe,
                field,
                ..
            } => assert_eq!(field, "preference.beta", "{beta}: {error}"),
            other => panic!("{beta}: {other}"),
        }
    }
    for beta in [1e-300, 0.1, 1.0, 1e300] {
        let mut recipe = Recipe::from_json(with_preference(false).as_bytes()).unwrap();
        recipe.preference = Some(PreferenceSpec { beta });
        recipe.check(&limits).unwrap();
    }
}

#[test]
fn a_damaged_adapter_is_still_found_next_to_preference_pairs() {
    let mut recipe = Recipe::from_json(with_preference(true).as_bytes()).unwrap();
    recipe.adapter.as_mut().unwrap().rank = 0;
    let error = recipe.check(&learning_limits()).unwrap_err();
    assert!(error.to_string().contains("adapter.rank"), "{error}");
}

#[test]
fn the_batch_of_a_run_on_preference_pairs_counts_pairs_of_two_rows_each() {
    let limits = learning_limits();
    let most = limits.training.max_batch;
    // Without preference pairs a batch counts rows: the largest batch is allowed.
    let mut plain = Recipe::from_json(RECIPE.as_bytes()).unwrap();
    plain.batch = most;
    plain.check(&limits).unwrap();
    // With them it counts pairs, and every pair is two rows of token ids.
    let mut recipe = Recipe::from_json(with_preference(false).as_bytes()).unwrap();
    recipe.batch = most / 2;
    recipe.check(&limits).unwrap();
    recipe.batch = most / 2 + 1;
    let error = recipe.check(&limits).unwrap_err();
    match &error {
        FormatError::Invalid {
            file: FileKind::Recipe,
            field,
            reason,
        } => {
            assert_eq!(field, "batch", "{error}");
            assert!(
                reason.contains("pairs") && reason.contains(&most.to_string()),
                "{error}"
            );
        }
        other => panic!("{other}"),
    }
}
