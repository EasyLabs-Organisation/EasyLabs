//! Runs of the real worker through the core: training, stopping, continuing, two runs at
//! once, and the cap.

mod common;

use common::{Lab, big_data, finish, last_checkpoint, steps};
use easylabs_core::{JobEnd, JobMessage, RunOptions, RunState};
use easylabs_ir::{Event, JsonFile, RunStatus};
use std::{collections::BTreeMap, fs, time::Duration};

#[test]
fn a_run_of_thirty_steps_lowers_the_loss() {
    let lab = Lab::new("thirty");
    let recipe = lab.recipe("recipes/default.json");
    let job = lab.start(&recipe, None);
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    let logged = lab.log(job.run_id());
    assert_eq!(logged.events, events);
    assert_eq!(logged.status(), RunStatus::Finished);
    let steps = steps(&events);
    assert_eq!(steps.len(), 30);
    assert_eq!(
        steps.iter().map(|step| step.0).collect::<Vec<_>>(),
        (1..=30).collect::<Vec<_>>()
    );
    let first = steps[0].1;
    let last = steps[29].1;
    assert!(last < first * 0.8, "the loss went from {first} to {last}");
    let checkpoints: Vec<u64> = events
        .iter()
        .filter_map(|event| match event {
            Event::Checkpoint { step, .. } => Some(*step),
            _ => None,
        })
        .collect();
    assert_eq!(checkpoints, [10, 20, 30]);
    match &events[0] {
        Event::Started { device, step, .. } => {
            assert_eq!(*step, 0);
            assert_eq!(device, "CPU (Burn Flex)");
        }
        other => panic!("{other:?}"),
    }
    let detail = lab.core.run_detail(&lab.project, job.run_id()).unwrap();
    assert_eq!(detail.manifest.engine.name, "burn");
    assert_eq!(detail.summary.state, RunState::Finished);
    assert_eq!(detail.summary.last_loss, Some(last));
}

#[test]
fn a_stopped_and_continued_run_equals_a_run_in_one_piece() {
    let lab = Lab::new("resume");
    let recipe = lab.recipe("recipes/default.json");
    let whole = lab.start(&recipe, None);
    let (whole_events, end) = finish(&whole);
    assert_eq!(end, JobEnd::Finished);

    let parts = lab.start(&recipe, Some(10));
    let (first_events, end) = finish(&parts);
    assert_eq!(end, JobEnd::Cancelled);
    assert_eq!(first_events.last(), Some(&Event::Cancelled { step: 10 }));
    assert_eq!(last_checkpoint(&first_events).0, 10);
    let resumed = lab.resume(parts.run_id());
    let (second_events, end) = finish(&resumed);
    assert_eq!(end, JobEnd::Finished);
    assert!(matches!(second_events[0], Event::Started { step: 10, .. }));

    let mut pieced = steps(&first_events);
    pieced.extend(steps(&second_events));
    // Every loss and learning rate, bit for bit.
    assert_eq!(pieced, steps(&whole_events));
    let (step, whole_file, whole_sha) = last_checkpoint(&whole_events);
    let (pieced_step, pieced_file, pieced_sha) = last_checkpoint(&second_events);
    assert_eq!((step, pieced_step), (30, 30));
    assert_eq!(whole_sha, pieced_sha);
    let whole_bytes = fs::read(lab.run_path(whole.run_id()).join(whole_file)).unwrap();
    let pieced_bytes = fs::read(lab.run_path(parts.run_id()).join(pieced_file)).unwrap();
    assert_eq!(whole_bytes, pieced_bytes);
    assert_eq!(lab.log(parts.run_id()).status(), RunStatus::Finished);
}

