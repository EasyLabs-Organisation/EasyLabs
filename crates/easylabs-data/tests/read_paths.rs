//! Every public way of reading a dataset file refuses a file that does not match its
//! manifest: shorter, longer, or changed with the same size.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DataError, DescribeOptions, SplitOptions, SplitRequest, SplitUnit, TrainingReader,
    check_dataset, describe, describe_preferences, preview, split_dataset,
};
use easylabs_ir::DatasetFormat;
use std::fs;

const ORIGINAL: &[u8] = b"{\"prompt\":\"p1\",\"chosen\":\"a\",\"rejected\":\"b\"}\n\
{\"prompt\":\"p2\",\"chosen\":\"c\",\"rejected\":\"d\"}\n\
{\"prompt\":\"p3\",\"chosen\":\"e\",\"rejected\":\"f\"}\n";

/// The file as it is changed, and the code every reader has to refuse it with.
fn changes() -> Vec<(&'static str, Vec<u8>, &'static str)> {
    let shorter = ORIGINAL[..ORIGINAL.len() / 3 * 2].to_vec();
    let mut longer = ORIGINAL.to_vec();
    longer.extend_from_slice(b"{\"prompt\":\"p4\",\"chosen\":\"g\",\"rejected\":\"h\"}\n");
    // The same size, every line still a valid entry.
    let same_size = String::from_utf8(ORIGINAL.to_vec())
        .unwrap()
        .replace("p2", "q2")
        .into_bytes();
    vec![
        ("shorter", shorter, "EL-DATA-023"),
        ("longer", longer, "EL-DATA-023"),
        ("same-size", same_size, "EL-DATA-024"),
    ]
}

fn code<T>(result: Result<T, DataError>) -> String {
    result.map_or_else(|error| error.code().to_owned(), |_| "Ok".to_owned())
}

#[test]
fn every_reader_refuses_a_file_that_does_not_match_its_manifest() {
    for (change, bytes, expected) in changes() {
        let scratch = Scratch::new("read-paths");
        scratch
            .try_import(
                "pairs",
                DatasetFormat::JsonLines,
                &Content::Preferences,
                ORIGINAL,
            )
            .unwrap();
        fs::write(scratch.project.join("data/pairs/train.jsonl"), &bytes).unwrap();
        let dataset = scratch.dataset("pairs");
        let content = Content::Preferences;
        let found = [
            (
                "preview",
                code(preview(&dataset, "train", &content, 1, &limits(), &mut go)),
            ),
            (
                "check",
                code(check_dataset(&dataset, &content, &limits(), &mut go)),
            ),
            (
                "describe",
                code(describe(
                    &dataset,
                    "train",
                    &content,
                    &DescribeOptions {
                        long_entry_characters: 100,
                    },
                    &limits(),
                    &mut go,
                )),
            ),
            (
                "describe_preferences",
                code(describe_preferences(&dataset, "train", &limits(), &mut go)),
            ),
            (
                "reader",
                code(TrainingReader::open(
                    &dataset,
                    "train",
                    &content,
                    1,
                    &limits(),
                    &mut go,
                )),
            ),
            (
                "split",
                code(split_dataset(
                    &SplitRequest {
                        source: dataset,
                        split: "train",
                        content: &content,
                        target: "parts",
                        options: SplitOptions {
                            seed: 1,
                            validation_per_mille: 500,
                            unit: SplitUnit::Entries,
                            deduplicate: false,
                        },
                    },
                    &limits(),
                    &mut go,
                )),
            ),
        ];
        for (reader, found) in found {
            assert_eq!(found, expected, "{change}: {reader}");
        }
        scratch.remove();
    }
}

#[test]
fn a_preview_shows_at_most_the_listed_number_and_reads_the_whole_file_cancellably() {
    let scratch = Scratch::new("preview-bounded");
    let mut text = String::new();
    for number in 0..40_000 {
        text.push_str(&format!(
            "line {number} of a file that is read to its end\n"
        ));
    }
    scratch.import("long", DatasetFormat::Text, text.as_bytes());
    let dataset = scratch.dataset("long");
    let mut stages = Vec::new();
    let shown = preview(
        &dataset,
        "train",
        &Content::Any,
        usize::MAX,
        &limits(),
        &mut |progress| {
            stages.push(progress);
            std::ops::ControlFlow::Continue(())
        },
    )
    .unwrap();
    assert_eq!(shown.entries.len(), limits().max_listed);
    assert!(!shown.complete);
    // The file is read to its end for its checksum, with progress on the way.
    let last = stages.last().copied().unwrap();
    assert_eq!(last.done_bytes, text.len() as u64);
    assert!(stages.len() > 2, "{stages:?}");
    assert!(
        stages
            .iter()
            .all(|progress| progress.stage == easylabs_data::Stage::Previewing)
    );
    // And the caller can stop it.
    let error = preview(
        &dataset,
        "train",
        &Content::Any,
        3,
        &limits(),
        &mut |progress| {
            if progress.done_bytes > 0 {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        },
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-003");
    scratch.remove();
}
