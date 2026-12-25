//! The catalog and the detector: the samples, every format of the catalog, damaged files
//! and hostile input.

mod common;

use common::{limits, put, sample, sample_path, scratch, transformer_weights};
use easylabs_legacy_import::{
    Handling, Key, LegacyLimits, Support, detect, format, formats, import_weights,
};
use std::collections::BTreeSet;

#[test]
fn every_format_has_a_unique_id_a_purpose_and_a_note() {
    let mut ids = BTreeSet::new();
    for spec in formats() {
        assert!(ids.insert(spec.id), "{} is listed twice", spec.id);
        assert!(!spec.purpose.is_empty(), "{}", spec.id);
        assert!(!spec.target.is_empty(), "{}", spec.id);
        assert!(
            !spec.note.is_empty(),
            "{}: every status needs its reason",
            spec.id
        );
    }
    assert!(
        formats().len() >= 100,
        "the old program wrote over 100 formats"
    );
}

/// EasyLabs trains adapters (LoRA) and on preference pairs (DPO) itself. What is said of an
/// old file about them is why it is not taken over and what the user can do instead: not
/// that EasyLabs lacks it, and nothing about plans.
#[test]
fn files_of_a_lora_or_dpo_training_say_what_the_user_can_do_instead() {
    let about = |id: &str| id.contains("graph-lora") || id.contains("graph-dpo");
    let notes = formats().iter().filter(|spec| about(spec.id));
    let mut texts: Vec<&str> = notes.map(|spec| spec.note).collect();
    assert!(texts.len() >= 15, "{} formats", texts.len());
    let adapter = import_weights(&sample("adapt/adapter.json"), &limits()).expect("LoRA");
    texts.push(&adapter.convertibility.reason);
    for text in texts {
        assert!(text.contains("can be"), "{text}");
        assert!(text.contains("in the area Train"), "{text}");
        for denied in ["not in EasyLabs", "has no adapters", " yet"] {
            assert!(!text.contains(denied), "{text}");
        }
    }
    for spec in formats() {
        assert!(!spec.note.contains("design phase"), "{}", spec.id);
    }
}

#[test]
fn the_main_formats_of_the_old_program_are_in_the_catalog() {
    for id in [
        "ai-studio-project-v1",
        "easy-labs-tensor-graph-v1",
        "studio-architecture-a01",
        "classic-graph-v0.1-v0.2",
        "kb-lab-order-v1",
        "kb-lab-order-v2",
        "kb-lab-job-receipt-v1",
        "kb-lab-job-receipt-v2",
        "kb-lab-mid-job-receipt-v1",
        "kb-text-worker-job-v1",
        "kb-native-text-worker-job-v2",
        "kb-native-text-mid-worker-job-v1",
        "easylabs-preference-dataset-v1",
        "easylabs-curated-text-dataset-v1",
        "kb-native-preferences-v1",
        "kb-neural-text-v1",
        "kb-neural-text-v2",
        "kb-neural-text-mid-v1",
        "kb-native-lora-v1",
        "kb-native-output-bias-v1",
        "kb-openweight-logit-adapter-v1",
        "safetensors-weights",
        "sqlite-database",
        "sqlite3-database",
    ] {
        assert!(format(id).is_some(), "{id} is missing");
    }
}

#[test]
fn the_samples_are_recognized() {
    let cases = [
        ("architektur/Beispiel_GRU.json", "studio-architecture-a01"),
        (
            "architektur/Beispiel_Transformer.json",
            "studio-architecture-a01",
        ),
        (
            "architektur/Lauf_Transformer_A01/architecture.json",
            "studio-architecture-a01",
        ),
        (
            "architektur/Lauf_Transformer_A01/report.json",
            "architecture-toy-run-a01",
        ),
        ("algorithmen/Graph_A.json", "studio-architecture-a01"),
        (
            "classic/Qwen_Beispielprojekt.json",
            "classic-graph-v0.1-v0.2",
        ),
        ("plattform/beispiel_plattform.json", "ai-studio-project-v1"),
        ("plattform/letzter_plattformlauf.json", "ai-studio-run-v1"),
        ("job/job.json", "kb-text-worker-job-v1"),
        ("job/unsupported.json", "kb-text-worker-job-v1"),
        ("job/train.txt", "text-dataset-file"),
        ("job/sft.jsonl", "text-dataset-file"),
        ("job/eval.jsonl", "text-dataset-file"),
        ("worker-output/report.json", "kb-text-worker-report-v1"),
        ("worker-output/pre-checkpoint.json", "kb-neural-text-v1"),
        ("adapt/adapter.json", "kb-native-lora-v1"),
        ("adapt/output-bias.json", "kb-native-output-bias-v1"),
        ("misc/limits.json", "kb-hard-limits-v1"),
        (
            "misc/smollm2-adapter.json",
            "kb-openweight-logit-adapter-v1",
        ),
        ("misc/lab-smoke.json", "kb-lab-smoke-v1"),
        (
            "settings/Native-Preferences.json",
            "kb-native-preferences-v1",
        ),
    ];
    let weights = put(
        &scratch("weights"),
        "model.safetensors",
        &transformer_weights(),
    );
    let mut paths: Vec<(std::path::PathBuf, &str)> = cases
        .iter()
        .map(|(file, expected)| (sample_path(file), *expected))
        .collect();
    paths.push((weights, "safetensors-weights"));
    for (file, expected) in paths {
        let shown = file.display().to_string();
        let detection = detect(&file, &limits()).expect(&shown);
        assert_eq!(detection.format_id(), Some(expected), "{shown}");
        assert_eq!(detection.damage, None, "{shown}");
        assert!(!detection.cut, "{shown}");
    }
}