#[test]
fn a_run_cancelled_while_it_trains_continues_to_the_same_result() {
    let lab = Lab::new("cancel");
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.steps = 200;
    recipe.checkpoint_every = 50;
    lab.write("recipes/long.json", &recipe.to_json().unwrap());
    let recipe = lab.recipe("recipes/long.json");
    let job = lab.start(&recipe, None);
    let mut first_events = Vec::new();
    loop {
        match job.next(Duration::from_secs(120)) {
            Some(JobMessage::Event(event)) => {
                if matches!(event, Event::Step { step: 10, .. }) {
                    lab.core.cancel_job(job.job()).unwrap();
                }
                first_events.push(event);
            }
            Some(JobMessage::Ended(end)) => {
                assert_eq!(end, JobEnd::Cancelled);
                break;
            }
            Some(
                other @ (JobMessage::LeftOver(_) | JobMessage::Output(_) | JobMessage::Machine(_)),
            ) => {
                panic!("unexpected: {other:?}")
            }
            None => panic!("no message within two minutes"),
        }
    }
    let Some(Event::Cancelled { step: stopped }) = first_events.last().cloned() else {
        panic!("{:?}", first_events.last());
    };
    assert!(
        (10..200).contains(&stopped),
        "stopped after {stopped} steps"
    );
    assert_eq!(last_checkpoint(&first_events).0, stopped);
    let resumed = lab.resume(job.run_id());
    let (second_events, end) = finish(&resumed);
    assert_eq!(end, JobEnd::Finished);
    let whole = lab.start(&recipe, None);
    let (whole_events, end) = finish(&whole);
    assert_eq!(end, JobEnd::Finished);
    let mut pieced = steps(&first_events);
    pieced.extend(steps(&second_events));
    assert_eq!(pieced, steps(&whole_events));
    assert_eq!(
        last_checkpoint(&second_events).2,
        last_checkpoint(&whole_events).2
    );
}

#[test]
fn two_runs_at_once_in_one_project_give_the_same_result() {
    let lab = Lab::new("two");
    let recipe = lab.recipe("recipes/default.json");
    let first = lab.start(&recipe, None);
    let second = lab.start(&recipe, None);
    assert_ne!(first.run_id(), second.run_id());
    let (first_events, first_end) = finish(&first);
    let (second_events, second_end) = finish(&second);
    assert_eq!(
        (first_end, second_end),
        (JobEnd::Finished, JobEnd::Finished)
    );
    assert_eq!(steps(&first_events), steps(&second_events));
    assert_eq!(lab.log(first.run_id()).events, first_events);
    assert_eq!(lab.log(second.run_id()).events, second_events);
    let runs = lab.core.runs(&lab.project).unwrap();
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|run| run.state == RunState::Finished));
}

#[test]
fn the_cap_refuses_a_worker_more_memory_than_the_profile_grants() {
    let lab = Lab::new("cap");
    let bytes = 96 * 1024 * 1024;
    big_data(&lab, bytes);
    let recipe = lab.recipe("recipes/big.json");
    // A machine with 256 MiB: the learning profile grants the worker 64 MiB.
    let small = lab.core_on(256);
    let job = small
        .start_run(&lab.project, &recipe, RunOptions::default())
        .unwrap();
    let (events, end) = finish(&job);
    match end {
        JobEnd::Failed(failure) => {
            assert_eq!(failure.code, common::OVER_THE_CAP, "{failure}");
            assert!(failure.message.contains("64 MiB"), "{failure}");
        }
        other => panic!("{other:?}"),
    }
    assert!(events.is_empty());
    assert!(lab.core.runs(&lab.project).unwrap().is_empty());
    // With the memory of a usual machine the same data is read and the run trains.
    let job = lab.start(&recipe, None);
    assert_eq!(finish(&job).1, JobEnd::Finished);
}

