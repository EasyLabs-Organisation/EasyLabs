//! `FakeCore`: "Try it" answers through a job as the clock moves, refuses what the core
//! refuses, and gives the same answer for the same question.

mod common;

use common::fake::{fake, new_project, recipe, text};
use easylabs_i18n::{LANGUAGES, Translator};
use easylabs_workbench::{
    Core, CoreFailure, CoreMethod, FakeCore, FakeTryOut, JobEnd, JobFeed, JobKind, JobMessage,
    ManualClock, ProjectInfo, RunId, TaskContext, TryOutCheckpoint, TryOutInput, TryOutModel,
    TryOutOutput, TryOutReason, TryOutRequest, TryOutSettings,
};
use std::sync::Arc;

fn characters(known: &str) -> TryOutInput {
    TryOutInput::Characters {
        known: known.chars().map(String::from).collect(),
    }
}

fn model(run: &str, input: TryOutInput) -> TryOutModel {
    TryOutModel {
        run: RunId::new(run),
        checkpoints: [2, 4]
            .map(|step| TryOutCheckpoint {
                name: format!("checkpoints/part1/step{step}.safetensors"),
                step,
            })
            .to_vec(),
        input,
        context: 8,
        classes: Vec::new(),
        examples: Vec::new(),
    }
}

fn request(run: &str, prompt: &str) -> TryOutRequest {
    TryOutRequest {
        run: RunId::new(run),
        checkpoint: None,
        prompt: prompt.to_owned(),
        settings: TryOutSettings {
            length: 3,
            ..TryOutSettings::default()
        },
    }
}

/// The fake core with an open project and `models` to try out, a piece every 10 ms.
fn core(models: Vec<TryOutModel>) -> (Arc<ManualClock>, FakeCore, ProjectInfo) {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    core.fake_try_out(|try_out| {
        *try_out = FakeTryOut {
            models: Some(models),
            pace_ms: 10,
            ..FakeTryOut::default()
        }
    });
    (clock, core, project)
}

/// Everything the job behind `feed` still sends.
fn rest(core: &FakeCore, clock: &ManualClock, feed: &JobFeed) -> Vec<JobMessage> {
    clock.advance(1_000_000);
    core.pump();
    feed.poll()
}

