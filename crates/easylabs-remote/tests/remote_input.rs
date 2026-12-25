//! What comes back from the machine is not trusted: names of checkpoints that Windows or
//! the partial copy would read otherwise, links below the local checkpoint folder, event
//! lines with control characters, endless or very fast output, and very many checkpoint
//! events all end without a file outside the run folder and with bounded memory.

mod common;

use common::{
    RUN_DIR, TempDir, plan,
    scripted::{Scripted, follow_frames, line, sha256},
};
use easylabs_ir::Event;
use easylabs_remote::{
    Cancel, RemoteError, RunObserver, RunPlan, follow_run, prepare_run, run_remote, start_run,
};

struct Quiet;

impl RunObserver for Quiet {}

fn started() -> String {
    line(&Event::Started {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        run_id: "run-1".to_owned(),
        step: 0,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    })
}

/// A checkpoint event for `file`, written by hand so that names `easylabs-ir` would not
/// write can be sent too.
fn checkpoint(step: u64, file: &str, sha: &str) -> String {
    let valid = line(&Event::Checkpoint {
        step,
        file: "placeholder.bin".to_owned(),
        sha256: sha.to_owned(),
    });
    valid.replace(
        "\"placeholder.bin\"",
        &serde_json::to_string(file).expect("json"),
    )
}

/// The innermost cause of an error that stopped the run.
fn cause(error: &RemoteError) -> &RemoteError {
    match error {
        RemoteError::RunStopped { cause } | RemoteError::RunMayBeActive { cause, .. } => {
            self::cause(cause)
        }
        other => other,
    }
}

fn files_below(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

#[test]
fn a_checkpoint_name_windows_or_the_partial_copy_would_misread_is_refused() {
    let bytes = b"checkpoint".to_vec();
    let sha = sha256(&bytes);
    for name in [
        "CON",
        "checkpoints/nul.bin",
        "aux",
        "com1.txt",
        "LPT9",
        "step-1.",
        "a./step-1.bin",
        "step-1.bin ",
        "step-1.part",
        "step-1.PART",
        "step-1.bin.part.id",
        "checkpoints/x.part",
        "PROGRA~1/x.bin",
        "a:b",
        "a\\b",
        "/abs.bin",
        "../up.bin",
    ] {
        let dir = TempDir::new("checkpoint-names");
        let plan = plan(&dir);
        std::fs::create_dir_all(&plan.local_checkpoints).expect("folder");
        let mut runtime = Scripted::new(common::limits());
        runtime
            .files
            .insert(format!("{RUN_DIR}/{name}"), bytes.clone());
        runtime.follow = follow_frames(&[started(), checkpoint(3, name, &sha)], "gone");
        let machine = runtime.machine.clone();
        let error =
            follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new()).expect_err(name);
        let code = cause(&error).code();
        assert!(
            ["EL-REMOTE-034", "EL-REMOTE-051", "EL-REMOTE-033"].contains(&code),
            "{name:?}: {error}"
        );
        assert!(
            runtime.downloads.is_empty(),
            "{name:?}: {:?}",
            runtime.downloads
        );
        assert!(files_below(&plan.local_checkpoints).is_empty(), "{name:?}");
        let events = std::fs::read_to_string(&plan.local_events).unwrap_or_default();
        assert!(!events.contains("checkpoint"), "{name:?}: {events}");
    }
}

/// Makes `link` a link to the folder `target`: a junction on Windows (no rights needed),
/// a symbolic link elsewhere, judged by its result.
fn folder_link(link: &std::path::Path, target: &std::path::Path) {
    easylabs_ir::test_links::link_folder(link, target);
}

#[test]
fn a_link_below_the_checkpoint_folder_is_not_followed() {
    let dir = TempDir::new("checkpoint-link");
    let plan = plan(&dir);
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).expect("outside");
    std::fs::create_dir_all(&plan.local_checkpoints).expect("checkpoints");
    folder_link(&plan.local_checkpoints.join("sub"), &outside);
    let bytes = b"checkpoint".to_vec();
    let sha = sha256(&bytes);
    let mut runtime = Scripted::new(common::limits());
    runtime
        .files
        .insert(format!("{RUN_DIR}/sub/step-3.bin"), bytes);
    runtime.follow = follow_frames(&[started(), checkpoint(3, "sub/step-3.bin", &sha)], "gone");
    let machine = runtime.machine.clone();
    let error =
        follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new()).expect_err("a link");
    assert_eq!(cause(&error).code(), "EL-REMOTE-033", "{error}");
    assert!(runtime.downloads.is_empty(), "{:?}", runtime.downloads);
    assert!(
        files_below(&outside).is_empty(),
        "nothing went outside the run folder"
    );
    easylabs_ir::test_links::remove_link(&plan.local_checkpoints.join("sub"));
}