#[test]
fn a_checkpoint_that_holds_other_steps_than_the_log_records_is_refused() {
    let lab = Lab::new("other-steps");
    let recipe = lab.recipe("recipes/default.json");
    let whole = lab.start(&recipe, None);
    let (whole_events, end) = finish(&whole);
    assert_eq!(end, JobEnd::Finished);
    let later = whole_events
        .iter()
        .find_map(|event| match event {
            Event::Checkpoint { step: 20, file, .. } => Some(file.clone()),
            _ => None,
        })
        .unwrap();
    let parts = lab.start(&recipe, Some(10));
    let (events, end) = finish(&parts);
    assert_eq!(end, JobEnd::Cancelled);
    let (_, file, sha256) = last_checkpoint(&events);
    // The checkpoint of step 20 of the other run, under the name of step 10, with a log
    // that records its checksum: the engine accepts the file, the step count gives it away.
    let bytes = fs::read(lab.run_path(whole.run_id()).join(later)).unwrap();
    let swapped = easylabs_ir::fingerprint(&bytes);
    fs::write(lab.run_path(parts.run_id()).join(&file), &bytes).unwrap();
    let log = lab.run_path(parts.run_id()).join("events.jsonl");
    let text = fs::read_to_string(&log).unwrap().replace(&sha256, &swapped);
    fs::write(&log, &text).unwrap();
    let resumed = lab.resume(parts.run_id());
    let (events, end) = finish(&resumed);
    match end {
        JobEnd::Failed(failure) => {
            assert_eq!(failure.code, "EL-WORKER-008", "{failure}");
            assert!(failure.message.contains("20 steps"), "{failure}");
        }
        other => panic!("{other:?}"),
    }
    assert!(events.is_empty());
    assert_eq!(fs::read_to_string(&log).unwrap(), text);
}

#[test]
fn a_changed_checkpoint_or_copy_is_refused_before_a_run_continues() {
    let lab = Lab::new("tamper");
    let recipe = lab.recipe("recipes/default.json");
    let job = lab.start(&recipe, Some(10));
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled);
    let (_, file, _) = last_checkpoint(&events);
    let checkpoint = lab.run_path(job.run_id()).join(file);
    let original = fs::read(&checkpoint).unwrap();
    let mut changed = original.clone();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    fs::write(&checkpoint, &changed).unwrap();
    let error = lab
        .core
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-314", "{error}");
    fs::write(&checkpoint, &original).unwrap();
    let graph = lab.run_path(job.run_id()).join("graph.json");
    let text = fs::read_to_string(&graph)
        .unwrap()
        .replace("\"width\": 64", "\"width\": 65");
    fs::write(&graph, text).unwrap();
    let error = lab
        .core
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-017", "{error}");
}

/// A graph whose attention over 1024 bytes needs far more memory for one step than its
/// few parameters suggest. Each tensor of attention scores (a batch of 8, 1024 × 1024
/// values) takes 32 MiB, within what the engine allows a single tensor in 64 MiB, so the
/// step is not refused before it starts; together the tensors of one step need more.
const LONG_GRAPH: &str = r#"{
  "schema_version": 1,
  "name": "long",
  "nodes": [
    { "id": "ids", "block": "std.input_ids", "params": { "vocab": 256, "context": 1024 } },
    {
      "id": "emb",
      "block": "std.embedding",
      "inputs": { "x": { "node": "ids", "port": "out" } },
      "params": { "vocab": 256, "width": 32 }
    },
    {
      "id": "mix",
      "block": "std.attention",
      "inputs": { "x": { "node": "emb", "port": "out" } },
      "params": { "heads": 1 }
    },
    {
      "id": "scores",
      "block": "std.head",
      "inputs": { "x": { "node": "mix", "port": "out" } },
      "params": { "vocab": 256 }
    }
  ],
  "outputs": [{ "node": "scores", "port": "out" }]
}
"#;