fn answered(messages: &[JobMessage]) -> String {
    messages
        .iter()
        .filter_map(|message| match message {
            JobMessage::Output(TryOutOutput::Token { text, .. }) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn try_it_answers_through_a_job() {
    let (clock, core, project) = core(vec![model("run-1", TryOutInput::Text)]);
    let ticket = core.try_out(&project, &request("run-1", "Hello")).unwrap();
    let active = core.active_jobs();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].kind, JobKind::TryOut);
    // The answer comes piece by piece.
    core.pump();
    assert!(ticket.feed.poll().is_empty());
    clock.advance(10);
    core.pump();
    let first = ticket.feed.poll();
    let [
        JobMessage::Output(TryOutOutput::Token {
            index: 0,
            text,
            chosen,
            best,
        }),
    ] = first.as_slice()
    else {
        panic!("not one token: {first:?}");
    };
    assert_eq!(text, &chosen.name.en);
    assert_eq!(&best[0], chosen, "without a temperature the likeliest");
    assert!(
        best.windows(2)
            .all(|pair| pair[0].probability >= pair[1].probability)
    );
    let rest = rest(&core, &clock, &ticket.feed);
    assert_eq!(
        rest[2..],
        [
            JobMessage::Output(TryOutOutput::End {
                reason: TryOutReason::Length,
            }),
            JobMessage::Ended(JobEnd::Finished),
        ]
    );
    assert!(core.active_jobs().is_empty());
}

#[test]
fn a_run_and_an_answer_are_told_apart() {
    let (_clock, core, project) = core(vec![model("run-1", TryOutInput::Text)]);
    core.start_run(&project, &recipe(), false).unwrap();
    core.try_out(&project, &request("run-1", "a")).unwrap();
    let kinds: Vec<JobKind> = core.active_jobs().iter().map(|job| job.kind).collect();
    assert_eq!(kinds, [JobKind::Run, JobKind::TryOut]);
}

#[test]
fn the_same_question_has_the_same_answer_and_another_checkpoint_another() {
    let (clock, core, project) = core(vec![model("run-1", characters("abcdefgh"))]);
    let ask = |request: &TryOutRequest| {
        let ticket = core.try_out(&project, request).unwrap();
        answered(&rest(&core, &clock, &ticket.feed))
    };
    let mut last = request("run-1", "abc");
    last.settings.length = 8;
    let first = TryOutRequest {
        checkpoint: Some("checkpoints/part1/step2.safetensors".to_owned()),
        ..last.clone()
    };
    assert_eq!(ask(&last), ask(&last));
    assert_ne!(ask(&last), ask(&first));
    let drawn = |seed: u64| TryOutRequest {
        settings: TryOutSettings {
            temperature: 1.0,
            length: 8,
            seed,
            ..TryOutSettings::default()
        },
        ..last.clone()
    };
    assert_eq!(ask(&drawn(1)), ask(&drawn(1)));
    assert_ne!(ask(&drawn(1)), ask(&drawn(2)));
}

#[test]
fn classes_come_all_at_once_with_their_probabilities() {
    let mut classes = model("run-1", characters("abc"));
    classes.classes = vec![text("no", "nein"), text("yes", "ja")];
    let (clock, core, project) = core(vec![classes]);
    let ticket = core.try_out(&project, &request("run-1", "ab")).unwrap();
    let messages = rest(&core, &clock, &ticket.feed);
    let [
        JobMessage::Output(TryOutOutput::Classes { count: 2, best }),
        JobMessage::Output(TryOutOutput::End {
            reason: TryOutReason::Answered,
        }),
        JobMessage::Ended(JobEnd::Finished),
    ] = messages.as_slice()
    else {
        panic!("not the classes: {messages:?}");
    };
    let sum: f64 = best.iter().map(|chance| chance.probability).sum();
    assert!((sum - 1.0).abs() < 1e-9, "{sum}");
    assert!(best.iter().any(|chance| chance.name.de == "ja"));
}

#[test]
fn what_the_core_refuses_is_refused_with_its_code_and_starts_no_job() {
    let mut untrained = model("run-4", TryOutInput::Text);
    untrained.checkpoints.clear();
    let names = TryOutInput::Names {
        known: vec!["up".to_owned(), "down".to_owned()],
    };
    let (_clock, core, project) = core(vec![
        model("run-1", characters("ab")),
        model("run-2", names),
        model("run-3", TryOutInput::Numbers { count: 5 }),
        untrained,
    ]);
    let mut cold = request("run-1", "ab");
    cold.settings.length = 0;
    let mut elsewhere = request("run-1", "ab");
    elsewhere.checkpoint = Some("step9".to_owned());
    for (request, code) in [
        (request("run-1", ""), "EL-CORE-141"),
        (request("run-2", "  "), "EL-CORE-141"),
        (request("run-1", "abc"), "EL-CORE-142"),
        (request("run-2", "up left"), "EL-CORE-142"),
        (request("run-3", "1 5"), "EL-CORE-142"),
        (request("run-1", "ababababa"), "EL-CORE-143"),
        (request("run-4", "a"), "EL-CORE-144"),
        (elsewhere, "EL-CORE-144"),
        (cold, "EL-CORE-146"),
        (request("run-9", "ab"), "EL-WB-101"),
    ] {
        let failure = core.try_out(&project, &request).unwrap_err();
        assert_eq!(failure.code, code, "{request:?}: {failure}");
        for language in LANGUAGES {
            let translator = Translator::builtin(language).unwrap();
            assert!(
                translator.explained_codes().any(|known| known == code),
                "{language:?}: {code}"
            );
        }
    }
    assert!(core.active_jobs().is_empty());
    assert_eq!(core.fake_try_out(|try_out| try_out.asked.len()), 10);
    assert_eq!(core.calls(CoreMethod::TryOut), 10);
}

#[test]
fn an_answer_can_be_cancelled_and_can_fail_in_the_middle() {
    let (clock, core, project) = core(vec![model("run-1", TryOutInput::Text)]);
    let ticket = core.try_out(&project, &request("run-1", "a")).unwrap();
    clock.advance(10);
    core.pump();
    core.cancel_job(ticket.job).unwrap();
    let messages = ticket.feed.poll();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(messages[1], JobMessage::Ended(JobEnd::Cancelled));
    assert!(core.active_jobs().is_empty());

    let failed = JobMessage::Ended(JobEnd::Failed(CoreFailure::other(
        "EL-CORE-012",
        "the worker ended",
    )));
    let script = vec![(0, common::fake::token("a")), (10, failed.clone())];
    core.fake_try_out(|try_out| try_out.script = Some(script));
    let ticket = core.try_out(&project, &request("run-1", "a")).unwrap();
    let messages = rest(&core, &clock, &ticket.feed);
    assert_eq!(messages, [common::fake::token("a"), failed]);
}

#[test]
fn the_model_of_a_run_is_described() {
    let (_clock, core, project) = core(vec![model("run-1", TryOutInput::Text)]);
    let task = TaskContext::detached();
    let known = core
        .try_out_model(&project, &RunId::new("run-1"), &task)
        .unwrap();
    assert_eq!(known, model("run-1", TryOutInput::Text));
    let failure = core
        .try_out_model(&project, &RunId::new("run-2"), &task)
        .unwrap_err();
    assert_eq!(failure.code, "EL-WB-101");
}
