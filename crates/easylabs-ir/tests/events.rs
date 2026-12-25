//! The event log of a run: one JSON line per event.

mod common;

use common::{learning_limits, scratch_folder};
use easylabs_ir::{
    Event, EventError, EventLog, Measure, RunFileKind, RunStatus, SCHEMA_VERSION, fingerprint,
};
use std::fs;

fn started(step: u64) -> Event {
    Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: "run-0001".into(),
        step,
        device: "cpu".into(),
        inputs_sha256: None,
    }
}

fn step(step: u64) -> Event {
    Event::Step {
        step,
        loss: 2.5 / step as f64,
        learning_rate: 0.004,
    }
}

fn checkpoint(step: u64) -> Event {
    Event::Checkpoint {
        step,
        file: format!("checkpoints/step-{step}.safetensors"),
        sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
    }
}

fn log(events: &[Event]) -> Vec<u8> {
    events
        .iter()
        .flat_map(|event| event.to_line().unwrap().into_bytes())
        .collect()
}

#[test]
fn every_event_is_one_line_with_its_kind() {
    let cases = [
        (
            started(0),
            r#"{"event":"started","schema_version":1,"run_id":"run-0001","step":0,"device":"cpu"}"#,
        ),
        (
            Event::Step {
                step: 3,
                loss: 1.5,
                learning_rate: 0.25,
            },
            r#"{"event":"step","step":3,"loss":1.5,"learning_rate":0.25}"#,
        ),
        (
            Event::Finished {
                step: 30,
                loss: 0.5,
            },
            r#"{"event":"finished","step":30,"loss":0.5}"#,
        ),
        (
            Event::Failed {
                step: 4,
                code: "EL-ENGINE-007".into(),
                message: "the loss is not finite\nat node \"head\"".into(),
            },
            r#"{"event":"failed","step":4,"code":"EL-ENGINE-007","message":"the loss is not finite\nat node \"head\""}"#,
        ),
        (
            Event::Cancelled { step: 10 },
            r#"{"event":"cancelled","step":10}"#,
        ),
    ];
    for (event, expected) in cases {
        let line = event.to_line().unwrap();
        assert_eq!(line, format!("{expected}\n"));
        assert_eq!(line.matches('\n').count(), 1);
        assert_eq!(Event::from_line(&line).unwrap(), event);
        assert_eq!(Event::from_line(expected).unwrap(), event);
    }
    let line = checkpoint(10).to_line().unwrap();
    assert_eq!(Event::from_line(&line).unwrap(), checkpoint(10));
}

fn measures(step: u64, values: &[(&str, f64)]) -> Event {
    Event::Measures {
        step,
        values: values
            .iter()
            .map(|(name, value)| Measure {
                name: (*name).to_owned(),
                value: *value,
            })
            .collect(),
    }
}

fn run_file(step: u64, kind: RunFileKind) -> Event {
    Event::File {
        step,
        kind,
        file: "files/part1/adapter.safetensors".into(),
        sha256: SHA.into(),
        bytes: 512,
    }
}

#[test]
fn counts_measures_and_files_are_events_of_their_own() {
    let cases = [
        (
            Event::Parameters {
                step: 4,
                trainable: 128,
                frozen: 40_000,
            },
            r#"{"event":"parameters","step":4,"trainable":128,"frozen":40000}"#.to_owned(),
        ),
        (
            measures(5, &[("chosen_share", 0.75), ("mean_margin", -1.5)]),
            concat!(
                r#"{"event":"measures","step":5,"values":[{"name":"chosen_share","value":0.75},"#,
                r#"{"name":"mean_margin","value":-1.5}]}"#
            )
            .to_owned(),
        ),
    ];
    let files = [
        (RunFileKind::Adapter, "adapter"),
        (RunFileKind::PreferenceReference, "preference_reference"),
        (RunFileKind::MergedWeights, "merged_weights"),
    ]
    .map(|(kind, word)| {
        let line = format!(
            r#"{{"event":"file","step":6,"kind":"{word}","file":"files/part1/adapter.safetensors","sha256":"{SHA}","bytes":512}}"#
        );
        (run_file(6, kind), line)
    });
    for (event, expected) in cases.into_iter().chain(files) {
        assert_eq!(event.to_line().unwrap(), format!("{expected}\n"));
        assert_eq!(Event::from_line(&expected).unwrap(), event);
        assert!(!event.is_final());
    }
    let steps = [
        Event::Parameters {
            step: 4,
            trainable: 1,
            frozen: 0,
        },
        measures(5, &[("a", 1.0)]),
        run_file(6, RunFileKind::Adapter),
    ];
    assert_eq!(steps.map(|event| event.step()), [4, 5, 6]);
}

