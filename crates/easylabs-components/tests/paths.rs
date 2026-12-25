//! Paths and names from the catalog never leave the installation folder.

mod common;

use common::{bytes_of, catalog, entry, limits};
use easylabs_components::{
    Catalog, CatalogError, LocalFolderSource, NameFault, PathFault, SourceError, check_entry_id,
    check_relative_path, check_version,
};

fn path_fault(path: &str) -> PathFault {
    check_relative_path(path, 200).unwrap_err()
}

#[test]
fn ordinary_paths_are_accepted() {
    for path in [
        "model.safetensors",
        "onnx/model_q4.onnx",
        "tokenizer.json",
        ".gitattributes",
        "a/b/c/d-e_f+g.bin",
    ] {
        assert_eq!(check_relative_path(path, 200), Ok(()), "{path}");
    }
}

#[test]
fn a_parent_part_is_refused() {
    assert_eq!(path_fault("../evil.dll"), PathFault::DotPart);
    assert_eq!(path_fault("models/../../evil.dll"), PathFault::DotPart);
    assert_eq!(path_fault("models/.."), PathFault::DotPart);
    assert_eq!(path_fault("./model.bin"), PathFault::DotPart);
}

#[test]
fn an_absolute_path_is_refused() {
    assert_eq!(path_fault("/etc/passwd"), PathFault::Absolute);
}

#[test]
fn a_drive_is_refused() {
    assert_eq!(path_fault("C:/Windows/evil.dll"), PathFault::Colon);
    assert_eq!(path_fault("C:evil.dll"), PathFault::Colon);
    assert_eq!(path_fault("C:\\Windows\\evil.dll"), PathFault::Backslash);
}

#[test]
fn a_unc_path_is_refused() {
    assert_eq!(path_fault("//server/share/evil.dll"), PathFault::Absolute);
    assert_eq!(
        path_fault("\\\\server\\share\\evil.dll"),
        PathFault::Backslash
    );
    assert_eq!(path_fault("\\\\?\\C:\\evil.dll"), PathFault::Backslash);
}

#[test]
fn a_backslash_inside_is_refused() {
    assert_eq!(path_fault("models\\model.bin"), PathFault::Backslash);
}

#[test]
fn reserved_windows_names_are_refused_in_any_case_and_with_any_extension() {
    for (path, part) in [
        ("CON", "CON"),
        ("nul.txt", "nul.txt"),
        ("models/Aux.json", "Aux.json"),
        ("com1", "com1"),
        ("LPT9.bin", "LPT9.bin"),
        ("prn.tar.gz", "prn.tar.gz"),
        ("con .txt", "con .txt"),
        ("conin$", "conin$"),
    ] {
        assert_eq!(
            path_fault(path),
            PathFault::ReservedName {
                part: part.to_owned()
            },
            "{path}"
        );
    }
}

#[test]
fn an_alternate_data_stream_is_refused() {
    assert_eq!(path_fault("model.bin:Zone.Identifier"), PathFault::Colon);
    assert_eq!(path_fault("model.bin::$DATA"), PathFault::Colon);
}

#[test]
fn a_part_ending_in_a_dot_or_a_space_is_refused() {
    for (path, part) in [
        ("model.", "model."),
        ("model.bin ", "model.bin "),
        ("weights./model.bin", "weights."),
        ("weights /model.bin", "weights "),
        ("...", "..."),
    ] {
        assert_eq!(
            path_fault(path),
            PathFault::TrailingDotOrSpace {
                part: part.to_owned()
            },
            "{path}"
        );
    }
}

#[test]
fn empty_parts_and_empty_paths_are_refused() {
    assert_eq!(path_fault(""), PathFault::Empty);
    assert_eq!(path_fault("models//model.bin"), PathFault::EmptyPart);
    assert_eq!(path_fault("models/"), PathFault::EmptyPart);
}

#[test]
fn characters_outside_the_portable_set_are_refused() {
    for (path, character) in [
        ("a<b.bin", '<'),
        ("na\u{ef}ve.bin", '\u{ef}'),
        ("two words.bin", ' '),
        ("a\u{0}b", '\u{0}'),
        ("COM\u{b9}", '\u{b9}'),
        ("what?.bin", '?'),
    ] {
        assert_eq!(
            path_fault(path),
            PathFault::InvalidCharacter { character },
            "{path}"
        );
    }
}

#[test]
fn a_long_path_is_refused() {
    let path = "a".repeat(201);
    assert_eq!(
        check_relative_path(&path, 200),
        Err(PathFault::TooLong {
            found: 201,
            maximum: 200
        })
    );
}

