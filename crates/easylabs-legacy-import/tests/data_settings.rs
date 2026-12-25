//! Dataset descriptions, preference pairs and settings.

mod common;

use common::{sample, sample_bytes, sorted};
use easylabs_ir::{DatasetFormat, DatasetManifest, Hardware, Language, SafetyProfile};
use easylabs_legacy_import::{
    ComputeWish, FileFacts, ImportReport, InterfaceSettings, Theme, dataset_from_human_preferences,
    dataset_from_manifest, dataset_from_text_job, facts_of, import_settings,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const SHA: &str = "8bd22a22d26ffa93a8862e9c2a32a89b8d4d07a2fb2032f3e767c7ecfcccbbeb";

fn ir_limits() -> easylabs_ir::Limits {
    SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 })
}

/// A manifest of a preference dataset in the layout of the old program; no real one
/// exists.
fn preference_manifest() -> Value {
    let file = |name: &str, bytes: u64| json!({"name": name, "bytes": bytes, "sha256": SHA});
    json!({
        "schema": "easylabs-preference-dataset-v1",
        "raw_sha256": SHA,
        "records": 3,
        "license_status": "declared_not_verified",
        "split_policy": "source_family_and_exact_prompt_isolation",
        "format": "explicit_text_prompt_chosen_rejected",
        "files": [file("provenance.jsonl", 400), file("train.jsonl", 100), file("dev.jsonl", 90), file("eval.jsonl", 80)],
        "splits": [{"id": "train", "pairs": 1}, {"id": "dev", "pairs": 1}, {"id": "eval", "pairs": 1}],
        "training_started": false
    })
}

/// A manifest of a curated text dataset in the layout of the old program; no real one exists.
fn curated_manifest() -> Value {
    let file = |bytes: u64| json!({"sha256": SHA, "bytes": bytes});
    json!({
        "schema": "easylabs-curated-text-dataset-v1",
        "raw_sha256": SHA,
        "raw_records": 6,
        "kept_records": 5,
        "same_split_duplicates_dropped": 1,
        "splits": [{"id": "train", "causal_documents": 2, "instruction_pairs": 1, "sha256": SHA}],
        "files": {"curated.jsonl": file(900), "train.txt": file(120), "sft.jsonl": file(80), "dev.jsonl": file(70), "eval.jsonl": file(60)},
        "policy": "exact normalized whitespace, source/family isolation, embedded holdout prompts of at least 16 bytes and 3 words",
        "license_status": "declared_not_verified",
        "model_started": false
    })
}

#[test]
fn a_preference_manifest_becomes_one_dataset() {
    let import =
        dataset_from_manifest(&preference_manifest(), "prefs", "data/prefs").expect("dataset");
    assert_eq!(import.manifests.len(), 1);
    let manifest = &import.manifests[0];
    assert_eq!(manifest.format, DatasetFormat::JsonLines);
    let splits: Vec<(&str, &str, u64)> = manifest
        .splits
        .iter()
        .map(|split| (split.name.as_str(), split.file.as_str(), split.bytes))
        .collect();
    assert_eq!(
        splits,
        [
            ("train", "data/prefs/train.jsonl", 100),
            ("validation", "data/prefs/dev.jsonl", 90),
            ("eval", "data/prefs/eval.jsonl", 80)
        ]
    );
    manifest.check(&ir_limits()).expect("a valid manifest");
    assert_eq!(
        sorted(import.report.lost_fields()),
        [
            "files[provenance.jsonl]",
            "format",
            "license_status",
            "raw_sha256",
            "records",
            "split_policy",
            "splits",
            "training_started"
        ]
    );
}

/// EasyLabs measures on the part `validation` only. A part held back under the old name `dev`
/// would never be measured on.
#[test]
fn the_part_an_old_preference_dataset_held_back_is_the_one_measured_on() {
    let import =
        dataset_from_manifest(&preference_manifest(), "prefs", "data/prefs").expect("dataset");
    let measured = import.manifests[0]
        .splits
        .iter()
        .find(|split| split.name == "validation")
        .expect("a part to measure on");
    assert_eq!(measured.file, "data/prefs/dev.jsonl");
}

/// The splits of `manifest` as pairs of a name and a file name.
fn split_files(manifest: &DatasetManifest) -> Vec<(&str, &str)> {
    let splits = manifest.splits.iter();
    splits
        .map(|split| {
            let file = split.file.rsplit('/').next().unwrap_or_default();
            (split.name.as_str(), file)
        })
        .collect()
}

