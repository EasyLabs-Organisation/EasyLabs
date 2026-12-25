//! The adapter of a recipe: recipes without one read and write exactly as before, and the
//! values of one are checked.

mod common;

use common::learning_limits;
use easylabs_ir::{BlockId, FileKind, FormatError, JsonFile, LoraSpec, LoraTarget, Recipe};

/// A recipe as it was written before recipes could have an adapter.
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

/// The fingerprint of [`RECIPE`], taken before recipes could have an adapter.
const RECIPE_FINGERPRINT: &str = "9b27d1e5044905559ac6f8a742e7719cfaa50eba98cb346a55d85fc0cf7429da";

/// The same recipe with an adapter.
fn with_adapter() -> String {
    RECIPE.replace(
        "\"checkpoint_every\": 10",
        r#""checkpoint_every": 10,
  "start": { "from": "run", "run": "run-0001" },
  "adapter": {
    "rank": 4,
    "alpha": 8.0,
    "targets": [
      { "tensor": "*/query" },
      { "tensor": "l*/weight", "block": "std.linear" }
    ]
  }"#,
    )
}

#[test]
fn a_recipe_without_an_adapter_reads_and_writes_as_before() {
    let recipe = Recipe::from_json(RECIPE.as_bytes()).unwrap();
    assert_eq!(recipe.adapter, None);
    recipe.check(&learning_limits()).unwrap();
    let written = String::from_utf8(recipe.to_json().unwrap()).unwrap();
    assert!(!written.contains("adapter"), "{written}");
    assert_eq!(Recipe::from_json(written.as_bytes()).unwrap(), recipe);
    assert_eq!(recipe.fingerprint().unwrap(), RECIPE_FINGERPRINT);
}

#[test]
fn a_recipe_with_an_adapter_reads_checks_and_writes_it() {
    let recipe = Recipe::from_json(with_adapter().as_bytes()).unwrap();
    let expected = LoraSpec {
        rank: 4,
        alpha: 8.0,
        targets: vec![
            LoraTarget {
                tensor: "*/query".to_owned(),
                block: None,
            },
            LoraTarget {
                tensor: "l*/weight".to_owned(),
                block: Some(BlockId::new("std.linear")),
            },
        ],
    };
    assert_eq!(recipe.adapter.as_ref(), Some(&expected));
    recipe.check(&learning_limits()).unwrap();
    let written = recipe.to_json().unwrap();
    assert_eq!(Recipe::from_json(&written).unwrap(), recipe);
    assert_ne!(recipe.fingerprint().unwrap(), RECIPE_FINGERPRINT);
}

#[test]
fn an_unknown_or_missing_field_of_an_adapter_is_refused() {
    for (from, to) in [
        ("\"rank\": 4,", "\"rank\": 4, \"dropout\": 0.1,"),
        ("\"rank\": 4,", ""),
        ("\"alpha\": 8.0,", ""),
        (
            "{ \"tensor\": \"*/query\" }",
            "{ \"tensor\": \"*/query\", \"x\": 1 }",
        ),
        (
            "{ \"tensor\": \"*/query\" }",
            "{ \"block\": \"std.linear\" }",
        ),
        ("\"rank\": 4", "\"rank\": -4"),
        ("\"rank\": 4", "\"rank\": 4.5"),
    ] {
        let text = with_adapter().replace(from, to);
        assert_ne!(text, with_adapter());
        let error = Recipe::from_json(text.as_bytes()).unwrap_err();
        assert_eq!(error.code(), "EL-IR-202", "{to}: {error}");
    }
}

#[test]
fn senseless_values_of_an_adapter_are_refused_and_named() {
    type Damage = (&'static str, fn(&mut LoraSpec));
    let damages: [Damage; 9] = [
        ("adapter.rank", |spec| spec.rank = 0),
        ("adapter.alpha", |spec| spec.alpha = 0.0),
        ("adapter.alpha", |spec| spec.alpha = -1.0),
        ("adapter.alpha", |spec| spec.alpha = f64::NAN),
        ("adapter.alpha", |spec| spec.alpha = f64::INFINITY),
        ("adapter.targets", |spec| spec.targets.clear()),
        ("adapter.targets[1].tensor", |spec| {
            spec.targets[1].tensor.clear()
        }),
        ("adapter.targets[0].tensor", |spec| {
            spec.targets[0].tensor = "a\u{7}b".to_owned()
        }),
        ("adapter.targets[1].block", |spec| {
            spec.targets[1].block = Some(BlockId::new("not an id"))
        }),
    ];
    let limits = learning_limits();
    for (field, damage) in damages {
        let mut recipe = Recipe::from_json(with_adapter().as_bytes()).unwrap();
        damage(recipe.adapter.as_mut().unwrap());
        let error = recipe.check(&limits).unwrap_err();
        match &error {
            FormatError::Invalid {
                file: FileKind::Recipe,
                field: named,
                ..
            } => assert_eq!(named, field, "{error}"),
            other => panic!("{field}: {other}"),
        }
    }

    let mut recipe = Recipe::from_json(with_adapter().as_bytes()).unwrap();
    let adapter = recipe.adapter.as_mut().unwrap();
    let target = adapter.targets[0].clone();
    adapter.targets = vec![target; limits.graph.max_nodes + 1];
    let error = recipe.check(&limits).unwrap_err();
    assert!(error.to_string().contains("adapter.targets"), "{error}");
}

#[test]
fn a_target_chooses_by_name_and_block() {
    let linear = BlockId::new("std.linear");
    let attention = BlockId::new("std.grouped_attention");
    let any = LoraTarget {
        tensor: "*/weight".to_owned(),
        block: None,
    };
    assert!(any.chooses("l1/weight", &linear));
    assert!(any.chooses("attn/weight", &attention));
    assert!(!any.chooses("l1/bias", &linear));
    let only_linear = LoraTarget {
        block: Some(linear.clone()),
        ..any
    };
    assert!(only_linear.chooses("l1/weight", &linear));
    assert!(!only_linear.chooses("attn/weight", &attention));
}
