//! The names Windows reads otherwise than they are written, checked against the list in
//! "Naming Files, Paths, and Namespaces" of Microsoft: device names, also with an extension
//! and with dots or spaces at their end, the superscript digits of `COM` and `LPT`,
//! `CONIN$` and `CONOUT$`, data streams, the prefixes `\\?\` and `\\.\`, short 8.3 names
//! and names that differ in case only.

mod common;

use common::learning_limits;
use common::scratch_folder;
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, PathError, SCHEMA_VERSION, check_portable_path,
    check_relative_path, file_name_key, find_case_collision, is_device_name, is_short_name,
    resolve_in_project,
};
use std::fs;

const MAX: usize = 4_096;

#[test]
fn every_reserved_device_name_is_refused_in_every_spelling() {
    let devices = [
        "CON",
        "PRN",
        "AUX",
        "NUL",
        "CONIN$",
        "CONOUT$",
        "CLOCK$",
        "COM0",
        "COM1",
        "COM2",
        "COM3",
        "COM4",
        "COM5",
        "COM6",
        "COM7",
        "COM8",
        "COM9",
        "COM\u{b9}",
        "COM\u{b2}",
        "COM\u{b3}",
        "LPT0",
        "LPT1",
        "LPT2",
        "LPT3",
        "LPT4",
        "LPT5",
        "LPT6",
        "LPT7",
        "LPT8",
        "LPT9",
        "LPT\u{b9}",
        "LPT\u{b2}",
        "LPT\u{b3}",
    ];
    for device in devices {
        for spelling in [
            device.to_owned(),
            device.to_lowercase(),
            format!("{device}.txt"),
            format!("{}.tar.gz", device.to_lowercase()),
            format!("{device} .json"),
            format!("{device}  .json"),
            format!("{device}..txt"),
        ] {
            assert!(is_device_name(&spelling), "{spelling:?}");
            let path = format!("data/{spelling}");
            let error = check_relative_path(&path, MAX).unwrap_err();
            assert!(matches!(error, PathError::Invalid { .. }), "{path:?}");
            assert!(check_portable_path(&path, MAX).is_err(), "{path:?}");
        }
        // A dot or a space at the very end is dropped by Windows, so that `NUL.` and
        // `NUL ` are the device too; the path rules refuse every such ending.
        for ending in [".", " ", ". ", " ."] {
            let path = format!("data/{device}{ending}");
            assert!(check_relative_path(&path, MAX).is_err(), "{path:?}");
        }
    }
    for name in [
        "console",
        "nullable",
        "com10",
        "lpt",
        "a.nul",
        "_con",
        "conin",
        "com\u{b4}",
        "COM\u{2074}",
    ] {
        assert!(!is_device_name(name), "{name:?}");
    }
}

#[test]
fn prefixes_that_reach_devices_or_raw_paths_are_refused() {
    for path in [
        "\\\\?\\C:\\Windows\\win.ini",
        "\\\\.\\COM1",
        "\\\\.\\PhysicalDrive0",
        "\\\\?\\UNC\\server\\share\\x",
        "//?/C:/Windows/win.ini",
        "//./COM1",
        "//server/share/x",
        "\\\\server\\share\\x",
        "C:x",
        "C:/x",
        "/x",
    ] {
        assert!(check_relative_path(path, MAX).is_err(), "{path:?}");
        assert!(check_portable_path(path, MAX).is_err(), "{path:?}");
    }
}

#[test]
fn alternate_data_streams_are_refused() {
    for path in [
        "data/train.txt:hidden",
        "data/train.txt::$DATA",
        "data/train.txt:hidden:$DATA",
        "data:hidden/train.txt",
        "data/:hidden",
    ] {
        assert!(check_relative_path(path, MAX).is_err(), "{path:?}");
        assert!(check_portable_path(path, MAX).is_err(), "{path:?}");
    }
}

#[test]
fn names_in_the_form_of_a_short_name_are_refused() {
    for name in [
        "A-LONG~1.JSO",
        "a-long~1.jso",
        "PROGRA~1",
        "DATAF~12",
        "~1",
        "AB12~1.TXT",
        "~$DOC~1.DOC",
        "X~123456",
    ] {
        assert!(is_short_name(name), "{name:?}");
        let path = format!("data/{name}");
        assert!(check_relative_path(&path, MAX).is_err(), "{path:?}");
        assert!(check_portable_path(&path, MAX).is_err(), "{path:?}");
    }
    for name in [
        "a-long-file~1.json",
        "backup~.txt",
        "a~b.txt",
        "notes~1x.txt",
        "PROGRA~1.TEXT",
        "a.b~1",
        "x~1.a.b",
    ] {
        assert!(!is_short_name(name), "{name:?}");
    }
    // Long names with a tilde stay allowed for paths people write.
    check_relative_path("data/a-long-file~1.json", MAX).unwrap();
}

