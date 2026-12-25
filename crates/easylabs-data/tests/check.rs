//! Checking a dataset against its manifest. Files and manifests are not trusted.

mod common;

use common::{Scratch, go, limits, sha256};
use easylabs_data::{
    Content, DataError, DataLimits, EntryProblem, FieldKind, FieldRule, FieldRules, OtherFields,
    check_dataset, check_each_split, load_manifest,
};
use easylabs_ir::{DatasetFormat, DatasetManifest, DatasetSplit, JsonFile};
use std::fs;
use std::ops::ControlFlow;

fn text_rules() -> Content {
    Content::Fields(FieldRules {
        fields: vec![
            FieldRule {
                name: "text".to_owned(),
                kind: FieldKind::Text,
                required: true,
            },
            FieldRule {
                name: "weight".to_owned(),
                kind: FieldKind::Number,
                required: false,
            },
        ],
        others: OtherFields::Refuse,
    })
}

/// Writes a dataset by hand, without the import, so that broken files can be checked.
fn hand_written(scratch: &Scratch, name: &str, format: DatasetFormat, bytes: &[u8]) {
    let extension = match format {
        DatasetFormat::Text => "txt",
        DatasetFormat::JsonLines => "jsonl",
    };
    let file = format!("data/{name}/train.{extension}");
    fs::create_dir_all(scratch.project.join(format!("data/{name}"))).unwrap();
    fs::write(scratch.project.join(&file), bytes).unwrap();
    let manifest = DatasetManifest {
        schema_version: 1,
        name: name.to_owned(),
        title: None,
        format,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: vec![DatasetSplit {
            name: "train".to_owned(),
            file,
            sha256: sha256(bytes),
            bytes: bytes.len() as u64,
        }],
    };
    write_manifest(scratch, name, &manifest);
}

fn write_manifest(scratch: &Scratch, name: &str, manifest: &DatasetManifest) {
    fs::write(
        scratch.project.join(format!("data/{name}.json")),
        manifest.to_json().unwrap(),
    )
    .unwrap();
}

