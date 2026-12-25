//! A model that has just been trained answers once by itself, below the curve of its run: only
//! after a run that finished, never in the free profile and never beside the next training. What
//! cannot be asked leaves no trace.

mod common;
mod train_support;
mod try_out_support;

use common::{press, wait_until_idle};
use easylabs_ir::{Event, SafetyProfile};
use easylabs_workbench::{
    CoreFailure, FakeTryOut, JobEnd, JobMessage, RunId, TryOutChance, TryOutExample, TryOutInput,
    TryOutModel, TryOutOutput, TryOutRequest, TryOutSettings,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use train_support::{Lab, Setup, checkpoint, lab, standard, started, step};
use try_out_support::{classes, letters, offering, text};

const WAITING: &str = "Your model is answering for the first time…";
const TITLE: &str = "This is what your model writes now:";
const SAID: &str = "Your model has answered for the first time.";

/// The area Train in `profile`, beside a core that lets models be tried out as `try_out` says.
fn train_in(test: &str, profile: SafetyProfile, try_out: FakeTryOut) -> Lab {
    let setup = Setup {
        profile,
        core: Some(Box::new(move |builder| builder.fake_try_out(try_out))),
        ..Setup::default()
    };
    lab(test, setup, standard)
}

/// The same in the profile a new project has.
fn train(test: &str, try_out: FakeTryOut) -> Lab {
    train_in(test, SafetyProfile::Learning, try_out)
}

/// Lets the run of job `index`, which has started, do two steps with a checkpoint and end with
/// `last` and `end`.
fn end_run(lab: &mut Lab, index: usize, last: Event, end: JobEnd) {
    let run = format!("run-{}", index + 1);
    lab.send(
        index,
        vec![
            started(&run, 0),
            step(1, 2.0),
            step(2, 1.0),
            checkpoint(2),
            JobMessage::Event(last),
            JobMessage::Ended(end),
        ],
    );
    wait_until_idle(&mut lab.harness);
}

/// Starts run number `index` and lets it finish.
fn finish_run(lab: &mut Lab, index: usize) {
    lab.click("Start training");
    let last = Event::Finished { step: 2, loss: 1.0 };
    end_run(lab, index, last, JobEnd::Finished);
}

/// What the models were asked so far.
fn asked(lab: &Lab) -> Vec<TryOutRequest> {
    lab.source
        .core
        .fake_try_out(|try_out| try_out.asked.clone())
}

/// Lets everything arrive that the core has sent by now.
fn arrive(lab: &mut Lab) {
    lab.source.core.pump();
    wait_until_idle(&mut lab.harness);
}

/// A token or a class called `name`.
fn chance(name: &str) -> TryOutChance {
    TryOutChance {
        id: 0,
        name: text(name, name),
        probability: 0.5,
    }
}

/// An answer made of `outputs`, all of them at once.
fn script(outputs: Vec<TryOutOutput>) -> Option<Vec<(u64, JobMessage)>> {
    let outputs = outputs.into_iter().map(JobMessage::Output);
    let messages = outputs.chain([JobMessage::Ended(JobEnd::Finished)]);
    Some(messages.map(|message| (0, message)).collect())
}

#[test]
fn a_model_answers_once_by_itself_when_its_run_has_finished() {
    let models = vec![letters("run-1")];
    let mut lab = train("first-answer", offering(models));
    lab.click("Start training");
    assert!(!lab.shows(WAITING), "the run only begins");
    let last = Event::Finished { step: 2, loss: 1.0 };
    end_run(&mut lab, 0, last, JobEnd::Finished);
    lab.expect(WAITING);
    assert!(!lab.shows(TITLE) && !lab.shows(SAID));

    let question = TryOutRequest {
        run: RunId::new("run-1"),
        checkpoint: Some("checkpoints/part1/step4.safetensors".to_owned()),
        prompt: "abc".to_owned(),
        settings: TryOutSettings::default(),
    };
    assert_eq!(asked(&lab), std::slice::from_ref(&question));

    lab.clock.advance(60_000);
    arrive(&mut lab);
    lab.expect(TITLE);
    lab.expect(SAID);
    assert!(!lab.shows(WAITING));
    // One letter per token, right behind the input.
    let length = "abc".len() + TryOutSettings::default().length as usize;
    let mut lines = lab.harness.query_all_by_label_contains("abc");
    assert!(
        lines.any(|line| {
            let text = line.accesskit_node().value().unwrap_or_default();
            text.starts_with("abc") && text.len() == length
        }),
        "the input and the whole answer stand in one line"
    );
    assert_eq!(asked(&lab), [question], "it is asked once");
}

/// A model that learned lines writes lines. They stand below each other, and what comes below
/// the answer does not move while it arrives.
#[test]
fn an_answer_of_several_lines_is_shown_line_by_line_in_a_place_kept_for_it() {
    let pieces = [
        " lacht am Fenster.\nDer",
        " alte Mann mag den Hund.\n",
        "Die Maus sieht einen",
    ];
    let token = |(index, piece): (u32, &str)| TryOutOutput::Token {
        index,
        text: piece.to_owned(),
        chosen: chance(piece),
        best: vec![chance(piece)],
    };
    let try_out = FakeTryOut {
        script: script((0..).zip(pieces).map(token).collect()),
        ..offering(vec![TryOutModel {
            input: TryOutInput::Text,
            context: 32,
            examples: vec![TryOutExample {
                input: "Die Katze".to_owned(),
                answer: None,
            }],
            ..letters("run-1")
        }])
    };
    let mut lab = train("first-answer-lines", try_out);
    finish_run(&mut lab, 0);
    lab.expect(WAITING);
    let below = |lab: &Lab| {
        let mut about = lab
            .harness
            .query_all_by_label_contains("The loss says how far");
        about.next().expect("what explains the curve").rect().top()
    };
    let before = below(&lab);

    arrive(&mut lab);
    let top = |line: &str| {
        let line = lab.harness.get_by_role_and_label(Role::Label, line);
        line.rect().top()
    };
    let first = top("Die Katze lacht am Fenster.");
    let second = top("Der alte Mann mag den Hund. …");
    assert!(first < second, "{first} and {second}");
    // The answer ends inside a line where its length is reached; that line says nothing.
    assert!(!lab.shows("Die Maus"));
    let after = below(&lab);
    assert!(
        second < after,
        "the answer stands above what explains the curve"
    );
    assert!((after - before).abs() < 2.0, "{before} became {after}");
}

#[test]
fn a_model_of_classes_says_its_likeliest_one_and_what_is_right() {
    let outputs = vec![TryOutOutput::Classes {
        count: 2,
        best: vec![chance("no"), chance("yes")],
    }];
    let try_out = FakeTryOut {
        script: script(outputs),
        ..offering(vec![classes("run-1")])
    };
    let mut lab = train("first-answer-classes", try_out);
    finish_run(&mut lab, 0);
    arrive(&mut lab);
    lab.expect("Input: abba · answer of your model: no · the right one: yes");
    assert!(!lab.shows(TITLE), "a class is nothing the model writes");
}

#[test]
fn a_run_that_did_not_finish_asks_its_model_nothing() {
    let failure = CoreFailure::other("EL-ENG-001", "it broke");
    let failed = Event::Failed {
        step: 2,
        code: failure.code.clone(),
        message: failure.message.clone(),
    };
    for (test, last, end) in [
        (
            "first-answer-paused",
            Event::Cancelled { step: 2 },
            JobEnd::Cancelled,
        ),
        ("first-answer-failed", failed, JobEnd::Failed(failure)),
    ] {
        let mut lab = train(test, offering(vec![letters("run-1")]));
        lab.click("Start training");
        end_run(&mut lab, 0, last, end);
        assert!(asked(&lab).is_empty(), "{test}");
        assert!(!lab.shows(WAITING), "{test}");
    }
}

/// In the free profile nothing computes that the person did not say yes to.
#[test]
fn in_the_free_profile_no_model_answers_by_itself() {
    let try_out = offering(vec![letters("run-1")]);
    let mut lab = train_in("first-answer-free", SafetyProfile::Free, try_out);
    lab.click("Start training");
    lab.click("Yes, train without limits");
    let last = Event::Finished { step: 2, loss: 1.0 };
    end_run(&mut lab, 0, last, JobEnd::Finished);
    lab.expect("Run run-1 finished after 2 steps.");
    assert!(asked(&lab).is_empty());
    assert!(!lab.shows(WAITING));
}

#[test]
fn the_next_run_has_the_computer_for_itself() {
    let models = vec![letters("run-1"), letters("run-2")];
    let mut lab = train("first-answer-next", offering(models));
    finish_run(&mut lab, 0);
    lab.expect(WAITING);
    assert_eq!(lab.source.core.running_jobs(), 1, "the model answers");

    lab.click("Start training");
    assert_eq!(lab.source.core.running_jobs(), 0, "it was stopped");
    assert!(!lab.shows(WAITING));

    let last = Event::Finished { step: 2, loss: 1.0 };
    end_run(&mut lab, 1, last, JobEnd::Finished);
    lab.expect(WAITING);
    let runs: Vec<String> = asked(&lab)
        .iter()
        .map(|question| question.run.to_string())
        .collect();
    assert_eq!(runs, ["run-1", "run-2"]);
}

/// Opens "Try it" with its key.
fn open_try_it(lab: &mut Lab) {
    press(&mut lab.harness, Modifiers::CTRL, Key::T);
    assert!(lab.harness.state().state().try_out_open);
}

/// Whoever opens "Try it" asks the model themselves. Two answers at a time would only keep each
/// other waiting, so the one nobody asked for goes.
#[test]
fn opening_try_it_ends_an_answer_that_is_under_way() {
    let mut lab = train("first-answer-opened", offering(vec![letters("run-1")]));
    finish_run(&mut lab, 0);
    lab.expect(WAITING);
    assert_eq!(lab.source.core.running_jobs(), 1, "the model answers");

    open_try_it(&mut lab);
    assert_eq!(lab.source.core.running_jobs(), 0, "it was stopped");
    assert!(!lab.shows(WAITING));
    lab.clock.advance(60_000);
    arrive(&mut lab);
    assert!(!lab.shows(TITLE) && !lab.shows(SAID));
}

#[test]
fn an_answer_that_is_there_stays_when_try_it_opens() {
    let mut lab = train("first-answer-stays", offering(vec![letters("run-1")]));
    finish_run(&mut lab, 0);
    lab.clock.advance(60_000);
    arrive(&mut lab);
    lab.expect(TITLE);
    open_try_it(&mut lab);
    lab.expect(TITLE);
}

/// The window can be open since before the run ended: then nobody opens it, and the answer goes
/// on. The button of the run still takes the person to it.
#[test]
fn beside_an_open_try_it_the_answer_goes_on_until_somebody_comes_for_the_model() {
    let mut lab = train("first-answer-beside", offering(vec![letters("run-1")]));
    lab.click("Start training");
    open_try_it(&mut lab);
    let last = Event::Finished { step: 2, loss: 1.0 };
    end_run(&mut lab, 0, last, JobEnd::Finished);
    lab.expect(WAITING);
    assert_eq!(lab.source.core.running_jobs(), 1, "the model answers");

    // The header has a button of the same name; the one of the run is below it. The window may
    // lie over it, so the pointer is of no use here.
    let buttons = lab
        .harness
        .get_all_by_role_and_label(Role::Button, "Try it");
    let of_the_run = buttons.max_by(|one, other| one.rect().top().total_cmp(&other.rect().top()));
    of_the_run
        .expect("the run has the button")
        .click_accesskit();
    wait_until_idle(&mut lab.harness);
    assert!(!lab.shows(WAITING));
    assert_eq!(lab.source.core.running_jobs(), 0, "it was stopped");
}

/// Nobody asked for the answer, so a model that cannot give one is no problem to report. The
/// last word stays the one about the run.
#[test]
fn a_model_that_cannot_be_asked_leaves_no_trace() {
    let with = |examples: Vec<TryOutExample>| {
        offering(vec![TryOutModel {
            examples,
            ..letters("run-1")
        }])
    };
    let example = |input: &str| TryOutExample {
        input: input.to_owned(),
        answer: None,
    };
    let bare = TryOutModel {
        checkpoints: Vec::new(),
        ..letters("run-1")
    };
    for (what, try_out, questions) in [
        ("not-offered", FakeTryOut::default(), 0),
        ("no-checkpoint", offering(vec![bare]), 0),
        ("no-example", with(Vec::new()), 0),
        ("too-long", with(vec![example("abcdefabcdef")]), 0),
        ("refused", with(vec![example("xyz")]), 1),
    ] {
        let mut lab = train(&format!("first-answer-{what}"), try_out);
        finish_run(&mut lab, 0);
        assert_eq!(asked(&lab).len(), questions, "{what}");
        assert!(!lab.shows(WAITING) && !lab.shows(TITLE), "{what}");
        assert!(!lab.shows("EL-"), "{what}: no card reports it");
        lab.expect("Run run-1 finished after 2 steps.");
    }
}

/// An example that is longer than the model reads is passed over.
#[test]
fn the_first_example_that_fits_is_asked() {
    let example = |input: &str| TryOutExample {
        input: input.to_owned(),
        answer: None,
    };
    let model = TryOutModel {
        examples: vec![example("abcdefabcdef"), example("fed")],
        ..letters("run-1")
    };
    let mut lab = train("first-answer-fits", offering(vec![model]));
    finish_run(&mut lab, 0);
    assert_eq!(asked(&lab)[0].prompt, "fed");
}

/// Where no curve is in front, "below the curve" would say nothing.
#[test]
fn somebody_in_another_area_finds_the_answer_when_they_come_back() {
    let mut lab = train("first-answer-away", offering(vec![letters("run-1")]));
    finish_run(&mut lab, 0);
    press(&mut lab.harness, Modifiers::CTRL, Key::Num1);
    lab.clock.advance(60_000);
    arrive(&mut lab);
    assert!(!lab.shows(SAID) && !lab.shows(TITLE));

    press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    lab.expect(TITLE);
}