#[test]
fn the_handling_follows_the_status_of_the_format() {
    let partial = detect(&sample_path("job/job.json"), &limits()).expect("job");
    assert!(
        matches!(partial.handling, Handling::Partial { ref lost } if lost.contains("compute profile"))
    );
    let view = detect(&sample_path("misc/limits.json"), &limits()).expect("limits");
    assert!(matches!(view.handling, Handling::ViewOnly { .. }));
    let folder = scratch("handling");
    let database = put(
        &folder,
        "laeufe.sqlite",
        b"SQLite format 3\0rest of the page",
    );
    let detection = detect(&database, &limits()).expect("database");
    assert_eq!(detection.format_id(), Some("sqlite-database"));
    assert!(
        matches!(detection.handling, Handling::Unsupported { ref reason } if reason.contains("SQLite"))
    );
    assert_eq!(
        format("sqlite-database").map(|spec| spec.support),
        Some(Support::Unsupported)
    );
}

#[test]
fn damaged_files_are_reported_not_guessed() {
    let folder = scratch("damaged");
    let cases: [(&str, &[u8], &str); 6] = [
        (
            "cut.json",
            br#"{"schema":"kb-text-worker-job-v1","files":["#,
            "not valid JSON",
        ),
        (
            "twice.json",
            br#"{"schema":"kb-lab-order-v1","schema":"kb-lab-order-v2"}"#,
            "appears twice",
        ),
        ("short.safetensors", b"\x10\0\0", "shorter than eight bytes"),
        (
            "gap.safetensors",
            b"\x02\0\0\0\0\0\0\0{}\0\0\0\0",
            "cover 0 bytes",
        ),
        ("fake.sqlite3", b"not a database at all", "SQLite"),
        ("broken.jsonl", b"{\"id\":1,\n", "not a JSON object"),
    ];
    for (name, bytes, expected) in cases {
        let path = put(&folder, name, bytes);
        let detection = detect(&path, &limits()).expect(name);
        let damage = detection.damage.clone().unwrap_or_default();
        assert!(damage.contains(expected), "{name}: {damage}");
        assert!(
            matches!(detection.handling, Handling::Unsupported { .. }),
            "{name}"
        );
    }
}