#[test]
fn a_worker_that_runs_out_of_memory_inside_the_engine_is_reported_with_a_code() {
    let lab = Lab::new("engine-memory");
    lab.write("graphs/long.json", LONG_GRAPH.as_bytes());
    big_data(&lab, 8 * 1024);
    let mut recipe = lab.recipe("recipes/big.json");
    recipe.graph = "graphs/long.json".to_owned();
    lab.write("recipes/long.json", &recipe.to_json().unwrap());
    let recipe = lab.recipe("recipes/long.json");
    // A machine with 256 MiB: the learning profile grants the worker 64 MiB, and one step
    // of this graph needs more. Each tensor of it stays below the size the engine allows
    // one tensor (the scores of the attention take 8 x 1024 x 1024 x 4 bytes = 32 MiB), so
    // the engine runs out of memory while it computes, not before.
    let small = lab.core_on(256);
    let job = small
        .start_run(&lab.project, &recipe, RunOptions::default())
        .unwrap();
    let (events, end) = finish(&job);
    let JobEnd::Failed(failure) = end else {
        panic!("{end:?} {events:?}");
    };
    let codes: &[&str] = if cfg!(target_os = "macos") {
        &[common::OVER_THE_CAP]
    } else {
        &["EL-CORE-013", "EL-WORKER-002"]
    };
    assert!(codes.contains(&failure.code.as_str()), "{failure}");
    eprintln!("the worker out of memory was reported as {failure}");
    // The core is unharmed: the same core lists the run, and the run is failed, not
    // running and not finished.
    for summary in small.runs(&lab.project).unwrap() {
        assert_ne!(summary.state, RunState::Running, "{summary:?}");
        assert_ne!(summary.state, RunState::Finished, "{summary:?}");
    }
}

