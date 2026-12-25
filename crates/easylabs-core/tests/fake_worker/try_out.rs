//! The scenarios of trying a model out: the runs hold real weight files, and a fake worker
//! answers the order as its mode says.

use super::{Lab, PATIENT, failed_with, finish};
use crate::common::no_worker;
use easylabs_core::{
    Core, JobEnd, JobHandle, JobMessage, RunState, TryOutInput, TryOutOptions, TryOutOutput,
    TryOutReason, TryOutSettings,
};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};

/// A lab with a finished run of a worker in `mode`, and the name of the run.
fn trained(name: &str, mode: &str) -> (Lab, String) {
    let lab = Lab::new(name);
    let core = lab.core(mode);
    let job = lab.start(&core, None);
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let run = job.run_id().to_owned();
    (lab, run)
}

/// An order for an answer of `length` tokens to `input`.
fn order(input: &str, length: u32) -> TryOutOptions {
    TryOutOptions {
        settings: TryOutSettings {
            length,
            ..TryOutSettings::default()
        },
        ..TryOutOptions::input(input)
    }
}

/// Every piece of the answer of `job` from now on, and how it ended.
fn answer(job: &JobHandle) -> (Vec<TryOutOutput>, JobEnd) {
    let mut pieces = Vec::new();
    let end = job.wait_with(&mut |message| match message {
        JobMessage::Output(piece) => pieces.push(piece.clone()),
        other => panic!("unexpected: {other:?}"),
    });
    (pieces, end)
}

