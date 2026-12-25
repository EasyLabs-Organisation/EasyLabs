//! The weights a run starts from, in its recipe and in its manifest, and the files of a run
//! beside its checkpoints.

mod common;

use common::learning_limits;
use easylabs_ir::{
    FileKind, FormatError, JsonFile, LoraSpec, LoraTarget, PreferenceSpec, Recipe, RunFileKind,
    RunFileRecord, RunManifest, StartRecord, StartWeights,
};

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

const RECIPE: &str = r#"{
  "schema_version": 1,
  "graph": "graphs/tiny-transformer.json",
  "data": "data/tiny-text.json",
  "loss": { "id": "std.cross_entropy" },
  "optimizer": { "id": "std.adamw" },
  "schedule": { "id": "std.constant" },
  "steps": 30,
  "batch": 12,
  "seed": 17,
  "device": "cpu",
  "checkpoint_every": 10
}"#;

/// The recipe with the start `start`, a JSON value.
fn with_start(start: &str) -> String {
    RECIPE.replace(
        "\"checkpoint_every\": 10",
        &format!("\"checkpoint_every\": 10, \"start\": {start}"),
    )
}

fn recipe(start: Option<StartWeights>) -> Recipe {
    Recipe {
        start,
        ..Recipe::from_json(RECIPE.as_bytes()).unwrap()
    }
}

fn manifest() -> RunManifest {
    let value = serde_json::json!({
        "schema_version": 1,
        "run_id": "run-0002",
        "created_utc": "2026-12-21T09:30:00Z",
        "recipe_sha256": SHA,
        "graph_sha256": SHA,
        "dataset_sha256": SHA,
        "blocks": [],
        "engine": { "name": "burn", "version": "0.22.1" },
        "device": "cpu",
        "profile": "learning",
        "free_profile_confirmed": false,
        "limits": learning_limits(),
    });
    RunManifest::from_json(value.to_string().as_bytes()).unwrap()
}

fn run(name: &str, step: Option<u64>) -> StartWeights {
    StartWeights::Run {
        run: name.to_owned(),
        step,
    }
}

fn model(name: &str) -> StartWeights {
    StartWeights::Model {
        name: name.to_owned(),
    }
}

