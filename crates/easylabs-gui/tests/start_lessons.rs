//! The lessons of the area Start: the list with level and state, a whole lesson by pointer
//! and by keyboard alone, tasks checked or ticked off by hand, progress kept over a
//! restart, a damaged progress file, and the language changed while a lesson is open.

mod common;
mod start_support;

use common::{WIDE, fake_core, scratch_folder, services};
use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::kittest::Queryable as _;
use start_support::{
    LESSON_ONE, LESSON_ONE_TITLE, by_hand_file, click, description_of, enabled, english, pointer,
    press_button, press_space, progress_file, shown, shown_containing, start, start_in, start_with,
    step_on, steps_done, with_train, without_data_and_train,
};
use std::time::Duration;

const OPEN_ONE: &str = "Open “Train your first model”";

/// The answers to the question of lesson 1: a wrong one, and below it the right one.
const WRONG: &str = "It trains the model a little more on your input.";
const RIGHT: &str =
    "It lets the trained model continue your input and changes nothing in the model.";

#[test]
fn the_list_shows_every_lesson_with_level_state_and_the_next_one() {
    let scratch = scratch_folder("lessons-list");
    let harness = start(&scratch);
    assert!(shown(&harness, "Lessons · 0 of 6 done"));
    let first = description_of(&harness, LESSON_ONE_TITLE);
    assert!(first.contains("Recommended next"), "{first}");
    assert!(first.contains("Level 1"), "{first}");
    assert!(first.contains("Not started"), "{first}");
    let second = description_of(&harness, "Read the loss curve");
    assert!(second.contains("Level 2"), "{second}");
    assert!(
        second.contains("Locked: first finish “Train your first model”"),
        "{second}"
    );
    assert!(enabled(&harness, OPEN_ONE));
    assert!(!shown_containing(&harness, "not built yet"));
    // What cannot be opened is a line to read without a button, and what goes without saying
    // stands only in the descriptions.
    assert!(shown(&harness, "Lesson 2: Read the loss curve"));
    assert!(!shown(&harness, "Open “Read the loss curve”"));
    for unsaid in ["Recommended next", "Level ", "Not started", "Locked: "] {
        assert!(!shown_containing(&harness, unsaid), "{unsaid}");
    }
}

/// Goes through lesson 1, which is open, by pointer. Every step says where the person stands and
/// nothing beside it: how many steps are done stands in the list of the lessons.
fn lesson_one_by_pointer(harness: &mut egui_kittest::Harness<'static, easylabs_gui::App>) {
    click(harness, OPEN_ONE);
    for (index, step) in LESSON_ONE.into_iter().enumerate() {
        assert!(shown(harness, &format!("Step {} of 10", index + 1)));
        assert!(!shown_containing(harness, "steps done"));
        match step {
            "start" | "train" => {
                if step == "train" {
                    // Train is not built in this window: the task is a preview.
                    assert!(shown(
                        harness,
                        "EasyLabs cannot check this task: Train is not in this version yet. Tick it off by hand to go on; it then counts as ticked off by you, not as checked by EasyLabs."
                    ));
                    assert!(!shown(harness, "Go to Train"));
                } else {
                    assert!(
                        shown_containing(harness, "Tick it off by hand once you have done it")
                            || shown_containing(harness, "once a project is open")
                    );
                }
                click(harness, "Tick off by hand");
                assert!(shown(
                    harness,
                    "Ticked off by hand, not checked by EasyLabs."
                ));
                click(harness, "Next");
            }
            "check" => {
                pointer(harness, Role::RadioButton, RIGHT);
                assert!(shown(harness, "That is right."));
                assert!(shown_containing(harness, "This is called inference"));
                click(harness, "Next");
            }
            "try-it-yourself" => click(harness, "Finish the lesson"),
            _ => click(harness, "Next"),
        }
    }
    assert!(shown(harness, "You finished this lesson."));
}

