//! Every answer about the free profile belongs to exactly one question and reaches only
//! the area that asked it, once: two questions open at the same time from different areas,
//! or from the same area, are shown and answered one by one, whichever way the answer is
//! given (click, Enter, Escape). A question that goes away with its project is answered
//! "no", once; a request of an area to close the project does not pass the questions on
//! screen. Opening the dialog without asking answers nobody.

mod common;

use common::{
    WIDE, create_project, fake_core, harness_with, open_project, press, save_settings,
    scratch_folder, services,
};
use easylabs_gui::dialogs::{FreeProfileAskId, FreeProfileQuestion, FreeProfileReply};
use easylabs_gui::{AreaContext, AreaView, Areas};
use easylabs_workbench::{ActionId, Area, Dialog, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Debug, Default)]
struct Log {
    /// The questions asked, by area, in order.
    asked: Vec<(Area, FreeProfileAskId)>,
    /// The answers heard, by area: the question they answer and the answer.
    heard: Vec<(Area, FreeProfileAskId, bool)>,
    /// Questions to ask in the next update, by area.
    to_ask: Vec<Area>,
    /// Open the dialog directly, without a question, in the next update.
    open_bare: bool,
    /// Ask the window to close the project in the next update.
    close_project: bool,
    /// Whether the area Train holds unsaved changes (until the project changes).
    unsaved: bool,
}

#[derive(Debug, Clone, Default)]
struct Shared(Arc<Mutex<Log>>);

impl Shared {
    fn get(&self) -> MutexGuard<'_, Log> {
        self.0.lock().unwrap()
    }
}

struct Asking(Area, Shared);

impl AreaView for Asking {
    fn area(&self) -> Area {
        self.0
    }

    fn pane_ui(&mut self, _: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {}

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        let mut log = self.1.get();
        let mine = log.to_ask.iter().filter(|area| **area == self.0).count();
        log.to_ask.retain(|area| *area != self.0);
        for number in 0..mine {
            let id = ctx.ask_free_profile(FreeProfileQuestion {
                area: self.0,
                project: "Demo".to_owned(),
                recipe: format!("{:?} recipe {number}", self.0),
                resume: (number == 1).then(|| "run-7".to_owned()),
            });
            log.asked.push((self.0, id));
        }
        if self.0 == Area::Train && std::mem::take(&mut log.open_bare) {
            ctx.state.open_dialog(Dialog::ConfirmFreeProfile);
        }
        if self.0 == Area::Train && std::mem::take(&mut log.close_project) {
            ctx.request(easylabs_gui::ShellRequest::Run(ActionId::CloseProject));
        }
    }

    fn free_profile_answer(&mut self, reply: FreeProfileReply, _: &mut AreaContext<'_>) {
        let id = reply.id();
        self.1
            .get()
            .heard
            .push((self.0, id, reply.into_confirmed()));
    }

    fn has_unsaved(&self) -> bool {
        self.0 == Area::Train && self.1.get().unsaved
    }

    fn project_changed(&mut self, _: &mut AreaContext<'_>) {
        if self.0 == Area::Train {
            self.1.get().unsaved = false;
        }
    }
}

