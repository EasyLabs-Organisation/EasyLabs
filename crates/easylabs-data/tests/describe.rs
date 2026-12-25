//! Describing a dataset: what is in it and what looks odd.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DataError, DataLimits, DescribeOptions, Description, HintKey, NotableReason, Script,
    describe,
};
use easylabs_ir::DatasetFormat;
use std::fs;

const OPTIONS: DescribeOptions = DescribeOptions {
    long_entry_characters: 20,
};

fn described(scratch: &Scratch, name: &str, format: DatasetFormat, bytes: &[u8]) -> Description {
    scratch.import(name, format, bytes);
    describe(
        &scratch.dataset(name),
        "train",
        &Content::Any,
        &OPTIONS,
        &limits(),
        &mut go,
    )
    .unwrap()
}

fn hint(description: &Description, key: HintKey) -> Option<u64> {
    description
        .hints
        .iter()
        .find(|hint| hint.key == key)
        .map(|hint| hint.count)
}

#[test]
fn a_text_dataset_is_counted() {
    let scratch = Scratch::new("describe-text");
    let text = "Hello world\nПривет мир\n\n你好\nHello world\r\nhello   world\n";
    let description = described(&scratch, "greetings", DatasetFormat::Text, text.as_bytes());

    assert_eq!(description.dataset, "greetings");
    assert_eq!(description.split, "train");
    assert_eq!(description.format, DatasetFormat::Text);
    assert_eq!(description.bytes, text.len() as u64);
    assert_eq!(description.lines, 6);
    assert_eq!(description.entries, 6);
    assert_eq!(description.empty_entries, 1);
    // "Hello world" twice exactly, "hello   world" differs in case and stays distinct.
    assert_eq!(description.duplicate_entries, 1);
    let characters = 11 + 10 + 2 + 11 + 13;
    assert_eq!(description.characters, characters);
    assert_eq!(description.lengths.min, 0);
    assert_eq!(description.lengths.max, 13);
    assert_eq!(description.lengths.total, characters);
    let in_buckets: u64 = description.lengths.buckets.iter().map(|b| b.entries).sum();
    assert_eq!(in_buckets, 6);
    assert_eq!(description.line_endings.lf, 5);
    assert_eq!(description.line_endings.crlf, 1);
    assert_eq!(description.line_endings.none, 0);

    let script = |wanted: Script| {
        description
            .scripts
            .iter()
            .find(|count| count.script == wanted)
            .map(|count| count.characters)
    };
    assert_eq!(script(Script::Latin), Some(10 + 10 + 10));
    assert_eq!(script(Script::Cyrillic), Some(9));
    assert_eq!(script(Script::Han), Some(2));
    assert_eq!(script(Script::Common), Some(1 + 1 + 1 + 3));
    assert_eq!(description.classes.letters, 30 + 9 + 2);
    assert_eq!(description.classes.whitespace, 6);
    assert_eq!(description.classes.control, 0);

    assert_eq!(hint(&description, HintKey::DuplicateEntries), Some(1));
    assert_eq!(hint(&description, HintKey::EmptyEntries), Some(1));
    assert_eq!(hint(&description, HintKey::MixedLineEndings), Some(1));
    assert_eq!(hint(&description, HintKey::ControlCharacters), None);
    assert_eq!(HintKey::DuplicateEntries.as_str(), "duplicate_entries");
    scratch.remove();
}

#[test]
fn whitespace_does_not_hide_a_duplicate() {
    let scratch = Scratch::new("describe-whitespace");
    let description = described(
        &scratch,
        "spaced",
        DatasetFormat::Text,
        b"one  two\n one two \none\ttwo\n",
    );
    assert_eq!(description.duplicate_entries, 2);
    scratch.remove();
}

#[test]
fn odd_entries_are_listed_with_their_line() {
    let scratch = Scratch::new("describe-notable");
    let text = "short\nthis line is clearly longer than twenty\nbell \u{7} here\nend";
    let description = described(&scratch, "odd", DatasetFormat::Text, text.as_bytes());
    assert_eq!(description.notable.len(), 2);
    assert_eq!(description.notable[0].line, 2);
    assert_eq!(
        description.notable[0].reason,
        NotableReason::Long { characters: 39 }
    );
    assert_eq!(description.notable[1].line, 3);
    assert_eq!(
        description.notable[1].reason,
        NotableReason::ControlCharacter { code_point: 7 }
    );
    assert!(!description.notable[1].preview.contains('\u{7}'));
    assert_eq!(hint(&description, HintKey::LongEntries), Some(1));
    assert_eq!(hint(&description, HintKey::ControlCharacters), Some(1));
    assert_eq!(hint(&description, HintKey::NoFinalLineBreak), Some(1));
    assert_eq!(description.classes.control, 1);
    scratch.remove();
}

