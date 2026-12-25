//! A run in the free profile starts and goes on only after the user confirmed it in a
//! dialog that was shown, with the pointer or the keyboard; refusing starts nothing.

mod common;
mod train_support;

use common::press;
use easylabs_gui::areas::{ConsentSubject, TrainAbilities};
use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use train_support::{Setup, TestSource, interrupted, lab, standard};

fn free() -> Setup {
    Setup {
        profile: SafetyProfile::Free,
        ..Setup::default()
    }
}

#[test]
fn a_free_run_waits_for_the_yes_in_the_dialog_given_with_the_pointer() {
    let mut lab = lab("train-free-click", free(), standard);
    lab.click("Start training");
    lab.expect("Train without limits?");
    assert!(
        lab.calls().starts.is_empty(),
        "nothing starts before the answer"
    );

    lab.click("No, do not start");
    assert!(!lab.shows("Train without limits?"));
    assert!(lab.calls().starts.is_empty());

    lab.click("Start training");
    lab.click("Yes, train without limits");
    let calls = lab.calls();
    assert_eq!(calls.starts.len(), 1);
    let consent = calls.starts[0]
        .1
        .as_ref()
        .expect("the run carries the consent");
    assert_eq!(consent.project(), lab.folder.as_path());
    assert!(
        matches!(consent.subject(), ConsentSubject::NewRun(recipe) if **recipe == calls.starts[0].0)
    );
}

#[test]
fn the_keyboard_refuses_first_and_confirms_only_on_purpose() {
    let mut lab = lab("train-free-keys", free(), standard);
    press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    lab.expect("Train without limits?");
    // The focus starts on the careful answer: Enter refuses.
    press(&mut lab.harness, Modifiers::NONE, Key::Enter);
    assert!(!lab.shows("Train without limits?"));
    assert!(lab.calls().starts.is_empty());

    // Escape refuses too.
    press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    press(&mut lab.harness, Modifiers::NONE, Key::Escape);
    assert!(!lab.shows("Train without limits?"));
    assert!(lab.calls().starts.is_empty());

    // Tab to the yes, then Enter.
    press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    press(&mut lab.harness, Modifiers::NONE, Key::Tab);
    press(&mut lab.harness, Modifiers::NONE, Key::Enter);
    assert_eq!(lab.calls().starts.len(), 1);
    assert!(lab.calls().starts[0].1.is_some());
}

/// The answer gives the keyboard back to the button that asked. A key still held down from the
/// answer does not press that button again.
#[test]
fn after_the_answer_the_button_that_asked_has_the_keyboard_and_asks_nothing_by_itself() {
    let mut lab = lab("train-free-back", free(), standard);
    let start = "Start training";
    lab.harness
        .get_by_role_and_label(Role::Button, start)
        .focus();
    lab.harness.run();
    press(&mut lab.harness, Modifiers::NONE, Key::Enter);
    lab.expect("Train without limits?");
    for _ in 0..4 {
        lab.harness.key_down(Key::Enter);
        lab.harness.run();
        assert!(!lab.shows("Train without limits?"), "Enter refused");
    }
    lab.harness.key_up(Key::Enter);
    lab.harness.run();
    assert!(!lab.shows("Train without limits?"));
    assert!(lab.calls().starts.is_empty());
    let button = lab.harness.get_by_role_and_label(Role::Button, start);
    assert!(button.is_focused(), "the button has the keyboard again");
}

/// Whoever reads with large text sees both answers, on a small notebook and in the smallest
/// window: the explanation scrolls, not the buttons.
#[test]
fn the_answers_stay_in_view_with_the_largest_text() {
    let setup = Setup {
        language: Language::De,
        look: Some(Box::new(|settings| {
            settings.appearance.text_size_percent = 200;
        })),
        ..free()
    };
    let mut lab = lab("train-free-large-text", setup, standard);
    press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    lab.expect("Ohne Grenzen trainieren?");
    for size in [vec2(1366.0, 768.0), vec2(683.0, 384.0), vec2(480.0, 360.0)] {
        lab.harness.set_size(size);
        lab.harness.run_steps(4);
        let window = lab.harness.ctx.content_rect();
        for answer in ["Nein, nicht starten", "Ja, ohne Grenzen trainieren"] {
            let button = lab
                .harness
                .get_by_role_and_label(Role::Button, answer)
                .rect();
            assert!(
                window.contains_rect(button),
                "{size:?}: {answer} at {button:?}"
            );
        }
    }
}

