//! Taking a file into the project folder.

mod common;

use common::{Scratch, go, limits, sha256};
use easylabs_data::{
    Content, DataError, DataLimits, EntryProblem, ImportRequest, Progress, Stage, import_dataset,
};
use easylabs_ir::{DatasetFormat, DatasetManifest, JsonFile};
use std::{fs, ops::ControlFlow};

#[test]
fn a_text_file_is_copied_with_its_checksum_and_a_manifest() {
    let scratch = Scratch::new("import-text");
    let bytes = b"first line\nsecond line\n";
    let report = scratch.import("poems", DatasetFormat::Text, bytes);

    assert_eq!(report.manifest_file, "data/poems.json");
    assert_eq!(report.entries, 2);
    let manifest = &report.manifest;
    assert_eq!(manifest.name, "poems");
    assert_eq!(manifest.format, DatasetFormat::Text);
    assert_eq!(manifest.splits.len(), 1);
    let split = &manifest.splits[0];
    assert_eq!(split.name, "train");
    assert_eq!(split.file, "data/poems/train.txt");
    assert_eq!(split.bytes, bytes.len() as u64);
    assert_eq!(split.sha256, sha256(bytes));

    let copied = fs::read(scratch.project.join("data/poems/train.txt")).unwrap();
    assert_eq!(copied, bytes);
    let written = DatasetManifest::load(&scratch.project.join("data/poems.json")).unwrap();
    assert_eq!(&written, manifest);
    assert_eq!(
        scratch.project_tree(),
        [
            "data/",
            "data/poems.json",
            "data/poems/",
            "data/poems/train.txt"
        ]
    );
    scratch.remove();
}

#[test]
fn json_lines_get_the_extension_jsonl() {
    let scratch = Scratch::new("import-jsonl");
    let report = scratch.import(
        "pairs",
        DatasetFormat::JsonLines,
        b"{\"text\":\"a\"}\n{\"text\":\"b\"}",
    );
    assert_eq!(report.manifest.splits[0].file, "data/pairs/train.jsonl");
    assert_eq!(report.entries, 2);
    scratch.remove();
}

#[test]
fn crlf_endings_and_a_missing_final_line_break_are_taken_as_they_are() {
    let scratch = Scratch::new("import-endings");
    let bytes = b"{\"a\":1}\r\n{\"a\":2}\n{\"a\":3}";
    let report = scratch.import("mixed", DatasetFormat::JsonLines, bytes);
    assert_eq!(report.entries, 3);
    assert_eq!(report.lines, 3);
    let copied = fs::read(scratch.project.join("data/mixed/train.jsonl")).unwrap();
    assert_eq!(copied, bytes);
    scratch.remove();
}

