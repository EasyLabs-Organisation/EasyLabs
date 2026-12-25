//! What a split may never do: lose, change or repeat an entry without saying so, or put
//! what belongs together into both parts.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, Entry, EntryContent, SplitOptions, SplitReport, SplitRequest, SplitUnit, TRAIN_SPLIT,
    TrainingReader, VALIDATION_SPLIT, split_dataset,
};
use easylabs_ir::DatasetFormat;
use std::collections::BTreeSet;

fn split_with(
    scratch: &Scratch,
    source: &str,
    target: &str,
    seed: u64,
    unit: SplitUnit,
    deduplicate: bool,
) -> SplitReport {
    let request = SplitRequest {
        source: scratch.dataset(source),
        split: "train",
        content: &Content::Any,
        target,
        options: SplitOptions {
            seed,
            validation_per_mille: 500,
            unit,
            deduplicate,
        },
    };
    split_dataset(&request, &limits(), &mut go).unwrap()
}

/// Every entry the training reader hands out from the part `part`, one epoch, in file
/// order of their lines.
fn entries_of(scratch: &Scratch, target: &str, part: &str) -> Vec<Entry> {
    let mut reader = TrainingReader::open(
        &scratch.dataset(target),
        part,
        &Content::Any,
        0,
        &limits(),
        &mut go,
    )
    .unwrap();
    let mut entries: Vec<Entry> = (0..reader.entries())
        .map(|_| reader.next_entry().unwrap())
        .collect();
    entries.sort_by_key(|entry| entry.line);
    entries
}

fn texts_of(scratch: &Scratch, target: &str, part: &str) -> Vec<String> {
    entries_of(scratch, target, part)
        .into_iter()
        .map(|entry| match entry.content {
            EntryContent::Text(text) => text,
            EntryContent::Json(object) => serde_json::Value::Object(object).to_string(),
        })
        .collect()
}

#[test]
fn grouping_by_a_field_with_deduplication_keeps_every_different_entry() {
    let scratch = Scratch::new("integrity-field-dedup");
    scratch.import(
        "pairs",
        DatasetFormat::JsonLines,
        b"{\"p\":1,\"a\":1}\n{\"p\":1,\"a\":2}\n{\"p\":2,\"a\":3}\n",
    );
    for seed in 0..16 {
        let target = format!("pairs_{seed}");
        let report = split_with(
            &scratch,
            "pairs",
            &target,
            seed,
            SplitUnit::Field("p".to_owned()),
            true,
        );
        assert_eq!(report.duplicates_dropped, 0, "seed {seed}");
        assert_eq!(
            (report.entries, report.dropped_entries),
            (3, 0),
            "seed {seed}"
        );
        let train = texts_of(&scratch, &target, TRAIN_SPLIT);
        let validation = texts_of(&scratch, &target, VALIDATION_SPLIT);
        let all: BTreeSet<&String> = train.iter().chain(&validation).collect();
        assert_eq!(all.len(), 3, "seed {seed}: {train:?} {validation:?}");
        assert_eq!(train.len() + validation.len(), 3, "seed {seed}");
        let p1_in_train = train.iter().filter(|t| t.contains("\"p\":1")).count();
        let p1_in_validation = validation.iter().filter(|t| t.contains("\"p\":1")).count();
        assert!(
            p1_in_train == 0 || p1_in_validation == 0,
            "seed {seed}: the group p=1 is in both parts"
        );
    }
    scratch.remove();
}

#[test]
fn grouping_by_a_field_with_deduplication_drops_only_true_repeats() {
    let scratch = Scratch::new("integrity-field-repeats");
    scratch.import(
        "pairs",
        DatasetFormat::JsonLines,
        b"{\"p\":1,\"a\":1}\n{\"a\":1, \"p\":1}\n{\"p\":1,\"a\":2}\n{\"p\":2,\"a\":3}\n",
    );
    let report = split_with(
        &scratch,
        "pairs",
        "out",
        7,
        SplitUnit::Field("p".to_owned()),
        true,
    );
    assert_eq!(report.duplicates_dropped, 1);
    assert_eq!((report.entries, report.dropped_entries), (4, 1));
    let train = texts_of(&scratch, "out", TRAIN_SPLIT);
    let validation = texts_of(&scratch, "out", VALIDATION_SPLIT);
    assert_eq!(
        train.len() + validation.len(),
        3,
        "{train:?} {validation:?}"
    );
    scratch.remove();
}

