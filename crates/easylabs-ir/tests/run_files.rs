//! The JSON files of a run: recipe, run manifest and dataset manifest.

mod common;

use common::{HARDWARE, learning_limits, scratch_folder};
use easylabs_ir::{
    BlockId, BlockSource, BlockUse, ClassName, DatasetFormat, DatasetManifest, DatasetSplit,
    DeviceChoice, EngineInfo, FileKind, FormatError, JsonFile, MigrateError, ParamValue, Recipe,
    RunManifest, SCHEMA_VERSION, SafetyProfile,
};
use std::{collections::BTreeMap, fs};

/// A change that makes one field of a value invalid.
type Damage<T> = fn(&mut T);

/// A change that makes one field of a recipe invalid and may look at the limits.
type RecipeDamage = Box<dyn Fn(&mut Recipe)>;

const RECIPE: &str = r#"{
  "schema_version": 1,
  "graph": "graphs/tiny-transformer.json",
  "data": "data/tiny-text.json",
  "loss": { "id": "std.cross_entropy" },
  "optimizer": { "id": "std.adamw", "params": { "lr": 0.004, "weight_decay": 0.01 } },
  "schedule": { "id": "std.cosine", "params": { "warmup_steps": 5 } },
  "steps": 30,
  "batch": 12,
  "seed": 17,
  "device": "cpu",
  "checkpoint_every": 10
}"#;

const SHA_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn recipe() -> Recipe {
    Recipe::from_json(RECIPE.as_bytes()).unwrap()
}

fn manifest() -> RunManifest {
    RunManifest {
        schema_version: SCHEMA_VERSION,
        run_id: "run-0001".into(),
        created_utc: "2026-12-18T09:30:00Z".into(),
        recipe_sha256: SHA_A.into(),
        graph_sha256: SHA_B.into(),
        dataset_sha256: SHA_A.into(),
        blocks: vec![BlockSource {
            id: BlockId::new("my.loss"),
            file: "bausteine/my.loss.formula".into(),
            sha256: SHA_B.into(),
        }],
        engine: EngineInfo {
            name: "burn".into(),
            version: "0.22.1".into(),
        },
        device: "cpu".into(),
        profile: SafetyProfile::Learning,
        free_profile_confirmed: false,
        limits: learning_limits(),
        start: None,
        files: Vec::new(),
    }
}

fn dataset() -> DatasetManifest {
    DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: "tiny-text".into(),
        title: None,
        format: DatasetFormat::Text,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: vec![
            DatasetSplit {
                name: "train".into(),
                file: "data/tiny-text/train.txt".into(),
                sha256: SHA_A.into(),
                bytes: 4_096,
            },
            DatasetSplit {
                name: "validation".into(),
                file: "data/tiny-text/validation.txt".into(),
                sha256: SHA_B.into(),
                bytes: 512,
            },
        ],
    }
}

#[test]
fn a_recipe_becomes_typed_values() {
    let recipe = recipe();
    assert_eq!(recipe.graph, "graphs/tiny-transformer.json");
    assert_eq!(
        recipe.loss,
        BlockUse {
            id: BlockId::new("std.cross_entropy"),
            params: BTreeMap::new()
        }
    );
    assert_eq!(recipe.optimizer.params["lr"], ParamValue::Float(0.004));
    assert_eq!(recipe.schedule.params["warmup_steps"], ParamValue::Int(5));
    assert_eq!((recipe.steps, recipe.batch, recipe.seed), (30, 12, 17));
    assert_eq!(recipe.device, DeviceChoice::Cpu);
    assert_eq!(recipe.checkpoint_every, 10);
    recipe.check(&learning_limits()).unwrap();
}

#[test]
fn a_recipe_survives_writing_and_reading_with_the_same_fingerprint() {
    let written = recipe().to_json().unwrap();
    assert_eq!(written.last(), Some(&b'\n'));
    let again = Recipe::from_json(&written).unwrap();
    assert_eq!(again, recipe());
    assert_eq!(
        again.fingerprint().unwrap(),
        recipe().fingerprint().unwrap()
    );
    let mut other = recipe();
    other.seed += 1;
    assert_ne!(
        other.fingerprint().unwrap(),
        recipe().fingerprint().unwrap()
    );
}