/// Waits for the first token of the answer of `job`.
fn first_token(job: &JobHandle) {
    match job.next(Duration::from_secs(20)) {
        Some(JobMessage::Output(TryOutOutput::Token { index: 0, .. })) => {}
        other => panic!("{other:?}"),
    }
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

/// The answer comes token by token with its texts, then its end; the project stays as it
/// was, to the byte.
pub(super) fn passes_the_answer_on() {
    let (lab, run) = trained("try-good", "weights");
    let core = lab.core("try-good");
    let before = files(&lab.project.folder);
    let model = core.try_out_model(&lab.project, &run).unwrap();
    let steps: Vec<u64> = model.checkpoints.iter().map(|one| one.step).collect();
    assert_eq!(steps, [10, 20, 30]);
    assert_eq!((model.input, model.context), (TryOutInput::Text, 16));
    assert!(model.classes.is_empty());
    // The fake worker repeats the input: "Hä" has three bytes.
    let job = core.try_out(&lab.project, &run, &order("Hä", 5)).unwrap();
    let (pieces, end) = answer(&job);
    assert_eq!(end, JobEnd::Finished);
    let mut texts = Vec::new();
    for (place, piece) in (0_u32..).zip(&pieces[..5]) {
        let TryOutOutput::Token { index, text, .. } = piece else {
            panic!("{piece:?}");
        };
        assert_eq!(*index, place);
        texts.push(text.as_str());
    }
    assert_eq!(texts, ["H", "", "ä", "H", ""]);
    assert_eq!(
        pieces[5..],
        [TryOutOutput::End {
            reason: TryOutReason::Length,
        }]
    );
    let job = core
        .try_out(&lab.project, &run, &TryOutOptions::input("a"))
        .unwrap();
    let (pieces, end) = answer(&job);
    assert_eq!((pieces.len(), end), (65, JobEnd::Finished));
    assert_eq!(files(&lab.project.folder), before);
    assert_eq!(
        core.runs(&lab.project).unwrap()[0].state,
        RunState::Finished
    );
}

/// A worker that breaks the protocol, fails, crashes or falls silent ends the job with a
/// code, and what came before it stays.
pub(super) fn ends_a_worker_that_breaks_the_rules() {
    let (lab, run) = trained("try-rules", "weights");
    let before = files(&lab.project.folder);
    for (mode, pieces, code, detail) in [
        ("try-skip", 0, "EL-CORE-011", "the token 1"),
        ("try-too-many", 2, "EL-CORE-011", "the token 2"),
        ("try-unknown-id", 0, "EL-CORE-011", "256 of 256"),
        ("try-classes-late", 1, "EL-CORE-011", "after tokens"),
        ("try-early-end", 1, "EL-CORE-011", "after 1 of 2 tokens"),
        ("try-unasked-stop", 0, "EL-CORE-011", "nobody asked"),
        ("try-other-answer", 0, "EL-CORE-011", "does not belong"),
        ("try-garbage", 1, "EL-CORE-011", "not a line"),
        ("try-crash", 1, "EL-CORE-013", "fake worker gave up"),
        ("try-failure", 0, "EL-WORKER-021", "no answer"),
        ("silent", 0, "EL-CORE-013", ""),
    ] {
        let core = lab.core_with(mode, |config| {
            config.times.greeting = PATIENT;
            config.times.silence = PATIENT;
            config.times.exit = PATIENT;
        });
        let job = core.try_out(&lab.project, &run, &order("ab", 2)).unwrap();
        let (passed, end) = answer(&job);
        let message = failed_with(&end, code);
        assert!(message.contains(detail), "{mode}: {message}");
        assert_eq!(passed.len(), pieces, "{mode}: {passed:?}");
    }
    let core = lab.core_with("try-silent", |config| {
        config.times.silence = Duration::from_secs(1);
    });
    let job = core.try_out(&lab.project, &run, &order("ab", 2)).unwrap();
    let (passed, end) = answer(&job);
    let message = failed_with(&end, "EL-CORE-012");
    assert!(message.contains("reported nothing"), "{message}");
    assert!(passed.is_empty());
    assert_eq!(files(&lab.project.folder), before);
}

/// Two answers at a time, each cancelled in the middle: by a worker that stops and by one
/// that ignores it.
pub(super) fn stops_in_the_middle() {
    let (lab, run) = trained("try-cancel", "weights");
    let before = files(&lab.project.folder);
    for mode in ["try-until-cancel", "try-deaf"] {
        let core = lab.core_with(mode, |config| {
            config.times.cancel = Duration::from_secs(1);
        });
        let start = || core.try_out(&lab.project, &run, &order("ab", 9)).unwrap();
        let (left, right) = (start(), start());
        first_token(&left);
        first_token(&right);
        for job in [&left, &right] {
            let asked = Instant::now();
            job.cancel();
            assert_eq!(answer(job), (Vec::new(), JobEnd::Cancelled), "{mode}");
            assert!(
                asked.elapsed() < Duration::from_secs(10),
                "{mode}: {:?}",
                asked.elapsed()
            );
        }
    }
    assert_eq!(files(&lab.project.folder), before);
}

/// What can be said about an order without computing is said before a worker starts: the
/// core of this scenario has none.
pub(super) fn refuses_before_a_worker_starts() {
    let (lab, run) = trained("try-refused", "weights");
    let without = |lab: &Lab| lab.core_with("good", |config| config.worker = no_worker());
    let core = without(&lab);
    let code = |core: &Core, lab: &Lab, run: &str, options: &TryOutOptions| {
        let error = core.try_out(&lab.project, run, options).unwrap_err();
        (error.code().to_owned(), error.to_string())
    };
    let refused = |options: &TryOutOptions| code(&core, &lab, &run, options);
    assert_eq!(refused(&order("", 2)).0, "EL-CORE-141");
    let (long, text) = refused(&order(&"a".repeat(17), 2));
    assert_eq!(long, "EL-CORE-143");
    assert!(text.contains("17") && text.contains("16"), "{text}");
    let at = |checkpoint: &str| TryOutOptions {
        checkpoint: Some(checkpoint.to_owned()),
        ..order("ab", 2)
    };
    let (none, text) = refused(&at("15"));
    assert_eq!(none, "EL-CORE-144");
    assert!(
        text.contains("checkpoints/part1/step30.safetensors"),
        "{text}"
    );
    assert_eq!(refused(&order("ab", 0)).0, "EL-CORE-146");
    // An order without a fault gets as far as the worker, which is not there.
    let job = core.try_out(&lab.project, &run, &at("20")).unwrap();
    let (pieces, end) = answer(&job);
    failed_with(&end, "EL-CORE-009");
    assert!(pieces.is_empty());
    // A checkpoint that is not the file the log records any more.
    let damaged = lab
        .run_path(&run)
        .join("checkpoints/part1/step10.safetensors");
    let mut bytes = fs::read(&damaged).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&damaged, &bytes).unwrap();
    let (changed, text) = refused(&at("10"));
    assert!(changed.starts_with("EL-IR-"), "{changed}: {text}");
    // The other checkpoints are still tried out.
    assert!(core.try_out(&lab.project, &run, &at("20")).is_ok());
    // Checkpoints of another graph, with an adapter the run never trained, and one that is no
    // weight file.
    for (mode, expected) in [
        ("foreign-weights", "EL-CORE-145"),
        ("adapter-weights", "EL-CORE-145"),
        ("good", "EL-WEIGHTS-"),
    ] {
        let (lab, run) = trained("try-other", mode);
        let core = without(&lab);
        let (found, text) = code(&core, &lab, &run, &order("ab", 2));
        assert!(found.starts_with(expected), "{mode}: {found}: {text}");
    }
    // A run stopped before its first step has no checkpoint.
    let training = lab.core("weights");
    let stopped = lab.start(&training, Some(0));
    assert_eq!(finish(&stopped).1, JobEnd::Cancelled);
    let (none, text) = code(&core, &lab, stopped.run_id(), &order("ab", 2));
    assert_eq!(none, "EL-CORE-144");
    assert!(text.contains("no checkpoint yet"), "{text}");
}
