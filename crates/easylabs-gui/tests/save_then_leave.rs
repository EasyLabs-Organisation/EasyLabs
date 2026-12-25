//! "Save and close" goes on only when the very save it asked for worked, for every area
//! that held changes, and nothing changed since. Another way the changes stop counting as
//! unsaved (another save that ends, a reload) is not the success of this save.

mod common;

use common::{
    WIDE, create_project, fake_core, harness_with, open_project, press, save_settings,
    scratch_folder, services,
};
use easylabs_gui::{AreaContext, AreaView, Areas, SaveRequest, SaveState, ShellRequest};
use easylabs_workbench::{ActionId, Area, Dialog, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Debug, Default)]
struct Log {
    unsaved: bool,
    fail_save: bool,
    saves: usize,
}

#[derive(Debug, Clone, Default)]
struct Shared(Arc<Mutex<Log>>);

impl Shared {
    fn get(&self) -> MutexGuard<'_, Log> {
        self.0.lock().unwrap()
    }
}

/// An area that saves at once, when asked with "Save", and whose save can fail.
struct SyncArea {
    log: Shared,
}

impl AreaView for SyncArea {
    fn area(&self) -> Area {
        Area::Design
    }

    fn pane_ui(&mut self, ui: &mut Ui, _pane: PaneKind, ctx: &mut AreaContext<'_>) {
        if ui.button("Close the project").clicked() {
            ctx.request(ShellRequest::Run(ActionId::CloseProject));
        }
    }

    fn run_action(&mut self, action: ActionId, _ctx: &mut AreaContext<'_>) -> bool {
        if action != ActionId::SaveGraph {
            return false;
        }
        let mut log = self.log.get();
        log.saves += 1;
        if !log.fail_save {
            log.unsaved = false;
        }
        true
    }

    fn has_unsaved(&self) -> bool {
        self.log.get().unsaved
    }
}

fn setup(test: &str) -> (Harness<'static, easylabs_gui::App>, Shared) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let log = Shared::default();
    let areas = Areas::standard().with(Box::new(SyncArea { log: log.clone() }));
    let mut harness = harness_with(services(core, &scratch), areas, WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num2);
    (harness, log)
}

fn request_close(harness: &mut Harness<'_, easylabs_gui::App>) {
    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    harness.step();
}

fn closes(harness: &Harness<'_, easylabs_gui::App>) -> bool {
    harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .is_some_and(|viewport| viewport.commands.contains(&ViewportCommand::Close))
}

fn asking(harness: &Harness<'_, easylabs_gui::App>) -> bool {
    harness
        .state()
        .state()
        .dialogs
        .contains(&Dialog::UnsavedChanges)
}

fn click_now(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    harness
        .get_all_by_role_and_label(Role::Button, label)
        .next()
        .unwrap_or_else(|| panic!("a button {label}"))
        .click();
}

/// How the window is left after "Save".
#[derive(Debug, Clone, Copy)]
enum Leave {
    Window,
    Project,
}

fn ask(leave: Leave, harness: &mut Harness<'_, easylabs_gui::App>) {
    match leave {
        Leave::Window => request_close(harness),
        Leave::Project => {
            click_now(harness, "Close the project");
            harness.step();
        }
    }
    harness.run_steps(3);
    assert!(asking(harness), "{leave:?}: asked first");
}

fn left(leave: Leave, harness: &mut Harness<'_, easylabs_gui::App>, steps: usize) -> bool {
    let mut gone = false;
    for _ in 0..steps {
        harness.step();
        gone |= match leave {
            Leave::Window => closes(harness),
            Leave::Project => harness.state().state().project.is_none(),
        };
    }
    gone
}

#[test]
fn a_failed_save_never_counts_as_done_when_the_changes_go_away_otherwise() {
    for leave in [Leave::Window, Leave::Project] {
        let (mut harness, log) = setup("save-other-way");
        {
            let mut log = log.get();
            log.unsaved = true;
            log.fail_save = true;
        }
        ask(leave, &mut harness);
        click_now(&mut harness, "Save and close");
        // The frame of the click: the save is asked for, and it fails.
        harness.step();
        assert_eq!(log.get().saves, 1);
        // Before the next frame, the changes stop counting as unsaved some other way.
        log.get().unsaved = false;
        assert!(
            !left(leave, &mut harness, 6),
            "{leave:?}: the save that was asked for failed"
        );
    }
}