#[test]
fn an_unknown_field_in_a_recipe_is_refused_and_named() {
    let text = RECIPE.replace("\"steps\": 30,", "\"steps\": 30, \"epochs\": 2,");
    let error = Recipe::from_json(text.as_bytes()).unwrap_err();
    assert!(matches!(
        error,
        FormatError::NotThisFormat {
            file: FileKind::Recipe,
            ..
        }
    ));
    assert_eq!(error.code(), "EL-IR-202");
    assert!(error.to_string().contains("epochs"), "{error}");

    let nested = RECIPE.replace(
        "\"id\": \"std.cross_entropy\"",
        "\"id\": \"std.cross_entropy\", \"weight\": 1",
    );
    assert_eq!(
        Recipe::from_json(nested.as_bytes()).unwrap_err().code(),
        "EL-IR-202"
    );
}

#[test]
fn a_recipe_with_a_missing_or_mistyped_field_is_refused() {
    for (from, to) in [
        ("\"seed\": 17,", ""),
        ("\"steps\": 30", "\"steps\": -30"),
        ("\"steps\": 30", "\"steps\": 30.5"),
        ("\"device\": \"cpu\"", "\"device\": \"quantum\""),
        ("\"lr\": 0.004", "\"lr\": null"),
        ("\"lr\": 0.004", "\"lr\": [0.004]"),
    ] {
        let text = RECIPE.replace(from, to);
        assert_ne!(text, RECIPE);
        let error = Recipe::from_json(text.as_bytes()).unwrap_err();
        assert_eq!(error.code(), "EL-IR-202", "{to}");
    }
}

#[test]
fn a_recipe_written_as_lists_is_refused() {
    let positional = RECIPE.replace(
        "{ \"id\": \"std.cross_entropy\" }",
        "[\"std.cross_entropy\", {}]",
    );
    assert_ne!(positional, RECIPE);
    let error = Recipe::from_json(positional.as_bytes()).unwrap_err();
    assert_eq!(error.code(), "EL-IR-202");
    assert!(error.to_string().contains("loss"), "{error}");
}

#[test]
fn a_recipe_of_a_newer_program_is_refused_as_such() {
    let text = RECIPE.replace("\"schema_version\": 1", "\"schema_version\": 7");
    let error = Recipe::from_json(text.as_bytes()).unwrap_err();
    assert_eq!(
        error,
        FormatError::Migrate(MigrateError::NewerThanProgram {
            found: 7,
            supported: SCHEMA_VERSION
        })
    );
}