fn setup(test: &str) -> (Harness<'static, easylabs_gui::App>, Shared) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let log = Shared::default();
    let areas = Areas::standard()
        .with(Box::new(Asking(Area::Train, log.clone())))
        .with(Box::new(Asking(Area::Design, log.clone())));
    let mut harness = harness_with(services(core, &scratch), areas, WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    (harness, log)
}

fn dialog_open(harness: &Harness<'_, easylabs_gui::App>) -> bool {
    harness
        .state()
        .state()
        .dialogs
        .contains(&Dialog::ConfirmFreeProfile)
}

/// The ways to answer: the answer each gives.
#[derive(Debug, Clone, Copy)]
enum Way {
    Allow,
    Decline,
    Enter,
    Escape,
}

impl Way {
    fn answer(self) -> bool {
        matches!(self, Way::Allow)
    }

    fn give(self, harness: &mut Harness<'_, easylabs_gui::App>) {
        match self {
            Way::Allow | Way::Decline => {
                let label = if matches!(self, Way::Allow) {
                    "Allow for this run"
                } else {
                    "Do not allow"
                };
                harness
                    .get_all_by_role_and_label(Role::Button, label)
                    .next()
                    .unwrap_or_else(|| panic!("a button {label}"))
                    .click();
            }
            // Enter on the button that has the focus first ("Do not allow").
            Way::Enter => harness.key_press(Key::Enter),
            Way::Escape => harness.key_press(Key::Escape),
        }
        harness.run();
    }
}

const WAYS: [Way; 4] = [Way::Allow, Way::Decline, Way::Enter, Way::Escape];

#[test]
fn two_questions_from_two_areas_are_answered_one_by_one() {
    for first in WAYS {
        for second in WAYS {
            let (mut harness, log) = setup("free-two-areas");
            log.get().to_ask = vec![Area::Train, Area::Design];
            harness.run();
            let asked = log.get().asked.clone();
            assert_eq!(asked.len(), 2);
            assert_ne!(asked[0].1, asked[1].1, "every question has its own number");
            assert!(dialog_open(&harness));

            first.give(&mut harness);
            assert_eq!(
                log.get().heard,
                [(asked[0].0, asked[0].1, first.answer())],
                "{first:?}: one answer, for the first question, to the area that asked it"
            );
            assert!(
                dialog_open(&harness),
                "the second question is shown on its own"
            );

            second.give(&mut harness);
            assert_eq!(
                log.get().heard,
                [
                    (asked[0].0, asked[0].1, first.answer()),
                    (asked[1].0, asked[1].1, second.answer()),
                ],
                "{first:?} then {second:?}"
            );
            assert!(!dialog_open(&harness));
        }
    }
}

#[test]
fn two_questions_of_one_area_are_two_answers() {
    let (mut harness, log) = setup("free-one-area");
    log.get().to_ask = vec![Area::Train, Area::Train];
    harness.run();
    // The second question is about a resume and says so.
    harness.get_by_label_contains("Train recipe 0");
    Way::Allow.give(&mut harness);
    harness.get_by_label_contains("run-7");
    Way::Decline.give(&mut harness);
    let asked = log.get().asked.clone();
    assert_eq!(
        log.get().heard,
        [
            (Area::Train, asked[0].1, true),
            (Area::Train, asked[1].1, false)
        ]
    );
    assert!(!dialog_open(&harness));
}

#[test]
fn a_question_asked_while_another_is_answered_waits_for_its_own_answer() {
    let (mut harness, log) = setup("free-later");
    log.get().to_ask = vec![Area::Train];
    harness.run();
    // The Design area asks in the frame the first answer is given.
    log.get().to_ask = vec![Area::Design];
    Way::Allow.give(&mut harness);
    let asked = log.get().asked.clone();
    assert_eq!(log.get().heard, [(Area::Train, asked[0].1, true)]);
    assert!(dialog_open(&harness));
    Way::Escape.give(&mut harness);
    assert_eq!(
        log.get().heard,
        [
            (Area::Train, asked[0].1, true),
            (Area::Design, asked[1].1, false)
        ]
    );
}

#[test]
fn a_request_to_close_the_project_does_not_pass_the_questions() {
    let (mut harness, log) = setup("free-project-stays");
    log.get().to_ask = vec![Area::Train, Area::Design];
    harness.run();
    log.get().close_project = true;
    harness.run();
    assert!(
        harness.state().state().project.is_some(),
        "the project stays while the questions wait"
    );
    assert!(log.get().heard.is_empty(), "nobody was answered");
    assert!(dialog_open(&harness), "the question stays on screen");
    let first = "Answer the question whether a run may use the profile “Free” first";
    let notices = harness.state().notices();
    assert!(
        notices.iter().any(|notice| notice.contains(first)),
        "{notices:?}"
    );
    // A new line in the status bar is said: a screen reader does not look there by itself.
    let said = easylabs_egui_kit::a11y::announcement(&harness.ctx).unwrap_or_default();
    assert!(said.contains(first), "{said}");
}

#[test]
fn questions_that_go_away_with_the_project_are_answered_no_once() {
    let (mut harness, log) = setup("free-project-gone");
    // Closing the project with unsaved changes asks about them first.
    log.get().unsaved = true;
    log.get().close_project = true;
    harness.run();
    assert!(
        harness
            .state()
            .state()
            .dialogs
            .contains(&Dialog::UnsavedChanges)
    );
    // Both questions about the free profile come while that question is open: they wait in
    // line behind it.
    log.get().to_ask = vec![Area::Train, Area::Design];
    harness.run();
    let asked = log.get().asked.clone();
    assert_eq!(asked.len(), 2);
    assert!(!dialog_open(&harness), "one question at a time");
    // The project closes while both questions wait.
    harness
        .get_by_role_and_label(Role::Button, "Close without saving")
        .click();
    harness.run();
    assert!(harness.state().state().project.is_none());
    assert_eq!(
        log.get().heard,
        [
            (asked[0].0, asked[0].1, false),
            (asked[1].0, asked[1].1, false)
        ]
    );
    assert!(!dialog_open(&harness));
}

#[test]
fn the_dialog_opened_without_a_question_answers_nobody() {
    let (mut harness, log) = setup("free-bare");
    log.get().open_bare = true;
    harness.run();
    assert!(!dialog_open(&harness), "nothing asked: nothing shown");
    assert!(log.get().heard.is_empty());
}
