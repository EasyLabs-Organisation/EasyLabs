//! "Try it" with the real worker, the way the window goes: a project from every template, a
//! few steps of training, what its model takes, an answer that arrives piece by piece. The
//! same question gives the same answer, two answers can be computed at a time, and an
//! answer that is cancelled or fails ends with its reason.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::{Scratch, follow, live, new_project_from};
use easylabs_core::RunOptions;
use easylabs_live::LiveCore;
use easylabs_workbench::{
    Core, JobEnd, JobFeed, JobKind, JobMessage, ProjectInfo, RunId, TaskContext, TryOutChance,
    TryOutInput, TryOutModel, TryOutOutput, TryOutReason, TryOutRequest, TryOutSettings,
};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::{Arc, Condvar, Mutex},
};

/// The steps each run trains; its recipe plans more, so the run stops early.
const STEPS: u64 = 3;

/// A project from `template` with a run that trained [`STEPS`] steps and wrote a checkpoint
/// after each.
fn trained(core: &LiveCore, folder: &Path, template: &str) -> (ProjectInfo, RunId) {
    let project = new_project_from(core, folder, template);
    let opened = core.core().open_project(&project.folder).unwrap();
    let mut recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    recipe.checkpoint_every = 1;
    let options = RunOptions {
        stop_after: Some(STEPS),
        ..RunOptions::default()
    };
    let ticket = core.start_run_with(&project, &recipe, options).unwrap();
    let (events, end) = follow(&ticket.feed, |_| {});
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    (project, ticket.run)
}

fn described(core: &LiveCore, project: &ProjectInfo, run: &RunId) -> TryOutModel {
    core.try_out_model(project, run, &TaskContext::detached())
        .unwrap()
}

fn request(run: &RunId, prompt: &str) -> TryOutRequest {
    TryOutRequest {
        run: run.clone(),
        checkpoint: None,
        prompt: prompt.to_owned(),
        settings: TryOutSettings {
            length: 8,
            ..TryOutSettings::default()
        },
    }
}

/// Follows the answer behind `feed` to its end, passing every piece to `visit`. It waits
/// for the messages themselves, never for a time.
fn answer(feed: &JobFeed, mut visit: impl FnMut(&TryOutOutput)) -> (Vec<TryOutOutput>, JobEnd) {
    let bell = Arc::new((Mutex::new(false), Condvar::new()));
    let ringer = Arc::clone(&bell);
    feed.set_waker(Arc::new(move || {
        *ringer.0.lock().unwrap() = true;
        ringer.1.notify_all();
    }));
    let mut pieces = Vec::new();
    loop {
        *bell.0.lock().unwrap() = false;
        for message in feed.poll() {
            match message {
                JobMessage::Output(piece) => {
                    visit(&piece);
                    pieces.push(piece);
                }
                JobMessage::Ended(end) => return (pieces, end),
                other => panic!("an answer sent {other:?}"),
            }
        }
        let mut rung = bell.0.lock().unwrap();
        while !*rung {
            rung = bell.1.wait(rung).unwrap();
        }
    }
}

/// The complete answer to `request`.
fn answered(core: &LiveCore, project: &ProjectInfo, request: &TryOutRequest) -> Vec<TryOutOutput> {
    let ticket = core.try_out(project, request).unwrap();
    assert_eq!(ticket.run, request.run);
    let (pieces, end) = answer(&ticket.feed, |_| {});
    assert_eq!(end, JobEnd::Finished, "{pieces:?}");
    pieces
}

/// Every file below `folder` with its bytes.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                found.insert(path.display().to_string(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn are_probabilities(chances: &[TryOutChance]) -> bool {
    chances
        .windows(2)
        .all(|pair| pair[0].probability >= pair[1].probability)
        && chances
            .iter()
            .all(|chance| (0.0..=1.0).contains(&chance.probability))
}