#[test]
fn a_file_beside_the_checkpoints_is_no_point_to_resume_from() {
    let bytes = log(&[
        started(0),
        step(1),
        checkpoint(1),
        run_file(1, RunFileKind::Adapter),
    ]);
    let log = EventLog::parse(&bytes).unwrap();
    assert_eq!(log.last_checkpoint(), Some(&checkpoint(1)));
    assert_eq!(log.status(), RunStatus::Incomplete);
}

#[test]
fn measures_that_are_not_finite_or_not_named_once_are_refused() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = measures(1, &[("a", 0.0), ("b", value)])
            .to_line()
            .unwrap_err();
        assert_eq!(error, EventError::NotFinite { field: "values" });
    }
    for values in [
        &[][..],
        &[("a", 1.0), ("a", 2.0)],
        &[("not a name", 1.0)],
        &[("", 1.0)],
    ] {
        let error = measures(1, values).to_line().unwrap_err();
        assert!(
            matches!(
                &error,
                EventError::Invalid {
                    field: "values",
                    ..
                }
            ),
            "{values:?}: {error:?}"
        );
    }
    // A name counts against the limit for names.
    let limits = learning_limits().graph;
    let long = "a".repeat(limits.max_identifier_bytes + 1);
    let line = measures(1, &[(&long, 1.0)]).to_line().unwrap();
    assert!(Event::from_line(&line).is_ok());
    assert_eq!(
        Event::from_line_limited(&line, &limits).unwrap_err().code(),
        "EL-IR-235"
    );
    // Fields by position are refused, as everywhere in the files of EasyLabs.
    let positional = r#"{"event":"measures","step":1,"values":[["a",1.0]]}"#;
    assert_eq!(
        Event::from_line(positional).unwrap_err().code(),
        "EL-IR-231"
    );
}

#[test]
fn an_event_with_a_value_that_is_not_finite_cannot_be_written() {
    for loss in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = Event::Step {
            step: 1,
            loss,
            learning_rate: 0.1,
        }
        .to_line()
        .unwrap_err();
        assert_eq!(error, EventError::NotFinite { field: "loss" });
        assert_eq!(error.code(), "EL-IR-233");
        assert!(Event::Finished { step: 1, loss }.to_line().is_err());
    }
    let error = Event::Step {
        step: 1,
        loss: 0.5,
        learning_rate: f64::NAN,
    }
    .to_line()
    .unwrap_err();
    assert_eq!(
        error,
        EventError::NotFinite {
            field: "learning_rate"
        }
    );
}

#[test]
fn a_line_that_is_not_an_event_is_refused() {
    for line in [
        "",
        "{}",
        r#"{"event":"exploded","step":1}"#,
        r#"{"event":"cancelled"}"#,
        r#"{"event":"cancelled","step":1,"extra":true}"#,
        r#"{"event":"cancelled","step":1,"step":2}"#,
        r#"{"event":"step","step":1,"loss":null,"learning_rate":0.1}"#,
        r#"["cancelled",1]"#,
        r#"{"event":"cancelled","step":1} {"event":"cancelled","step":2}"#,
    ] {
        let error = Event::from_line(line).unwrap_err();
        assert!(
            matches!(error, EventError::Line { line: 1, .. }),
            "{line}: {error:?}"
        );
        assert_eq!(error.code(), "EL-IR-231");
    }
}

#[test]
fn a_run_that_ran_to_the_end_is_finished() {
    let bytes = log(&[
        started(0),
        step(1),
        step(2),
        checkpoint(2),
        Event::Finished {
            step: 2,
            loss: 1.25,
        },
    ]);
    let log = EventLog::parse(&bytes).unwrap();
    assert_eq!(log.events.len(), 5);
    assert!(!log.torn_tail);
    assert_eq!(log.status(), RunStatus::Finished);
    assert_eq!(log.last_step(), Some(2));
    assert_eq!(log.last_checkpoint(), Some(&checkpoint(2)));
}

#[test]
fn a_run_without_a_final_event_is_incomplete() {
    assert_eq!(
        EventLog::parse(b"").unwrap().status(),
        RunStatus::Incomplete
    );
    let log = EventLog::parse(&log(&[started(0), step(1), checkpoint(1), step(2)])).unwrap();
    assert_eq!(log.status(), RunStatus::Incomplete);
    assert_eq!(log.last_step(), Some(2));
    assert_eq!(log.last_checkpoint(), Some(&checkpoint(1)));
}

