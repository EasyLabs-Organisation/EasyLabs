//! What the views remember lives in the settings: it reads back the same, a file without it
//! takes the defaults (the flat view first), and values out of range or unknown fields are
//! refused like every other setting.

mod common;

use common::scratch_folder;
use easylabs_workbench::{
    AppSettings, DesignView, EasyLabsHome, SPACE_PITCH_RANGE, SPACE_YAW_RANGE, SettingsLoad,
    ViewMemory,
};
use serde_json::{Value, json};
use std::fs;

fn written(settings: &AppSettings) -> Value {
    serde_json::from_slice(&settings.to_json().expect("writes")).expect("JSON")
}

#[test]
fn the_flat_view_is_the_default_and_a_file_without_views_reads_as_before() {
    let defaults = AppSettings::default();
    assert_eq!(defaults.views.design_view, DesignView::Flat);
    assert_eq!(defaults.views, ViewMemory::default());
    let mut file = written(&defaults);
    let object = file.as_object_mut().expect("an object");
    assert!(object.remove("views").is_some(), "the file names the views");
    let bytes = serde_json::to_vec(&file).expect("JSON");
    let read = AppSettings::from_json(&bytes).expect("an older file without views reads");
    assert_eq!(read.views, ViewMemory::default());
}

#[test]
fn what_the_views_remember_reads_back_the_same_from_a_temporary_folder() {
    let folder = scratch_folder("views-round-trip");
    let home = EasyLabsHome::at(folder.join("EasyLabs"));
    let settings = AppSettings {
        views: ViewMemory {
            design_view: DesignView::Space,
            space_yaw_degrees: SPACE_YAW_RANGE.0,
            space_pitch_degrees: SPACE_PITCH_RANGE.1,
        },
        ..AppSettings::default()
    };
    settings.save(&home).expect("saves");
    assert_eq!(
        AppSettings::load(&home),
        SettingsLoad::Loaded(settings.clone())
    );
    assert_eq!(
        written(&settings)["views"],
        json!({"design_view": "space", "space_yaw_degrees": -180, "space_pitch_degrees": 90})
    );
    fs::remove_dir_all(&folder).expect("the temporary folder goes away");
}

#[test]
fn turns_out_of_range_and_unknown_fields_are_refused() {
    for (field, value) in [
        ("space_yaw_degrees", json!(181)),
        ("space_yaw_degrees", json!(-181)),
        ("space_pitch_degrees", json!(91)),
        ("space_pitch_degrees", json!(-91)),
    ] {
        let mut file = written(&AppSettings::default());
        file["views"][field] = value.clone();
        let bytes = serde_json::to_vec(&file).expect("JSON");
        let refused = AppSettings::from_json(&bytes);
        assert!(refused.is_err(), "{field} = {value} must be refused");
        let message = refused
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(message.contains(&format!("views.{field}")), "{message}");
    }
    for (field, value) in [
        ("space_yaw_degrees", json!(1.5)),
        ("space_yaw_degrees", json!(40_000)),
        ("design_view", json!("round")),
        ("camera", json!(1)),
    ] {
        let mut file = written(&AppSettings::default());
        file["views"][field] = value.clone();
        let bytes = serde_json::to_vec(&file).expect("JSON");
        assert!(
            AppSettings::from_json(&bytes).is_err(),
            "{field} = {value} must be refused"
        );
    }
}