#[test]
fn a_save_that_worked_goes_on() {
    for leave in [Leave::Window, Leave::Project] {
        let (mut harness, log) = setup("save-worked");
        log.get().unsaved = true;
        ask(leave, &mut harness);
        click_now(&mut harness, "Save and close");
        assert!(
            left(leave, &mut harness, 6),
            "{leave:?}: saved, so it goes on"
        );
        assert_eq!(log.get().saves, 1);
    }
}

/// What the save of the background area answers when the test says so.
#[derive(Debug, Default)]
struct Background {
    unsaved: bool,
    /// The save asked for, and how it went; `None` while it runs.
    asked: Option<SaveRequest>,
    result: Option<SaveState>,
}

#[derive(Debug, Clone, Default)]
struct SharedBackground(Arc<Mutex<Background>>);

impl SharedBackground {
    fn get(&self) -> MutexGuard<'_, Background> {
        self.0.lock().unwrap()
    }
}

/// An area that saves in the background, in the area Data.
struct BackgroundArea(SharedBackground);

impl AreaView for BackgroundArea {
    fn area(&self) -> Area {
        Area::Data
    }

    fn pane_ui(&mut self, _: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {}

    fn has_unsaved(&self) -> bool {
        self.0.get().unsaved
    }

    fn save_for_leaving(&mut self, request: SaveRequest, _: &mut AreaContext<'_>) -> SaveState {
        self.0.get().asked = Some(request);
        SaveState::Running
    }

    fn save_state(&self, request: SaveRequest) -> SaveState {
        let state = self.0.get();
        if state.asked != Some(request) {
            return SaveState::Failed;
        }
        state.result.unwrap_or(SaveState::Running)
    }
}

fn setup_both(
    test: &str,
) -> (
    Harness<'static, easylabs_gui::App>,
    Shared,
    SharedBackground,
) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let log = Shared::default();
    let background = SharedBackground::default();
    let areas = Areas::standard()
        .with(Box::new(SyncArea { log: log.clone() }))
        .with(Box::new(BackgroundArea(background.clone())));
    let mut harness = harness_with(services(core, &scratch), areas, WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num2);
    (harness, log, background)
}

/// What happens while the background save runs, and how it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meanwhile {
    /// It works, nothing else happens: the window goes on.
    Works,
    /// It fails, though the changes stop counting as unsaved some other way.
    FailsButCleanOtherwise,
    /// It works, but a new change comes in before the window goes on.
    WorksThenNewChange,
    /// The other area's save fails while this one works.
    OtherAreaFails,
}

#[test]
fn only_the_answer_for_this_very_save_counts_on_every_way_out() {
    for leave in [Leave::Window, Leave::Project] {
        for meanwhile in [
            Meanwhile::Works,
            Meanwhile::FailsButCleanOtherwise,
            Meanwhile::WorksThenNewChange,
            Meanwhile::OtherAreaFails,
        ] {
            let (mut harness, log, background) = setup_both("save-background");
            log.get().unsaved = true;
            log.get().fail_save = meanwhile == Meanwhile::OtherAreaFails;
            background.get().unsaved = true;
            ask(leave, &mut harness);
            click_now(&mut harness, "Save and close");
            harness.step();
            assert!(
                background.get().asked.is_some(),
                "the background area was asked"
            );
            assert!(
                !left(leave, &mut harness, 3),
                "{leave:?} {meanwhile:?}: still saving"
            );
            {
                let mut state = background.get();
                match meanwhile {
                    Meanwhile::Works | Meanwhile::OtherAreaFails => {
                        state.unsaved = false;
                        state.result = Some(SaveState::Saved);
                    }
                    Meanwhile::FailsButCleanOtherwise => {
                        state.unsaved = false;
                        state.result = Some(SaveState::Failed);
                    }
                    Meanwhile::WorksThenNewChange => {
                        state.result = Some(SaveState::Saved);
                        // A new change, before the window looks again.
                        state.unsaved = true;
                    }
                }
            }
            let gone = left(leave, &mut harness, 6);
            assert_eq!(
                gone,
                meanwhile == Meanwhile::Works,
                "{leave:?} {meanwhile:?}"
            );
            if !gone {
                let notices = harness.state().notices().to_vec();
                assert!(
                    !notices.is_empty(),
                    "{leave:?} {meanwhile:?}: a notice says why nothing was closed"
                );
            }
        }
    }
}