#[test]
fn a_final_line_cut_off_by_a_crash_is_reported_and_the_rest_is_kept() {
    let whole = log(&[
        started(0),
        step(1),
        checkpoint(1),
        step(2),
        Event::Finished {
            step: 2,
            loss: 1.25,
        },
    ]);
    let last_line_start = whole[..whole.len() - 1]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .unwrap()
        + 1;
    for cut in last_line_start + 1..whole.len() {
        let log = EventLog::parse(&whole[..cut]).unwrap();
        assert!(log.torn_tail, "cut at {cut}");
        assert_eq!(log.events.len(), 4, "cut at {cut}");
        assert_eq!(log.status(), RunStatus::Incomplete, "cut at {cut}");
        assert_eq!(log.last_checkpoint(), Some(&checkpoint(1)));
    }
    let complete = EventLog::parse(&whole[..last_line_start]).unwrap();
    assert!(!complete.torn_tail);
    assert_eq!(complete.status(), RunStatus::Incomplete);
}

#[test]
fn a_damaged_line_in_the_middle_is_an_error_with_its_line_number() {
    let mut bytes = log(&[started(0), step(1)]);
    bytes.extend_from_slice(b"{\"event\":\"step\",\"st\n");
    bytes.extend(log(&[step(3)]));
    let error = EventLog::parse(&bytes).unwrap_err();
    assert!(
        matches!(error, EventError::Line { line: 3, .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("line 3"), "{error}");

    let mut zeroes = log(&[started(0)]);
    zeroes.extend_from_slice(&[0; 64]);
    zeroes.push(b'\n');
    assert!(matches!(
        EventLog::parse(&zeroes).unwrap_err(),
        EventError::Line { line: 2, .. }
    ));

    let mut not_text = log(&[started(0)]);
    not_text.extend_from_slice(&[0xff, 0xfe, b'\n']);
    assert!(matches!(
        EventLog::parse(&not_text).unwrap_err(),
        EventError::Line { line: 2, .. }
    ));
}

#[test]
fn a_log_has_to_begin_with_a_start() {
    let error = EventLog::parse(&log(&[step(1)])).unwrap_err();
    assert!(
        matches!(error, EventError::OutOfOrder { line: 1, .. }),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-IR-232");
}

#[test]
fn after_a_final_event_only_a_new_start_may_follow() {
    let error =
        EventLog::parse(&log(&[started(0), Event::Cancelled { step: 0 }, step(1)])).unwrap_err();
    assert!(
        matches!(error, EventError::OutOfOrder { line: 3, .. }),
        "{error:?}"
    );
}

#[test]
fn a_cancelled_and_resumed_run_is_one_log() {
    let cancelled = [
        started(0),
        step(1),
        step(2),
        checkpoint(2),
        Event::Cancelled { step: 2 },
    ];
    let log_cancelled = EventLog::parse(&log(&cancelled)).unwrap();
    assert_eq!(log_cancelled.status(), RunStatus::Cancelled);

    let mut resumed = cancelled.to_vec();
    resumed.extend([
        started(2),
        step(3),
        Event::Finished {
            step: 3,
            loss: 0.75,
        },
    ]);
    let log_resumed = EventLog::parse(&log(&resumed)).unwrap();
    assert_eq!(log_resumed.status(), RunStatus::Finished);
    assert_eq!(log_resumed.last_step(), Some(3));
}

#[test]
fn a_crashed_run_may_be_resumed_without_a_final_event_in_between() {
    let events = [
        started(0),
        step(1),
        checkpoint(1),
        step(2),
        started(1),
        step(2),
    ];
    let log = EventLog::parse(&log(&events)).unwrap();
    assert_eq!(log.status(), RunStatus::Incomplete);
    assert_eq!(log.last_step(), Some(2));
}

#[test]
fn a_failed_run_keeps_its_code() {
    let failed = Event::Failed {
        step: 4,
        code: "EL-ENGINE-007".into(),
        message: "the loss is not finite".into(),
    };
    let log = EventLog::parse(&log(&[started(0), failed])).unwrap();
    assert_eq!(log.status(), RunStatus::Failed);
}

#[test]
fn a_log_of_another_schema_version_is_refused() {
    let line = started(0)
        .to_line()
        .unwrap()
        .replace("\"schema_version\":1", "\"schema_version\":2");
    let error = EventLog::parse(line.as_bytes()).unwrap_err();
    assert_eq!(
        error,
        EventError::UnsupportedSchemaVersion {
            line: 1,
            found: 2,
            supported: SCHEMA_VERSION
        }
    );
    assert_eq!(error.code(), "EL-IR-234");
}

#[test]
fn a_single_line_of_another_schema_version_is_refused_too() {
    for found in [0_u32, 2, 999, u32::MAX] {
        let line = format!(
            r#"{{"event":"started","schema_version":{found},"run_id":"run-0001","step":0,"device":"cpu"}}"#
        );
        let expected = EventError::UnsupportedSchemaVersion {
            line: 1,
            found,
            supported: SCHEMA_VERSION,
        };
        assert_eq!(Event::from_line(&line), Err(expected.clone()), "{line}");
        let limits = easylabs_ir::GraphLimits {
            max_nodes: 16,
            max_inputs_per_node: 16,
            max_params_per_node: 16,
            max_outputs: 16,
            max_identifier_bytes: 64,
            max_text_bytes: 256,
        };
        assert_eq!(
            Event::from_line_limited(&line, &limits),
            Err(expected),
            "{line}"
        );
    }
    // A log names the line the start stands on.
    let first = started(0).to_line().unwrap();
    let second = first.replace("\"schema_version\":1", "\"schema_version\":3");
    let error = EventLog::parse(format!("{first}{second}").as_bytes()).unwrap_err();
    assert_eq!(
        error,
        EventError::UnsupportedSchemaVersion {
            line: 2,
            found: 3,
            supported: SCHEMA_VERSION
        }
    );
}

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Lines that have the form of an event but carry a value that is not allowed, with the
/// field that holds it.
fn invalid_lines() -> Vec<(String, &'static str)> {
    let file = |file: &str, sha256: &str| {
        format!(
            r#"{{"event":"file","step":5,"kind":"adapter","file":"{file}","sha256":"{sha256}","bytes":1}}"#
        )
    };
    let checkpoint = |file: &str, sha256: &str| {
        format!(r#"{{"event":"checkpoint","step":5,"file":"{file}","sha256":"{sha256}"}}"#)
    };
    let started = |run_id: &str, device: &str| {
        format!(
            r#"{{"event":"started","schema_version":1,"run_id":"{run_id}","step":0,"device":"{device}"}}"#
        )
    };
    let failed = |code: &str, message: &str| {
        format!(r#"{{"event":"failed","step":1,"code":"{code}","message":"{message}"}}"#)
    };
    vec![
        (checkpoint("C:/Users/x/AppData/secret", SHA), "file"),
        (checkpoint("../../other-project/runs/y/ckpt", SHA), "file"),
        (checkpoint("/etc/passwd", SHA), "file"),
        (checkpoint("checkpoints\\\\step-5.bin", SHA), "file"),
        (checkpoint("checkpoints/nul.bin", SHA), "file"),
        (checkpoint("checkpoints/step-5.bin", "nix"), "sha256"),
        (
            checkpoint("checkpoints/step-5.bin", &SHA.to_uppercase()),
            "sha256",
        ),
        (file("../../adapter.safetensors", SHA), "file"),
        (file("C:/adapter.safetensors", SHA), "file"),
        (file("files/adapter.safetensors", "nix"), "sha256"),
        (started("../run", "cpu"), "run_id"),
        (started("CON", "cpu"), "run_id"),
        (started("run-1", ""), "device"),
        (started("run-1", "cpu\\u001b]0;owned\\u0007"), "device"),
        (failed("EL-X\\u001b[2J", "stopped"), "code"),
        (failed("EL-X-1", "stopped\\u001b[1A\\u001b[2K"), "message"),
        (failed("EL-X-1", "a\\u0000b"), "message"),
    ]
}

#[test]
fn an_event_with_a_value_that_is_not_allowed_is_refused_with_its_field() {
    for (line, field) in invalid_lines() {
        let error = Event::from_line(&line).unwrap_err();
        assert!(
            matches!(&error, EventError::Invalid { line: 1, field: found, .. } if *found == field),
            "{line}: {error:?}"
        );
        assert_eq!(error.code(), "EL-IR-235", "{line}");
        assert!(!error.to_string().contains('\u{1b}'), "{error}");

        // In a log, the error names the line.
        let mut bytes = log(&[started(0)]);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        let error = EventLog::parse(&bytes).unwrap_err();
        assert!(
            matches!(&error, EventError::Invalid { line: 2, .. }),
            "{line}: {error:?}"
        );
    }
}

#[test]
fn an_event_with_a_value_that_is_not_allowed_cannot_be_written() {
    let refused = [
        Event::Checkpoint {
            step: 1,
            file: "../outside.bin".into(),
            sha256: SHA.into(),
        },
        Event::Started {
            schema_version: SCHEMA_VERSION,
            run_id: "run 1".into(),
            step: 0,
            device: "cpu".into(),
            inputs_sha256: None,
        },
        Event::Failed {
            step: 1,
            code: "EL-X-1".into(),
            message: "\u{1b}[2J".into(),
        },
    ];
    for event in refused {
        let error = event.to_line().unwrap_err();
        assert_eq!(error.code(), "EL-IR-235", "{event:?}");
    }
}

#[test]
fn an_event_log_is_read_under_a_bound() {
    let folder = scratch_folder("events-load");
    let path = folder.join("events.jsonl");
    let bytes = log(&[started(0), step(1)]);
    fs::write(&path, &bytes).unwrap();
    assert_eq!(
        EventLog::load(&path, bytes.len() as u64)
            .unwrap()
            .events
            .len(),
        2
    );
    let error = EventLog::load(&path, bytes.len() as u64 - 1).unwrap_err();
    assert_eq!(error.code(), "EL-IR-001");
    fs::remove_dir_all(&folder).unwrap();
}

/// A project folder with one run whose checkpoint holds `content`, and the log of that run.
fn resumable_run(test: &str, content: &[u8]) -> (std::path::PathBuf, EventLog) {
    let project = scratch_folder(test);
    let checkpoints = project.join("runs").join("run-0001").join("checkpoints");
    fs::create_dir_all(&checkpoints).unwrap();
    fs::write(checkpoints.join("step-2.bin"), content).unwrap();
    let checkpoint = Event::Checkpoint {
        step: 2,
        file: "checkpoints/step-2.bin".into(),
        sha256: fingerprint(b"the weights after two steps"),
    };
    let events = EventLog::parse(&log(&[started(0), step(1), step(2), checkpoint])).unwrap();
    (project, events)
}

#[test]
fn resuming_hands_out_only_a_checkpoint_that_is_checked() {
    let limits = learning_limits();
    let (project, events) = resumable_run("resume-sound", b"the weights after two steps");
    let point = events
        .resume_point(&project, "runs/run-0001", &limits)
        .unwrap()
        .unwrap();
    assert_eq!(point.step(), 2);
    assert!(
        point
            .path()
            .starts_with(fs::canonicalize(&project).unwrap())
    );
    assert_eq!(point.sha256(), fingerprint(b"the weights after two steps"));
    assert_eq!(point.open(&limits).unwrap().size(), 27);
    fs::remove_dir_all(&project).unwrap();

    let (project, events) = resumable_run("resume-swapped", b"other weights, same name");
    let point = events
        .resume_point(&project, "runs/run-0001", &limits)
        .unwrap()
        .unwrap();
    assert_eq!(point.open(&limits).unwrap_err().code(), "EL-IR-314");
    fs::remove_dir_all(&project).unwrap();

    let without = EventLog::parse(&log(&[started(0), step(1)])).unwrap();
    assert_eq!(
        without.resume_point(&project, "runs/run-0001", &limits),
        Ok(None)
    );
    assert_eq!(
        events
            .resume_point(&project, "../elsewhere", &limits)
            .unwrap_err()
            .code(),
        "EL-IR-301"
    );
}

#[test]
fn resuming_does_not_follow_a_link_out_of_the_run() {
    let limits = learning_limits();
    let (project, events) = resumable_run("resume-junction", b"the weights after two steps");
    let elsewhere = scratch_folder("resume-junction-target");
    fs::write(elsewhere.join("step-2.bin"), b"the weights after two steps").unwrap();
    let checkpoints = project.join("runs").join("run-0001").join("checkpoints");
    fs::remove_dir_all(&checkpoints).unwrap();
    // Refusing the link does not go through it: the check runs the same in a session that
    // may not go through a link.
    common::links::link_folder(&checkpoints, &elsewhere);
    let error = events
        .resume_point(&project, "runs/run-0001", &limits)
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-303");
    fs::remove_dir_all(&project).unwrap();
    fs::remove_dir_all(&elsewhere).unwrap();
}