/// Text with two blocks that share the line `x`, separated by `separator`, followed by
/// `others` blocks of two unique lines each.
fn shared_line_text(separator: &str, others: usize) -> String {
    let mut text = format!("x\na\n{separator}x\nb\n{separator}");
    for index in 0..others {
        text.push_str(&format!("u{index} one\nu{index} two\n{separator}"));
    }
    text
}

#[test]
fn blocks_that_share_a_line_go_to_the_same_part() {
    for (unit, separator) in [(SplitUnit::Lines(2), ""), (SplitUnit::Paragraphs, "\n")] {
        let scratch = Scratch::new("integrity-shared-line");
        scratch.import(
            "text",
            DatasetFormat::Text,
            shared_line_text(separator, 10).as_bytes(),
        );
        for seed in 0..16 {
            let target = format!("text_{seed}");
            let report = split_with(&scratch, "text", &target, seed, unit.clone(), true);
            let train = texts_of(&scratch, &target, TRAIN_SPLIT);
            let validation = texts_of(&scratch, &target, VALIDATION_SPLIT);
            let shared: BTreeSet<&String> = train.iter().collect();
            assert!(
                !validation.iter().any(|line| shared.contains(line)),
                "{unit:?} seed {seed}: a line is in both parts: {train:?} {validation:?}"
            );
            let with_x = if train.contains(&"x".to_owned()) {
                &train
            } else {
                &validation
            };
            for line in ["a", "b"] {
                assert!(with_x.contains(&line.to_owned()), "{unit:?} seed {seed}");
            }
            assert_eq!(report.units, 11, "{unit:?} seed {seed}");
            assert_eq!(report.joined_units, 2, "{unit:?} seed {seed}");
            assert_eq!(report.entries, 24, "{unit:?} seed {seed}");
            assert_eq!(train.len() + validation.len(), 24, "{unit:?} seed {seed}");
        }
        scratch.remove();
    }
}

#[test]
fn blocks_that_share_only_a_line_that_divides_are_not_joined() {
    for (unit, separator) in [(SplitUnit::Lines(2), ""), (SplitUnit::Paragraphs, "\n")] {
        let scratch = Scratch::new("integrity-shared-divider");
        let text = shared_line_text(separator, 10).replace("x\n", "***\n");
        scratch.import("text", DatasetFormat::Text, text.as_bytes());
        let report = split_with(&scratch, "text", "out", 1, unit.clone(), true);
        assert_eq!((report.units, report.joined_units), (12, 0), "{unit:?}");
        assert_eq!((report.entries, report.dropped_entries), (24, 0));
        scratch.remove();
    }
}

#[test]
fn blocks_joined_into_one_group_cannot_be_split() {
    let scratch = Scratch::new("integrity-one-group");
    scratch.import("text", DatasetFormat::Text, b"x\na\nx\nb\n");
    let request = SplitRequest {
        source: scratch.dataset("text"),
        split: "train",
        content: &Content::Any,
        target: "out",
        options: SplitOptions {
            seed: 1,
            validation_per_mille: 500,
            unit: SplitUnit::Lines(2),
            deduplicate: true,
        },
    };
    let error = split_dataset(&request, &limits(), &mut go).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-040", "{error:?}");
    assert!(!scratch.project.join("data/out").exists());
    scratch.remove();
}