#[test]
fn an_event_with_a_control_character_is_not_taken_over() {
    for event in [
        r#"{"event":"failed","step":0,"code":"E1","message":"\u001b[2Jgone"}"#.to_owned(),
        r#"{"event":"failed","step":0,"code":"E\u0007","message":"x"}"#.to_owned(),
        r#"{"event":"failed","step":0,"code":"E1","message":"a\u0085b"}"#.to_owned(),
        started().replace("\"cpu\"", "\"cpu\\r\""),
    ] {
        let dir = TempDir::new("control-characters");
        let plan = plan(&dir);
        let mut runtime = Scripted::new(common::limits());
        let lines = if event.contains("\"started\"") {
            vec![event.clone()]
        } else {
            vec![started(), event.clone()]
        };
        runtime.follow = follow_frames(&lines, "gone");
        let machine = runtime.machine.clone();
        let error = follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
            .expect_err(&event);
        assert_eq!(cause(&error).code(), "EL-REMOTE-051", "{event}: {error}");
        let local = std::fs::read_to_string(&plan.local_events).unwrap_or_default();
        assert!(!local.contains("\\u00"), "{local}");
    }
}

fn flood_plan(dir: &TempDir) -> (RunPlan, Scripted) {
    let plan = plan(dir);
    let mut runtime = Scripted::new(common::limits());
    runtime.flood_max = 5_000_000;
    (plan, runtime)
}

#[test]
fn endless_output_of_a_short_command_is_cut_off() {
    let budget = common::limits().max_response_bytes;
    for flood in [
        "@easylabs/1 beat 0 alive",
        "a warning of the system that never ends",
        "@easylabs/1 not-running",
    ] {
        // `remote start`.
        let dir = TempDir::new("flood-start");
        let (plan, mut runtime) = flood_plan(&dir);
        runtime.flood = Some(flood.to_owned());
        let machine = runtime.machine.clone();
        let error =
            start_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new()).expect_err(flood);
        assert_eq!(error.code(), "EL-REMOTE-043", "{flood}: {error}");
        let taken = runtime.consumed * (flood.len() as u64 + 1);
        assert!(
            runtime.consumed < runtime.flood_max && taken <= budget + flood.len() as u64 + 1,
            "{flood}: {} lines taken",
            runtime.consumed
        );
        // `chmod` while preparing, and `remote cancel`.
        let (plan, mut runtime) = flood_plan(&dir);
        runtime.flood = Some(flood.to_owned());
        runtime.flood_all = true;
        let error = prepare_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
            .expect_err(flood);
        assert_eq!(error.code(), "EL-REMOTE-043", "{flood}: {error}");
        assert!(runtime.consumed < runtime.flood_max, "{flood}");
        let error =
            easylabs_remote::cancel_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
                .expect_err(flood);
        assert_eq!(error.code(), "EL-REMOTE-043", "{flood}: {error}");
        assert!(runtime.consumed < runtime.flood_max, "{flood}");
    }
}

/// More checkpoints than the 1,024 whose files the outcome of a run names.
const VERY_MANY: u64 = 1_100;

#[test]
fn very_many_checkpoint_events_keep_the_outcome_small() {
    let dir = TempDir::new("many-checkpoints");
    let plan = plan(&dir);
    let bytes = b"checkpoint".to_vec();
    let sha = sha256(&bytes);
    let mut events = vec![started()];
    for step in 1..=VERY_MANY {
        events.push(checkpoint(step, "checkpoints/last.bin", &sha));
    }
    let mut runtime = Scripted::new(common::limits());
    runtime
        .files
        .insert(format!("{RUN_DIR}/checkpoints/last.bin"), bytes);
    runtime.follow = follow_frames(&events, "gone");
    let machine = runtime.machine.clone();
    let outcome =
        follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new()).expect("followed");
    assert_eq!(runtime.downloads.len(), 1, "fetched once");
    assert_eq!(
        outcome.checkpoints.len(),
        1,
        "{}",
        outcome.checkpoints.len()
    );
    assert_eq!(outcome.last_step, Some(VERY_MANY));
}

/// Each checkpoint has a largest size, but the machine decides how many it names. Once they fill
/// the room there is for them here, no more are fetched. The run goes on: it is healthy.
#[test]
fn the_checkpoints_of_a_run_cannot_fill_the_disk() {
    let dir = TempDir::new("checkpoint-bytes");
    let mut plan = plan(&dir);
    plan.max_checkpoint_bytes = 1_000;
    let mut runtime = Scripted::new(common::limits());
    let mut events = vec![started()];
    for step in 1..=50u8 {
        let bytes = vec![step; 300];
        let file = format!("checkpoints/step-{step}.bin");
        events.push(checkpoint(u64::from(step), &file, &sha256(&bytes)));
        runtime.files.insert(format!("{RUN_DIR}/{file}"), bytes);
    }
    runtime.follow = follow_frames(&events, "gone");
    let machine = runtime.machine.clone();
    // What is there already counts when the run is followed again.
    for follow in ["first", "second"] {
        let error = follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
            .expect_err("more than allowed");
        assert_eq!(error.code(), "EL-REMOTE-033", "{follow}: {error:?}");
        let fetched = runtime.downloads.len();
        assert_eq!(fetched, 4, "{follow}: 1000 bytes are reached by four");
    }
    assert_eq!(runtime.cancels, 0, "the run was asked to stop");
}

