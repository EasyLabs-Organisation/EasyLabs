//! The settings file: fresh, read, damaged, from a newer version; nothing is overwritten
//! without a copy.

mod common;

use common::{names_in, scratch_folder};
use easylabs_i18n::Language;
use easylabs_ir::{
    RetryLimits,
    faults::{FileSystem, on_this_thread},
    remove_left_over,
};
use easylabs_workbench::{
    AppSettings, Arrangement, EasyLabsHome, SETTINGS_SCHEMA_VERSION, SettingsLoad, ThemeChoice,
};
use serde_json::{Value, json};
use std::{cell::RefCell, fs, rc::Rc};

fn home(test: &str) -> EasyLabsHome {
    EasyLabsHome::at(scratch_folder(test).join("EasyLabs"))
}

fn written(settings: &AppSettings) -> Value {
    serde_json::from_slice(&settings.to_json().unwrap()).unwrap()
}

#[test]
fn a_fresh_home_has_no_settings_and_loading_writes_nothing() {
    let home = home("fresh");
    assert_eq!(AppSettings::load(&home), SettingsLoad::Fresh);
    assert!(!home.root().exists(), "loading must not create the folder");
}

#[test]
fn saved_settings_read_back_the_same() {
    let home = home("round-trip");
    let mut settings = AppSettings {
        language: Some(Language::De),
        ..AppSettings::default()
    };
    settings.appearance.theme = ThemeChoice::HighContrast;
    settings.appearance.scale_percent = 150;
    settings.workspace.arrangement = Arrangement::Expert;
    settings
        .recent_projects
        .push("C:\\projects\\first".to_owned());

    let report = settings.save(&home).unwrap();
    assert_eq!(report.set_aside, None);
    assert_eq!(AppSettings::load(&home), SettingsLoad::Loaded(settings));
    assert_eq!(
        names_in(home.root()),
        ["settings.json", "settings.lock"],
        "no temporary file is left, only the lock every save takes"
    );
}

#[test]
fn the_recipe_of_a_project_is_remembered_until_the_project_is_forgotten() {
    let home = home("recipes");
    let folder = std::path::Path::new("C:\\projects\\first");
    let mut settings = AppSettings::default();
    settings.remember_project(folder);
    settings.remember_recipe(folder, "recipes/long.json".to_owned());
    settings.save(&home).unwrap();
    let SettingsLoad::Loaded(mut read) = AppSettings::load(&home) else {
        panic!("the settings were saved");
    };
    assert_eq!(read, settings);
    assert!(read.recipes.values().eq(["recipes/long.json"]));
    read.forget_project(folder);
    assert!(read.recipes.is_empty());
}

#[test]
fn the_file_states_its_version_and_every_section() {
    let value = written(&AppSettings::default());
    assert_eq!(value["schema_version"], json!(SETTINGS_SCHEMA_VERSION));
    for section in [
        "language",
        "appearance",
        "canvas",
        "workspace",
        "layouts",
        "shortcuts",
        "projects",
        "recent_projects",
        "projects_folder",
        "legacy",
    ] {
        assert!(value.get(section).is_some(), "{section} is missing");
    }
    assert_eq!(
        value["language"],
        Value::Null,
        "no language: ask at the first start"
    );
}

