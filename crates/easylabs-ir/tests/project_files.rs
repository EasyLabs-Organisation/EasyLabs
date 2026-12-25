//! The two TOML files of a project folder: `easylabs.toml` and `models.lock.toml`.

mod common;

use common::{learning_limits, scratch_folder};
use easylabs_ir::{
    FileKind, FormatError, Language, LockedFile, LockedModel, MigrateError, ModelsLock,
    ProjectFile, ReadError, RequestedProfile, SCHEMA_VERSION, SafetyProfile, TomlFile,
};
use std::fs;

/// A change that makes one field of a value invalid.
type Damage<T> = fn(&mut T);

const PROJECT: &str = r#"
schema_version = 1
name = "My first model"
safety_profile = "learning"
language = "de"
"#;

const LOCK: &str = r#"
schema_version = 1

[[models]]
name = "smollm2-135m"
source = "https://example.org/models/smollm2-135m"
revision = "4e9c2b7"

[[models.files]]
path = "model.safetensors"
sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
bytes = 269060552

[[models.files]]
path = "tokenizer/tokenizer.json"
sha256 = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"
bytes = 2104556
"#;

fn project() -> ProjectFile {
    ProjectFile::from_toml(PROJECT).unwrap()
}

fn lock() -> ModelsLock {
    ModelsLock::from_toml(LOCK).unwrap()
}

#[test]
fn a_project_file_becomes_typed_values() {
    assert_eq!(
        project(),
        ProjectFile {
            schema_version: SCHEMA_VERSION,
            name: "My first model".into(),
            safety_profile: RequestedProfile::new(SafetyProfile::Learning),
            language: Language::De,
        }
    );
    project().check(&learning_limits()).unwrap();
}

#[test]
fn a_new_project_starts_in_the_learning_profile() {
    let fresh = ProjectFile::new("demo");
    assert_eq!(fresh.schema_version, SCHEMA_VERSION);
    assert_eq!(fresh.safety_profile.wish(), SafetyProfile::Learning);
    assert_eq!(fresh.language, Language::En);
}

#[test]
fn a_project_file_survives_writing_and_reading() {
    let written = project().to_toml().unwrap();
    assert_eq!(ProjectFile::from_toml(&written).unwrap(), project());
}

#[test]
fn an_unknown_field_in_a_project_file_is_refused_and_named() {
    let error = ProjectFile::from_toml(&format!("{PROJECT}telemetry = true\n")).unwrap_err();
    assert_eq!(error.code(), "EL-IR-202");
    assert!(error.to_string().contains("telemetry"), "{error}");
    assert!(error.to_string().contains("easylabs.toml"), "{error}");
}

#[test]
fn an_unknown_profile_is_refused() {
    let text = PROJECT.replace("learning", "unlimited");
    let error = ProjectFile::from_toml(&text).unwrap_err();
    assert!(matches!(
        error,
        FormatError::NotThisFormat {
            file: FileKind::Project,
            ..
        }
    ));
    assert!(error.to_string().contains("unlimited"), "{error}");
}

