//! A run in the free profile needs the user's confirmation: the window shows the question
//! and hands the answer to the areas.

mod common;

use common::{
    WIDE, create_project, fake_core, harness_with, open_project, press, save_settings,
    scratch_folder, services,
};
use easylabs_gui::dialogs::{FreeProfileQuestion, FreeProfileReply};
use easylabs_gui::{AreaContext, AreaView, Areas};
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, Area, Dialog, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// An area that asks for the free profile on a click and keeps the answers.
struct AskingArea {
    answers: Arc<Mutex<Vec<bool>>>,
}

impl AreaView for AskingArea {
    fn area(&self) -> Area {
        Area::Train
    }

    fn pane_ui(&mut self, ui: &mut Ui, _pane: PaneKind, ctx: &mut AreaContext<'_>) {
        if ui.button("Start free run").clicked() {
            ctx.ask_free_profile(FreeProfileQuestion {
                area: Area::Train,
                project: "Demo".to_owned(),
                recipe: "Recipe".to_owned(),
                resume: None,
            });
        }
    }

    fn free_profile_answer(&mut self, reply: FreeProfileReply, _ctx: &mut AreaContext<'_>) {
        self.answers.lock().unwrap().push(reply.into_confirmed());
    }
}

fn with_asking_area(test: &str) -> (Harness<'static, easylabs_gui::App>, Arc<Mutex<Vec<bool>>>) {
    asking_area_with(test, |_| {})
}

fn asking_area_with(
    test: &str,
    change: impl FnOnce(&mut AppSettings),
) -> (Harness<'static, easylabs_gui::App>, Arc<Mutex<Vec<bool>>>) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, change);
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let answers = Arc::new(Mutex::new(Vec::new()));
    let areas = Areas::standard().with(Box::new(AskingArea {
        answers: Arc::clone(&answers),
    }));
    let mut harness = harness_with(services(core, &scratch), areas, WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    (harness, answers)
}

fn click(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    harness
        .get_all_by_role_and_label(Role::Button, label)
        .next()
        .unwrap_or_else(|| panic!("a button {label}"))
        .click();
    harness.run();
}

fn dialog_open(harness: &Harness<'_, easylabs_gui::App>) -> bool {
    harness
        .state()
        .state()
        .dialogs
        .contains(&Dialog::ConfirmFreeProfile)
}

#[test]
fn the_question_is_shown_and_its_answer_reaches_the_area() {
    let (mut harness, answers) = with_asking_area("free-confirm");
    click(&mut harness, "Start free run");
    assert!(dialog_open(&harness));
    harness.get_by_role_and_label(Role::Dialog, "Allow the profile “Free” for this run?");
    click(&mut harness, "Allow for this run");
    assert!(!dialog_open(&harness), "the question closes");
    assert_eq!(*answers.lock().unwrap(), [true]);

    click(&mut harness, "Start free run");
    click(&mut harness, "Do not allow");
    assert!(!dialog_open(&harness));
    assert_eq!(*answers.lock().unwrap(), [true, false]);
}

/// Whoever reads with large text sees both answers, on a small notebook and in the smallest
/// window: the explanation scrolls, not the buttons.
#[test]
fn the_answers_stay_in_view_with_the_largest_text() {
    let (mut harness, _) = asking_area_with("free-large-text", |settings| {
        settings.language = Some(Language::De);
        settings.appearance.text_size_percent = 200;
    });
    click(&mut harness, "Start free run");
    assert!(dialog_open(&harness));
    for size in [vec2(1366.0, 768.0), vec2(683.0, 384.0), vec2(480.0, 360.0)] {
        harness.set_size(size);
        harness.run_steps(4);
        let window = harness.ctx.content_rect();
        for answer in ["Nicht erlauben", "Für diesen Lauf erlauben"] {
            let button = harness.get_by_role_and_label(Role::Button, answer).rect();
            assert!(
                window.contains_rect(button),
                "{size:?}: {answer} at {button:?}"
            );
        }
    }
}
