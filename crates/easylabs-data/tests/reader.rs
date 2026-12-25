//! Reading a dataset for training: shuffled, epoch after epoch, and resumable.

mod common;

use common::{Bytes, Scratch, go, limits};
use easylabs_data::{
    Content, DataError, Entry, EntryContent, ReaderState, TextSource, TrainingReader,
};
use easylabs_ir::DatasetFormat;
use std::{collections::BTreeSet, fs};

fn open(scratch: &Scratch, name: &str, seed: u64) -> TrainingReader {
    TrainingReader::open(
        &scratch.dataset(name),
        "train",
        &Content::Any,
        seed,
        &limits(),
        &mut go,
    )
    .unwrap()
}

fn resume(scratch: &Scratch, name: &str, state: &ReaderState) -> Result<TrainingReader, DataError> {
    TrainingReader::resume(
        &scratch.dataset(name),
        "train",
        &Content::Any,
        state,
        &limits(),
        &mut go,
    )
}

fn take(reader: &mut TrainingReader, count: usize) -> Vec<u64> {
    (0..count)
        .map(|_| reader.next_entry().unwrap().line)
        .collect()
}

fn text_of(entry: &Entry) -> &str {
    match &entry.content {
        EntryContent::Text(text) => text,
        EntryContent::Json(_) => panic!("{entry:?}"),
    }
}

fn numbered(count: usize) -> String {
    (0..count).map(|index| format!("entry {index}\n")).collect()
}

#[test]
fn every_epoch_is_a_shuffled_pass_over_all_entries() {
    let scratch = Scratch::new("reader-epochs");
    scratch.import("lines", DatasetFormat::Text, numbered(9).as_bytes());
    let mut reader = open(&scratch, "lines", 3);
    assert_eq!(reader.entries(), 9);
    let first = take(&mut reader, 9);
    assert_eq!((reader.state().epoch, reader.state().position), (0, 9));
    let second = take(&mut reader, 9);
    // The next epoch begins with the next entry; until then the state says "epoch 1 done".
    assert_eq!((reader.state().epoch, reader.state().position), (1, 9));
    take(&mut reader, 1);
    assert_eq!((reader.state().epoch, reader.state().position), (2, 1));
    drop(reader);
    for epoch in [&first, &second] {
        let lines: BTreeSet<u64> = epoch.iter().copied().collect();
        assert_eq!(lines, (1..=9).collect());
    }
    assert_ne!(first, second);
    assert_ne!(first, (1..=9).collect::<Vec<u64>>());
    scratch.remove();
}

#[test]
fn the_same_seed_gives_the_same_order_and_another_seed_another() {
    let scratch = Scratch::new("reader-seed");
    scratch.import("lines", DatasetFormat::Text, numbered(50).as_bytes());
    let order = |seed| take(&mut open(&scratch, "lines", seed), 120);
    assert_eq!(order(17), order(17));
    assert_ne!(order(17), order(18));
    scratch.remove();
}

#[test]
fn a_resumed_reader_continues_where_the_first_one_stopped() {
    let scratch = Scratch::new("reader-resume");
    scratch.import("lines", DatasetFormat::Text, numbered(7).as_bytes());
    let whole = take(&mut open(&scratch, "lines", 99), 30);
    for stop in [0, 1, 6, 7, 8, 13, 14, 29] {
        let mut first = open(&scratch, "lines", 99);
        let mut lines = take(&mut first, stop);
        let saved = first.state().to_json().unwrap();
        drop(first);
        let state = ReaderState::from_json(&saved).unwrap();
        let mut second = resume(&scratch, "lines", &state).unwrap();
        lines.extend(take(&mut second, 30 - stop));
        assert_eq!(lines, whole, "stopped after {stop}");
    }
    scratch.remove();
}