/// Trains a run of `template` and tries it out on the first example its model offers, or on
/// `text` if the model takes any text. `classes` are the classes its data names.
fn is_tried_out_in_the_window(template: &str, text: &str, classes: &[&str]) {
    let scratch = Scratch::new(&format!("try-out-{template}"));
    let core = live(&scratch.path("home"));
    let (project, run) = trained(&core, &scratch.path("lab"), template);
    let before = files(&project.folder.join("runs"));

    let model = described(&core, &project, &run);
    assert_eq!(model.run, run);
    let steps: Vec<u64> = model.checkpoints.iter().map(|known| known.step).collect();
    assert_eq!(steps.last(), Some(&STEPS), "{steps:?}");
    assert!(model.checkpoints.len() > 1, "{steps:?}");
    let named: Vec<&str> = model.classes.iter().map(|name| name.en.as_str()).collect();
    assert_eq!(named, classes);
    assert!(!model.examples.is_empty(), "the template holds data back");
    let input = if model.input == TryOutInput::Text {
        text.to_owned()
    } else {
        model.examples[0].input.clone()
    };
    let tokens = model.input.tokens(&input);
    assert!((1..=model.context).contains(&tokens), "{tokens}: {input}");

    let last = request(&run, &input);
    let pieces = answered(&core, &project, &last);
    let Some((TryOutOutput::End { reason }, rest)) = pieces.split_last() else {
        panic!("no end: {pieces:?}");
    };
    if classes.is_empty() {
        assert_eq!(*reason, TryOutReason::Length);
        assert_eq!(rest.len(), 8);
        for (place, piece) in (0_u32..).zip(rest) {
            let TryOutOutput::Token {
                index,
                chosen,
                best,
                ..
            } = piece
            else {
                panic!("not a token: {piece:?}");
            };
            assert_eq!(*index, place);
            assert!(are_probabilities(best), "{best:?}");
            assert_eq!(best[0].id, chosen.id, "the likeliest one is taken");
            assert!(!chosen.name.en.is_empty() && !chosen.name.de.is_empty());
        }
    } else {
        assert_eq!(*reason, TryOutReason::Answered);
        let [TryOutOutput::Classes { count, best }] = rest else {
            panic!("not the classes: {rest:?}");
        };
        assert_eq!(usize::try_from(*count).unwrap(), classes.len());
        assert_eq!(best.len(), classes.len());
        assert!(are_probabilities(best), "{best:?}");
        let sum: f64 = best.iter().map(|chance| chance.probability).sum();
        assert!((sum - 1.0).abs() < 1e-3, "{sum}");
    }

    // The same question, the same answer; another checkpoint, other probabilities.
    assert_eq!(answered(&core, &project, &last), pieces);
    let first = TryOutRequest {
        checkpoint: Some(model.checkpoints[0].name.clone()),
        ..last
    };
    assert_ne!(answered(&core, &project, &first), pieces);
    assert_eq!(
        files(&project.folder.join("runs")),
        before,
        "trying out changed a run"
    );
    assert!(core.active_jobs().is_empty());
}

#[test]
fn a_run_of_simple_sentences_is_tried_out_in_the_window() {
    is_tried_out_in_the_window("simple-sentences", "The cat", &[]);
}

#[test]
fn a_run_of_tiny_bytes_is_tried_out_in_the_window() {
    is_tried_out_in_the_window("tiny-bytes", "The cat", &[]);
}

#[test]
fn a_run_of_tiny_mlp_is_tried_out_in_the_window() {
    is_tried_out_in_the_window("tiny-mlp", "", &[]);
}

#[test]
fn a_run_of_tiny_transformer_is_tried_out_in_the_window() {
    is_tried_out_in_the_window("tiny-transformer", "", &[]);
}

#[test]
fn a_run_of_char_lm_is_tried_out_in_the_window() {
    is_tried_out_in_the_window("char-lm", "", &[]);
}

#[test]
fn a_run_of_signal_classifier_is_tried_out_in_the_window() {
    is_tried_out_in_the_window("signal-classifier", "", &["no", "yes"]);
}

#[test]
fn a_run_of_moe_experts_is_tried_out_in_the_window() {
    is_tried_out_in_the_window("moe-experts", "", &["no", "yes", "wait"]);
}

