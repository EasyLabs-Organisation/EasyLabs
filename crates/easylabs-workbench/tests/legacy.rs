//! Taking over the settings of the earlier application (`KI-Baukasten`). The cases are those
//! that application tested its own reader of these settings with.

mod common;

use common::{scratch_folder, snapshot};
use easylabs_i18n::Language;
use easylabs_workbench::{
    AppSettings, Arrangement, LegacyImport, LegacySettings, ThemeChoice, import_legacy_settings,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

/// The document the earlier application writes with its defaults.
fn legacy_document() -> Value {
    json!({
        "schema": "kb-native-preferences-v1",
        "expert": false,
        "english": false,
        "theme": "dark",
        "scale_percent": 100,
        "compute": {
            "schema": "kb-compute-profile-v1",
            "cpu_logical_budget": 4,
            "ram_mib_budget": 2048,
            "gpu_percent_requested": 0,
            "vram_mib_requested": 0,
            "npu_percent_requested": 0
        }
    })
}

/// A local app-data folder that holds `bytes` as the old preferences file.
fn local_app_data(test: &str, bytes: &[u8]) -> PathBuf {
    let root = scratch_folder(test);
    let old = root.join("KI-Baukasten");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("Native-Preferences.json"), bytes).unwrap();
    root
}

fn import(
    test: &str,
    document: &Value,
) -> Result<easylabs_workbench::LegacyResult, easylabs_workbench::WbError> {
    let root = local_app_data(test, &serde_json::to_vec(document).unwrap());
    let before = snapshot(&root);
    let result = import_legacy_settings(&root);
    assert_eq!(snapshot(&root), before, "the old folder is never changed");
    result
}

#[test]
fn the_defaults_of_the_old_application_are_taken_over() {
    let result = import("legacy-valid", &legacy_document()).unwrap();
    assert_eq!(
        result.imported,
        Some(LegacySettings {
            arrangement: Arrangement::Simple,
            language: Language::De,
            theme: ThemeChoice::Dark,
            scale_percent: 100,
        })
    );
    assert_eq!(result.ignored, ["compute"]);
}

#[test]
fn english_expert_light_and_a_larger_scale_are_taken_over() {
    let mut document = legacy_document();
    document["english"] = json!(true);
    document["expert"] = json!(true);
    document["theme"] = json!("light");
    document["scale_percent"] = json!(130);
    let imported = import("legacy-english", &document)
        .unwrap()
        .imported
        .unwrap();
    assert_eq!(imported.language, Language::En);
    assert_eq!(imported.arrangement, Arrangement::Expert);
    assert_eq!(imported.theme, ThemeChoice::Light);
    assert_eq!(imported.scale_percent, 130);
}

#[test]
fn what_the_old_application_refused_is_refused() {
    for (field, value, code) in [
        ("schema", json!("kb-native-preferences-v2"), "EL-WB-018"),
        ("english", json!(1), "EL-WB-019"),
        ("expert", json!("true"), "EL-WB-019"),
        ("theme", json!("unknown"), "EL-WB-019"),
        ("scale_percent", json!(74), "EL-WB-019"),
        ("scale_percent", json!(201), "EL-WB-019"),
        ("scale_percent", json!(100.0), "EL-WB-019"),
        ("token", json!("not a setting"), "EL-WB-018"),
    ] {
        let mut document = legacy_document();
        document[field] = value.clone();
        let error = import("legacy-refused", &document).unwrap_err();
        assert_eq!(error.code(), code, "{field} = {value}");
    }
}

#[test]
fn a_file_too_large_is_refused_without_reading_it_whole() {
    let mut text = serde_json::to_string(&legacy_document()).unwrap();
    text.push_str(&" ".repeat(4097 - text.len()));
    assert_eq!(text.len(), 4097);
    let root = local_app_data("legacy-large", text.as_bytes());
    let error = import_legacy_settings(&root).unwrap_err();
    assert_eq!(error.code(), "EL-WB-016");

    // 4096 bytes exactly is still read.
    text.pop();
    let root = local_app_data("legacy-limit", text.as_bytes());
    assert!(import_legacy_settings(&root).unwrap().imported.is_some());
}

#[test]
fn a_folder_in_place_of_the_file_is_refused() {
    let root = scratch_folder("legacy-folder");
    fs::create_dir_all(root.join("KI-Baukasten").join("Native-Preferences.json")).unwrap();
    let before = snapshot(&root);
    let error = import_legacy_settings(&root).unwrap_err();
    assert_eq!(error.code(), "EL-WB-015");
    assert_eq!(snapshot(&root), before);
}

#[test]
fn a_damaged_or_doubled_document_is_refused() {
    let root = local_app_data("legacy-broken", b"{ \"schema\": ");
    assert_eq!(
        import_legacy_settings(&root).unwrap_err().code(),
        "EL-WB-017"
    );

    let text = serde_json::to_string(&legacy_document()).unwrap();
    let doubled = format!("{{\"english\":false,{}", &text[1..]);
    let root = local_app_data("legacy-doubled", doubled.as_bytes());
    assert_eq!(
        import_legacy_settings(&root).unwrap_err().code(),
        "EL-WB-017"
    );
}

#[test]
fn nothing_there_means_nothing_to_take_over() {
    let root = scratch_folder("legacy-none");
    let result = import_legacy_settings(&root).unwrap();
    assert_eq!(result.imported, None);
    assert!(result.ignored.is_empty());

    fs::create_dir_all(root.join("KI-Baukasten")).unwrap();
    let result = import_legacy_settings(&root).unwrap();
    assert_eq!(result.imported, None);
    assert!(
        !root
            .join("KI-Baukasten")
            .join("Native-Preferences.json")
            .exists()
    );
}

#[test]
fn the_result_goes_into_the_new_settings_and_is_remembered() {
    let mut document = legacy_document();
    document["english"] = json!(true);
    document["expert"] = json!(true);
    document["scale_percent"] = json!(150);
    let result = import("legacy-apply", &document);
    let mut settings = AppSettings::default();
    assert_eq!(settings.legacy, LegacyImport::NotChecked);
    settings.apply_legacy(&result);
    assert_eq!(settings.legacy, LegacyImport::Imported);
    assert_eq!(settings.language, Some(Language::En));
    assert_eq!(settings.workspace.arrangement, Arrangement::Expert);
    assert_eq!(settings.appearance.scale_percent, 150);
    assert!(settings.check().is_ok());

    let mut settings = AppSettings::default();
    settings.apply_legacy(&Ok(easylabs_workbench::LegacyResult::default()));
    assert_eq!(settings.legacy, LegacyImport::NothingFound);

    let mut document = legacy_document();
    document["theme"] = json!("neon");
    let refused = import("legacy-apply-refused", &document);
    let mut settings = AppSettings::default();
    settings.apply_legacy(&refused);
    assert_eq!(
        settings.legacy,
        LegacyImport::Refused {
            code: "EL-WB-019".to_owned()
        }
    );
    assert_eq!(
        settings.language, None,
        "a refused file changes nothing else"
    );
}