#[test]
fn a_damaged_file_stays_until_the_user_saves_and_is_then_set_aside() {
    let home = home("damaged");
    fs::create_dir_all(home.root()).unwrap();
    let damaged = b"{ \"schema_version\": 1, \"appearance\": ".to_vec();
    fs::write(home.settings_file(), &damaged).unwrap();

    match AppSettings::load(&home) {
        SettingsLoad::Damaged { defaults, error } => {
            assert_eq!(defaults, AppSettings::default());
            assert_eq!(error.code(), "EL-WB-005");
        }
        other => panic!("expected damaged settings, got {other:?}"),
    }
    // Loading again changes nothing.
    let _ = AppSettings::load(&home);
    assert_eq!(fs::read(home.settings_file()).unwrap(), damaged);
    assert_eq!(names_in(home.root()), ["settings.json"]);

    let report = AppSettings::default().save(&home).unwrap();
    let aside = report.set_aside.expect("the damaged file is set aside");
    assert_eq!(aside, home.root().join("settings.damaged-1.json"));
    assert_eq!(
        fs::read(&aside).unwrap(),
        damaged,
        "the copy is the old file, byte for byte"
    );
    assert!(matches!(AppSettings::load(&home), SettingsLoad::Loaded(_)));

    // A second damaged file gets the next number; the first copy stays.
    fs::write(home.settings_file(), b"not json").unwrap();
    let report = AppSettings::default().save(&home).unwrap();
    assert_eq!(
        report.set_aside,
        Some(home.root().join("settings.damaged-2.json"))
    );
    assert_eq!(fs::read(&aside).unwrap(), damaged);
    assert_eq!(
        names_in(home.root()),
        [
            "settings.damaged-1.json",
            "settings.damaged-2.json",
            "settings.json",
            "settings.lock"
        ]
    );
}

#[test]
fn setting_aside_never_replaces_a_file_another_program_makes_at_the_same_moment() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use std::{ffi::OsStr, io, path::Path};
    for hard_links in [true, false] {
        let home = home(&format!("aside-race-{hard_links}"));
        fs::create_dir_all(home.root()).unwrap();
        fs::write(home.settings_file(), b"{ damaged").unwrap();
        // Another program takes the first free name in the moment after every check of
        // this one, right before the damaged file would get it.
        let first = OsStr::new("settings.damaged-1.json");
        let other_program = move |from: &Path, to: &Path| -> io::Result<()> {
            if to.file_name() == Some(first) && !to.exists() {
                fs::write(to, b"theirs")?;
            }
            if hard_links {
                fs::hard_link(from, to)
            } else {
                Err(io::ErrorKind::Unsupported.into())
            }
        };
        let file_system = FileSystem {
            link: Box::new(other_program),
            ..FileSystem::default()
        };
        let report =
            on_this_thread(file_system, || AppSettings::default().save(&home)).expect("saved");
        let root = home.root();
        assert_eq!(
            report.set_aside,
            Some(root.join("settings.damaged-2.json")),
            "hard links: {hard_links}"
        );
        assert_eq!(
            fs::read(root.join("settings.damaged-1.json")).unwrap(),
            b"theirs",
            "the file of the other program was replaced (hard links: {hard_links})"
        );
        assert_eq!(
            fs::read(root.join("settings.damaged-2.json")).unwrap(),
            b"{ damaged"
        );
        assert_eq!(
            names_in(root),
            [
                "settings.damaged-1.json",
                "settings.damaged-2.json",
                "settings.json",
                "settings.lock"
            ]
        );
    }
}