#[test]
fn a_whole_lesson_by_pointer_unlocks_the_next_ones() {
    let scratch = scratch_folder("lesson-pointer");
    // A window of a version without Data and Train, so the task at Train is a preview.
    english(&scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = start_in(services, None, without_data_and_train(), WIDE);
    lesson_one_by_pointer(&mut harness);
    assert_eq!(steps_done(&scratch), LESSON_ONE.len());
    click(&mut harness, "Back to Start");
    assert!(shown(&harness, "Lessons · 1 of 6 done"));
    let first = description_of(&harness, LESSON_ONE_TITLE);
    assert!(first.contains("Done"), "{first}");
    let second = description_of(&harness, "Read the loss curve");
    assert!(second.contains("Recommended next"), "{second}");
    assert!(enabled(&harness, "Open “Read the loss curve”"));
    // Now that there is a choice, the list says which one comes next.
    assert!(shown(&harness, "Recommended next"));
}

#[test]
fn a_whole_lesson_by_keyboard_alone() {
    let scratch = scratch_folder("lesson-keyboard");
    let mut harness = start(&scratch);
    press_button(&mut harness, OPEN_ONE);
    for step in LESSON_ONE {
        match step {
            "start" | "train" => {
                press_button(&mut harness, "Tick off by hand");
                assert!(shown(
                    &harness,
                    "Ticked off by hand, not checked by EasyLabs."
                ));
                press_button(&mut harness, "Next");
            }
            "check" => {
                press_space(&mut harness, Role::RadioButton, WRONG);
                assert!(shown(&harness, "Not yet. Choose another answer."));
                press_space(&mut harness, Role::RadioButton, RIGHT);
                assert!(shown(&harness, "That is right."));
                let answer = harness.get_by_role_and_label(Role::RadioButton, RIGHT);
                assert!(
                    answer.is_focused(),
                    "the reason above it went away, the keyboard did not"
                );
                press_button(&mut harness, "Next");
            }
            "try-it-yourself" => press_button(&mut harness, "Finish the lesson"),
            _ => press_button(&mut harness, "Next"),
        }
    }
    assert!(shown(&harness, "You finished this lesson."));
    press_button(&mut harness, "Back to Start");
    assert!(shown(&harness, "Lessons · 1 of 6 done"));
}

/// A task passed over stays open: it does not count, and the way on from the last step leads
/// back to it.
#[test]
fn a_step_passed_over_does_not_count_and_the_end_leads_back_to_it() {
    let scratch = scratch_folder("lesson-skip");
    let mut harness = start(&scratch);
    click(&mut harness, OPEN_ONE);
    assert!(!enabled(&harness, "Back"), "nothing stands before step 1");
    click(&mut harness, "Next");
    assert!(!shown(&harness, "Next"), "the task is still open");
    click(&mut harness, "Skip");
    assert!(shown(&harness, "Step 3 of 10"));
    assert_eq!(steps_done(&scratch), 1);
    for _ in 0..7 {
        step_on(&mut harness);
    }
    click(&mut harness, "Finish the lesson");
    assert!(shown(&harness, "Step 10 of 10"));
    assert_eq!(steps_done(&scratch), 7);
    assert!(!shown(&harness, "You finished this lesson."));
    click(&mut harness, "Go to the open step");
    assert!(shown(&harness, "Step 2 of 10"));
}

/// A finished lesson leads on to the one that comes next.
#[test]
fn the_end_of_a_lesson_leads_to_the_next_one() {
    let scratch = scratch_folder("lesson-next");
    english(&scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = start_in(services, None, without_data_and_train(), WIDE);
    lesson_one_by_pointer(&mut harness);
    click(&mut harness, "Next lesson");
    assert!(shown(&harness, "Lesson 2: Read the loss curve"));
    assert!(shown_containing(&harness, "Step 1 of "));
}

/// What a lesson is for stands at its beginning, and "Back" leads there. The steps after it
/// have the room for themselves.
#[test]
fn only_the_first_step_says_what_the_lesson_is_for() {
    let scratch = scratch_folder("lesson-about");
    let mut harness = start(&scratch);
    click(&mut harness, OPEN_ONE);
    let goal = "Train a small model from a template, watch it learn, and try it out.";
    for part in ["About this lesson", goal] {
        assert!(shown(&harness, part), "{part}");
    }
    click(&mut harness, "Next");
    for part in ["About this lesson", goal] {
        assert!(!shown(&harness, part), "{part}");
    }
    click(&mut harness, "Back");
    assert!(shown(&harness, "About this lesson"));
}

/// Whoever reads on does not have to look for the way: at every step it is in the window, also
/// in the smallest one.
#[test]
fn the_way_on_is_in_view_at_every_step() {
    for size in [WIDE, vec2(480.0, 360.0)] {
        let scratch = scratch_folder("lesson-in-view");
        english(&scratch, |_| {});
        let services = services(fake_core(Duration::ZERO), &scratch);
        let mut harness = start_with(services, None, size);
        click(&mut harness, OPEN_ONE);
        for step in LESSON_ONE {
            let on = ["Next", "Skip", "Finish the lesson"]
                .into_iter()
                .find_map(|label| harness.query_by_role_and_label(Role::Button, label))
                .unwrap_or_else(|| panic!("{size:?}, {step}: no way on"))
                .rect();
            let window = harness.ctx.content_rect();
            assert!(window.contains_rect(on), "{size:?}, {step}: {on:?}");
            if step != "try-it-yourself" {
                step_on(&mut harness);
            }
        }
    }
}

/// To choose is to answer. A wrong one is explained below it, and which one is right is left to
/// be found. The window says once whether an answer is right, and the reason begins with the why.
#[test]
fn a_wrong_answer_gives_its_reason_and_does_not_count() {
    let scratch = scratch_folder("lesson-wrong");
    let mut harness = start(&scratch);
    click(&mut harness, OPEN_ONE);
    for _ in 0..8 {
        step_on(&mut harness);
    }
    // The six steps to read count, the two tasks passed over do not.
    assert!(shown(&harness, "Step 9 of 10"));
    assert_eq!(steps_done(&scratch), 6);
    assert!(!shown(&harness, "Check the answer"));
    pointer(&mut harness, Role::RadioButton, WRONG);
    let not_yet = "Not yet. Choose another answer.";
    let why_wrong = "Try it does not learn anything; the parameters stay as the run left them.";
    let why_right = "This is called inference: the model is used, and nothing is learned.";
    assert!(shown(&harness, not_yet));
    assert!(shown(&harness, why_wrong));
    assert!(!shown_containing(&harness, why_right));
    assert_eq!(steps_done(&scratch), 6);
    // The reason stands with its answer, before the next one.
    let place = |label: &str| {
        let answer = harness.get_by_role_and_label(Role::RadioButton, label);
        answer.rect()
    };
    let reason = harness.get_by_label_contains(why_wrong).rect();
    let (answer, next) = (place(WRONG), place(RIGHT));
    assert!(
        answer.bottom() <= reason.top() && reason.bottom() <= next.top(),
        "{answer:?}, {reason:?}, {next:?}"
    );

    // Another choice takes its place, and once it is right, the others are explained as well.
    pointer(&mut harness, Role::RadioButton, RIGHT);
    assert!(shown(&harness, "That is right."));
    assert!(shown(&harness, why_right));
    assert!(!shown(&harness, not_yet));
    assert!(!shown_containing(&harness, why_wrong));
    assert_eq!(steps_done(&scratch), 7);
    // That is the one sentence about it on the screen. Whoever listens is told as well.
    let bar = harness.get_by_role_and_label(Role::Region, "Status bar");
    let again = bar
        .query_all_by(|node| {
            [node.label(), node.value()]
                .into_iter()
                .flatten()
                .any(|text| text.contains("answer"))
        })
        .count();
    assert_eq!(again, 0, "the status bar does not say it a second time");
    let said = easylabs_egui_kit::a11y::announcement(&harness.ctx);
    assert_eq!(said.as_deref(), Some("Your answer is right."));
    let others = "Why the others are not right";
    pointer(&mut harness, Role::DisclosureTriangle, others);
    assert!(shown_containing(&harness, why_wrong));

    // What is said to a screen reader stays to be found in the overview, where there is nothing to
    // choose.
    pointer(&mut harness, Role::RadioButton, WRONG);
    click(&mut harness, "Back to Start");
    assert!(shown(&harness, "Your answer is not right yet."));
    assert!(!shown(&harness, not_yet));
}

/// Where more than one answer is right, all are chosen first and checked together. After that
/// every answer has its reason.
#[test]
fn a_question_with_several_right_answers_is_checked_as_a_whole() {
    let scratch = scratch_folder("lesson-several");
    english(&scratch, |_| {});
    let progress = progress_file(&scratch);
    std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
    let done = "schema_version = 1\ncompleted = [\"first-model\"]\n\n[done]\n";
    std::fs::write(&progress, done).unwrap();
    let mut harness = start_with(services(fake_core(Duration::ZERO), &scratch), None, WIDE);
    click(&mut harness, "Open “Read the loss curve”");
    for _ in 0..7 {
        step_on(&mut harness);
    }
    assert!(shown(&harness, "Choose 2 answers."));
    assert!(!enabled(&harness, "Check the answer"), "nothing is chosen");
    let climbs = "The training loss climbs steadily.";
    pointer(&mut harness, Role::CheckBox, climbs);
    click(&mut harness, "Check the answer");
    assert!(shown(
        &harness,
        "Not quite. Read the reasons and try again."
    ));
    for head in [
        "Right (your choice): The training loss climbs",
        "Right: The run stops with a message",
        "Wrong: The curve is jagged",
    ] {
        assert!(shown_containing(&harness, head), "{head}");
    }
    let stops = "The run stops with a message about a loss that is not finite.";
    pointer(&mut harness, Role::CheckBox, stops);
    click(&mut harness, "Check the answer");
    assert!(shown(&harness, "That is right."));
    assert!(enabled(&harness, "Next"));
}

#[test]
fn progress_and_ticks_by_hand_survive_a_restart() {
    let scratch = scratch_folder("lesson-restart");
    {
        let mut harness = start(&scratch);
        click(&mut harness, OPEN_ONE);
        click(&mut harness, "Next");
        click(&mut harness, "Tick off by hand");
        assert!(progress_file(&scratch).is_file());
        assert!(by_hand_file(&scratch).is_file());
    }
    let mut again = start_with(services(fake_core(Duration::ZERO), &scratch), None, WIDE);
    let first = description_of(&again, LESSON_ONE_TITLE);
    assert!(first.contains("Begun: 2 of 10 steps done"), "{first}");
    click(&mut again, "Continue “Train your first model”");
    assert!(shown(&again, "Step 3 of 10"));
    click(&mut again, "Back");
    assert!(shown(
        &again,
        "Ticked off by hand, not checked by EasyLabs."
    ));
}

/// The card says that the next step tries again. That goes for every file that could not be
/// written, not only for the one the next step changes: without its file a task ticked off by hand
/// would count as checked by EasyLabs after the next start.
#[test]
fn what_could_not_be_saved_is_saved_with_the_next_step() {
    let scratch = scratch_folder("lesson-not-saved");
    let mut harness = start(&scratch);
    click(&mut harness, OPEN_ONE);
    click(&mut harness, "Next");
    // A folder in its place keeps the file from being written.
    let file = by_hand_file(&scratch);
    std::fs::create_dir_all(&file).unwrap();
    click(&mut harness, "Tick off by hand");
    click(&mut harness, "Back to Start");
    let not_saved = "Your learning progress could not be saved";
    assert!(shown(&harness, not_saved));

    std::fs::remove_dir(&file).unwrap();
    click(&mut harness, "Continue “Train your first model”");
    click(&mut harness, "Next");
    let kept = std::fs::read_to_string(&file).unwrap();
    assert!(kept.contains("first-model start"), "{kept}");
    click(&mut harness, "Back to Start");
    assert!(!shown(&harness, not_saved));
}

#[test]
fn a_damaged_progress_file_is_shown_and_never_written_over() {
    let scratch = scratch_folder("lesson-damaged");
    english(&scratch, |_| {});
    let file = progress_file(&scratch);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let garbage = "schema_version = 1\ncompleted = [\"oops\"\n";
    std::fs::write(&file, garbage).unwrap();
    let mut harness = start_with(services(fake_core(Duration::ZERO), &scratch), None, WIDE);
    assert!(shown(&harness, "Your learning progress could not be read"));
    click(&mut harness, OPEN_ONE);
    click(&mut harness, "Next");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), garbage);
    click(&mut harness, "Back to Start");
    click(&mut harness, "Put the file aside and start afresh");
    assert!(!shown(&harness, "Your learning progress could not be read"));
    let aside = file.with_file_name("progress.toml.damaged-1");
    assert_eq!(std::fs::read_to_string(&aside).unwrap(), garbage);
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains("areas"), "{written}");
    assert!(shown_containing(&harness, "The damaged file now lies at"));
}

