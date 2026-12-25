//! The one setting about updates: whether EasyLabs asks for a newer version of itself when
//! it starts. It is off unless the person switches it on.

use easylabs_workbench::{AppSettings, SettingsSection, ThemeChoice, UpdateSettings};
use serde_json::{Value, json};

fn written(settings: &AppSettings) -> Value {
    serde_json::from_slice(&settings.to_json().unwrap()).unwrap()
}

fn read(value: &Value) -> Result<AppSettings, easylabs_workbench::WbError> {
    AppSettings::from_json(&serde_json::to_vec(value).unwrap())
}

#[test]
fn asking_at_start_is_off_unless_switched_on() {
    assert!(!AppSettings::default().updates.check_at_start);
    assert_eq!(
        UpdateSettings::default(),
        UpdateSettings {
            check_at_start: false
        }
    );
    assert_eq!(
        written(&AppSettings::default())["updates"],
        json!({ "check_at_start": false })
    );
}

#[test]
fn the_setting_survives_the_file() {
    let mut settings = AppSettings::default();
    settings.updates.check_at_start = true;
    let value = written(&settings);
    assert_eq!(value["updates"]["check_at_start"], json!(true));
    assert_eq!(read(&value).unwrap(), settings);
}

#[test]
fn a_file_without_the_setting_does_not_ask() {
    let mut value = written(&AppSettings::default());
    value.as_object_mut().unwrap().remove("updates");
    assert!(!read(&value).unwrap().updates.check_at_start);
    let mut value = written(&AppSettings::default());
    value["updates"] = json!({});
    assert!(!read(&value).unwrap().updates.check_at_start);
}

#[test]
fn a_wrong_or_unknown_value_refuses_the_file() {
    for updates in [
        json!({ "check_at_start": "yes" }),
        json!({ "check_at_start": 1 }),
        json!({ "check_at_start": true, "address": "https://elsewhere.example" }),
        json!(true),
    ] {
        let mut value = written(&AppSettings::default());
        value["updates"] = updates.clone();
        assert!(read(&value).is_err(), "{updates} was accepted");
    }
}

#[test]
fn the_setting_is_put_back_on_its_own() {
    let mut settings = AppSettings::default();
    settings.updates.check_at_start = true;
    settings.appearance.theme = ThemeChoice::Dark;
    settings.reset_to(SettingsSection::Updates, AppSettings::default());
    assert!(!settings.updates.check_at_start);
    assert_eq!(settings.appearance.theme, ThemeChoice::Dark);
    settings.updates.check_at_start = true;
    settings.reset_to(SettingsSection::Appearance, AppSettings::default());
    assert!(settings.updates.check_at_start, "other sections leave it");
}