#[test]
fn a_state_for_other_data_is_refused() {
    let scratch = Scratch::new("reader-state");
    scratch.import("lines", DatasetFormat::Text, numbered(7).as_bytes());
    scratch.import("other", DatasetFormat::Text, numbered(8).as_bytes());
    let mut reader = open(&scratch, "lines", 1);
    take(&mut reader, 3);
    let state = reader.state();
    drop(reader);

    let error = resume(&scratch, "other", &state).err().unwrap();
    assert!(matches!(error, DataError::State { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-DATA-050");

    let beyond = ReaderState {
        position: 8,
        ..state.clone()
    };
    let error = resume(&scratch, "lines", &beyond).err().unwrap();
    assert!(matches!(error, DataError::State { .. }), "{error:?}");

    let json = String::from_utf8(state.to_json().unwrap()).unwrap();
    let extended = json.replacen('{', "{\"unknown\":1,", 1);
    let error = ReaderState::from_json(extended.as_bytes()).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-051");
    let newer = json.replace("\"schema_version\": 1", "\"schema_version\": 2");
    assert_ne!(newer, json);
    assert_eq!(
        ReaderState::from_json(newer.as_bytes()).unwrap_err().code(),
        "EL-DATA-051"
    );
    scratch.remove();
}

#[test]
fn a_changed_file_is_not_read() {
    let scratch = Scratch::new("reader-changed");
    scratch.import("lines", DatasetFormat::Text, numbered(5).as_bytes());
    let state = open(&scratch, "lines", 1).state();
    fs::write(
        scratch.project.join("data/lines/train.txt"),
        numbered(5).replace('4', "5"),
    )
    .unwrap();
    let error = TrainingReader::open(
        &scratch.dataset("lines"),
        "train",
        &Content::Any,
        1,
        &limits(),
        &mut go,
    )
    .err()
    .unwrap();
    assert_eq!(error.code(), "EL-DATA-024");
    assert_eq!(
        resume(&scratch, "lines", &state).err().unwrap().code(),
        "EL-DATA-024"
    );
    scratch.remove();
}

#[cfg(windows)]
#[test]
fn on_windows_nobody_can_change_the_file_while_it_is_read() {
    let scratch = Scratch::new("reader-locked");
    scratch.import("lines", DatasetFormat::Text, numbered(3).as_bytes());
    let file = scratch.project.join("data/lines/train.txt");
    let mut reader = open(&scratch, "lines", 1);
    assert!(fs::write(&file, "changed\n").is_err());
    assert!(fs::remove_file(&file).is_err());
    assert!(fs::rename(&file, scratch.project.join("data/lines/moved.txt")).is_err());
    assert!(fs::OpenOptions::new().append(true).open(&file).is_err());
    assert_eq!(take(&mut reader, 3).len(), 3);
    drop(reader);
    fs::write(&file, "changed\n").unwrap();
    scratch.remove();
}

/// Elsewhere the file can be changed while it is read. The reader keeps the file that was
/// checked when another one takes its name, and notices an entry that was changed in place.
#[cfg(not(windows))]
#[test]
fn elsewhere_no_change_of_the_file_reaches_an_entry() {
    let scratch = Scratch::new("reader-changing");
    scratch.import("lines", DatasetFormat::Text, numbered(3).as_bytes());
    let file = scratch.project.join("data/lines/train.txt");
    let moved = scratch.project.join("data/lines/moved.txt");
    let mut reader = open(&scratch, "lines", 1);
    fs::rename(&file, &moved).unwrap();
    fs::write(&file, "changed\n").unwrap();
    assert_eq!(take(&mut reader, 3).len(), 3);
    fs::write(&moved, "changed\n").unwrap();
    let error = reader.next_entry().err().unwrap();
    assert_eq!(error.code(), "EL-DATA-050", "{error:?}");
    drop(reader);
    scratch.remove();
}

/// A program that has the file open for writing already could change it while it is read:
/// the reader does not open it then.
#[cfg(windows)]
#[test]
fn on_windows_a_file_open_for_writing_elsewhere_is_not_read() {
    let scratch = Scratch::new("reader-written");
    scratch.import("lines", DatasetFormat::Text, numbered(3).as_bytes());
    let file = scratch.project.join("data/lines/train.txt");
    let writer = fs::OpenOptions::new().append(true).open(&file).unwrap();
    let error = TrainingReader::open(
        &scratch.dataset("lines"),
        "train",
        &Content::Any,
        1,
        &limits(),
        &mut go,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-010", "{error:?}");
    drop(writer);
    assert_eq!(take(&mut open(&scratch, "lines", 1), 3).len(), 3);
    scratch.remove();
}

#[test]
fn json_entries_without_text_are_handed_out_too() {
    let scratch = Scratch::new("reader-numbers");
    scratch.import(
        "numbers",
        DatasetFormat::JsonLines,
        b"{\"x\":1}\n{\"x\":2}\n",
    );
    let mut reader = open(&scratch, "numbers", 1);
    assert_eq!(reader.entries(), 2);
    let mut lines = take(&mut reader, 2);
    drop(reader);
    lines.sort();
    assert_eq!(lines, [1, 2]);
    scratch.remove();
}

#[test]
fn blank_lines_are_not_handed_out_and_endings_are_removed() {
    let scratch = Scratch::new("reader-blank");
    scratch.import("lines", DatasetFormat::Text, b"one\r\n\r\n  \ntwo\nthree");
    let mut reader = open(&scratch, "lines", 5);
    assert_eq!(reader.entries(), 3);
    let mut seen: Vec<(u64, String)> = (0..3)
        .map(|_| {
            let entry = reader.next_entry().unwrap();
            (entry.line, text_of(&entry).to_owned())
        })
        .collect();
    drop(reader);
    seen.sort();
    assert_eq!(
        seen,
        [
            (1, "one".to_owned()),
            (4, "two".to_owned()),
            (5, "three".to_owned())
        ]
    );
    scratch.remove();
}

#[test]
fn entries_are_turned_into_ids_through_the_encoder() {
    let scratch = Scratch::new("reader-encode");
    scratch.import(
        "chat",
        DatasetFormat::JsonLines,
        b"{\"text\":\"hi\",\"n\":1}\n",
    );
    let entry = open(&scratch, "chat", 0).next_entry().unwrap();
    let ids = entry
        .encode(&TextSource::Field("text".to_owned()), &mut Bytes)
        .unwrap();
    assert_eq!(ids, [104, 105]);
    let error = entry
        .encode(&TextSource::Field("n".to_owned()), &mut Bytes)
        .unwrap_err();
    assert!(
        matches!(error, DataError::NoText { line: 1, .. }),
        "{error:?}"
    );
    let error = entry.encode(&TextSource::Line, &mut Bytes).unwrap_err();
    assert!(matches!(error, DataError::NoText { .. }), "{error:?}");

    scratch.import("plain", DatasetFormat::Text, b"refuse\n");
    let entry = open(&scratch, "plain", 0).next_entry().unwrap();
    let error = entry.encode(&TextSource::Line, &mut Bytes).unwrap_err();
    assert!(
        matches!(
            &error,
            DataError::Encode {
                code: "EL-TEST-001",
                line: 1,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-060");
    scratch.remove();
}