#[test]
fn a_run_stopped_many_times_in_many_ways_equals_a_run_in_one_piece() {
    let lab = Lab::new("many-stops");
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.steps = 60;
    recipe.checkpoint_every = 7;
    lab.write("recipes/sixty.json", &recipe.to_json().unwrap());
    let recipe = lab.recipe("recipes/sixty.json");
    let whole = lab.start(&recipe, None);
    let (whole_events, end) = finish(&whole);
    assert_eq!(end, JobEnd::Finished);
    let expected: BTreeMap<u64, (f64, f64)> = steps(&whole_events)
        .into_iter()
        .map(|(step, loss, rate)| (step, (loss, rate)))
        .collect();
    assert_eq!(expected.len(), 60);

    let mut pieces = Vec::new();
    // First a stop on purpose after 9 steps, then after 23 in all.
    let job = lab.start(&recipe, Some(9));
    let run = job.run_id().to_owned();
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled);
    pieces.extend(events);
    let options = RunOptions {
        confirm_free: false,
        stop_after: Some(23),
        allow_other_device: false,
    };
    let (events, end) = finish(&lab.core.resume_run(&lab.project, &run, options).unwrap());
    assert_eq!(end, JobEnd::Cancelled);
    assert_eq!(events.last(), Some(&Event::Cancelled { step: 23 }));
    pieces.extend(events);
    // Then a cancel that ends the worker at once, wherever it is: in a step or while it
    // writes a checkpoint.
    let mut hasty = common::config(&lab.scratch.path("settings"), 16_384);
    hasty.times.cancel = Duration::ZERO;
    let hasty = easylabs_core::Core::new(hasty);
    let job = hasty
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    let mut events = Vec::new();
    let end = loop {
        match job.next(common::JOB_LIMIT) {
            Some(JobMessage::Event(event)) => {
                if matches!(event, Event::Step { step: 30, .. }) {
                    hasty.cancel_job(job.job()).unwrap();
                }
                events.push(event);
            }
            Some(JobMessage::Ended(end)) => break end,
            Some(
                other @ (JobMessage::LeftOver(_) | JobMessage::Output(_) | JobMessage::Machine(_)),
            ) => {
                panic!("unexpected: {other:?}")
            }
            None => panic!("no message within the limit"),
        }
    };
    assert_eq!(end, JobEnd::Cancelled);
    pieces.extend(events);
    drop(hasty);
    // Then the program is taken to have died in the middle of a line: the final event is
    // missing, half a line follows, and the run holds what a death while the checkpoint of
    // the last step it records was written leaves: that checkpoint under the name the core
    // gave it but not recorded, and in the staging folder half of the next one with the
    // temporary file of the engine.
    let log_path = lab.run_path(&run).join("events.jsonl");
    let mut logged = lab.log(&run).events;
    assert!(matches!(logged.pop(), Some(Event::Cancelled { .. })));
    let last = logged
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::Step { step, .. } => Some(*step),
            _ => None,
        })
        .unwrap();
    let mut bytes: Vec<u8> = logged
        .iter()
        .flat_map(|event| event.to_line().unwrap().into_bytes())
        .collect();
    bytes.extend_from_slice(b"{\"event\":\"step\",\"step\":");
    fs::write(&log_path, &bytes).unwrap();
    let folder = lab.run_path(&run).join("checkpoints/part3");
    // A checkpoint the log does not know, though, means the log does not hold the work of
    // the run: the run is damaged and is not continued, and nothing is changed.
    for stranger in [
        format!("step{}.safetensors", last + 5),
        format!(".step{}.staging.safetensors", last + 5),
    ] {
        fs::write(folder.join(&stranger), b"a checkpoint no log names").unwrap();
        let summary = lab
            .core
            .runs(&lab.project)
            .unwrap()
            .into_iter()
            .find(|summary| summary.run_id == run)
            .unwrap();
        assert_eq!(summary.state, RunState::Damaged, "{stranger}: {summary:?}");
        let refused = lab
            .core
            .resume_run(&lab.project, &run, RunOptions::default())
            .map(|_| ())
            .unwrap_err();
        assert_eq!(
            Some(refused.code()),
            summary
                .problem
                .as_ref()
                .map(|problem| problem.code.as_str()),
            "{refused}"
        );
        assert!(!lab.run_path(&run).join("checkpoints/part4").exists());
        fs::remove_file(folder.join(&stranger)).unwrap();
    }
    let checkpoint = folder.join(format!("step{last}.safetensors"));
    if !checkpoint.exists() {
        fs::write(&checkpoint, b"a checkpoint named but not recorded").unwrap();
    }
    let staging = lab.run_path(&run).join("staging");
    fs::create_dir_all(&staging).unwrap();
    fs::write(
        staging.join(format!("step{}.safetensors", last + 1)),
        b"half a checkpoint",
    )
    .unwrap();
    fs::write(
        staging.join(format!(".step{}.safetensors.77.3.tmp", last + 1)),
        b"half a temporary file",
    )
    .unwrap();
    let summary = lab.core.run_detail(&lab.project, &run).unwrap().summary;
    assert_eq!(summary.state, RunState::Interrupted, "{summary:?}");
    let from = summary.checkpoint_step.unwrap();
    assert!((28..60).contains(&from), "continues from {from}");
    // At last the run is continued to its end.
    let (events, end) = finish(&lab.resume(&run));
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert!(
        matches!(events[0], Event::Started { step, .. } if step == from),
        "{events:?}"
    );
    pieces.extend(events.iter().cloned());

    // Every step that was computed, in whichever segment, equals the run in one piece, bit
    // for bit, and every step was computed.
    let mut seen = BTreeMap::new();
    for (step, loss, rate) in steps(&pieces) {
        assert_eq!(Some(&(loss, rate)), expected.get(&step), "step {step}");
        seen.insert(step, (loss, rate));
    }
    assert_eq!(seen, expected);
    let (step, whole_file, whole_sha) = last_checkpoint(&whole_events);
    let (pieced_step, pieced_file, pieced_sha) = last_checkpoint(&events);
    assert_eq!((step, pieced_step), (60, 60));
    assert_eq!(whole_sha, pieced_sha);
    let whole_bytes = fs::read(lab.run_path(whole.run_id()).join(whole_file)).unwrap();
    let pieced_bytes = fs::read(lab.run_path(&run).join(pieced_file)).unwrap();
    assert_eq!(whole_bytes, pieced_bytes);
    let detail = lab.core.run_detail(&lab.project, &run).unwrap();
    assert_eq!(detail.summary.state, RunState::Finished);
    assert_eq!(detail.log.segments, 4);
    let torn = fs::read(lab.run_path(&run).join("events.torn-1.jsonl")).unwrap();
    assert_eq!(torn, b"{\"event\":\"step\",\"step\":");
}