fn entry_error(scratch: &Scratch, name: &str, content: &Content) -> (u64, EntryProblem, String) {
    let error = check_dataset(&scratch.dataset(name), content, &limits(), &mut go).unwrap_err();
    let code = error.code();
    match error {
        DataError::Entry {
            file,
            line,
            problem,
        } => {
            assert_eq!(code, problem.code());
            (line, problem, file)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_imported_dataset_passes() {
    let scratch = Scratch::new("check-pass");
    scratch.import(
        "notes",
        DatasetFormat::JsonLines,
        b"{\"text\":\"a\",\"weight\":1}\n{\"text\":\"b\"}\n",
    );
    let report =
        check_dataset(&scratch.dataset("notes"), &text_rules(), &limits(), &mut go).unwrap();
    assert_eq!(report.manifest.name, "notes");
    assert_eq!(report.splits.len(), 1);
    assert_eq!(report.splits[0].name, "train");
    assert_eq!(report.splits[0].file, "data/notes/train.jsonl");
    assert_eq!(report.splits[0].entries, 2);
    assert_eq!(report.splits[0].bytes, 37);
    scratch.remove();
}

#[test]
fn a_changed_byte_is_a_checksum_mismatch() {
    let scratch = Scratch::new("check-sha");
    scratch.import("poems", DatasetFormat::Text, b"roses are red\n");
    fs::write(
        scratch.project.join("data/poems/train.txt"),
        b"roses are blu\n",
    )
    .unwrap();
    let error =
        check_dataset(&scratch.dataset("poems"), &Content::Any, &limits(), &mut go).unwrap_err();
    assert!(
        matches!(&error, DataError::ChecksumMismatch { file, .. } if file == "data/poems/train.txt"),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-024");
    scratch.remove();
}

#[test]
fn a_shorter_file_is_a_size_mismatch() {
    let scratch = Scratch::new("check-size");
    scratch.import("poems", DatasetFormat::Text, b"roses are red\n");
    fs::write(scratch.project.join("data/poems/train.txt"), b"roses\n").unwrap();
    let error =
        check_dataset(&scratch.dataset("poems"), &Content::Any, &limits(), &mut go).unwrap_err();
    assert!(
        matches!(
            error,
            DataError::SizeMismatch {
                expected: 14,
                found: 6,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-023");
    scratch.remove();
}

/// A list of datasets says of every split how it is, also of one that stands after a changed one.
#[test]
fn every_split_can_be_checked_by_itself() {
    let scratch = Scratch::new("check-each");
    scratch.import("poems", DatasetFormat::Text, b"roses are red\n");
    // A second split beside the one of the import.
    let mut manifest = load_manifest(&scratch.dataset("poems"), &limits()).unwrap();
    let held = b"violets are blue\n";
    fs::write(scratch.project.join("data/poems/validation.txt"), held).unwrap();
    manifest.splits.push(DatasetSplit {
        name: "validation".to_owned(),
        file: "data/poems/validation.txt".to_owned(),
        sha256: sha256(held),
        bytes: held.len() as u64,
    });
    write_manifest(&scratch, "poems", &manifest);
    let dataset = scratch.dataset("poems");
    let checks = check_each_split(&dataset, &Content::Any, &limits(), &mut go).unwrap();
    assert_eq!(checks.len(), 2);
    assert!(checks.iter().all(Result::is_ok), "{checks:?}");

    fs::write(scratch.project.join("data/poems/train.txt"), b"roses\n").unwrap();
    let error = check_dataset(&dataset, &Content::Any, &limits(), &mut go).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-023");
    let checks = check_each_split(&dataset, &Content::Any, &limits(), &mut go).unwrap();
    assert_eq!(checks[0], Err(error));
    assert_eq!(checks[1].as_ref().unwrap().name, "validation");

    // Cancelling ends the whole; it is no result of a split.
    let mut stop = |_| ControlFlow::Break(());
    let error = check_each_split(&dataset, &Content::Any, &limits(), &mut stop).unwrap_err();
    assert_eq!(error, DataError::Cancelled);
    scratch.remove();
}

#[test]
fn a_checksum_mismatch_is_reported_before_a_content_problem() {
    let scratch = Scratch::new("check-order");
    scratch.import("notes", DatasetFormat::JsonLines, b"{\"a\":1}\n");
    // Same size, broken JSON.
    fs::write(
        scratch.project.join("data/notes/train.jsonl"),
        b"{\"a\":x}\n",
    )
    .unwrap();
    let error =
        check_dataset(&scratch.dataset("notes"), &Content::Any, &limits(), &mut go).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-024", "{error:?}");
    scratch.remove();
}

#[test]
fn every_kind_of_broken_json_line_names_file_and_line() {
    let cases: [(&[u8], u64, &str); 10] = [
        (b"{\"text\":\"a\"}\n{\"text\":", 2, "EL-DATA-104"),
        (b"{\"text\":\"a\"}\n\n{\"text\":\"b\"}\n", 2, "EL-DATA-103"),
        (b"{\"text\":\"a\"}\n   \n", 2, "EL-DATA-103"),
        (b"{\"text\":\"a\"}\n[1,2]\n", 2, "EL-DATA-105"),
        (b"{\"text\":\"a\"}\n\"text\"\n", 2, "EL-DATA-105"),
        (b"{\"text\":\"a\",\"text\":\"b\"}\n", 1, "EL-DATA-104"),
        (b"{\"text\":\"a\"} {\"text\":\"b\"}\n", 1, "EL-DATA-104"),
        (b"{\"text\":\"a\"}\n{\"txt\":\"b\"}\n", 2, "EL-DATA-106"),
        (
            b"{\"text\":\"a\"}\r\n{\"text\":\"b\",\"extra\":1}\r\n",
            2,
            "EL-DATA-107",
        ),
        (
            b"{\"text\":\"a\"}\n{\"text\":\"b\",\"weight\":\"heavy\"}",
            2,
            "EL-DATA-108",
        ),
    ];
    for (index, (bytes, expected_line, expected_code)) in cases.into_iter().enumerate() {
        let scratch = Scratch::new("check-broken");
        let name = format!("case{index}");
        hand_written(&scratch, &name, DatasetFormat::JsonLines, bytes);
        let (line, problem, file) = entry_error(&scratch, &name, &text_rules());
        assert_eq!(
            (line, problem.code()),
            (expected_line, expected_code),
            "case {index}: {problem:?}"
        );
        assert_eq!(file, format!("data/{name}/train.jsonl"));
        scratch.remove();
    }
}

#[test]
fn the_problem_names_the_field() {
    let scratch = Scratch::new("check-field");
    hand_written(
        &scratch,
        "notes",
        DatasetFormat::JsonLines,
        b"{\"text\":1}\n",
    );
    let (_, problem, _) = entry_error(&scratch, "notes", &text_rules());
    assert_eq!(
        problem,
        EntryProblem::FieldType {
            field: "text".to_owned(),
            expected: FieldKind::Text,
        }
    );
    scratch.remove();
}

#[test]
fn a_byte_order_mark_in_json_lines_is_named() {
    let scratch = Scratch::new("check-bom");
    hand_written(
        &scratch,
        "notes",
        DatasetFormat::JsonLines,
        b"\xef\xbb\xbf{\"text\":\"a\"}\n",
    );
    let (line, problem, _) = entry_error(&scratch, "notes", &Content::Any);
    assert_eq!((line, problem), (1, EntryProblem::ByteOrderMark));
    scratch.remove();
}

#[test]
fn invalid_utf8_in_a_text_dataset_names_line_and_column() {
    let scratch = Scratch::new("check-utf8");
    hand_written(
        &scratch,
        "poems",
        DatasetFormat::Text,
        b"ok\r\nok\r\n\xc3\x28 broken\r\n",
    );
    let (line, problem, _) = entry_error(&scratch, "poems", &Content::Any);
    assert_eq!((line, problem), (3, EntryProblem::NotUtf8 { column: 1 }));
    scratch.remove();
}

#[test]
fn a_utf8_sequence_cut_at_the_end_of_the_file_is_refused() {
    let scratch = Scratch::new("check-cut");
    hand_written(&scratch, "poems", DatasetFormat::Text, b"ok\nend \xe2\x82");
    let (line, problem, _) = entry_error(&scratch, "poems", &Content::Any);
    assert_eq!((line, problem), (2, EntryProblem::NotUtf8 { column: 5 }));
    scratch.remove();
}

#[test]
fn an_empty_dataset_file_is_refused() {
    let scratch = Scratch::new("check-empty");
    hand_written(&scratch, "empty", DatasetFormat::Text, b"");
    let error =
        check_dataset(&scratch.dataset("empty"), &Content::Any, &limits(), &mut go).unwrap_err();
    assert!(matches!(error, DataError::NoEntries { .. }), "{error:?}");
    scratch.remove();
}

#[test]
fn a_file_over_the_limit_is_refused() {
    let scratch = Scratch::new("check-large");
    hand_written(&scratch, "big", DatasetFormat::Text, &[b'x'; 500]);
    let small = DataLimits {
        max_file_bytes: 499,
        ..limits()
    };
    let error = check_dataset(&scratch.dataset("big"), &Content::Any, &small, &mut go).unwrap_err();
    assert!(
        matches!(error, DataError::TooLarge { limit: 499, .. }),
        "{error:?}"
    );
    scratch.remove();
}

#[test]
fn a_manifest_that_points_outside_the_project_is_refused() {
    let scratch = Scratch::new("check-outside");
    fs::write(scratch.root.join("secret.txt"), b"secret\n").unwrap();
    fs::create_dir(scratch.project.join("data")).unwrap();
    for file in [
        "../secret.txt",
        "data/../../secret.txt",
        "/secret.txt",
        "C:/secret.txt",
        "data\\..\\..\\secret.txt",
    ] {
        let manifest = DatasetManifest {
            schema_version: 1,
            name: "evil".to_owned(),
            title: None,
            format: DatasetFormat::Text,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: vec![DatasetSplit {
                name: "train".to_owned(),
                file: file.to_owned(),
                sha256: sha256(b"secret\n"),
                bytes: 7,
            }],
        };
        write_manifest(&scratch, "evil", &manifest);
        let error =
            check_dataset(&scratch.dataset("evil"), &Content::Any, &limits(), &mut go).unwrap_err();
        assert!(
            matches!(error, DataError::Manifest { .. }),
            "{file}: {error:?}"
        );
        assert_eq!(error.code(), "EL-IR-203", "{file}");
    }
    scratch.remove();
}

#[test]
fn a_link_out_of_the_project_is_refused() {
    let scratch = Scratch::new("check-link");
    fs::write(scratch.outside.join("train.txt"), b"secret\n").unwrap();
    fs::create_dir(scratch.project.join("data")).unwrap();
    let link = scratch.project.join("data").join("evil");
    // Judged by its result; refusing it does not go through it, so this runs the same in a
    // session that may not go through a link.
    easylabs_ir::test_links::link_folder(&link, &scratch.outside);
    let manifest = DatasetManifest {
        schema_version: 1,
        name: "evil".to_owned(),
        title: None,
        format: DatasetFormat::Text,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: vec![DatasetSplit {
            name: "train".to_owned(),
            file: "data/evil/train.txt".to_owned(),
            sha256: sha256(b"secret\n"),
            bytes: 7,
        }],
    };
    write_manifest(&scratch, "evil", &manifest);
    let error =
        check_dataset(&scratch.dataset("evil"), &Content::Any, &limits(), &mut go).unwrap_err();
    assert!(
        matches!(&error, DataError::OutsideProject { path } if path == "data/evil/train.txt"),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-012");
    easylabs_ir::test_links::remove_link(&link);
    scratch.remove();
}

#[test]
fn a_manifest_with_another_name_or_unknown_fields_is_refused() {
    let scratch = Scratch::new("check-manifest");
    scratch.import("poems", DatasetFormat::Text, b"text\n");
    let path = scratch.project.join("data/poems.json");
    let original = fs::read_to_string(&path).unwrap();

    fs::write(&path, original.replace("\"poems\"", "\"other\"")).unwrap();
    let error = load_manifest(&scratch.dataset("poems"), &limits()).unwrap_err();
    assert!(matches!(error, DataError::ManifestName { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-DATA-021");

    fs::write(
        &path,
        original.replace("\"name\"", "\"extra\": 1, \"name\""),
    )
    .unwrap();
    let error = load_manifest(&scratch.dataset("poems"), &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-IR-202", "{error:?}");

    // Without its manifest the folder of the dataset is no dataset: it takes the name, as the
    // listing and every step say.
    fs::remove_file(&path).unwrap();
    let error = load_manifest(&scratch.dataset("poems"), &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-026", "{error:?}");
    fs::remove_dir_all(scratch.project.join("data/poems")).unwrap();
    let error = load_manifest(&scratch.dataset("poems"), &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-IR-004", "{error:?}");
    scratch.remove();
}

#[test]
fn a_folder_where_the_file_should_be_is_refused() {
    let scratch = Scratch::new("check-dir");
    scratch.import("poems", DatasetFormat::Text, b"text\n");
    let file = scratch.project.join("data/poems/train.txt");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    let error =
        check_dataset(&scratch.dataset("poems"), &Content::Any, &limits(), &mut go).unwrap_err();
    assert!(matches!(error, DataError::NotAFile { .. }), "{error:?}");
    scratch.remove();
}

#[test]
fn a_missing_file_is_an_io_error() {
    let scratch = Scratch::new("check-missing");
    scratch.import("poems", DatasetFormat::Text, b"text\n");
    fs::remove_file(scratch.project.join("data/poems/train.txt")).unwrap();
    let error =
        check_dataset(&scratch.dataset("poems"), &Content::Any, &limits(), &mut go).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-010", "{error:?}");
    // Named by its place in the project, not by the full path on this machine.
    assert!(
        matches!(&error, DataError::Io { path, .. } if path == "data/poems/train.txt"),
        "{error:?}"
    );
    scratch.remove();
}