#[test]
fn line_boundaries_count_when_blocks_are_compared() {
    let scratch = Scratch::new("integrity-boundaries");
    let mut text = "a b\n\na\nb\n\n".to_owned();
    for index in 0..6 {
        text.push_str(&format!("p{index}\n\n"));
    }
    scratch.import("text", DatasetFormat::Text, text.as_bytes());
    let report = split_with(&scratch, "text", "out", 3, SplitUnit::Paragraphs, true);
    assert_eq!(report.duplicates_dropped, 0);
    assert_eq!(report.units, 8);
    let mut all = texts_of(&scratch, "out", TRAIN_SPLIT);
    all.extend(texts_of(&scratch, "out", VALIDATION_SPLIT));
    all.sort();
    let mut expected = vec!["a b", "a", "b", "p0", "p1", "p2", "p3", "p4", "p5"];
    expected.sort();
    assert_eq!(all, expected);
    scratch.remove();
}

/// The lines of `bytes` as the training reader sees them: split at `\n`, one `\r` before it
/// taken off, no empty line after a final break.
fn reader_lines(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut lines: Vec<Vec<u8>> = bytes
        .split(|byte| *byte == b'\n')
        .map(<[u8]>::to_vec)
        .collect();
    if bytes.ends_with(b"\n") {
        lines.pop();
    }
    let last = lines.len().saturating_sub(1);
    for (index, line) in lines.iter_mut().enumerate() {
        let had_break = index < last || bytes.ends_with(b"\n");
        if had_break && line.ends_with(b"\r") {
            line.pop();
        }
    }
    lines
}

#[test]
fn every_line_keeps_its_bytes_through_a_split() {
    let cases: [(&str, DatasetFormat, SplitUnit, &[u8]); 5] = [
        (
            "cr_last",
            DatasetFormat::Text,
            SplitUnit::Lines(1),
            b"a\nc\r",
        ),
        (
            "cr_crlf",
            DatasetFormat::Text,
            SplitUnit::Lines(1),
            b"a\nc\r\r\nd\r\r",
        ),
        (
            "mixed",
            DatasetFormat::Text,
            SplitUnit::Lines(1),
            b"x\r\ny\rz\n\r\r\nw\r\n v \n",
        ),
        (
            "json_cr",
            DatasetFormat::JsonLines,
            SplitUnit::Entries,
            b"{\"t\":1}\r\r\n{\"t\":2}\n{\"t\":3}\r",
        ),
        (
            "paragraphs",
            DatasetFormat::Text,
            SplitUnit::Paragraphs,
            b"p\r\r\nq\r\n\r\nr\r\n\ns\r",
        ),
    ];
    for (name, format, unit, bytes) in cases {
        let scratch = Scratch::new("integrity-bytes");
        scratch.import(name, format, bytes);
        let blank = |line: &Vec<u8>| {
            format == DatasetFormat::Text
                && std::str::from_utf8(line).is_ok_and(|text| text.trim().is_empty())
        };
        let mut expected: Vec<Vec<u8>> = reader_lines(bytes)
            .into_iter()
            .filter(|l| !blank(l))
            .collect();
        expected.sort();
        for seed in 0..8 {
            let target = format!("{name}_{seed}");
            let report = split_with(&scratch, name, &target, seed, unit.clone(), false);
            let extension = if format == DatasetFormat::Text {
                "txt"
            } else {
                "jsonl"
            };
            let mut found = Vec::new();
            for part in [TRAIN_SPLIT, VALIDATION_SPLIT] {
                let file = scratch
                    .project
                    .join(format!("data/{target}/{part}.{extension}"));
                let written = std::fs::read(file).unwrap();
                found.extend(reader_lines(&written).into_iter().filter(|l| !blank(l)));
            }
            found.sort();
            assert_eq!(found, expected, "{name} seed {seed}");
            assert_eq!(report.entries, expected.len() as u64, "{name} seed {seed}");
            let mut handed_out = texts_of(&scratch, &target, TRAIN_SPLIT);
            handed_out.extend(texts_of(&scratch, &target, VALIDATION_SPLIT));
            assert_eq!(handed_out.len(), expected.len(), "{name} seed {seed}");
            if format == DatasetFormat::Text {
                let mut texts: Vec<Vec<u8>> =
                    handed_out.into_iter().map(String::into_bytes).collect();
                texts.sort();
                assert_eq!(texts, expected, "{name} seed {seed}");
            }
        }
        scratch.remove();
    }
}

