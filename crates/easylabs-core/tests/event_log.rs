//! The scanner of event logs: torn tails, damaged lines and the rules of one run.

mod common;

use common::Scratch;
use easylabs_core::scan_log;
use easylabs_ir::{Event, RunStatus};
use std::fs;

const RUN: &str = "run-1";

fn started(step: u64) -> Event {
    Event::Started {
        schema_version: 1,
        run_id: RUN.to_owned(),
        step,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    }
}

fn step(step: u64, loss: f64) -> Event {
    Event::Step {
        step,
        loss,
        learning_rate: 0.1,
    }
}

fn checkpoint(step: u64) -> Event {
    Event::Checkpoint {
        step,
        file: format!("checkpoints/part1/step{step}.safetensors"),
        sha256: "a".repeat(64),
    }
}

fn text(events: &[Event]) -> String {
    events
        .iter()
        .map(|event| event.to_line().unwrap())
        .collect()
}

#[test]
fn a_complete_log_is_summarised() {
    let scratch = Scratch::new("log-complete");
    let path = scratch.path("events.jsonl");
    let events = [
        started(0),
        step(1, 3.0),
        step(2, 2.5),
        checkpoint(2),
        Event::Finished { step: 2, loss: 2.5 },
    ];
    fs::write(&path, text(&events)).unwrap();
    let mut seen = Vec::new();
    let summary = scan_log(&path, RUN, Some(2), 1 << 20, &mut |event| {
        seen.push(event.clone())
    })
    .unwrap();
    assert_eq!(seen, events);
    assert_eq!(summary.status, RunStatus::Finished);
    assert_eq!(summary.segments, 1);
    assert_eq!(summary.lines, 5);
    assert!(!summary.torn_tail);
    assert_eq!(summary.last_step, Some(2));
    assert_eq!(summary.last_loss, Some((2, 2.5)));
    let record = summary.last_checkpoint.unwrap();
    assert_eq!(record.step, 2);
    assert_eq!(record.loss, Some(2.5));
    assert_eq!(summary.valid_bytes, fs::metadata(&path).unwrap().len());
}

#[test]
fn a_torn_tail_is_recognised_and_not_read() {
    let scratch = Scratch::new("log-torn");
    let path = scratch.path("events.jsonl");
    let whole = text(&[started(0), step(1, 3.0)]);
    fs::write(&path, format!("{whole}{{\"event\":\"step\",\"st")).unwrap();
    let summary = scan_log(&path, RUN, Some(30), 1 << 20, &mut |_| {}).unwrap();
    assert!(summary.torn_tail);
    assert_eq!(summary.status, RunStatus::Incomplete);
    assert_eq!(summary.lines, 2);
    assert_eq!(summary.valid_bytes, whole.len() as u64);
}

/// What a power cut can leave of the lines that were not on the disk yet.
#[test]
fn zeros_after_the_events_are_a_torn_tail_and_no_damage() {
    let scratch = Scratch::new("log-zeros");
    let path = scratch.path("events.jsonl");
    let whole = text(&[started(0), step(1, 3.0)]);
    // More than a reader takes in at once.
    for zeros in [1, 300, 20_000] {
        fs::write(&path, format!("{whole}{}", "\0".repeat(zeros))).unwrap();
        let summary = scan_log(&path, RUN, Some(30), 1 << 20, &mut |_| {}).unwrap();
        assert!(summary.torn_tail, "{zeros}");
        assert_eq!(summary.status, RunStatus::Incomplete, "{zeros}");
        assert_eq!(summary.lines, 2, "{zeros}");
        assert_eq!(summary.valid_bytes, whole.len() as u64, "{zeros}");
        // Anything else among them is nothing a power cut leaves.
        fs::write(&path, format!("{whole}{}x", "\0".repeat(zeros))).unwrap();
        let error = scan_log(&path, RUN, Some(30), 1 << 20, &mut |_| {}).unwrap_err();
        assert_eq!(error.code(), "EL-IR-231", "{zeros}: {error}");
    }
}

#[test]
fn a_missing_log_has_no_events() {
    let scratch = Scratch::new("log-missing");
    let summary = scan_log(
        &scratch.path("events.jsonl"),
        RUN,
        Some(30),
        1 << 20,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(summary.lines, 0);
    assert_eq!(summary.status, RunStatus::Incomplete);
}

#[test]
fn a_damaged_line_or_a_broken_rule_is_refused_with_its_line() {
    let scratch = Scratch::new("log-broken");
    let path = scratch.path("events.jsonl");
    let cases: Vec<(String, &str, usize)> = vec![
        (
            format!(
                "{}not an event\n{}",
                text(&[started(0)]),
                text(&[step(1, 1.0)])
            ),
            "EL-IR-",
            2,
        ),
        (text(&[started(0), step(2, 1.0)]), "EL-IR-", 2),
        (
            text(&[
                started(0),
                step(1, 1.0),
                Event::Finished { step: 1, loss: 1.0 },
            ]),
            "EL-IR-",
            3,
        ),
        (
            text(&[started(0), step(1, 1.0), checkpoint(2)]),
            "EL-IR-",
            3,
        ),
        (text(&[started(0), step(1, 1.0), started(1)]), "EL-IR-", 3),
        (
            text(&[Event::Started {
                schema_version: 1,
                run_id: "another".to_owned(),
                step: 0,
                device: "cpu".to_owned(),
                inputs_sha256: None,
            }]),
            "EL-IR-",
            1,
        ),
        (text(&[step(1, 1.0)]), "EL-IR-", 1),
        (
            text(&[started(0), Event::Cancelled { step: 0 }, step(1, 1.0)]),
            "EL-IR-",
            3,
        ),
    ];
    for (content, code, line) in cases {
        fs::write(&path, &content).unwrap();
        let error = scan_log(&path, RUN, Some(30), 1 << 20, &mut |_| {}).unwrap_err();
        assert!(error.code().starts_with(code), "{error} for {content}");
        assert!(
            error.to_string().contains(&format!("line {line}")),
            "{error} for {content}"
        );
    }
}

#[test]
fn a_resumed_log_is_read_segment_by_segment() {
    let scratch = Scratch::new("log-segments");
    let path = scratch.path("events.jsonl");
    let events = [
        started(0),
        step(1, 3.0),
        checkpoint(1),
        step(2, 2.0),
        Event::Cancelled { step: 2 },
        started(1),
        step(2, 2.0),
    ];
    fs::write(&path, text(&events)).unwrap();
    let summary = scan_log(&path, RUN, Some(30), 1 << 20, &mut |_| {}).unwrap();
    assert_eq!(summary.segments, 2);
    assert_eq!(summary.status, RunStatus::Incomplete);
    assert_eq!(summary.last_step, Some(2));
}

#[test]
fn a_log_larger_than_the_limit_is_refused() {
    let scratch = Scratch::new("log-large");
    let path = scratch.path("events.jsonl");
    let content = text(&[started(0), step(1, 3.0)]);
    fs::write(&path, &content).unwrap();
    let error = scan_log(&path, RUN, Some(30), content.len() as u64 - 1, &mut |_| {}).unwrap_err();
    assert_eq!(error.code(), "EL-IR-001", "{error}");
}
