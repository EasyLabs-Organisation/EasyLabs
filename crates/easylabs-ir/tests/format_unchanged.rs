//! Files written before runs could start from weights, record extra files or report
//! measures keep their bytes and their fingerprints. The texts below stand for files on
//! disk; the values were taken with the program as it was before those fields existed.

use easylabs_ir::{EventLog, JsonFile, Recipe, RunManifest, fingerprint_json};

/// A recipe without any optional part.
const PLAIN: &str = r#"{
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

/// The manifest of a run with one block source.
const MANIFEST: &str = r#"{
  "schema_version": 1,
  "run_id": "run-0001",
  "created_utc": "2026-12-18T09:30:00Z",
  "recipe_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "graph_sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
  "dataset_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "blocks": [
    {
      "id": "my.loss",
      "file": "blocks/my.loss.formula",
      "sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"
    }
  ],
  "engine": { "name": "burn", "version": "0.22.1" },
  "device": "cpu",
  "profile": "learning",
  "free_profile_confirmed": false,
  "limits": {
    "graph": {
      "max_nodes": 64,
      "max_inputs_per_node": 8,
      "max_params_per_node": 16,
      "max_outputs": 8,
      "max_identifier_bytes": 64,
      "max_text_bytes": 8192
    },
    "worker": { "cpu_percent": 50, "memory_mib": 4096 },
    "training": { "max_steps": 2000, "max_batch": 64, "max_parameters": 2000000 },
    "formula": { "max_source_bytes": 2000, "max_nodes": 200, "max_constant": 1000000 },
    "files": {
      "max_file_bytes": 1048576,
      "max_streamed_bytes": 1073741824,
      "max_entries": 64
    }
  }
}"#;

/// One line of every kind of event there was.
const LOG: &str = concat!(
    r#"{"event":"started","schema_version":1,"run_id":"run-0001","step":0,"device":"cpu"}"#,
    "\n",
    r#"{"event":"step","step":1,"loss":2.5,"learning_rate":0.004}"#,
    "\n",
    r#"{"event":"checkpoint","step":1,"file":"checkpoints/step-1.safetensors","#,
    r#""sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}"#,
    "\n",
    r#"{"event":"cancelled","step":1}"#,
    "\n",
    r#"{"event":"started","schema_version":1,"run_id":"run-0001","step":1,"device":"cpu"}"#,
    "\n",
    r#"{"event":"failed","step":1,"code":"EL-WORKER-001","message":"stopped"}"#,
    "\n",
    r#"{"event":"started","schema_version":1,"run_id":"run-0001","step":1,"device":"cpu"}"#,
    "\n",
    r#"{"event":"finished","step":1,"loss":2.5}"#,
    "\n",
);

/// The recipe with `more` after its last field.
fn recipe_with(more: &str) -> String {
    PLAIN.replace(
        "\"checkpoint_every\": 10",
        &format!("\"checkpoint_every\": 10{more}"),
    )
}

/// What identifies a file: the fingerprint of its value, and the fingerprint of the exact
/// text EasyLabs writes for it.
fn identity<T: JsonFile>(text: &str) -> (String, String) {
    let value = T::from_json(text.as_bytes()).unwrap();
    let written = String::from_utf8(value.to_json().unwrap()).unwrap();
    (
        value.fingerprint().unwrap(),
        fingerprint_json(&serde_json::Value::String(written)),
    )
}

#[track_caller]
fn assert_identity(found: (String, String), value: &str, bytes: &str) {
    assert_eq!((found.0.as_str(), found.1.as_str()), (value, bytes));
}

#[test]
fn a_plain_recipe_keeps_its_fingerprint_and_its_bytes() {
    assert_identity(
        identity::<Recipe>(PLAIN),
        "9b27d1e5044905559ac6f8a742e7719cfaa50eba98cb346a55d85fc0cf7429da",
        "47155d585263659db1050498785fa37808e4b65b2c7409808a2897876c4342bf",
    );
}

#[test]
fn a_recipe_with_an_adapter_keeps_its_fingerprint_and_its_bytes() {
    let text = recipe_with(
        r#", "adapter": { "rank": 4, "alpha": 8.0, "targets": [ { "tensor": "*/query" } ] }"#,
    );
    assert_identity(
        identity::<Recipe>(&text),
        "ba4bf60c22959cb81388a74c714e4f0080c1f352da1fdc0578c667d3befcb2d1",
        "4bda12bfbe1383cfd6bd4ce00112a74234cd1f0891a91fe128aad16df3153589",
    );
}

#[test]
fn a_recipe_with_preference_pairs_keeps_its_fingerprint_and_its_bytes() {
    let text = recipe_with(r#", "preference": { "beta": 0.1 }"#);
    assert_identity(
        identity::<Recipe>(&text),
        "0979a4d0e6f6372707a498f0021f846ec1cad815d0fbd5bbb14c2a6d62128b21",
        "49294431cd920b3e37f3e73265a6139d0afd9460728bb41bf15d5e7803c2a12c",
    );
}

#[test]
fn a_run_manifest_keeps_its_fingerprint_and_its_bytes() {
    assert_identity(
        identity::<RunManifest>(MANIFEST),
        "c3c6fe0559253cca69bd6e8db7b6d343107a096bd50ec56b7f11f7e568146821",
        "5ffe14879701894b1a77cac247a5240985f0846978e7c6f0a4caa29eb55a9b43",
    );
}

#[test]
fn an_event_log_is_written_again_byte_for_byte() {
    let log = EventLog::parse(LOG.as_bytes()).unwrap();
    let written: String = log
        .events
        .iter()
        .map(|event| event.to_line().unwrap())
        .collect();
    assert_eq!(written, LOG);
}