#[test]
fn rounding_of_small_sets_is_defined_and_reported() {
    let scratch = Scratch::new("integrity-rounding");
    scratch.import("two", DatasetFormat::Text, b"a\nb\n");
    scratch.import("three", DatasetFormat::Text, b"a\nb\nc\n");
    // (source, per mille, wanted after rounding half up, validation groups, train groups)
    let cases = [
        ("two", 1, 0, 1, 1),
        ("two", 999, 2, 1, 1),
        ("two", 250, 1, 1, 1),
        ("three", 500, 2, 2, 1),
        ("three", 166, 0, 1, 2),
        ("three", 167, 1, 1, 2),
    ];
    for (index, (source, per_mille, wanted, validation, train)) in cases.into_iter().enumerate() {
        let target = format!("out_{index}");
        let request = SplitRequest {
            source: scratch.dataset(source),
            split: "train",
            content: &Content::Any,
            target: &target,
            options: SplitOptions {
                seed: 4,
                validation_per_mille: per_mille,
                unit: SplitUnit::Lines(1),
                deduplicate: false,
            },
        };
        let report = split_dataset(&request, &limits(), &mut go).unwrap();
        let case = format!("{source} {per_mille}");
        assert_eq!(report.wanted_validation_units, wanted, "{case}");
        assert_eq!(report.validation.units, validation, "{case}");
        assert_eq!(report.train.units, train, "{case}");
        assert!(
            report.validation.entries >= 1 && report.train.entries >= 1,
            "{case}"
        );
        assert_eq!(
            report.validation.entries + report.train.entries,
            report.entries,
            "{case}"
        );
    }
    scratch.remove();
}

/// The same seed and input give the same parts and the same order everywhere: the values
/// below were produced by an earlier run and are pinned, so a run in another process or on
/// another machine has to give them again.
#[test]
fn the_same_seed_gives_the_same_parts_and_order_in_every_run() {
    let scratch = Scratch::new("integrity-pinned");
    let text: String = (0..20).map(|index| format!("line {index}\n")).collect();
    scratch.import("lines", DatasetFormat::Text, text.as_bytes());
    split_with(&scratch, "lines", "out", 42, SplitUnit::Lines(1), false);
    let validation =
        std::fs::read_to_string(scratch.project.join("data/out/validation.txt")).unwrap();
    assert_eq!(validation, PINNED_VALIDATION);

    let mut reader = TrainingReader::open(
        &scratch.dataset("lines"),
        "train",
        &Content::Any,
        7,
        &limits(),
        &mut go,
    )
    .unwrap();
    let order: Vec<u64> = (0..40).map(|_| reader.next_entry().unwrap().line).collect();
    assert_eq!(order, PINNED_ORDER);
    drop(reader);
    scratch.remove();
}

const PINNED_VALIDATION: &str =
    "line 1\nline 2\nline 4\nline 5\nline 6\nline 10\nline 13\nline 14\nline 17\nline 18\n";
const PINNED_ORDER: [u64; 40] = [
    20, 18, 19, 3, 13, 6, 15, 10, 8, 12, 5, 7, 11, 17, 2, 4, 14, 1, 16, 9, // epoch 0
    10, 7, 8, 13, 12, 15, 11, 6, 14, 17, 5, 18, 1, 16, 9, 4, 19, 20, 2, 3, // epoch 1
];

/// The text of `value` as it decides whether two entries are the same: every text with its
/// white space made single spaces, the keys of objects in order.
fn same_as(value: &serde_json::Value) -> String {
    use serde_json::Value;
    match value {
        Value::String(text) => {
            Value::String(text.split_whitespace().collect::<Vec<_>>().join(" ")).to_string()
        }
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(same_as).collect::<Vec<_>>().join(",")
        ),
        Value::Object(entries) => {
            let mut pairs: Vec<String> = entries
                .iter()
                .map(|(key, item)| format!("{}:{}", Value::from(key.as_str()), same_as(item)))
                .collect();
            pairs.sort();
            format!("{{{}}}", pairs.join(","))
        }
        other => other.to_string(),
    }
}