#[test]
fn the_lists_stay_within_the_limit() {
    let scratch = Scratch::new("describe-bounded");
    let mut text = String::new();
    for index in 0..50 {
        text.push_str(&format!("{index} and a line that is longer than twenty\n"));
    }
    scratch.import("long", DatasetFormat::Text, text.as_bytes());
    let small = DataLimits {
        max_listed: 3,
        ..limits()
    };
    let description = describe(
        &scratch.dataset("long"),
        "train",
        &Content::Any,
        &OPTIONS,
        &small,
        &mut go,
    )
    .unwrap();
    assert_eq!(description.notable.len(), 3);
    assert_eq!(description.notable_unlisted, 47);
    assert_eq!(hint(&description, HintKey::LongEntries), Some(50));
    assert_eq!(description.frequent_characters.len(), 3);
    let counts: Vec<u64> = description
        .frequent_characters
        .iter()
        .map(|c| c.count)
        .collect();
    assert!(
        counts.windows(2).all(|pair| pair[0] >= pair[1]),
        "{counts:?}"
    );
    scratch.remove();
}

#[test]
fn json_lines_are_described_by_their_text_and_fields() {
    let scratch = Scratch::new("describe-json");
    let bytes = concat!(
        "{\"prompt\":\"Hi\",\"answer\":\"Hello\"}\n",
        "{\"answer\":\"Hello\",\"prompt\":\"Hi\"}\n",
        "{\"prompt\":\"\",\"answer\":\" \"}\n",
        "{\"prompt\":\"Why?\",\"answer\":\"Because\",\"score\":3}\n",
    );
    let description = described(&scratch, "chat", DatasetFormat::JsonLines, bytes.as_bytes());
    assert_eq!(description.entries, 4);
    assert_eq!(description.duplicate_entries, 1);
    assert_eq!(description.empty_entries, 1);
    let field = |name: &str| {
        description
            .fields
            .iter()
            .find(|field| field.name == name)
            .cloned()
            .unwrap()
    };
    let prompt = field("prompt");
    assert_eq!((prompt.present, prompt.text, prompt.empty_text), (4, 4, 1));
    assert_eq!(prompt.characters, 2 + 2 + 4);
    let score = field("score");
    assert_eq!((score.present, score.text), (1, 0));
    scratch.remove();
}

#[test]
fn the_description_is_stable_and_round_trips() {
    let scratch = Scratch::new("describe-stable");
    let first = described(&scratch, "one", DatasetFormat::Text, b"b a\na b\nb a\n");
    let again = describe(
        &scratch.dataset("one"),
        "train",
        &Content::Any,
        &OPTIONS,
        &limits(),
        &mut go,
    )
    .unwrap();
    assert_eq!(first, again);
    let json = first.to_json().unwrap();
    assert_eq!(Description::from_json(&json).unwrap(), first);
    let text = String::from_utf8(json).unwrap();
    let extended = text.replacen('{', "{\"unknown\": 1,", 1);
    assert!(Description::from_json(extended.as_bytes()).is_err());
    scratch.remove();
}

