//! Resuming the training reader: wherever a run stops, it reads on without skipping or
//! repeating an entry, and a state that does not fit is refused.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DataError, FieldKind, FieldRule, FieldRules, OtherFields, ReaderState, TrainingReader,
};
use easylabs_ir::DatasetFormat;
use std::fs;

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

/// Stops `reader` the way a run does: its state goes through the bytes of a file, and the
/// reader is closed.
fn stop(reader: TrainingReader) -> ReaderState {
    let bytes = reader.state().to_json().unwrap();
    drop(reader);
    ReaderState::from_json(&bytes).unwrap()
}

#[test]
fn resuming_after_a_stop_at_any_place_neither_skips_nor_repeats() {
    let scratch = Scratch::new("resume-anywhere");
    let text: String = (0..7).map(|index| format!("entry {index}\n")).collect();
    scratch.import("lines", DatasetFormat::Text, text.as_bytes());
    let total = 3 * 7;
    let whole = take(&mut open(&scratch, "lines", 5), total);
    for first in 0..=total {
        // Stopped once after `first` entries.
        let mut reader = open(&scratch, "lines", 5);
        let mut read = take(&mut reader, first);
        let state = stop(reader);
        read.extend(take(
            &mut resume(&scratch, "lines", &state).unwrap(),
            total - first,
        ));
        assert_eq!(read, whole, "stopped after {first}");
        // Stopped twice, the second time three entries later.
        let second = (first + 3).min(total);
        let mut reader = open(&scratch, "lines", 5);
        let mut read = take(&mut reader, first);
        let mut reader = resume(&scratch, "lines", &stop(reader)).unwrap();
        read.extend(take(&mut reader, second - first));
        let mut reader = resume(&scratch, "lines", &stop(reader)).unwrap();
        read.extend(take(&mut reader, total - second));
        assert_eq!(read, whole, "stopped after {first} and {second}");
    }
    scratch.remove();
}

#[test]
fn the_epoch_after_the_last_one_is_refused_instead_of_repeated() {
    let scratch = Scratch::new("resume-last-epoch");
    scratch.import("lines", DatasetFormat::Text, b"a\nb\nc\n");
    let mut state = open(&scratch, "lines", 1).state();
    state.entries = 3;
    state.epoch = u64::MAX;
    state.position = 3;
    let mut reader = resume(&scratch, "lines", &state).unwrap();
    let error = reader.next_entry().unwrap_err();
    assert_eq!(error.code(), "EL-DATA-050", "{error:?}");
    assert_eq!(
        (reader.state().epoch, reader.state().position),
        (u64::MAX, 3)
    );
    drop(reader);
    scratch.remove();
}

#[test]
fn a_state_does_not_fit_the_same_bytes_read_in_another_format() {
    let scratch = Scratch::new("resume-format");
    scratch.import(
        "objects",
        DatasetFormat::JsonLines,
        b"{\"a\":1}\n{\"a\":2}\n{\"a\":3}\n",
    );
    let mut reader = open(&scratch, "objects", 2);
    take(&mut reader, 2);
    let state = stop(reader);
    let manifest_path = scratch.project.join("data/objects.json");
    let manifest = fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("json_lines"), "{manifest}");
    fs::write(&manifest_path, manifest.replace("json_lines", "text")).unwrap();
    let error = resume(&scratch, "objects", &state).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-050", "{error:?}");
    scratch.remove();
}

#[test]
fn a_state_does_not_fit_other_content_rules_for_the_same_bytes() {
    let scratch = Scratch::new("resume-content");
    let pairs = "{\"prompt\":\"p1\",\"chosen\":\"a\",\"rejected\":\"b\"}\n\
                 {\"prompt\":\"p2\",\"chosen\":\"c\",\"rejected\":\"d\"}\n\
                 {\"prompt\":\"p3\",\"chosen\":\"e\",\"rejected\":\"f\"}\n";
    scratch.import("pairs", DatasetFormat::JsonLines, pairs.as_bytes());
    let dataset = scratch.dataset("pairs");
    let text_field = |name: &str, required| FieldRule {
        name: name.to_owned(),
        kind: FieldKind::Text,
        required,
    };
    let fields = Content::Fields(FieldRules {
        fields: vec![
            text_field("prompt", true),
            text_field("chosen", true),
            text_field("rejected", true),
        ],
        others: OtherFields::Refuse,
    });
    // The same rules written in another order are the same rules.
    let reordered = Content::Fields(FieldRules {
        fields: vec![
            text_field("rejected", true),
            text_field("prompt", true),
            text_field("chosen", true),
        ],
        others: OtherFields::Refuse,
    });
    let loose = Content::Fields(FieldRules {
        fields: vec![text_field("prompt", false)],
        others: OtherFields::Allow,
    });
    let every = [&Content::Any, &Content::Preferences, &fields, &loose];
    for read_with in every {
        let mut reader =
            TrainingReader::open(&dataset, "train", read_with, 3, &limits(), &mut go).unwrap();
        take(&mut reader, 2);
        let state = stop(reader);
        for resume_with in every {
            let resumed =
                TrainingReader::resume(&dataset, "train", resume_with, &state, &limits(), &mut go);
            if resume_with == read_with {
                let mut reader = resumed.unwrap();
                assert_eq!(reader.state(), state);
                reader.next_entry().unwrap();
            } else {
                let error = resumed.unwrap_err();
                assert_eq!(
                    error.code(),
                    "EL-DATA-050",
                    "read with {read_with:?}, resumed with {resume_with:?}: {error:?}"
                );
            }
        }
        if *read_with == fields {
            TrainingReader::resume(&dataset, "train", &reordered, &state, &limits(), &mut go)
                .unwrap();
        }
    }
    scratch.remove();
}
