//! What is never taken silently: a byte order mark, bytes that are not UTF-8.

mod common;

use common::Scratch;
use easylabs_data::{Content, DataError, EntryProblem};
use easylabs_ir::DatasetFormat;

#[test]
fn a_byte_order_mark_at_the_start_of_a_text_file_is_refused() {
    let scratch = Scratch::new("text-bom");
    let error = scratch
        .try_import(
            "text",
            DatasetFormat::Text,
            &Content::Any,
            b"\xef\xbb\xbfx\ny\n",
        )
        .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-102", "{error:?}");
    assert!(
        matches!(&error, DataError::Entry { line: 1, .. }),
        "{error:?}"
    );
    assert!(
        scratch.project_tree().is_empty(),
        "{:?}",
        scratch.project_tree()
    );
    // The same character later in the file is text like any other.
    scratch
        .try_import(
            "later",
            DatasetFormat::Text,
            &Content::Any,
            "x\n\u{feff}y\n".as_bytes(),
        )
        .unwrap();
    scratch.remove();
}

#[test]
fn bytes_that_are_not_utf8_are_named_by_their_byte_position() {
    let scratch = Scratch::new("text-utf8");
    let error = scratch
        .try_import(
            "text",
            DatasetFormat::Text,
            &Content::Any,
            b"ok\n\xc3\xa4\xff\n",
        )
        .unwrap_err();
    let DataError::Entry { line, problem, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(*line, 2);
    assert_eq!(*problem, EntryProblem::NotUtf8 { column: 3 });
    let message = error.to_string();
    assert!(message.contains("byte 3 of the line"), "{message}");
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
}

/// English text saved as UTF-16 without a mark is valid UTF-8, with a zero character after
/// every letter. It is refused, and so is such a character in the middle of a text.
#[test]
fn a_zero_character_in_a_text_file_is_refused() {
    let scratch = Scratch::new("text-zero");
    let wide: Vec<u8> = "plain\nenglish\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    for (bytes, at) in [(&wide[..], (1, 2)), (&b"ok\n\xc3\xa4b\0c\n"[..], (2, 4))] {
        let error = scratch
            .try_import("text", DatasetFormat::Text, &Content::Any, bytes)
            .unwrap_err();
        assert_eq!(error.code(), "EL-DATA-112", "{error}");
        let DataError::Entry { line, problem, .. } = &error else {
            panic!("{error:?}");
        };
        let (expected_line, column) = at;
        assert_eq!(*line, expected_line);
        assert_eq!(*problem, EntryProblem::ZeroCharacter { column });
    }
    // JSON may hold one as an escape: it is what the writer of the file wanted.
    scratch
        .try_import(
            "json",
            DatasetFormat::JsonLines,
            &Content::Any,
            b"{\"text\":\"a\\u0000b\"}\n",
        )
        .unwrap();
    scratch.remove();
}

#[test]
fn messages_name_files_without_the_folders_above_them() {
    let scratch = Scratch::new("text-paths");
    let folders = scratch.root.display().to_string();
    let missing = scratch.outside.join("missing.txt");
    let broken = scratch.source("broken.txt", b"\xff\n");
    let mut messages = Vec::new();
    for source in [
        missing.as_path(),
        broken.as_path(),
        scratch.outside.as_path(),
    ] {
        let request = easylabs_data::ImportRequest {
            source,
            project: &scratch.project,
            name: "text",
            split: "train",
            format: DatasetFormat::Text,
            content: &Content::Any,
        };
        let error = easylabs_data::import_dataset(&request, &common::limits(), &mut common::go)
            .unwrap_err();
        messages.push(error.to_string());
    }
    let gone = scratch.root.join("no-project");
    let request = easylabs_data::ImportRequest {
        source: &broken,
        project: &gone,
        name: "text",
        split: "train",
        format: DatasetFormat::Text,
        content: &Content::Any,
    };
    messages.push(
        easylabs_data::import_dataset(&request, &common::limits(), &mut common::go)
            .unwrap_err()
            .to_string(),
    );
    for message in &messages {
        assert!(!message.contains(&folders), "{message}");
    }
    assert!(messages[0].contains("missing.txt"), "{}", messages[0]);
    assert!(messages[1].contains("broken.txt"), "{}", messages[1]);
    scratch.remove();
}

#[test]
fn reading_on_past_a_broken_entry_still_reports_progress_and_can_be_cancelled() {
    use easylabs_data::{PROGRESS_INTERVAL_BYTES, check_dataset};
    use std::ops::ControlFlow;
    let scratch = Scratch::new("text-cancel-rest");
    let line = "a line of text that is long enough\n";
    let count = (8 * PROGRESS_INTERVAL_BYTES as usize) / line.len();
    let text = line.repeat(count);
    scratch.import("big", DatasetFormat::Text, text.as_bytes());
    // The same size, but the first line is no longer UTF-8: the check reads on to the end
    // for the checksum.
    let file = scratch.project.join("data/big/train.txt");
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[0] = 0xff;
    std::fs::write(&file, &bytes).unwrap();
    let total = bytes.len() as u64;
    let mut reported = Vec::new();
    let error = check_dataset(
        &scratch.dataset("big"),
        &Content::Any,
        &common::limits(),
        &mut |progress| {
            reported.push(progress.done_bytes);
            if progress.done_bytes > 0 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        },
    )
    .unwrap_err();
    assert!(matches!(error, DataError::Cancelled), "{error:?}");
    let last = *reported.last().unwrap();
    assert!(last > 0 && last < total, "{reported:?} of {total}");
    scratch.remove();
}