#[test]
fn text_that_is_not_toml_is_refused() {
    let error = ProjectFile::from_toml("name = \"half").unwrap_err();
    assert!(
        matches!(
            error,
            FormatError::Toml {
                file: FileKind::Project,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-IR-201");
}

#[test]
fn a_number_that_is_not_finite_is_refused_and_named() {
    for (text, field) in [
        (format!("{PROJECT}extra = nan\n"), "extra"),
        (
            format!("{PROJECT}[table]\nvalues = [1.0, -inf]\n"),
            "table.values[1]",
        ),
        (PROJECT.replace("\"learning\"", "inf"), "safety_profile"),
    ] {
        let error = ProjectFile::from_toml(&text).unwrap_err();
        assert_eq!(error.code(), "EL-IR-201", "{error}");
        assert!(error.to_string().contains(field), "{error}");
        assert!(error.to_string().contains("not finite"), "{error}");
    }
}

/// What the bound on the nesting lets through has to fit on the smallest usual stack.
#[test]
fn the_deepest_nesting_that_is_read_fits_on_a_small_stack() {
    let nested = format!("{PROJECT}extra = {}{}\n", "[".repeat(60), "]".repeat(60));
    let error = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || ProjectFile::from_toml(&nested).unwrap_err())
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(error.code(), "EL-IR-202", "{error}");
}

#[test]
fn a_byte_order_mark_is_refused_as_in_a_json_file() {
    let error = ProjectFile::from_toml(&format!("\u{feff}{PROJECT}")).unwrap_err();
    assert_eq!(error.code(), "EL-IR-201", "{error}");
    assert!(error.to_string().contains("byte order mark"), "{error}");
}

#[test]
fn a_key_written_twice_is_refused() {
    let error = ProjectFile::from_toml(&format!("{PROJECT}name = \"again\"\n")).unwrap_err();
    assert_eq!(error.code(), "EL-IR-201");
}

#[test]
fn a_project_file_of_a_newer_program_is_refused_as_such() {
    let text = PROJECT.replace("schema_version = 1", "schema_version = 2");
    let error = ProjectFile::from_toml(&text).unwrap_err();
    assert_eq!(
        error,
        FormatError::Migrate(MigrateError::NewerThanProgram {
            found: 2,
            supported: SCHEMA_VERSION
        })
    );
    assert_eq!(error.code(), "EL-IR-211");
}

#[test]
fn a_project_file_without_a_version_is_refused() {
    let text = PROJECT.replace("schema_version = 1", "");
    let error = ProjectFile::from_toml(&text).unwrap_err();
    assert_eq!(error, FormatError::Migrate(MigrateError::VersionNotStated));
}

#[test]
fn a_project_name_is_checked_against_the_limits() {
    let limits = learning_limits();
    let mut empty = project();
    empty.name = String::new();
    let error = empty.check(&limits).unwrap_err();
    assert_eq!(error.code(), "EL-IR-203");
    assert!(error.to_string().contains("name"), "{error}");

    let mut long = project();
    long.name = "n".repeat(limits.graph.max_text_bytes + 1);
    assert_eq!(long.check(&limits).unwrap_err().code(), "EL-IR-203");

    let mut control = project();
    control.name = "two\nlines".into();
    assert_eq!(control.check(&limits).unwrap_err().code(), "EL-IR-203");
}

#[test]
fn a_project_file_is_loaded_within_a_byte_limit() {
    let folder = scratch_folder("project-load");
    let path = folder.join("easylabs.toml");
    fs::write(&path, PROJECT).unwrap();
    assert_eq!(ProjectFile::load(&path, 1_000).unwrap(), project());

    let error = ProjectFile::load(&path, 10).unwrap_err();
    assert_eq!(error, FormatError::Read(ReadError::TooLarge { limit: 10 }));

    let error = ProjectFile::load(&folder.join("absent.toml"), 1_000).unwrap_err();
    assert_eq!(error.code(), "EL-IR-004");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_half_written_project_file_is_refused() {
    let folder = scratch_folder("project-torn");
    let path = folder.join("easylabs.toml");
    for cut in [0, 5, PROJECT.len() / 2, PROJECT.len() - 6] {
        fs::write(&path, &PROJECT.as_bytes()[..cut]).unwrap();
        assert!(ProjectFile::load(&path, 1_000).is_err(), "cut at {cut}");
    }
    fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(
        ProjectFile::load(&path, 1_000).unwrap_err().code(),
        "EL-IR-201"
    );
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_models_lock_becomes_typed_values() {
    let lock = lock();
    assert_eq!(lock.schema_version, SCHEMA_VERSION);
    assert_eq!(lock.models.len(), 1);
    assert_eq!(lock.models[0].name, "smollm2-135m");
    assert_eq!(lock.models[0].revision, "4e9c2b7");
    assert_eq!(
        lock.models[0].files[1],
        LockedFile {
            path: "tokenizer/tokenizer.json".into(),
            sha256: "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210".into(),
            bytes: 2_104_556,
        }
    );
    lock.check(&learning_limits()).unwrap();
}

#[test]
fn a_models_lock_survives_writing_and_reading() {
    let written = lock().to_toml().unwrap();
    assert_eq!(ModelsLock::from_toml(&written).unwrap(), lock());
    let empty = ModelsLock::new();
    assert_eq!(
        ModelsLock::from_toml(&empty.to_toml().unwrap()).unwrap(),
        empty
    );
}

#[test]
fn a_models_lock_with_a_bad_entry_is_refused_with_the_field() {
    let limits = learning_limits();
    let cases: [(&str, Damage<LockedModel>); 12] = [
        ("models[0].name", |model| model.name = "two words".into()),
        ("models[0].revision", |model| model.revision = String::new()),
        ("models[0].source", |model| model.source = "a\u{0}b".into()),
        ("models[0].files[0].sha256", |model| {
            model.files[0].sha256 = "ABCDEF".into()
        }),
        ("models[0].files[0].sha256", |model| {
            model.files[0].sha256 = model.files[0].sha256.to_uppercase();
        }),
        ("models[0].files[1].path", |model| {
            model.files[1].path = "../outside.bin".into()
        }),
        ("models[0].files[1].path", |model| {
            model.files[1].path = model.files[0].path.clone();
        }),
        ("models[0].files", |model| model.files.clear()),
        // On Windows these two name one file.
        ("models[0].files[1].path", |model| {
            model.files[1].path = model.files[0].path.to_uppercase();
        }),
        // The name of a model becomes the name of its folder.
        ("models[0].name", |model| model.name = "aux".into()),
        ("models[0].name", |model| model.name = "Lpt1.model".into()),
        ("models[0].name", |model| model.name = "smollm2.".into()),
    ];
    for (field, damage) in cases {
        let mut lock = lock();
        damage(&mut lock.models[0]);
        let error = lock.check(&limits).unwrap_err();
        assert_eq!(error.code(), "EL-IR-203", "{field}");
        assert!(
            matches!(&error, FormatError::Invalid { file: FileKind::ModelsLock, field: found, .. } if found == field),
            "{field}: {error:?}"
        );
    }
}

#[test]
fn a_models_lock_path_that_windows_cannot_hold_is_refused() {
    let limits = learning_limits();
    for path in [
        "model<1>.bin",
        "model|x.bin",
        "model?.bin",
        "model*.bin",
        "com0",
        "COM0.bin",
        "weights/lpt0",
        "LPT0.safetensors",
    ] {
        let mut lock = lock();
        lock.models[0].files[1].path = path.into();
        let error = lock.check(&limits).unwrap_err();
        assert!(
            matches!(&error, FormatError::Invalid { file: FileKind::ModelsLock, field, .. } if field == "models[0].files[1].path"),
            "{path:?}: {error:?}"
        );
    }
}

#[test]
fn two_models_of_one_name_are_refused() {
    let mut lock = lock();
    lock.models.push(lock.models[0].clone());
    let error = lock.check(&learning_limits()).unwrap_err();
    assert!(error.to_string().contains("smollm2-135m"), "{error}");
}

#[test]
fn a_models_lock_with_too_many_entries_is_refused() {
    let limits = learning_limits();
    let mut lock = lock();
    let model = lock.models[0].clone();
    lock.models = (0..=limits.files.max_entries)
        .map(|number| LockedModel {
            name: format!("model-{number}"),
            ..model.clone()
        })
        .collect();
    assert_eq!(lock.check(&limits).unwrap_err().code(), "EL-IR-203");
}

#[test]
fn a_table_written_as_a_list_is_refused() {
    let positional = r#"
schema_version = 1
models = [["smollm2", "https://example.org", "rev", []]]
"#;
    let error = ModelsLock::from_toml(positional).unwrap_err();
    assert_eq!(error.code(), "EL-IR-202");
}
