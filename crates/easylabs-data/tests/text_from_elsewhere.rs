//! Text and JSON Lines from elsewhere: other line endings, other encodings, large numbers,
//! and files damaged at random.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DescribeOptions, HintKey, SplitOptions, SplitRequest, SplitUnit, describe,
    split_dataset,
};
use easylabs_ir::DatasetFormat;
use std::fs;

/// Text saved with the line ending of old Macs, a single carriage return: the whole file
/// is one line. It may be refused, split into its lines, or taken with a hint that says so;
/// silently training on one entry instead of a thousand is none of these.
#[test]
fn a_file_with_carriage_returns_alone_does_not_become_one_entry_without_a_word() {
    let scratch = Scratch::new("elsewhere-text-cr");
    let text = "eins\rzwei\rdrei\r".repeat(300);
    let imported = scratch.try_import("cr", DatasetFormat::Text, &Content::Any, text.as_bytes());
    if let Ok(report) = &imported
        && report.entries == 1
    {
        let description = describe(
            &scratch.dataset("cr"),
            "train",
            &Content::Any,
            &DescribeOptions {
                long_entry_characters: 1_000_000,
            },
            &limits(),
            &mut go,
        )
        .unwrap();
        let hints: Vec<HintKey> = description.hints.iter().map(|hint| hint.key).collect();
        assert!(
            hints.iter().any(|hint| *hint != HintKey::NoFinalLineBreak),
            "one entry of 900 lines, and the description says only {hints:?}"
        );
    }
    scratch.remove();
}

/// Text saved as UTF-16 without a byte order mark is valid UTF-8 as long as it is English:
/// every second byte is NUL. The import takes it; the description has to say so.
#[test]
fn utf16_without_a_mark_is_at_least_hinted_at() {
    let scratch = Scratch::new("elsewhere-text-utf16");
    let bytes: Vec<u8> = "plain english text\nsecond line\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let imported = scratch.try_import("wide", DatasetFormat::Text, &Content::Any, &bytes);
    if imported.is_ok() {
        let description = describe(
            &scratch.dataset("wide"),
            "train",
            &Content::Any,
            &DescribeOptions {
                long_entry_characters: 1_000,
            },
            &limits(),
            &mut go,
        )
        .unwrap();
        assert!(
            description
                .hints
                .iter()
                .any(|hint| hint.key == HintKey::ControlCharacters),
            "{:?}",
            description.hints
        );
    }
    scratch.remove();
}

/// Entries that differ only in a number too large for 64 bits are different entries: a
/// split that leaves repeats out may not leave them out.
#[test]
fn entries_that_differ_in_a_large_number_only_are_not_repeats() {
    let scratch = Scratch::new("elsewhere-text-large");
    let mut lines = String::new();
    for last in 0..10 {
        lines.push_str(&format!(
            "{{\"text\":\"t\",\"id\":3402823669209384634{last}}}\n"
        ));
    }
    lines.push_str("{\"text\":\"other\",\"id\":1}\n");
    scratch.import("ids", DatasetFormat::JsonLines, lines.as_bytes());
    let report = split_dataset(
        &SplitRequest {
            source: scratch.dataset("ids"),
            split: "train",
            content: &Content::Any,
            target: "parts",
            options: SplitOptions {
                unit: SplitUnit::Entries,
                validation_per_mille: 100,
                seed: 1,
                deduplicate: true,
            },
        },
        &limits(),
        &mut go,
    )
    .unwrap();
    assert_eq!(report.duplicates_dropped, 0, "{report:?}");
    scratch.remove();
}

/// SplitMix64: small, and the same numbers on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound.max(1) as u64).unwrap()
    }
}

/// Damaged at random, a file is refused, or its copy is the file byte for byte and the
/// report counts the lines and entries an independent look at the bytes counts.
#[test]
fn a_damaged_file_is_refused_or_counted_as_its_bytes_say() {
    let scratch = Scratch::new("elsewhere-text-damaged");
    let json = "{\"prompt\":\"Frage\",\"answer\":\"Ja\"}\r\n{\"prompt\":\"a\\u00e4\",\"answer\":\"\"}\n{\"n\":[1,2.5,-3],\"x\":{\"y\":null}}\n";
    let text = "erste Zeile\n\nzweite \u{2028} Zeile\r\n  \ndritte\u{b}Zeile\u{85}ende\nletzte";
    let inserts: [&[u8]; 9] = [
        b"\n",
        b"\r",
        b"\r\n",
        b"\0",
        b"\"",
        b"{",
        b"\xEF\xBB\xBF",
        b"\xFF",
        b"\xE2\x80\xA8",
    ];
    let mut rng = Rng(11);
    let (mut taken, mut refused) = (0, 0);
    for round in 0..400 {
        let (format, valid) = match round % 2 {
            0 => (DatasetFormat::JsonLines, json),
            _ => (DatasetFormat::Text, text),
        };
        let mut bytes = valid.as_bytes().to_vec();
        for _ in 0..rng.below(3) {
            let at = rng.below(bytes.len());
            match rng.below(4) {
                0 => bytes[at] ^= 1 << rng.below(8),
                1 => bytes.truncate(at.max(1)),
                _ => {
                    let part = inserts[rng.below(inserts.len())];
                    bytes.splice(at..at, part.iter().copied());
                }
            }
        }
        let name = format!("d{round}");
        let report = match scratch.try_import(&name, format, &Content::Any, &bytes) {
            Ok(report) => report,
            Err(error) => {
                assert!(error.code().starts_with("EL-DATA-"), "{error}");
                refused += 1;
                continue;
            }
        };
        taken += 1;
        let copy = fs::read(scratch.project.join(&report.manifest.splits[0].file)).unwrap();
        assert_eq!(copy, bytes, "round {round}");
        let whole = std::str::from_utf8(&bytes).unwrap();
        let mut lines: Vec<&str> = whole.split('\n').collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        assert_eq!(report.lines, lines.len() as u64, "round {round}: {whole:?}");
        let entries = match format {
            DatasetFormat::JsonLines => lines.len(),
            DatasetFormat::Text => lines.iter().filter(|line| !line.trim().is_empty()).count(),
        };
        assert_eq!(report.entries, entries as u64, "round {round}: {whole:?}");
    }
    println!("taken {taken}, refused {refused}");
    assert!(taken > 80 && refused > 80, "{taken} {refused}");
    scratch.remove();
}