/// This holds for every old dataset with parts. Where there are two parts beside the one to
/// train on, the second keeps its name, and the report says that a name changed.
#[test]
fn every_old_dataset_with_parts_has_one_to_measure_on() {
    let renamed = |report: &ImportReport| {
        let mut items = report.assumed.iter();
        let item = items.find(|item| item.field == "(split)");
        item.map(|item| (item.value.clone(), item.reason.clone()))
    };
    let validation = "\"validation\"";
    for (value, parts) in [
        (
            preference_manifest(),
            [
                ("train", "train.jsonl"),
                ("validation", "dev.jsonl"),
                ("eval", "eval.jsonl"),
            ],
        ),
        (
            curated_manifest(),
            [
                ("train", "sft.jsonl"),
                ("validation", "dev.jsonl"),
                ("eval", "eval.jsonl"),
            ],
        ),
    ] {
        let import = dataset_from_manifest(&value, "old", "data/old").expect("dataset");
        let manifest = import.manifests.last().expect("a manifest");
        assert_eq!(split_files(manifest), parts);
        let (shown, reason) = renamed(&import.report).expect("the new name is assumed");
        assert_eq!(shown, validation);
        assert!(reason.contains("calls this part dev"), "{reason}");
    }

    let found: BTreeMap<String, FileFacts> = ["train.txt", "sft.jsonl", "eval.jsonl"]
        .into_iter()
        .map(|name| {
            let bytes = sample_bytes(&format!("job/{name}"));
            (name.to_owned(), facts_of(&bytes))
        })
        .collect();
    let import = dataset_from_text_job(&sample("job/job.json"), "job", "data/job", &found)
        .expect("datasets");
    assert_eq!(
        split_files(&import.manifests[1]),
        [("train", "sft.jsonl"), ("validation", "eval.jsonl")]
    );
    let (shown, reason) = renamed(&import.report).expect("the new name is assumed");
    assert_eq!(shown, validation);
    assert!(reason.contains("held back eval"), "{reason}");
}