#[test]
fn two_answers_are_computed_at_a_time_and_one_is_cancelled_in_the_middle() {
    let scratch = Scratch::new("try-out-two");
    let core = live(&scratch.path("home"));
    let (project, run) = trained(&core, &scratch.path("lab"), "tiny-bytes");
    let whole = core.try_out(&project, &request(&run, "The cat")).unwrap();
    let mut long = request(&run, "The cat");
    long.settings.length = TryOutSettings::MAX_LENGTH;
    let stopped = core.try_out(&project, &long).unwrap();
    let active = core.active_jobs();
    assert!(active.iter().any(|job| job.job == stopped.job));
    assert!(active.iter().all(|job| job.kind == JobKind::TryOut));

    let mut asked = false;
    let (pieces, end) = answer(&stopped.feed, |_| {
        if !asked {
            asked = true;
            core.cancel_job(stopped.job).unwrap();
        }
    });
    assert_eq!(end, JobEnd::Cancelled);
    assert!(!pieces.is_empty());
    assert!(
        !pieces
            .iter()
            .any(|piece| matches!(piece, TryOutOutput::End { .. })),
        "a cancelled answer is not complete"
    );
    // The other answer is not touched by it.
    let (pieces, end) = answer(&whole.feed, |_| {});
    assert_eq!(end, JobEnd::Finished);
    assert_eq!(pieces.len(), 9);
    assert!(core.active_jobs().is_empty());
}

#[test]
fn what_cannot_be_tried_out_says_why_without_a_folder_of_the_user() {
    let scratch = Scratch::new("try-out-refused");
    let core = live(&scratch.path("home"));
    let (project, run) = trained(&core, &scratch.path("lab"), "char-lm");
    let context = described(&core, &project, &run).context;
    let mut elsewhere = request(&run, "the cat");
    elsewhere.checkpoint = Some("checkpoints/part1/step99.safetensors".to_owned());
    let mut endless = request(&run, "the cat");
    endless.settings.length = 0;
    let folder = scratch.path("").display().to_string();
    let refused = |request: &TryOutRequest, code: &str| {
        let failure = core.try_out(&project, request).unwrap_err();
        assert_eq!(failure.code, code, "{failure}");
        assert!(!failure.message.contains(&folder), "{failure}");
    };
    refused(&request(&run, ""), "EL-CORE-141");
    refused(&request(&run, "the CAT"), "EL-CORE-142");
    refused(&request(&run, &"a".repeat(context + 1)), "EL-CORE-143");
    refused(&elsewhere, "EL-CORE-144");
    refused(&endless, "EL-CORE-146");

    // A checkpoint whose bytes changed is not computed with.
    let model = described(&core, &project, &run);
    let name = &model.checkpoints.last().unwrap().name;
    let file = project.folder.join("runs").join(run.as_str()).join(name);
    let mut bytes = fs::read(&file).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&file, bytes).unwrap();
    let failure = match core.try_out(&project, &request(&run, "the cat")) {
        Err(failure) => failure,
        Ok(ticket) => {
            let (pieces, end) = answer(&ticket.feed, |_| {});
            assert!(pieces.is_empty(), "{pieces:?}");
            let JobEnd::Failed(failure) = end else {
                panic!("a damaged checkpoint answered: {end:?}");
            };
            failure
        }
    };
    assert!(!failure.message.contains(&folder), "{failure}");
    assert!(core.active_jobs().is_empty());

    let nobody = core
        .try_out_model(&project, &RunId::new("nobody"), &TaskContext::detached())
        .unwrap_err();
    assert!(!nobody.message.contains(&folder), "{nobody}");
}

#[test]
fn a_question_about_a_model_that_was_cancelled_is_not_answered() {
    let scratch = Scratch::new("try-out-cancelled");
    let core = live(&scratch.path("home"));
    let (project, run) = trained(&core, &scratch.path("lab"), "tiny-mlp");
    let task = TaskContext::detached();
    task.cancel();
    let failure = core.try_out_model(&project, &run, &task).unwrap_err();
    assert!(failure.is_cancelled(), "{failure}");
}