#[test]
fn continuing_a_free_run_asks_again() {
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab("train-free-resume", free(), move |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(10))
    });
    lab.click("Continue run-old");
    lab.expect("Train without limits?");
    lab.expect("continuing the run run-old");
    assert!(lab.calls().resumes.is_empty());
    lab.click("Yes, train without limits");
    let calls = lab.calls();
    assert_eq!(calls.resumes.len(), 1);
    let consent = calls.resumes[0]
        .1
        .as_ref()
        .expect("the resume carries the consent");
    assert!(matches!(consent.subject(), ConsentSubject::Resume(run) if run.as_str() == "run-old"));
}

#[test]
fn without_a_way_to_pass_the_consent_a_free_run_does_not_go_on() {
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab("train-free-unavailable", free(), move |core, recipe| {
        TestSource::new(core, recipe)
            .with_abilities(TrainAbilities {
                read_recipes: true,
                all_phases: true,
                resume_with_consent: false,
            })
            .with_run(entry, log, Some(10))
    });
    assert!(!lab.shows("Continue run-old"), "no button that cannot work");
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .click();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Continuing a run in the profile “Free” is not available yet");
    press(&mut lab.harness, Modifiers::NONE, Key::Escape);
    assert!(lab.calls().resumes.is_empty());
}

#[test]
fn a_value_over_a_limit_names_the_profile_that_allows_it_or_a_smaller_value() {
    // "Learning" allows 2,000 steps, "Standard" ten million; the project asks for "Standard".
    for (test, steps, way) in [
        (
            "limit-helps",
            3_000,
            "The profile “Standard” allows more here. Click the name of the project at the top, \
             then “Change limits…”",
        ),
        (
            "limit-smaller",
            20_000_000,
            "No profile you can choose for this project allows more. Enter a smaller value.",
        ),
    ] {
        let setup = Setup {
            steps,
            ..Setup::default()
        };
        let mut lab = lab(test, setup, standard);
        press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
        assert!(lab.calls().starts.is_empty(), "{steps} steps are refused");
        lab.expect(way);
    }
}

#[test]
fn the_approval_is_not_changed_while_a_run_goes_on() {
    let change = |lab: &train_support::Lab| {
        lab.harness
            .get_by_role_and_label(Role::Button, "Change limits…")
            .accesskit_node()
            .is_disabled()
    };
    let expert = Setup {
        expert: true,
        ..Setup::default()
    };
    let mut lab = lab("approval-run", expert, standard);
    assert!(!change(&lab), "without a run it can be changed");
    lab.click("Start training");
    lab.send(0, vec![train_support::started("run-1", 0)]);
    assert!(change(&lab), "a run goes on");
    let about = lab
        .harness
        .get_by_role_and_label(Role::Button, "Change limits…")
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned();
    assert!(about.contains("once it has ended"), "{about}");
}

/// The simple view has the way in the menu of the project, and it says why it has to wait.
#[test]
fn the_menu_of_the_project_says_why_its_limits_stay_while_a_run_goes_on() {
    let mut lab = lab("limits-run-menu", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![train_support::started("run-1", 0)]);
    common::choose_in_project_menu(&mut lab.harness, "Change limits…");
    lab.expect("Change limits…: A run goes on. You can change the limits once it has ended.");
    assert!(!lab.shows("Change the limits?"), "nothing is asked");
}

/// A value over a limit stops the person: only then the simple view shows the limits at the
/// bottom of the window, with the button that changes them, until they go to another area.
#[test]
fn the_bottom_of_the_window_shows_the_limits_where_one_is_in_the_way() {
    let at_the_bottom = |lab: &train_support::Lab| {
        let button = lab
            .harness
            .query_by_role_and_label(Role::Button, "Change limits…");
        button.is_some() && lab.shows("Limits: Learning")
    };
    let fine = lab("limits-fine", Setup::default(), standard);
    assert!(!at_the_bottom(&fine), "nothing is in the way");

    let too_many = Setup {
        steps: 3_000,
        ..Setup::default()
    };
    let mut lab = lab("limits-in-the-way", too_many, standard);
    assert!(at_the_bottom(&lab));
    press(&mut lab.harness, Modifiers::CTRL, Key::Num5);
    assert!(!at_the_bottom(&lab), "no limit is in the way there");
    press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    lab.click("Change limits…");
    lab.expect("Change the limits?");
}