#[test]
fn a_half_written_recipe_is_refused() {
    let folder = scratch_folder("recipe-torn");
    let path = folder.join("recipe.json");
    for cut in [0, 1, RECIPE.len() / 3, RECIPE.len() - 1] {
        fs::write(&path, &RECIPE.as_bytes()[..cut]).unwrap();
        let error = Recipe::load(&path).unwrap_err();
        assert_eq!(error.code(), "EL-IR-003", "cut at {cut}");
    }
    fs::write(&path, RECIPE).unwrap();
    assert_eq!(Recipe::load(&path).unwrap(), recipe());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_recipe_outside_the_limits_is_refused_with_the_field() {
    let limits = learning_limits();
    let cases: [(&str, RecipeDamage); 12] = [
        ("steps", Box::new(|recipe| recipe.steps = 0)),
        (
            "steps",
            Box::new(move |recipe| recipe.steps = limits.training.max_steps + 1),
        ),
        ("batch", Box::new(|recipe| recipe.batch = 0)),
        (
            "batch",
            Box::new(move |recipe| recipe.batch = limits.training.max_batch + 1),
        ),
        (
            "checkpoint_every",
            Box::new(|recipe| recipe.checkpoint_every = 0),
        ),
        (
            "graph",
            Box::new(|recipe| recipe.graph = "../other/graph.json".into()),
        ),
        (
            "graph",
            Box::new(|recipe| recipe.graph = "C:/graphs/graph.json".into()),
        ),
        (
            "data",
            Box::new(|recipe| recipe.data = "/etc/passwd".into()),
        ),
        (
            "data",
            Box::new(|recipe| recipe.data = "data\\tiny.json".into()),
        ),
        (
            "loss.id",
            Box::new(|recipe| recipe.loss.id = BlockId::new("no such block")),
        ),
        (
            "optimizer.params.lr",
            Box::new(|recipe| {
                recipe
                    .optimizer
                    .params
                    .insert("lr".into(), ParamValue::Float(f64::NAN));
            }),
        ),
        (
            "schedule.params",
            Box::new(|recipe| {
                recipe
                    .schedule
                    .params
                    .insert("bad name".into(), ParamValue::Int(1));
            }),
        ),
    ];
    for (field, damage) in cases {
        let mut recipe = recipe();
        damage(&mut recipe);
        let error = recipe.check(&limits).unwrap_err();
        assert_eq!(error.code(), "EL-IR-203", "{field}");
        assert!(
            matches!(&error, FormatError::Invalid { file: FileKind::Recipe, field: found, .. } if found == field),
            "{field}: {error:?}"
        );
    }
}

#[test]
fn a_recipe_with_a_value_that_is_not_finite_cannot_be_written() {
    let mut recipe = recipe();
    recipe
        .optimizer
        .params
        .insert("lr".into(), ParamValue::Float(f64::INFINITY));
    assert_eq!(recipe.to_json().unwrap_err().code(), "EL-IR-204");
    assert_eq!(recipe.fingerprint().unwrap_err().code(), "EL-IR-204");
}

#[test]
fn paths_that_name_a_windows_device_are_refused() {
    let limits = learning_limits();
    for path in [
        "graphs/NUL",
        "con",
        "graphs/com1.json",
        "graphs/COM0.json",
        "graphs/lpt0",
        "graphs/COM¹.json",
        "graphs/LPT³",
        "graphs/nul .json",
        "graphs/aux  .txt",
        "graphs/graph?.json",
        "graphs/a*.json",
        "graphs/a./b.json",
        "graphs//b.json",
        "graphs/./b.json",
        "",
    ] {
        let mut recipe = recipe();
        recipe.graph = path.into();
        assert!(recipe.check(&limits).is_err(), "{path:?}");
    }
}

#[test]
fn a_run_manifest_survives_writing_and_reading() {
    let written = manifest().to_json().unwrap();
    assert_eq!(RunManifest::from_json(&written).unwrap(), manifest());
    manifest().check(&learning_limits()).unwrap();
}

#[test]
fn a_run_in_the_free_profile_needs_its_confirmation_on_record() {
    let mut run = manifest();
    run.profile = SafetyProfile::Free;
    let allowed = SafetyProfile::Free.limits(&HARDWARE);
    let error = run.check(&allowed).unwrap_err();
    assert!(
        matches!(&error, FormatError::Invalid { file: FileKind::RunManifest, field, .. } if field == "free_profile_confirmed"),
        "{error:?}"
    );
    run.free_profile_confirmed = true;
    run.check(&allowed).unwrap();
}

#[test]
fn a_run_manifest_cannot_raise_its_own_limits_or_confirm_itself() {
    // A foreign manifest that records the free profile, its own confirmation and the
    // largest limits there are.
    let mut run = manifest();
    run.profile = SafetyProfile::Free;
    run.free_profile_confirmed = true;
    run.limits = SafetyProfile::Free.limits(&HARDWARE);
    let allowed = learning_limits();
    let error = run.check(&allowed).unwrap_err();
    assert_eq!(error.code(), "EL-IR-203");
    assert!(
        matches!(&error, FormatError::Invalid { file: FileKind::RunManifest, field, .. } if field.starts_with("limits.")),
        "{error:?}"
    );

    // One field above what this machine allows is enough.
    let mut run = manifest();
    run.limits.worker.cpu_percent = allowed.worker.cpu_percent + 1;
    let error = run.check(&allowed).unwrap_err();
    assert!(
        matches!(&error, FormatError::Invalid { field, .. } if field == "limits.worker.cpu_percent"),
        "{error:?}"
    );
    let mut run = manifest();
    run.limits.files.max_streamed_bytes = allowed.files.max_streamed_bytes + 1;
    let error = run.check(&allowed).unwrap_err();
    assert!(
        matches!(&error, FormatError::Invalid { field, .. } if field == "limits.files.max_streamed_bytes"),
        "{error:?}"
    );

    // Limits below what this machine allows are a record like any other.
    let mut run = manifest();
    run.limits.training.max_steps = 1;
    run.check(&allowed).unwrap();
}

#[test]
fn a_run_manifest_with_a_bad_entry_is_refused_with_the_field() {
    let cases: [(&str, Damage<RunManifest>); 10] = [
        ("run_id", |run| run.run_id = "../run".into()),
        // The name of a run is the name of its folder.
        ("run_id", |run| run.run_id = "CON".into()),
        ("run_id", |run| run.run_id = "nul.run".into()),
        ("run_id", |run| run.run_id = "run-1.".into()),
        ("created_utc", |run| run.created_utc = String::new()),
        ("recipe_sha256", |run| run.recipe_sha256 = "abc".into()),
        ("graph_sha256", |run| run.graph_sha256.push('0')),
        ("blocks[0].file", |run| {
            run.blocks[0].file = "/bausteine/x".into()
        }),
        ("blocks[1].id", |run| run.blocks.push(run.blocks[0].clone())),
        ("engine.version", |run| run.engine.version = String::new()),
    ];
    for (field, damage) in cases {
        let mut run = manifest();
        damage(&mut run);
        let error = run.check(&learning_limits()).unwrap_err();
        assert!(
            matches!(&error, FormatError::Invalid { file: FileKind::RunManifest, field: found, .. } if found == field),
            "{field}: {error:?}"
        );
    }
}

#[test]
fn a_run_manifest_with_an_unknown_field_is_refused() {
    let mut value: serde_json::Value =
        serde_json::from_slice(&manifest().to_json().unwrap()).unwrap();
    value["engine"]["commit"] = "abc".into();
    let error = RunManifest::from_json(value.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code(), "EL-IR-202");
    assert!(error.to_string().contains("commit"), "{error}");
}

#[test]
fn a_dataset_manifest_survives_writing_and_reading() {
    let written = dataset().to_json().unwrap();
    assert_eq!(DatasetManifest::from_json(&written).unwrap(), dataset());
    dataset().check(&learning_limits()).unwrap();
    assert!(
        String::from_utf8(written)
            .unwrap()
            .contains("\"format\": \"text\"")
    );
}

#[test]
fn a_dataset_split_file_that_windows_cannot_hold_or_that_repeats_is_refused() {
    let limits = learning_limits();
    for path in [
        "data/a<b.txt",
        "data/a>b.txt",
        "data/a|b.txt",
        "data/train?.txt",
        "data/*.txt",
        "data/com0",
        "data/COM0.txt",
        "lpt0/train.txt",
        "data/LPT0",
    ] {
        let mut data = dataset();
        data.splits[1].file = path.into();
        let error = data.check(&limits).unwrap_err();
        assert!(
            matches!(&error, FormatError::Invalid { file: FileKind::Dataset, field, .. } if field == "splits[1].file"),
            "{path:?}: {error:?}"
        );
    }
    // On Windows these name one file, so both splits would read the same data.
    let repeats: [fn(&DatasetManifest) -> String; 2] = [
        |data| data.splits[0].file.to_uppercase(),
        |data| data.splits[0].file.clone(),
    ];
    for other in repeats {
        let mut data = dataset();
        data.splits[1].file = other(&data);
        let error = data.check(&limits).unwrap_err();
        assert!(
            matches!(&error, FormatError::Invalid { file: FileKind::Dataset, field, .. } if field == "splits[1].file"),
            "{error:?}"
        );
    }
}

#[test]
fn a_dataset_manifest_with_a_bad_entry_is_refused_with_the_field() {
    let limits = learning_limits();
    let cases: [(&str, Damage<DatasetManifest>); 9] = [
        ("name", |data| data.name = "tiny text".into()),
        // The name of a dataset is the name of its file.
        ("name", |data| data.name = "prn".into()),
        ("name", |data| data.name = "tiny.".into()),
        // Names that differ in case only are one name.
        ("splits[1].name", |data| {
            data.splits[1].name = "TRAIN".into()
        }),
        ("splits", |data| data.splits.clear()),
        ("splits[1].name", |data| {
            data.splits[1].name = "train".into()
        }),
        ("splits[0].file", |data| {
            data.splits[0].file = "data/../../secret.txt".into()
        }),
        ("splits[1].sha256", |data| {
            data.splits[1].sha256 = "g".repeat(64)
        }),
        ("splits[0].name", |data| data.splits[0].name = String::new()),
    ];
    for (field, damage) in cases {
        let mut data = dataset();
        damage(&mut data);
        let error = data.check(&limits).unwrap_err();
        assert_eq!(error.code(), "EL-IR-203", "{field}");
        assert!(
            matches!(&error, FormatError::Invalid { file: FileKind::Dataset, field: found, .. } if found == field),
            "{field}: {error:?}"
        );
    }
}

/// Examples whose ids are the letters a to c and whose answers are the classes no and yes.
fn named_examples() -> DatasetManifest {
    let class = |en: &str, de: &str| ClassName {
        en: en.into(),
        de: de.into(),
    };
    DatasetManifest {
        format: DatasetFormat::JsonLines,
        vocabulary: vec!["a".into(), "b".into(), " ".into()],
        classes: vec![class("no", "nein"), class("yes", "ja")],
        ..dataset()
    }
}

#[test]
fn a_vocabulary_and_classes_survive_writing_and_reading() {
    let limits = learning_limits();
    let named = named_examples();
    named.check(&limits).unwrap();
    assert!(named.has_character_vocabulary());
    let written = named.to_json().unwrap();
    assert_eq!(DatasetManifest::from_json(&written).unwrap(), named);

    // A line break and a tab are characters a text can hold, too.
    let mut lines = named_examples();
    lines.vocabulary = vec!["a".into(), "\n".into(), "\t".into()];
    lines.check(&limits).unwrap();

    let mut names = named_examples();
    names.vocabulary = vec!["+".into(), "a0".into(), "b31".into()];
    names.check(&limits).unwrap();
    assert!(!names.has_character_vocabulary());
}

#[test]
fn a_dataset_can_have_a_title_beside_its_name() {
    let limits = learning_limits();
    let mut titled = dataset();
    titled.title = Some("Beispielsätze, 300 Stück".into());
    titled.check(&limits).unwrap();
    let written = titled.to_json().unwrap();
    assert_eq!(DatasetManifest::from_json(&written).unwrap(), titled);

    let too_long = "x".repeat(limits.graph.max_identifier_bytes + 1);
    for wrong in ["", "two\nlines", too_long.as_str()] {
        titled.title = Some(wrong.into());
        let error = titled.check(&limits).unwrap_err();
        assert!(
            matches!(&error, FormatError::Invalid { file: FileKind::Dataset, field, .. } if field == "title"),
            "{wrong:?}: {error:?}"
        );
    }
}

#[test]
fn a_dataset_manifest_without_names_is_read_and_written_as_before() {
    let text = format!(
        r#"{{
  "format": "json_lines",
  "name": "old",
  "schema_version": 1,
  "splits": [
    {{
      "bytes": 12,
      "file": "data/old/train.jsonl",
      "name": "train",
      "sha256": "{SHA_A}"
    }}
  ]
}}
"#
    );
    let old = DatasetManifest::from_json(text.as_bytes()).unwrap();
    old.check(&learning_limits()).unwrap();
    assert!(old.vocabulary.is_empty() && old.classes.is_empty());
    assert!(old.title.is_none() && !old.has_character_vocabulary());
    assert_eq!(String::from_utf8(old.to_json().unwrap()).unwrap(), text);
}