#[test]
fn a_curated_manifest_becomes_a_text_and_an_instruction_dataset() {
    let import =
        dataset_from_manifest(&curated_manifest(), "curated", "data/curated").expect("dataset");
    let names: Vec<(&str, DatasetFormat, usize)> = import
        .manifests
        .iter()
        .map(|manifest| {
            (
                manifest.name.as_str(),
                manifest.format,
                manifest.splits.len(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("curated-pretraining", DatasetFormat::Text, 1),
            ("curated-sft", DatasetFormat::JsonLines, 3)
        ]
    );
    for manifest in &import.manifests {
        manifest.check(&ir_limits()).expect("a valid manifest");
    }
    assert_eq!(
        sorted(import.report.lost_fields()),
        [
            "files[curated.jsonl]",
            "kept_records",
            "license_status",
            "model_started",
            "policy",
            "raw_records",
            "raw_sha256",
            "same_split_duplicates_dropped",
            "splits"
        ]
    );
}

#[test]
fn damaged_dataset_manifests_are_refused() {
    let mut missing = preference_manifest();
    missing["files"].as_array_mut().expect("list").remove(1);
    let mut checksum = preference_manifest();
    checksum["files"][1]["sha256"] = json!("ABC");
    let mut twice = preference_manifest();
    twice["files"][2]["name"] = json!("train.jsonl");
    let mut size = curated_manifest();
    size["files"]["train.txt"]["bytes"] = json!(-1);
    let mut extra = curated_manifest();
    extra["files"]["sft.jsonl"]["path"] = json!("../../secret");
    for case in [missing, checksum, twice, size, extra] {
        let error = dataset_from_manifest(&case, "x", "data/x").expect_err("refused");
        assert_eq!(error.code(), "EL-LEGACY-005", "{error}");
    }
}

#[test]
fn preference_pairs_collected_by_hand_become_a_file_and_a_manifest() {
    let pairs = json!({
        "schema": "kb-human-preferences-v1",
        "pairs": [
            {"prompt": "Ist Schnee weiß?", "chosen": "Ja", "rejected": "Nein", "source": "human_manual"},
            {"prompt": "2 + 2?", "chosen": "4", "rejected": "5", "source": "human_manual"}
        ]
    });
    let import = dataset_from_human_preferences(&pairs, "pairs", "data/pairs").expect("dataset");
    assert_eq!(import.report.lost_fields(), ["pairs[*].source"]);
    let file = &import.files[0];
    assert_eq!(file.path, "data/pairs/pairs.jsonl");
    let text = String::from_utf8(file.bytes.clone()).expect("text");
    assert_eq!(
        text,
        "{\"chosen\":\"Ja\",\"prompt\":\"Ist Schnee weiß?\",\"rejected\":\"Nein\"}\n{\"chosen\":\"4\",\"prompt\":\"2 + 2?\",\"rejected\":\"5\"}\n"
    );
    let split = &import.manifests[0].splits[0];
    assert_eq!(split.name, "train", "the split a training learns from");
    assert_eq!(split.sha256, facts_of(&file.bytes).sha256);
    import.manifests[0]
        .check(&ir_limits())
        .expect("a valid manifest");
    for broken in [
        json!({"schema": "kb-human-preferences-v1", "pairs": []}),
        json!({"schema": "kb-human-preferences-v1", "pairs": [{"prompt": 1, "chosen": "a", "rejected": "b", "source": "s"}]}),
        json!({"schema": "kb-human-preferences-v1", "pairs": [], "extra": 1}),
    ] {
        let error = dataset_from_human_preferences(&broken, "x", "data/x").expect_err("refused");
        assert_eq!(error.code(), "EL-LEGACY-005", "{error}");
    }
}

#[test]
fn the_real_text_job_finds_its_data_by_checksum() {
    let job = sample("job/job.json");
    let mut found: BTreeMap<String, FileFacts> = ["train.txt", "sft.jsonl", "eval.jsonl"]
        .into_iter()
        .map(|name| {
            (
                name.to_owned(),
                facts_of(&sample_bytes(&format!("job/{name}"))),
            )
        })
        .collect();
    let import = dataset_from_text_job(&job, "job", "data/job", &found).expect("datasets");
    assert_eq!(import.manifests[0].splits[0].file, "data/job/train.txt");
    assert_eq!(import.manifests[0].splits[0].bytes, 43);
    assert_eq!(import.manifests[1].splits.len(), 2);
    for manifest in &import.manifests {
        manifest.check(&ir_limits()).expect("a valid manifest");
    }
    found.insert("sft.jsonl".to_owned(), facts_of(b"changed"));
    let error = dataset_from_text_job(&job, "job", "data/job", &found).expect_err("changed data");
    assert_eq!(error.code(), "EL-LEGACY-006");
    found.remove("eval.jsonl");
    let error = dataset_from_text_job(&job, "job", "data/job", &found).expect_err("missing data");
    assert!(matches!(error.code(), "EL-LEGACY-006" | "EL-LEGACY-007"));
}

#[test]
fn the_settings_of_the_old_program_are_carried_over() {
    let mut value = sample("settings/Native-Preferences.json");
    let import = import_settings(&value, Some(16)).expect("settings");
    assert_eq!(
        import.settings.interface,
        Some(InterfaceSettings {
            expert: false,
            language: Language::En,
            theme: Theme::Light,
            scale_percent: 90,
        })
    );
    assert_eq!(
        import.settings.compute,
        ComputeWish {
            // 5 of 16 processors are 31.25 percent, rounded up.
            cpu_percent: Some(32),
            memory_mib: 768
        }
    );
    assert_eq!(
        sorted(import.report.lost_fields()),
        [
            "compute.gpu_percent_requested",
            "compute.npu_percent_requested",
            "compute.vram_mib_requested"
        ]
    );
    assert_eq!(
        import.report.assumed_fields(),
        ["compute.cpu_logical_budget"]
    );
    let unknown = import_settings(&value, None).expect("settings");
    assert_eq!(unknown.settings.compute.cpu_percent, None);
    assert!(
        unknown
            .report
            .lost_fields()
            .contains(&"compute.cpu_logical_budget")
    );
    // The other position of every switch.
    value["expert"] = json!(true);
    value["english"] = json!(false);
    value["theme"] = json!("dark");
    let other = import_settings(&value, Some(16)).expect("settings");
    assert_eq!(
        other.settings.interface,
        Some(InterfaceSettings {
            expert: true,
            language: Language::De,
            theme: Theme::Dark,
            scale_percent: 90,
        })
    );
}

#[test]
fn a_compute_profile_alone_is_read() {
    let profile = sample("job/unsupported.json")["profile"].clone();
    let import = import_settings(&profile, Some(2)).expect("profile");
    assert_eq!(import.settings.interface, None);
    assert_eq!(
        import.settings.compute,
        ComputeWish {
            cpu_percent: Some(100),
            memory_mib: 256
        }
    );
    assert!(
        import
            .report
            .lost
            .iter()
            .any(|item| item.field == "gpu_percent_requested" && item.value == "25")
    );
}

#[test]
fn damaged_settings_are_refused() {
    let value = sample("settings/Native-Preferences.json");
    let mut cases = Vec::new();
    for (path, replacement) in [
        ("/scale_percent", json!(74)),
        ("/scale_percent", json!(100.0)),
        ("/theme", json!("blue")),
        ("/english", json!(1)),
        ("/compute/ram_mib_budget", json!(8)),
        ("/compute/cpu_logical_budget", json!(u64::MAX)),
        ("/compute/schema", json!("kb-compute-profile-v2")),
        ("/token", json!("not a setting")),
    ] {
        let mut case = value.clone();
        match case.pointer_mut(path) {
            Some(slot) => *slot = replacement,
            None => {
                case["token"] = replacement;
            }
        }
        cases.push(case);
    }
    for case in cases {
        let error = import_settings(&case, Some(4)).expect_err("refused");
        assert_eq!(error.code(), "EL-LEGACY-005", "{case}: {error}");
    }
    let mut future = value.clone();
    future["schema"] = json!("kb-native-preferences-v2");
    assert_eq!(
        import_settings(&future, None).expect_err("v2").code(),
        "EL-LEGACY-004"
    );
}