#[test]
fn hostile_input_does_not_crash_the_detector() {
    let folder = scratch("hostile");
    let mut deep = "[".repeat(100_000);
    deep.push_str(&"]".repeat(100_000));
    let huge_header = [0xff_u8; 16];
    let cases: [(&str, Vec<u8>); 6] = [
        ("deep.json", deep.into_bytes()),
        ("number.json", br#"{"schema":1e999999,"x":-0}"#.to_vec()),
        ("wrong.json", br#"{"schema":["kb-lab-order-v1"]}"#.to_vec()),
        ("huge.safetensors", huge_header.to_vec()),
        ("binary.json", vec![0, 159, 146, 150, 255, 254]),
        ("empty.json", Vec::new()),
    ];
    for (name, bytes) in cases {
        let path = put(&folder, name, &bytes);
        let detection = detect(&path, &limits()).expect(name);
        assert!(
            detection.format.is_none() || detection.damage.is_some(),
            "{name}: {detection:?}"
        );
    }
}

#[test]
fn the_detector_reads_no_more_than_its_bound() {
    let folder = scratch("bound");
    let mut text = br#"{"padding":""#.to_vec();
    text.extend(std::iter::repeat_n(b'x', 10_000));
    text.extend_from_slice(br#"","schema":"kb-lab-order-v1"}"#);
    let path = put(&folder, "late-schema.json", &text);
    let small = LegacyLimits {
        max_probe_bytes: 1_000,
        ..limits()
    };
    let detection = detect(&path, &small).expect("cut");
    assert!(detection.cut);
    assert_eq!(detection.format, None);
    let whole = detect(&path, &limits()).expect("whole");
    assert_eq!(whole.format_id(), Some("kb-lab-order-v1"));
}

#[test]
fn every_sample_is_of_a_kind_the_repository_keeps() {
    // The repository ignores weights, binaries, archives and run output, so a sample of
    // such a kind would be missing from every fresh checkout.
    let ignored_files = [".safetensors", ".gguf", ".exe", ".dll", ".pdb", ".zip"];
    let ignored_folders = ["target", "models", "runs"];
    let mut pending = vec![sample_path("")];
    let mut count = 0;
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).expect("folder") {
            let path = entry.expect("entry").path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .expect("name")
                .to_ascii_lowercase();
            if path.is_dir() {
                assert!(!ignored_folders.contains(&name.as_str()), "{name}");
                pending.push(path);
            } else {
                assert!(
                    !ignored_files.iter().any(|end| name.ends_with(end)),
                    "{name}"
                );
                count += 1;
            }
        }
    }
    assert!(count > 0);
}

#[test]
fn a_complete_prefix_of_a_longer_file_is_marked_as_cut() {
    let folder = scratch("prefix");
    let path = put(&folder, "probe.json", b"{}junk");
    let small = LegacyLimits {
        max_probe_bytes: 2,
        ..limits()
    };
    let detection = detect(&path, &small).expect("detection");
    assert!(detection.cut, "the detector read 2 of 6 bytes");
}

/// 50,000 different top fields: the detector notes each field once and checks it against
/// a set; comparing every field with every earlier one took 1,249,975,000 comparisons.
/// The test does not measure time: a run that compares every pair would not end in any
/// time a test run allows.
#[test]
fn many_top_fields_are_read_in_linear_time() {
    let mut text = String::from("{");
    for index in 0..50_000 {
        if index > 0 {
            text.push(',');
        }
        text.push_str(&format!("\"f{index}\":0"));
    }
    text.push('}');
    let folder = scratch("many-fields");
    let path = put(&folder, "many.json", text.as_bytes());
    let detection = detect(&path, &limits()).expect("detection");
    assert!(!detection.cut);
    assert_eq!(detection.damage, None);
}

/// A small file of the format `id` as its key describes it: the file name and content
/// that make the detector take it for that format, and nothing more.
fn minimal(id: &str, key: Key) -> (String, Vec<u8>) {
    let object = |fields: &[&str]| {
        let map: serde_json::Map<String, serde_json::Value> = fields
            .iter()
            .map(|field| ((*field).to_owned(), serde_json::json!("x")))
            .collect();
        serde_json::to_vec(&map).expect("json")
    };
    match key {
        Key::Schema => ("file.json".to_owned(), object_with_schema(id)),
        Key::Inner(field) => (
            "file.json".to_owned(),
            serde_json::to_vec(&serde_json::json!({ field: {"schema": id} })).expect("json"),
        ),
        Key::Fields(fields) if fields.contains(&"sha256") => {
            let mut line = object(fields);
            line.push(b'\n');
            ("manifest.jsonl".to_owned(), line)
        }
        Key::Fields(fields) | Key::FieldsInclude(fields) => {
            ("file.json".to_owned(), object(fields))
        }
        Key::FileName(names) => {
            let name = names[0];
            let content = if name.ends_with(".json") {
                b"{}".to_vec()
            } else {
                b"x".to_vec()
            };
            (name.to_owned(), content)
        }
        Key::Extension("safetensors") => ("file.safetensors".to_owned(), transformer_weights()),
        Key::Extension(extension) if extension.starts_with("sqlite") => {
            (format!("file.{extension}"), b"SQLite format 3\0".to_vec())
        }
        // A notebook is one only with its cells and format version.
        Key::Extension(extension) => (
            format!("file.{extension}"),
            br#"{"cells":[],"nbformat":4}"#.to_vec(),
        ),
    }
}

fn object_with_schema(id: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({"schema": id})).expect("json")
}

/// Each of the formats of the catalog is recognized from a file that has only its key,
/// not just the ones a sample stands for.
#[test]
fn every_format_of_the_catalog_is_recognized_by_its_key() {
    let folder = scratch("every-format");
    let mut wrong = Vec::new();
    for (index, spec) in formats().iter().enumerate() {
        let (name, bytes) = minimal(spec.id, spec.key);
        let path = put(&folder.join(index.to_string()), &name, &bytes);
        match detect(&path, &limits()) {
            Ok(detection) if detection.format_id() == Some(spec.id) => {}
            other => wrong.push(format!("{}: {other:?}", spec.id)),
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {}:\n{}",
        wrong.len(),
        formats().len(),
        wrong.join("\n")
    );
}