/// The field a refusal of `file` names.
#[track_caller]
fn refused_field(error: FormatError, expected: FileKind) -> String {
    match error {
        FormatError::Invalid { file, field, .. } if file == expected => field,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_start_reads_checks_and_writes_in_each_of_its_forms() {
    for (text, start) in [
        (
            r#"{ "from": "run", "run": "run-0001", "step": 120 }"#,
            run("run-0001", Some(120)),
        ),
        (
            r#"{ "from": "run", "run": "run-0001" }"#,
            run("run-0001", None),
        ),
        (
            r#"{ "from": "model", "name": "smollm2" }"#,
            model("smollm2"),
        ),
    ] {
        let read = Recipe::from_json(with_start(text).as_bytes()).unwrap();
        assert_eq!(read, recipe(Some(start)));
        read.check(&learning_limits()).unwrap();
        let written = read.to_json().unwrap();
        assert_eq!(Recipe::from_json(&written).unwrap(), read);
        let value: serde_json::Value = serde_json::from_slice(&written).unwrap();
        let stated: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(value["start"], stated);
        assert_ne!(
            read.fingerprint().unwrap(),
            recipe(None).fingerprint().unwrap()
        );
    }
}

#[test]
fn a_start_of_another_form_is_refused() {
    for text in [
        r#"{ "from": "run" }"#,
        r#"{ "from": "run", "run": "run-0001", "name": "x" }"#,
        r#"{ "from": "model", "name": "x", "step": 1 }"#,
        r#"{ "from": "web", "name": "x" }"#,
        r#"{ "run": "run-0001" }"#,
        r#"{ "from": "run", "run": "run-0001", "step": -1 }"#,
        r#"["run", "run-0001"]"#,
        r#""run-0001""#,
    ] {
        let error = Recipe::from_json(with_start(text).as_bytes()).unwrap_err();
        assert_eq!(error.code(), "EL-IR-202", "{text}: {error}");
    }
}

#[test]
fn a_start_that_names_no_folder_or_no_step_is_refused_and_named() {
    let long = "a".repeat(learning_limits().graph.max_identifier_bytes + 1);
    for (start, field) in [
        (run("../run-0001", None), "start.run"),
        (run("", None), "start.run"),
        (run("CON", None), "start.run"),
        (run(&long, None), "start.run"),
        (run("run-0001", Some(0)), "start.step"),
        (model("a/b"), "start.name"),
        (model("model."), "start.name"),
    ] {
        let error = recipe(Some(start)).check(&learning_limits()).unwrap_err();
        assert_eq!(refused_field(error, FileKind::Recipe), field);
    }
}

#[test]
fn an_adapter_or_preference_pairs_without_a_start_are_refused_at_the_start() {
    let adapter = LoraSpec {
        rank: 2,
        alpha: 4.0,
        targets: vec![LoraTarget {
            tensor: "*/query".to_owned(),
            block: None,
        }],
    };
    let preference = PreferenceSpec { beta: 0.1 };
    for (adapter, preference) in [
        (Some(adapter.clone()), None),
        (None, Some(preference)),
        (Some(adapter), Some(preference)),
    ] {
        let without = Recipe {
            adapter,
            preference,
            ..recipe(None)
        };
        let error = without.check(&learning_limits()).unwrap_err();
        assert_eq!(refused_field(error, FileKind::Recipe), "start");
        let with = Recipe {
            start: Some(run("run-0001", None)),
            ..without
        };
        with.check(&learning_limits()).unwrap();
    }
}

#[test]
fn a_manifest_records_its_start_and_its_files() {
    let plain = String::from_utf8(manifest().to_json().unwrap()).unwrap();
    assert!(
        !plain.contains("\"start\"") && !plain.contains("\"files\": ["),
        "{plain}"
    );
    for source in [run("run-0001", Some(6)), model("smollm2")] {
        let recorded = RunManifest {
            start: Some(StartRecord {
                source,
                sha256: SHA.to_owned(),
            }),
            files: vec![RunFileRecord {
                kind: RunFileKind::MergedWeights,
                file: "files/merged.safetensors".to_owned(),
                sha256: SHA.to_owned(),
                bytes: 512,
            }],
            ..manifest()
        };
        recorded.check(&learning_limits()).unwrap();
        let written = recorded.to_json().unwrap();
        assert_eq!(RunManifest::from_json(&written).unwrap(), recorded);
    }
}

#[test]
fn a_manifest_with_a_bad_start_or_file_is_refused_with_the_field() {
    let limits = learning_limits();
    let file = |path: &str| RunFileRecord {
        kind: RunFileKind::Adapter,
        file: path.to_owned(),
        sha256: SHA.to_owned(),
        bytes: 1,
    };
    let start = |source, sha256: &str| {
        Some(StartRecord {
            source,
            sha256: sha256.to_owned(),
        })
    };
    let cases = [
        // The step is known once the weights are read, so a record without one is wrong.
        (
            start(run("run-0001", None), SHA),
            vec![],
            "start.source.step",
        ),
        (start(run("a/b", Some(1)), SHA), vec![], "start.source.run"),
        (start(model("m"), "abc"), vec![], "start.sha256"),
        (None, vec![file("../adapter")], "files[0].file"),
        (None, vec![file("a"), file("A")], "files[1].file"),
        (
            None,
            vec![RunFileRecord {
                sha256: "abc".to_owned(),
                ..file("a")
            }],
            "files[0].sha256",
        ),
        (
            None,
            vec![RunFileRecord {
                bytes: limits.files.max_streamed_bytes + 1,
                ..file("a")
            }],
            "files[0].bytes",
        ),
    ];
    for (start, files, field) in cases {
        let run = RunManifest {
            start,
            files,
            ..manifest()
        };
        let error = run.check(&limits).unwrap_err();
        assert_eq!(refused_field(error, FileKind::RunManifest), field);
    }
}