#[test]
fn a_new_run_never_starts_when_its_event_file_is_unusable() {
    // The local side is checked before anything is sent (kept from the earlier fix).
    let dir = TempDir::new("unusable-events");
    let mut plan = plan(&dir);
    plan.local_events = dir.file("occupied", b"x").join("events.jsonl");
    let mut runtime = Scripted::new(common::limits());
    let machine = runtime.machine.clone();
    let error = run_remote(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
        .expect_err("unusable");
    assert_eq!(error.code(), "EL-REMOTE-033");
    assert!(runtime.files.is_empty(), "nothing was sent");
}

#[test]
fn very_many_different_checkpoints_keep_the_outcome_bounded() {
    let dir = TempDir::new("many-different-checkpoints");
    let plan = plan(&dir);
    let mut events = vec![started()];
    let mut runtime = Scripted::new(common::limits());
    let count = VERY_MANY;
    for step in 1..=count {
        let bytes = format!("checkpoint {step}").into_bytes();
        let file = format!("checkpoints/step-{step}.bin");
        events.push(checkpoint(step, &file, &sha256(&bytes)));
        runtime.files.insert(format!("{RUN_DIR}/{file}"), bytes);
    }
    runtime.follow = follow_frames(&events, "gone");
    let machine = runtime.machine.clone();
    let outcome =
        follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new()).expect("followed");
    assert_eq!(runtime.downloads.len(), count as usize, "each fetched once");
    assert!(
        outcome.checkpoints.len() <= 1_024,
        "the outcome holds {} checkpoints",
        outcome.checkpoints.len()
    );
    // The outcome says how many it left out: none is lost without a word.
    assert_eq!(
        outcome.checkpoints.len() as u64 + outcome.checkpoints_dropped,
        count
    );
    // The latest are the ones kept, in the order of their events.
    assert_eq!(
        outcome.checkpoints.last(),
        Some(
            &plan
                .local_checkpoints
                .join(format!("checkpoints/step-{count}.bin"))
        )
    );
    assert_eq!(outcome.last_step, Some(count));
}

#[test]
fn an_event_file_that_would_grow_past_the_transfer_limit_is_not_taken_over() {
    let dir = TempDir::new("events-limit");
    let plan = plan(&dir);
    let mut limits = common::limits();
    limits.max_transfer_bytes = 4_096;
    let mut events = vec![started()];
    for step in 1..=500 {
        events.push(line(&Event::Step {
            step,
            loss: 1.0,
            learning_rate: 0.1,
        }));
    }
    let mut runtime = Scripted::new(limits);
    runtime.follow = follow_frames(&events, "gone");
    let machine = runtime.machine.clone();
    let error = follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
        .expect_err("too large");
    assert_eq!(cause(&error).code(), "EL-REMOTE-031", "{error}");
    let size = std::fs::metadata(&plan.local_events).map_or(0, |meta| meta.len());
    assert!(size <= 4_096, "the local copy has {size} bytes");
}

#[test]
fn an_event_file_that_is_already_past_the_transfer_limit_is_neither_read_nor_changed() {
    let dir = TempDir::new("events-over-limit");
    let plan = plan(&dir);
    let mut limits = common::limits();
    limits.max_transfer_bytes = 200;
    let mut text = format!("{}\n", started());
    for step in 1..=40 {
        text.push_str(&line(&Event::Step {
            step,
            loss: 1.0,
            learning_rate: 0.1,
        }));
        text.push('\n');
    }
    // A half line at the end, which an open within the limit would cut off.
    text.push_str("{\"half");
    std::fs::write(&plan.local_events, &text).expect("event file");
    let mut runtime = Scripted::new(limits);
    runtime.follow = follow_frames(&[], "gone");
    let machine = runtime.machine.clone();
    let error = follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
        .expect_err("too large");
    assert_eq!(cause(&error).code(), "EL-REMOTE-031", "{error}");
    assert_eq!(
        std::fs::read_to_string(&plan.local_events).expect("event file"),
        text,
        "the file is left as it was"
    );
}

#[test]
fn an_event_with_a_character_that_changes_the_direction_of_text_is_not_taken_over() {
    for unsafe_char in [
        "\\u202e", "\\u2066", "\\u200f", "\\u2028", "\u{202e}", "\u{2067}",
    ] {
        let event =
            format!(r#"{{"event":"failed","step":0,"code":"E1","message":"gone{unsafe_char}x"}}"#);
        let dir = TempDir::new("direction-characters");
        let plan = plan(&dir);
        let mut runtime = Scripted::new(common::limits());
        runtime.follow = follow_frames(&[started(), event.clone()], "gone");
        let machine = runtime.machine.clone();
        let error = follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
            .expect_err(&event);
        assert_eq!(cause(&error).code(), "EL-REMOTE-051", "{event}: {error}");
        let local = std::fs::read_to_string(&plan.local_events).unwrap_or_default();
        assert!(!local.contains("failed"), "{local}");
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(
                !text.contains(['\u{202e}', '\u{2066}', '\u{200f}', '\u{2028}', '\u{2067}']),
                "{text:?}"
            );
        }
    }
}