#[test]
fn an_unknown_field_is_refused_and_named() {
    let mut value = written(&AppSettings::default());
    value["appearance"]["sparkle"] = json!(true);
    let error = AppSettings::from_json(&serde_json::to_vec(&value).unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-WB-006");
    assert!(error.to_string().contains("sparkle"), "{error}");

    let mut value = written(&AppSettings::default());
    value["telemetry"] = json!(false);
    let error = AppSettings::from_json(&serde_json::to_vec(&value).unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-WB-006");
    assert!(error.to_string().contains("telemetry"), "{error}");
}

#[test]
fn a_key_given_twice_is_refused() {
    let text = br#"{"schema_version": 1, "schema_version": 1}"#;
    let error = AppSettings::from_json(text).unwrap_err();
    assert_eq!(error.code(), "EL-WB-005");
}

#[test]
fn a_value_out_of_range_is_refused_with_its_field() {
    for (section, field, value) in [
        ("appearance", "scale_percent", json!(74)),
        ("appearance", "scale_percent", json!(201)),
        ("appearance", "text_size_percent", json!(20)),
        ("canvas", "zoom_min_percent", json!(0)),
        ("canvas", "zoom_min_percent", json!(900)),
        ("canvas", "history_limit", json!(0)),
        ("workspace", "recent_limit", json!(0)),
    ] {
        let mut document = written(&AppSettings::default());
        document[section][field] = value.clone();
        let error = AppSettings::from_json(&serde_json::to_vec(&document).unwrap()).unwrap_err();
        assert_eq!(error.code(), "EL-WB-007", "{section}.{field} = {value}");
        assert!(
            error.to_string().contains(&format!("{section}.{field}")),
            "{error}"
        );
    }
}

#[test]
fn a_wrong_type_is_refused() {
    let mut document = written(&AppSettings::default());
    document["appearance"]["scale_percent"] = json!("large");
    let error = AppSettings::from_json(&serde_json::to_vec(&document).unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-WB-006");
    let mut document = written(&AppSettings::default());
    document["appearance"]["theme"] = json!("purple");
    let error = AppSettings::from_json(&serde_json::to_vec(&document).unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-WB-006");
}

#[test]
fn a_field_the_file_leaves_out_takes_its_default() {
    let mut document = written(&AppSettings::default());
    document["appearance"]
        .as_object_mut()
        .unwrap()
        .remove("density");
    document.as_object_mut().unwrap().remove("shortcuts");
    let read = AppSettings::from_json(&serde_json::to_vec(&document).unwrap()).unwrap();
    assert_eq!(read, AppSettings::default());
}

#[test]
fn a_file_without_a_version_is_refused() {
    let mut document = written(&AppSettings::default());
    document.as_object_mut().unwrap().remove("schema_version");
    let error = AppSettings::from_json(&serde_json::to_vec(&document).unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-WB-009");
}

/// Otherwise the window would start with a warning about damage and ask everything again that it
/// asks at the first start.
#[cfg(windows)]
#[test]
fn a_file_another_program_holds_for_a_moment_is_read_and_not_called_damaged() {
    use std::{os::windows::fs::OpenOptionsExt, thread, time::Duration};
    let home = home("held");
    let settings = AppSettings {
        language: Some(Language::De),
        ..AppSettings::default()
    };
    settings.save(&home).unwrap();
    // As a virus scanner holds it: nobody else may open the file.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(home.settings_file())
        .unwrap();
    let scanner = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        drop(held);
    });
    assert_eq!(AppSettings::load(&home), SettingsLoad::Loaded(settings));
    scanner.join().unwrap();
}

#[test]
fn a_file_of_a_newer_version_is_refused_and_kept() {
    let home = home("newer");
    fs::create_dir_all(home.root()).unwrap();
    let mut document = written(&AppSettings::default());
    document["schema_version"] = json!(SETTINGS_SCHEMA_VERSION + 1);
    document["appearance"]["hologram"] = json!(true);
    let newer = serde_json::to_vec_pretty(&document).unwrap();
    fs::write(home.settings_file(), &newer).unwrap();

    match AppSettings::load(&home) {
        SettingsLoad::Damaged { defaults, error } => {
            assert_eq!(defaults, AppSettings::default());
            assert_eq!(error.code(), "EL-WB-008");
            assert!(
                error
                    .to_string()
                    .contains(&(SETTINGS_SCHEMA_VERSION + 1).to_string())
            );
        }
        other => panic!("expected refused settings, got {other:?}"),
    }
    assert_eq!(fs::read(home.settings_file()).unwrap(), newer);

    let report = AppSettings::default().save(&home).unwrap();
    let aside = report.set_aside.expect("the newer file is set aside");
    assert_eq!(aside, home.root().join("settings.newer-1.json"));
    assert_eq!(
        fs::read(aside).unwrap(),
        newer,
        "nothing of the newer file is lost"
    );
}

#[test]
fn a_folder_in_place_of_the_file_is_damage_not_a_crash() {
    let home = home("folder");
    fs::create_dir_all(home.settings_file()).unwrap();
    match AppSettings::load(&home) {
        SettingsLoad::Damaged { error, .. } => assert_eq!(error.code(), "EL-WB-004"),
        other => panic!("expected damaged settings, got {other:?}"),
    }
    let error = AppSettings::default().save(&home).unwrap_err();
    assert_eq!(error.code(), "EL-WB-011");
    assert!(home.settings_file().is_dir(), "the folder is not touched");
}

#[test]
fn the_messages_about_the_settings_file_name_no_folder_of_the_machine() {
    let home = home("no-folder-in-messages");
    fs::create_dir_all(home.settings_file()).unwrap();
    let root = home.root().display().to_string();
    let SettingsLoad::Damaged { error, .. } = AppSettings::load(&home) else {
        panic!("expected damaged settings");
    };
    let error = error.to_string();
    let saved = AppSettings::default().save(&home).unwrap_err().to_string();
    for message in [&error, &saved] {
        assert!(!message.contains(&root), "{message}");
        assert!(message.contains("settings.json"), "{message}");
    }
}

/// A file system on which the settings file cannot get its new content: renaming onto
/// `settings.json` fails after `meanwhile` ran.
fn failing_save(meanwhile: impl Fn(&std::path::Path) + 'static) -> FileSystem {
    FileSystem {
        rename: Box::new(move |from, to| {
            if to.file_name().is_some_and(|name| name == "settings.json") {
                meanwhile(to.parent().unwrap());
                return Err(std::io::Error::other("refused for the test"));
            }
            fs::rename(from, to)
        }),
        ..FileSystem::default()
    }
}

#[test]
fn the_copy_of_a_save_that_fails_goes_again() {
    let home = home("copy-goes");
    fs::create_dir_all(home.root()).unwrap();
    fs::write(home.settings_file(), b"not json").unwrap();
    let error =
        on_this_thread(failing_save(|_| {}), || AppSettings::default().save(&home)).unwrap_err();
    assert_eq!(error.code(), "EL-WB-010", "{error}");
    assert_eq!(fs::read(home.settings_file()).unwrap(), b"not json");
    assert_eq!(names_in(home.root()), ["settings.json", "settings.lock"]);
}

#[test]
fn a_file_another_program_puts_under_the_name_of_the_copy_stays_when_the_save_fails() {
    let home = home("copy-theirs");
    fs::create_dir_all(home.root()).unwrap();
    fs::write(home.settings_file(), b"not json").unwrap();
    let replace_copy = |folder: &std::path::Path| {
        let theirs = folder.join("theirs");
        fs::write(&theirs, b"theirs").unwrap();
        fs::remove_file(folder.join("settings.damaged-1.json")).unwrap();
        fs::rename(&theirs, folder.join("settings.damaged-1.json")).unwrap();
    };
    let error = on_this_thread(failing_save(replace_copy), || {
        AppSettings::default().save(&home)
    })
    .unwrap_err();
    assert_eq!(error.code(), "EL-WB-010", "{error}");
    assert_eq!(
        fs::read(home.root().join("settings.damaged-1.json")).unwrap(),
        b"theirs"
    );
    assert_eq!(fs::read(home.settings_file()).unwrap(), b"not json");
}

#[test]
fn invalid_settings_are_never_written() {
    let home = home("invalid-save");
    let good = AppSettings::default();
    good.save(&home).unwrap();
    let before = fs::read(home.settings_file()).unwrap();

    let mut bad = AppSettings::default();
    bad.appearance.scale_percent = 1;
    let error = bad.save(&home).unwrap_err();
    assert_eq!(error.code(), "EL-WB-007");
    assert_eq!(fs::read(home.settings_file()).unwrap(), before);
    assert_eq!(names_in(home.root()), ["settings.json", "settings.lock"]);
}

#[test]
fn the_program_writes_only_settings_of_its_own_version() {
    let settings = AppSettings {
        schema_version: SETTINGS_SCHEMA_VERSION + 1,
        ..AppSettings::default()
    };
    let error = settings.to_json().unwrap_err();
    assert_eq!(error.code(), "EL-WB-008");
}

/// Names given through the shared write path while `run` ran: for each, the name, whether
/// it was taken already, and what the file to be named held.
type Namings = Rc<RefCell<Vec<(String, bool, Vec<u8>)>>>;

fn recording_links(seen: &Namings) -> FileSystem {
    let seen = Rc::clone(seen);
    FileSystem {
        link: Box::new(move |from, to| {
            let name = to.file_name().unwrap().to_string_lossy().into_owned();
            seen.borrow_mut()
                .push((name, to.exists(), fs::read(from).unwrap_or_default()));
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    }
}

#[test]
fn a_copy_aside_appears_under_its_name_only_whole() {
    let home = home("aside-whole");
    fs::create_dir_all(home.root()).unwrap();
    let damaged: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
    fs::write(home.settings_file(), &damaged).unwrap();

    let seen = Namings::default();
    let report = on_this_thread(recording_links(&seen), || {
        AppSettings::default().save(&home)
    })
    .unwrap();

    assert_eq!(
        report.set_aside,
        Some(home.root().join("settings.damaged-1.json"))
    );
    let seen = seen.borrow();
    assert!(
        seen.iter()
            .any(|(name, taken, held)| name == "settings.damaged-1.json"
                && !taken
                && *held == damaged),
        "the copy was not given its name whole in one step of the shared write path: {:?}",
        seen.iter()
            .map(|(name, taken, held)| (name, taken, held.len()))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        names_in(home.root()),
        ["settings.damaged-1.json", "settings.json", "settings.lock"]
    );
}

#[test]
fn a_copy_name_another_program_takes_at_the_last_moment_is_never_replaced() {
    let home = home("aside-race");
    fs::create_dir_all(home.root()).unwrap();
    fs::write(home.settings_file(), b"not json").unwrap();
    let theirs = home.root().join("settings.damaged-1.json");

    let other = theirs.clone();
    let file_system = FileSystem {
        link: Box::new(move |from, to| {
            if to == other && !other.exists() {
                // Another program makes the file just before the copy gets its name.
                fs::write(&other, b"theirs")?;
            }
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    };
    let report = on_this_thread(file_system, || AppSettings::default().save(&home)).unwrap();

    assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
    let aside = report.set_aside.expect("the damaged file is set aside");
    assert_eq!(aside, home.root().join("settings.damaged-2.json"));
    assert_eq!(fs::read(&aside).unwrap(), b"not json");
}

#[test]
fn a_temporary_file_of_the_copy_that_stays_is_named_and_the_copy_is_whole() {
    let home = home("aside-left-over");
    fs::create_dir_all(home.root()).unwrap();
    fs::write(home.settings_file(), b"not json").unwrap();

    let report = on_this_thread(
        FileSystem::keeping_temporary_files("held by a scanner"),
        || AppSettings::default().save(&home),
    )
    .unwrap();

    let aside = report.set_aside.expect("the damaged file is set aside");
    assert_eq!(fs::read(&aside).unwrap(), b"not json");
    let [left] = report.left_over.as_slice() else {
        panic!("expected one temporary file, got {:?}", report.left_over);
    };
    assert!(
        left.shown.starts_with(".settings.damaged-1.json.") && left.shown.ends_with(".tmp"),
        "{left:?}"
    );
    assert!(left.reason.contains("held by a scanner"), "{left:?}");
    assert!(fs::metadata(&left.path).is_ok(), "the named file is there");
    let cleanup = remove_left_over(&aside, &RetryLimits::default()).unwrap();
    assert!(fs::metadata(&left.path).is_err(), "{cleanup:?}");
    assert_eq!(
        names_in(home.root()),
        ["settings.damaged-1.json", "settings.json", "settings.lock"]
    );
}

#[test]
fn a_file_that_has_the_name_of_a_copy_already_is_never_replaced() {
    let home = home("aside-taken");
    fs::create_dir_all(home.root()).unwrap();
    fs::write(home.settings_file(), b"not json").unwrap();
    // Another program, or a copy of an earlier run, has the first names already.
    fs::write(
        home.root().join("settings.damaged-1.json"),
        b"someone else's",
    )
    .unwrap();
    fs::create_dir_all(home.root().join("settings.damaged-2.json")).unwrap();

    let report = AppSettings::default().save(&home).unwrap();
    assert_eq!(
        report.set_aside,
        Some(home.root().join("settings.damaged-3.json"))
    );
    assert_eq!(
        fs::read(home.root().join("settings.damaged-1.json")).unwrap(),
        b"someone else's"
    );
    assert!(home.root().join("settings.damaged-2.json").is_dir());
    assert_eq!(
        fs::read(home.root().join("settings.damaged-3.json")).unwrap(),
        b"not json"
    );
}