#[test]
fn a_vocabulary_or_a_class_that_cannot_be_told_apart_is_refused_with_the_field() {
    let limits = learning_limits();
    let cases: [(&str, Damage<DatasetManifest>); 9] = [
        ("vocabulary[1]", |data| data.vocabulary[1] = String::new()),
        ("vocabulary[1]", |data| data.vocabulary[1] = "a".into()),
        ("vocabulary[0]", |data| data.vocabulary[0] = "\u{7}".into()),
        // The space separates the names once one of them has two characters.
        ("vocabulary[2]", |data| data.vocabulary[0] = "aa".into()),
        ("vocabulary[0]", |data| data.vocabulary[0] = "a b".into()),
        ("vocabulary", |data| {
            data.vocabulary = vec!["x".repeat(9_000)]
        }),
        ("vocabulary", |data| data.format = DatasetFormat::Text),
        ("classes[1].de", |data| data.classes[1].de = String::new()),
        ("classes", |data| {
            data.vocabulary.clear();
            data.format = DatasetFormat::Text;
        }),
    ];
    for (field, damage) in cases {
        let mut data = named_examples();
        damage(&mut data);
        let error = data.check(&limits).unwrap_err();
        assert_eq!(error.code(), "EL-IR-203", "{field}");
        assert!(
            matches!(&error, FormatError::Invalid { file: FileKind::Dataset, field: found, .. } if found == field),
            "{field}: {error:?}"
        );
    }
}