#[test]
fn a_changed_file_is_not_described() {
    let scratch = Scratch::new("describe-changed");
    scratch.import("one", DatasetFormat::Text, b"text\n");
    fs::write(scratch.project.join("data/one/train.txt"), b"txet\n").unwrap();
    let error = describe(
        &scratch.dataset("one"),
        "train",
        &Content::Any,
        &OPTIONS,
        &limits(),
        &mut go,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-024");
    let error = describe(
        &scratch.dataset("one"),
        "validation",
        &Content::Any,
        &OPTIONS,
        &limits(),
        &mut go,
    )
    .unwrap_err();
    assert!(matches!(error, DataError::UnknownSplit { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-DATA-022");
    scratch.remove();
}

#[test]
fn objects_without_text_are_still_entries_and_can_repeat() {
    let scratch = Scratch::new("describe-numbers");
    let description = described(
        &scratch,
        "numbers",
        DatasetFormat::JsonLines,
        b"{\"n\":1}\n{ \"n\" : 1 }\n{\"t\":\"x\"}\n",
    );
    assert_eq!(description.entries, 3);
    assert_eq!(description.trainable_entries, 3);
    assert_eq!(description.empty_entries, 2);
    assert_eq!(description.duplicate_entries, 1);
    assert_eq!(hint(&description, HintKey::DuplicateEntries), Some(1));
    let text = described(&scratch, "text", DatasetFormat::Text, b"a\n\n  \nb\na\n");
    assert_eq!(text.entries, 5);
    assert_eq!(text.trainable_entries, 3);
    assert_eq!(text.empty_entries, 2);
    assert_eq!(text.duplicate_entries, 1);
    scratch.remove();
}

#[test]
fn a_description_with_long_field_names_can_be_read_back() {
    let scratch = Scratch::new("describe-wide");
    // 24 objects, each with one field whose name is about 50,000 bytes long: listed in
    // full, the names alone would be more than a description file may hold.
    let wide: String = (0..24)
        .map(|index| format!("{{\"{}{index}\":1}}\n", "k".repeat(50_000)))
        .collect();
    scratch.import("wide", DatasetFormat::JsonLines, wide.as_bytes());
    let limits = DataLimits {
        max_listed: 25,
        ..limits()
    };
    let description = describe(
        &scratch.dataset("wide"),
        "train",
        &Content::Any,
        &OPTIONS,
        &limits,
        &mut go,
    )
    .unwrap();
    let bytes = description.to_json().unwrap();
    assert!(
        bytes.len() <= easylabs_ir::MAX_JSON_BYTES,
        "{} bytes",
        bytes.len()
    );
    assert_eq!(Description::from_json(&bytes).unwrap(), description);
    // Fields that are not listed are still counted.
    let listed: u64 = description.fields.iter().map(|field| field.present).sum();
    assert!(
        description.fields.len() < 24,
        "{}",
        description.fields.len()
    );
    assert_eq!(listed + description.unlisted_field_values, 24);
    scratch.remove();
}

#[test]
fn many_listed_items_still_fit_a_description_file() {
    let scratch = Scratch::new("describe-many");
    // Every line is notable twice over (long and with a control character), and every
    // line has its own field and its own characters.
    let lines: String = (0..3_000u32)
        .map(|index| {
            let character = char::from_u32(0x4E00 + index).unwrap();
            format!(
                "{{\"f{index}\":\"\\u0001{}\"}}\n",
                character.to_string().repeat(100)
            )
        })
        .collect();
    scratch.import("many", DatasetFormat::JsonLines, lines.as_bytes());
    let limits = DataLimits {
        max_listed: 100_000,
        ..limits()
    };
    let description = describe(
        &scratch.dataset("many"),
        "train",
        &Content::Any,
        &OPTIONS,
        &limits,
        &mut go,
    )
    .unwrap();
    let bytes = description.to_json().unwrap();
    assert_eq!(Description::from_json(&bytes).unwrap(), description);
    let notable = description.notable.len() as u64 + description.notable_unlisted;
    assert_eq!(notable, 6_000);
    scratch.remove();
}

/// A carriage return ends no line: the file of an old Mac is one entry, and the description
/// says so. The one that belongs to the line ending of Windows is not meant.
#[test]
fn carriage_returns_inside_an_entry_are_a_hint() {
    let scratch = Scratch::new("describe-carriage-return");
    let old_mac = described(&scratch, "mac", DatasetFormat::Text, b"one\rtwo\rthree\r");
    assert_eq!(old_mac.entries, 1);
    assert_eq!(hint(&old_mac, HintKey::LoneCarriageReturns), Some(1));
    let windows = described(&scratch, "win", DatasetFormat::Text, b"one\r\ntwo\r\n");
    assert_eq!(hint(&windows, HintKey::LoneCarriageReturns), None);
    assert_eq!(
        HintKey::LoneCarriageReturns.as_str(),
        "lone_carriage_returns"
    );
    scratch.remove();
}