#[test]
fn paths_that_differ_only_in_case_are_one_file() {
    let document = catalog(
        1,
        vec![entry(
            "models.tiny",
            "1.0.0",
            &[("Model.bin", b"a"), ("model.bin", b"b")],
            &[],
        )],
    );
    let error = Catalog::from_json(&bytes_of(&document), &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-009");
    assert!(
        matches!(error, CatalogError::DuplicatePath { .. }),
        "{error:?}"
    );
}

#[test]
fn a_file_and_a_folder_of_the_same_name_are_refused() {
    let document = catalog(
        1,
        vec![entry(
            "models.tiny",
            "1.0.0",
            &[("weights", b"a"), ("Weights/part-1.bin", b"b")],
            &[],
        )],
    );
    let error = Catalog::from_json(&bytes_of(&document), &limits()).unwrap_err();
    assert!(
        matches!(error, CatalogError::DuplicatePath { .. }),
        "{error:?}"
    );
}

#[test]
fn a_bad_path_in_the_catalog_is_refused_with_its_place() {
    let document = catalog(
        1,
        vec![entry("models.tiny", "1.0.0", &[("../evil.dll", b"a")], &[])],
    );
    let error = Catalog::from_json(&bytes_of(&document), &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-006");
    match error {
        CatalogError::Path { field, fault } => {
            assert_eq!(field, "entries[0].files[0].path");
            assert_eq!(fault, PathFault::DotPart);
        }
        other => panic!("unexpected error {other:?}"),
    }
}

#[test]
fn the_local_source_checks_names_again() {
    let source = LocalFolderSource::new("source-folder");
    let inside = source
        .file_path("models.tiny", "1.0.0", "sub/m.bin")
        .unwrap();
    assert!(inside.starts_with("source-folder"));
    assert!(inside.ends_with("m.bin"));
    for (id, version, path) in [
        ("..", "1", "m.bin"),
        ("models.tiny", "..", "m.bin"),
        ("models.tiny", "1", "../../m.bin"),
        ("models.tiny", "1", "C:/m.bin"),
    ] {
        let error = source.file_path(id, version, path).unwrap_err();
        assert_eq!(error.code(), "EL-COMP-103", "{id} {version} {path}");
        assert!(matches!(error, SourceError::Refused { .. }));
    }
}

#[test]
fn entry_ids_are_safe_folder_names() {
    assert_eq!(check_entry_id("compute.nvidia-cuda", 64), Ok(()));
    assert_eq!(check_entry_id("models.qwen2.5-0.5b-instruct", 64), Ok(()));
    assert_eq!(
        check_entry_id("../x", 64),
        Err(NameFault::InvalidStart { character: '.' })
    );
    assert_eq!(
        check_entry_id("Models.x", 64),
        Err(NameFault::InvalidStart { character: 'M' })
    );
    assert_eq!(
        check_entry_id("models.X", 64),
        Err(NameFault::InvalidCharacter { character: 'X' })
    );
    assert_eq!(check_entry_id("models..x", 64), Err(NameFault::EmptyPart));
    assert_eq!(check_entry_id("models.", 64), Err(NameFault::EmptyPart));
    assert_eq!(
        check_entry_id("con", 64),
        Err(NameFault::ReservedName {
            part: "con".to_owned()
        })
    );
    assert_eq!(
        check_entry_id("nul.models", 64),
        Err(NameFault::ReservedName {
            part: "nul".to_owned()
        })
    );
    assert_eq!(
        check_entry_id("a/b", 64),
        Err(NameFault::InvalidCharacter { character: '/' })
    );
    assert_eq!(
        check_entry_id("abc", 2),
        Err(NameFault::TooLong {
            found: 3,
            maximum: 2
        })
    );
}

#[test]
fn versions_are_safe_folder_names() {
    assert_eq!(check_version("1.0.0", 64), Ok(()));
    assert_eq!(check_version("0.1.0-dev.0+build_7", 64), Ok(()));
    assert_eq!(check_version("1..0", 64), Err(NameFault::EmptyPart));
    assert_eq!(check_version("1.0.", 64), Err(NameFault::EmptyPart));
    assert_eq!(
        check_version("..", 64),
        Err(NameFault::InvalidStart { character: '.' })
    );
    assert_eq!(
        check_version("1/0", 64),
        Err(NameFault::InvalidCharacter { character: '/' })
    );
    assert_eq!(
        check_version("aux", 64),
        Err(NameFault::ReservedName {
            part: "aux".to_owned()
        })
    );
}
