//! A summary grows linearly with its file, stays within the budget of the caller and names
//! every field uniquely.

mod common;

use common::limits;
use easylabs_legacy_import::summarize;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// A key of `key` letters over `items` empty objects.
fn probe(key: usize, items: usize) -> Value {
    let mut file = Map::new();
    file.insert("k".repeat(key), Value::Array(vec![json!({}); items]));
    Value::Object(file)
}

/// The probe of 5,006 bytes made 2,030,920 bytes of summary when every entry repeated the
/// whole key. Now each of the 1,000 empty objects (`{},`, 3 bytes of the file) becomes one
/// entry of about 100 bytes: the key cut to 64 characters with its position, the index,
/// the value `{}` and the JSON around them. So the summary is about 20 times the file and
/// may not pass 25 times.
#[test]
fn a_long_key_over_many_values_is_not_repeated_in_full() {
    let value = probe(2000, 1000);
    let input = serde_json::to_vec(&value).expect("json").len();
    assert_eq!(input, 5_006);
    let summary = summarize("probe", &value, limits().max_summary_bytes);
    let output = serde_json::to_vec(&summary).expect("json").len();
    eprintln!("the probe of {input} bytes makes {output} bytes of summary");
    assert!(output <= 25 * input, "{output} bytes from {input}");
    assert_eq!(summary.entries.len(), 1000);
    assert!(!summary.cut);
    let fields: BTreeSet<&str> = summary
        .entries
        .iter()
        .map(|entry| entry.field.as_str())
        .collect();
    assert_eq!(fields.len(), 1000, "every field is named once");
}

/// A key of 400,000 letters over 100,000 empty objects fits into the 1,000,000 bytes the
/// strict reader accepts; the summary stops at its budget, says so and counts the rest.
#[test]
fn a_summary_stops_at_its_budget_and_says_so() {
    let value = probe(400_000, 100_000);
    let input = serde_json::to_vec(&value).expect("json").len();
    assert!(input < 1_000_000, "{input}");
    let budget = limits().max_summary_bytes;
    assert_eq!(budget, 1_000_000);
    let summary = summarize("probe", &value, budget);
    let output = serde_json::to_vec(&summary).expect("json").len();
    assert!(
        u64::try_from(output).expect("size") <= budget + 100,
        "{output} bytes"
    );
    assert!(summary.cut);
    assert_eq!(
        summary.omitted + u64::try_from(summary.entries.len()).expect("count"),
        100_000
    );
}

#[test]
fn a_key_with_a_dot_and_two_levels_are_told_apart() {
    let value = json!({"a.b": 1, "a": {"b": 2}, "list": [{"x": 3}], "say \"hi\"": 4});
    let summary = summarize("probe", &value, limits().max_summary_bytes);
    assert_eq!(summary.get("[\"a.b\"]"), Some("1"));
    assert_eq!(summary.get("a.b"), Some("2"));
    assert_eq!(summary.get("list[0].x"), Some("3"));
    assert_eq!(summary.get("[\"say \\\"hi\\\"\"]"), Some("4"));
}

#[test]
fn a_deep_file_gets_cut_places_that_stay_unique() {
    let mut value = json!({"end": 1, "other": 2});
    for _ in 0..100 {
        value = json!({"level_with_a_long_name": value, "z": 0});
    }
    let summary = summarize("probe", &value, limits().max_summary_bytes);
    let fields: BTreeSet<&str> = summary
        .entries
        .iter()
        .map(|entry| entry.field.as_str())
        .collect();
    assert_eq!(fields.len(), summary.entries.len());
    assert!(
        summary
            .entries
            .iter()
            .all(|entry| entry.field.len() <= 4 * 64 + 16)
    );
}

#[test]
fn every_file_that_is_only_shown_says_so_in_its_report() {
    use easylabs_legacy_import::{Handling, MigrationOptions, migrate};
    let old = common::scratch("view-only-old");
    for sample in [
        "misc/lab-smoke.json",
        "misc/limits.json",
        "misc/smollm2-adapter.json",
        "plattform/letzter_plattformlauf.json",
        "worker-output/report.json",
        "settings/Native-Preferences.json",
    ] {
        common::put(&old, sample, &common::sample_bytes(sample));
    }
    let new = common::scratch("view-only-new");
    let options = MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    };
    let migration = migrate(&old, &new, &options, &limits()).expect("migration");
    let mut shown = 0;
    for (entry, outcome) in migration.survey.files.iter().zip(&migration.files) {
        assert!(outcome.problems.is_empty(), "{outcome:?}");
        match entry.handling {
            Handling::ViewOnly { .. } => {
                shown += 1;
                assert!(
                    outcome
                        .reports
                        .iter()
                        .any(|report| report.lost_fields().contains(&"(file)")),
                    "{}: {:?}",
                    entry.path,
                    outcome.reports
                );
            }
            Handling::Full { .. } | Handling::Partial { .. } => {
                assert!(!outcome.reports.is_empty(), "{}", entry.path);
            }
            _ => {}
        }
    }
    assert!(shown > 0, "the samples hold a format that is only shown");
}