#[test]
fn a_task_the_window_can_check_needs_a_project_first() {
    let scratch = scratch_folder("lesson-checkable");
    // Train counts as built here; where it is not, the task is a preview.
    english(&scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = start_in(services, None, with_train(), WIDE);
    click(&mut harness, OPEN_ONE);
    for _ in 0..4 {
        step_on(&mut harness);
    }
    assert!(shown(&harness, "Step 5 of 10"));
    assert_eq!(steps_done(&scratch), 3);
    assert!(shown(
        &harness,
        "EasyLabs checks this once a project is open. You can also tick it off by hand."
    ));
    assert!(enabled(&harness, "Go to Train"));
    click(&mut harness, "Go to Train");
    assert_eq!(
        harness.state().state().area,
        easylabs_workbench::Area::Train
    );
}

#[test]
fn the_language_changes_while_a_lesson_is_open() {
    let scratch = scratch_folder("lesson-language");
    let mut harness = start(&scratch);
    click(&mut harness, OPEN_ONE);
    assert!(shown(&harness, "Next"));
    click(&mut harness, "View");
    click(&mut harness, "Deutsch");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(shown(&harness, "Weiter"));
    assert!(shown(&harness, "Lektion 1: Dein erstes Modell trainieren"));
    assert!(shown(&harness, "Schritt 1 von 10"));
    assert!(!shown(&harness, "Next"));
    click(&mut harness, "Zurück zu Start");
    let locked = description_of(&harness, "Die Verlustkurve lesen");
    assert!(
        locked.contains("Gesperrt: zuerst „Dein erstes Modell trainieren“ abschließen"),
        "{locked}"
    );
}