/// The entries of a part as they decide whether two entries are the same.
fn sameness_of(scratch: &Scratch, target: &str, part: &str) -> BTreeSet<String> {
    entries_of(scratch, target, part)
        .into_iter()
        .map(|entry| match entry.content {
            EntryContent::Text(text) => same_as(&serde_json::Value::from(text)),
            EntryContent::Json(object) => same_as(&serde_json::Value::Object(object)),
        })
        .collect()
}

/// A number from `state`, which moves on: a small generator, so that the test data are the
/// same in every run.
fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 33
}

/// One of a few texts, written with other white space each time.
fn some_text(state: &mut u64) -> String {
    let words = ["alpha", "beta", "gamma", "delta", "epsilon"];
    let first = words[(next(state) % 5) as usize];
    let second = words[(next(state) % 5) as usize];
    let gap = ["  ", " ", "\t", " \t "][(next(state) % 4) as usize];
    let lead = if next(state).is_multiple_of(3) {
        " "
    } else {
        ""
    };
    format!("{lead}{first}{gap}{second}")
}

#[test]
fn no_entry_is_in_both_parts_also_with_many_duplicates() {
    let scratch = Scratch::new("split-both-parts");
    let mut state = 7_u64;
    let mut text = String::new();
    let mut json = String::new();
    for _ in 0..400 {
        let line = some_text(&mut state);
        text.push_str(&line);
        text.push('\n');
        if next(&mut state).is_multiple_of(7) {
            text.push('\n');
        }
        let group = next(&mut state) % 6;
        let value = serde_json::json!({"group": group, "text": some_text(&mut state)});
        // The same object with its keys in the other order now and then.
        let written = if next(&mut state).is_multiple_of(2) {
            value.to_string()
        } else {
            format!(
                "{{\"text\":{},\"group\":{group}}}",
                serde_json::Value::from(value["text"].as_str().unwrap())
            )
        };
        json.push_str(&written);
        json.push('\n');
    }
    scratch.import("text", DatasetFormat::Text, text.as_bytes());
    scratch.import("json", DatasetFormat::JsonLines, json.as_bytes());
    let units = [
        ("text", SplitUnit::Lines(1)),
        ("text", SplitUnit::Lines(3)),
        ("text", SplitUnit::Paragraphs),
        ("json", SplitUnit::Entries),
        ("json", SplitUnit::Field("group".to_owned())),
        ("json", SplitUnit::Field("text".to_owned())),
    ];
    let mut checked = 0;
    for (number, (source, unit)) in units.iter().enumerate() {
        for seed in 0..6 {
            for deduplicate in [false, true] {
                let target = format!("parts_{number}_{seed}_{deduplicate}");
                let request = SplitRequest {
                    source: scratch.dataset(source),
                    split: "train",
                    content: &Content::Any,
                    target: &target,
                    options: SplitOptions {
                        seed,
                        validation_per_mille: 300,
                        unit: unit.clone(),
                        deduplicate,
                    },
                };
                // Blocks that share lines can all be joined into one group, which cannot be split.
                let report = match split_dataset(&request, &limits(), &mut go) {
                    Ok(report) => report,
                    Err(error) => {
                        assert_eq!(error.code(), "EL-DATA-040", "{unit:?}: {error:?}");
                        assert!(matches!(unit, SplitUnit::Lines(3) | SplitUnit::Paragraphs));
                        continue;
                    }
                };
                let train = sameness_of(&scratch, &target, TRAIN_SPLIT);
                let validation = sameness_of(&scratch, &target, VALIDATION_SPLIT);
                let both: Vec<&String> = train.intersection(&validation).collect();
                assert!(
                    both.is_empty(),
                    "{unit:?}, seed {seed}, deduplicate {deduplicate}: {both:?}"
                );
                assert_eq!(
                    report.train.entries + report.validation.entries + report.dropped_entries,
                    report.entries
                );
                checked += 1;
            }
        }
    }
    // Every grouping of single lines and entries was split with every seed.
    assert!(checked >= 4 * 6 * 2, "{checked}");
    scratch.remove();
}