#[test]
fn an_existing_dataset_is_never_replaced() {
    let scratch = Scratch::new("import-exists");
    scratch.import("poems", DatasetFormat::Text, b"old\n");
    let error = scratch
        .try_import("poems", DatasetFormat::Text, &Content::Any, b"new\n")
        .unwrap_err();
    assert!(matches!(error, DataError::Exists { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-DATA-013");
    let kept = fs::read(scratch.project.join("data/poems/train.txt")).unwrap();
    assert_eq!(kept, b"old\n");
    assert_eq!(
        scratch.project_tree(),
        [
            "data/",
            "data/poems.json",
            "data/poems/",
            "data/poems/train.txt"
        ]
    );
    scratch.remove();
}

#[test]
fn a_folder_left_without_manifest_is_not_replaced_either() {
    let scratch = Scratch::new("import-orphan");
    fs::create_dir_all(scratch.project.join("data/poems")).unwrap();
    fs::write(scratch.project.join("data/poems/train.txt"), b"keep").unwrap();
    let error = scratch
        .try_import("poems", DatasetFormat::Text, &Content::Any, b"new\n")
        .unwrap_err();
    // A folder without a manifest and without the journal of an import is not proven to be
    // what a stopped import left: it may be the user's, and it is named as such.
    assert!(matches!(error, DataError::Foreign { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-DATA-026");
    let kept = fs::read(scratch.project.join("data/poems/train.txt")).unwrap();
    assert_eq!(kept, b"keep");
    scratch.remove();
}

#[test]
fn a_cancelled_import_leaves_nothing_behind() {
    let scratch = Scratch::new("import-cancel");
    let line = "a line of text that is long enough to need several progress reports\n";
    let bytes = line.repeat(40_000);
    let source = scratch.source("big.txt", bytes.as_bytes());
    let request = ImportRequest {
        source: &source,
        project: &scratch.project,
        name: "big",
        split: "train",
        format: DatasetFormat::Text,
        content: &Content::Any,
    };
    let mut reports = Vec::new();
    let mut cancel_on_third = |progress: Progress| {
        reports.push(progress);
        if reports.len() == 3 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let error = import_dataset(&request, &limits(), &mut cancel_on_third).unwrap_err();
    assert!(matches!(error, DataError::Cancelled), "{error:?}");
    assert_eq!(error.code(), "EL-DATA-003");
    assert_eq!(reports.len(), 3);
    assert!(reports.iter().all(|report| report.stage == Stage::Copying));
    assert!(reports[2].done_bytes > 0, "{reports:?}");
    assert!(reports[2].done_bytes < bytes.len() as u64, "{reports:?}");
    assert_eq!(reports[2].total_bytes, bytes.len() as u64);
    assert!(
        scratch.project_tree().is_empty(),
        "{:?}",
        scratch.project_tree()
    );
    scratch.remove();
}

#[test]
fn a_failed_import_leaves_an_existing_data_folder_in_place() {
    let scratch = Scratch::new("import-keep-data");
    fs::create_dir(scratch.project.join("data")).unwrap();
    let error = scratch
        .try_import("broken", DatasetFormat::Text, &Content::Any, b"ok\n\xff\n")
        .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-101");
    assert_eq!(scratch.project_tree(), ["data/"]);
    scratch.remove();
}

#[test]
fn a_file_named_data_is_not_taken_for_the_data_folder() {
    let scratch = Scratch::new("import-data-file");
    fs::write(scratch.project.join("data"), b"not a folder").unwrap();
    let error = scratch
        .try_import("poems", DatasetFormat::Text, &Content::Any, b"text\n")
        .unwrap_err();
    assert!(matches!(error, DataError::NotAFolder { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-DATA-018");
    assert_eq!(
        fs::read(scratch.project.join("data")).unwrap(),
        b"not a folder"
    );
    scratch.remove();
}

#[test]
fn progress_ends_with_the_whole_size() {
    let scratch = Scratch::new("import-progress");
    let bytes = b"one\ntwo\n";
    let source = scratch.source("small.txt", bytes);
    let request = ImportRequest {
        source: &source,
        project: &scratch.project,
        name: "small",
        split: "train",
        format: DatasetFormat::Text,
        content: &Content::Any,
    };
    let mut reports = Vec::new();
    import_dataset(&request, &limits(), &mut |progress| {
        reports.push(progress);
        ControlFlow::Continue(())
    })
    .unwrap();
    let last = reports.last().unwrap();
    assert_eq!((last.done_bytes, last.total_bytes), (8, 8));
    scratch.remove();
}

#[test]
fn a_file_larger_than_the_limit_is_refused_before_anything_is_written() {
    let scratch = Scratch::new("import-too-large");
    let source = scratch.source("big.txt", &[b'x'; 2_000]);
    let request = ImportRequest {
        source: &source,
        project: &scratch.project,
        name: "big",
        split: "train",
        format: DatasetFormat::Text,
        content: &Content::Any,
    };
    let small = DataLimits {
        max_file_bytes: 1_000,
        ..limits()
    };
    let error = import_dataset(&request, &small, &mut go).unwrap_err();
    assert!(
        matches!(error, DataError::TooLarge { limit: 1_000, .. }),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-014");
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn a_line_longer_than_the_limit_is_refused_with_its_number() {
    let scratch = Scratch::new("import-long-line");
    let mut bytes = b"short\n".to_vec();
    bytes.extend_from_slice(&[b'x'; 101]);
    let source = scratch.source("long.txt", &bytes);
    let request = ImportRequest {
        source: &source,
        project: &scratch.project,
        name: "long",
        split: "train",
        format: DatasetFormat::Text,
        content: &Content::Any,
    };
    let small = DataLimits {
        max_line_bytes: 100,
        ..limits()
    };
    let error = import_dataset(&request, &small, &mut go).unwrap_err();
    assert!(
        matches!(
            error,
            DataError::LineTooLong {
                line: 2,
                limit: 100,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-016");
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn more_entries_than_allowed_are_refused() {
    let scratch = Scratch::new("import-entries");
    let source = scratch.source("many.txt", b"a\nb\nc\nd\n");
    let request = ImportRequest {
        source: &source,
        project: &scratch.project,
        name: "many",
        split: "train",
        format: DatasetFormat::Text,
        content: &Content::Any,
    };
    let small = DataLimits {
        max_entries: 3,
        ..limits()
    };
    let error = import_dataset(&request, &small, &mut go).unwrap_err();
    assert!(
        matches!(error, DataError::TooManyEntries { limit: 3, .. }),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-015");
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn an_empty_file_is_refused() {
    let scratch = Scratch::new("import-empty");
    for (name, format, bytes) in [
        ("empty_text", DatasetFormat::Text, &b""[..]),
        ("blank_text", DatasetFormat::Text, &b"\n  \r\n\t\n"[..]),
        ("empty_lines", DatasetFormat::JsonLines, &b""[..]),
    ] {
        let error = scratch
            .try_import(name, format, &Content::Any, bytes)
            .unwrap_err();
        assert!(matches!(error, DataError::NoEntries { .. }), "{error:?}");
        assert_eq!(error.code(), "EL-DATA-017");
    }
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn invalid_utf8_is_refused_with_line_and_column() {
    let scratch = Scratch::new("import-utf8");
    let error = scratch
        .try_import(
            "latin1",
            DatasetFormat::Text,
            &Content::Any,
            b"fine\r\nalso fine\nbad \xe4 here\n",
        )
        .unwrap_err();
    match &error {
        DataError::Entry {
            file,
            line,
            problem,
        } => {
            assert!(file.ends_with("latin1.source"), "{file}");
            assert_eq!(*line, 3);
            assert_eq!(*problem, EntryProblem::NotUtf8 { column: 5 });
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(error.code(), "EL-DATA-101");
    let message = error.to_string();
    assert!(message.contains("line 3"), "{message}");
    assert!(message.contains("latin1.source"), "{message}");
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn a_broken_json_line_is_refused_with_its_number() {
    let scratch = Scratch::new("import-json");
    let error = scratch
        .try_import(
            "broken",
            DatasetFormat::JsonLines,
            &Content::Any,
            b"{\"a\":1}\n{\"a\":\n",
        )
        .unwrap_err();
    assert!(
        matches!(
            error,
            DataError::Entry {
                line: 2,
                problem: EntryProblem::Json { .. },
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-104");
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn the_source_has_to_be_a_file() {
    let scratch = Scratch::new("import-folder");
    let request = ImportRequest {
        source: &scratch.outside,
        project: &scratch.project,
        name: "folder",
        split: "train",
        format: DatasetFormat::Text,
        content: &Content::Any,
    };
    let error = import_dataset(&request, &limits(), &mut go).unwrap_err();
    assert!(matches!(error, DataError::NotAFile { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-DATA-011");
    let missing = scratch.outside.join("missing.txt");
    let request = ImportRequest {
        source: &missing,
        ..request
    };
    let error = import_dataset(&request, &limits(), &mut go).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-010");
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn names_that_are_no_identifiers_or_devices_are_refused() {
    let scratch = Scratch::new("import-names");
    for name in ["", "../up", "with space", "1st", "con", "nul.txt"] {
        let error = scratch
            .try_import(name, DatasetFormat::Text, &Content::Any, b"text\n")
            .unwrap_err();
        assert!(
            matches!(error, DataError::InvalidRequest { .. }),
            "{name}: {error:?}"
        );
        assert_eq!(error.code(), "EL-DATA-002");
    }
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn field_rules_do_not_apply_to_text() {
    let scratch = Scratch::new("import-rules");
    let error = scratch
        .try_import(
            "text",
            DatasetFormat::Text,
            &Content::Preferences,
            b"text\n",
        )
        .unwrap_err();
    assert!(
        matches!(error, DataError::InvalidRequest { .. }),
        "{error:?}"
    );
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn invalid_limits_are_refused() {
    let scratch = Scratch::new("import-limits");
    let source = scratch.source("a.txt", b"a\n");
    let request = ImportRequest {
        source: &source,
        project: &scratch.project,
        name: "a",
        split: "train",
        format: DatasetFormat::Text,
        content: &Content::Any,
    };
    let zero = DataLimits {
        max_line_bytes: 0,
        ..limits()
    };
    let error = import_dataset(&request, &zero, &mut go).unwrap_err();
    assert!(
        matches!(error, DataError::InvalidLimits { .. }),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-001");
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

#[test]
fn a_json_line_may_be_as_long_as_the_line_limit_allows() {
    let scratch = Scratch::new("import-long-json");
    // One object of about 2 MB, under a line limit of 4 MiB.
    let long = format!(
        "{{\"text\":\"{}\"}}\n{{\"text\":\"short\"}}\n",
        "a".repeat(2_000_000)
    );
    let limits = DataLimits {
        max_line_bytes: 4 * 1024 * 1024,
        ..limits()
    };
    let source = scratch.source("long.jsonl", long.as_bytes());
    let request = ImportRequest {
        source: &source,
        project: &scratch.project,
        name: "long",
        split: "train",
        format: DatasetFormat::JsonLines,
        content: &Content::Any,
    };
    let report = import_dataset(&request, &limits, &mut go).unwrap();
    assert_eq!(report.entries, 2);
    let mut reader = easylabs_data::TrainingReader::open(
        &scratch.dataset("long"),
        "train",
        &Content::Any,
        1,
        &limits,
        &mut go,
    )
    .unwrap();
    let mut lengths: Vec<usize> = (0..2)
        .map(|_| match reader.next_entry().unwrap().content {
            easylabs_data::EntryContent::Json(object) => object["text"].as_str().unwrap().len(),
            other => panic!("{other:?}"),
        })
        .collect();
    lengths.sort_unstable();
    assert_eq!(lengths, [5, 2_000_000]);
    drop(reader);
    // A line over the limit is still refused, with the limit named.
    let tight = DataLimits {
        max_line_bytes: 1_000_000,
        ..limits
    };
    let source = scratch.source("long2.jsonl", long.as_bytes());
    let error = import_dataset(
        &ImportRequest {
            source: &source,
            name: "long2",
            ..request
        },
        &tight,
        &mut go,
    )
    .unwrap_err();
    assert!(
        matches!(
            error,
            DataError::LineTooLong {
                limit: 1_000_000,
                ..
            }
        ),
        "{error:?}"
    );
    scratch.remove();
}