/// Windows gives the first long name in a new folder the short name with `~1`; this volume
/// has to make short names for the check to mean anything.
#[cfg(windows)]
#[test]
fn a_short_name_on_disk_cannot_reach_another_file() {
    let project = scratch_folder("short-name");
    fs::create_dir(project.join("data")).unwrap();
    fs::write(
        project.join("data").join("a-long-file-name.json"),
        b"secret",
    )
    .unwrap();
    let alias = project.join("data").join("A-LONG~1.JSO");
    assert!(
        alias.exists(),
        "this volume makes no 8.3 short names (fsutil 8dot3name); the check of short names \
         on disk is NOT tested here"
    );
    let error = resolve_in_project(&project, "data/A-LONG~1.JSO", MAX).unwrap_err();
    assert!(matches!(error, PathError::Invalid { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-301");
    fs::create_dir(project.join("a-long-folder-name")).unwrap();
    let error = resolve_in_project(&project, "A-LONG~1/x.json", MAX).unwrap_err();
    assert!(matches!(error, PathError::Invalid { .. }), "{error:?}");
    fs::remove_dir_all(&project).unwrap();
}

/// Elsewhere no file has a second, short name, but one can really be called that. Such a
/// name is refused there too: on Windows it could mean another file.
#[cfg(not(windows))]
#[test]
fn a_file_really_named_like_a_short_name_is_refused() {
    let project = scratch_folder("short-name");
    fs::create_dir(project.join("data")).unwrap();
    fs::write(project.join("data").join("A-LONG~1.JSO"), b"a file").unwrap();
    let error = resolve_in_project(&project, "data/A-LONG~1.JSO", MAX).unwrap_err();
    assert!(matches!(error, PathError::Invalid { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-301");
    fs::create_dir(project.join("A-LONG~1")).unwrap();
    fs::write(project.join("A-LONG~1").join("x.json"), b"{}").unwrap();
    let error = resolve_in_project(&project, "A-LONG~1/x.json", MAX).unwrap_err();
    assert!(matches!(error, PathError::Invalid { .. }), "{error:?}");
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn names_that_differ_in_case_only_are_one_name() {
    assert_eq!(file_name_key("Model.BIN"), file_name_key("model.bin"));
    assert_eq!(
        file_name_key("data/Train.txt"),
        file_name_key("DATA/train.TXT")
    );
    // Windows compares by upper case: the long s and the dotless i are `S` and `I` there.
    assert_eq!(file_name_key("\u{17f}"), file_name_key("s"));
    assert_eq!(file_name_key("\u{131}"), file_name_key("i"));
    assert_ne!(file_name_key("model.bin"), file_name_key("model.bim"));

    assert_eq!(find_case_collision(["a.bin", "b.bin", "c.bin"]), None);
    assert_eq!(
        find_case_collision(["Model.bin", "other.bin", "model.BIN"]),
        Some(("Model.bin", "model.BIN"))
    );
    assert_eq!(
        find_case_collision(["same", "same"]),
        Some(("same", "same"))
    );
    assert_eq!(find_case_collision(Vec::<&str>::new()), None);
}

#[test]
fn a_manifest_refuses_two_files_that_windows_compares_as_one() {
    let split = |name: &str, file: &str| DatasetSplit {
        name: name.to_owned(),
        file: file.to_owned(),
        sha256: "0".repeat(64),
        bytes: 1,
    };
    let manifest = |second: &str| DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: "poems".to_owned(),
        title: None,
        format: DatasetFormat::Text,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: vec![split("train", "data/s.txt"), split("validation", second)],
    };
    manifest("data/t.txt").check(&learning_limits()).unwrap();
    // The long s is `S` in upper case, which is how Windows compares names.
    let error = manifest("data/\u{17f}.txt")
        .check(&learning_limits())
        .unwrap_err();
    assert!(error.to_string().contains("more than once"), "{error}");
}
