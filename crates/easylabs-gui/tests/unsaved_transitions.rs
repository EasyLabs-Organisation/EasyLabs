//! Unsaved changes are never dropped without asking: closing the project, opening another
//! one and a project opened by an area ask first, like closing the window. "Save and close"
//! closes only after the save worked; a failed save leaves nothing armed.

mod common;

use common::{
    WIDE, create_project, fake_core, harness_with, open_project, press, save_settings,
    scratch_folder, services,
};
use easylabs_gui::{AreaContext, AreaView, Areas, ShellRequest};
use easylabs_workbench::{ActionId, Area, CoreMethod, Dialog, FakeCore, PaneKind};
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

/// An area with unsaved changes on request, whose save can be made to fail, and a button
/// that asks the window to close the project.
struct GuardArea {
    log: Shared,
}

impl AreaView for GuardArea {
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

fn with_guard(test: &str) -> (Harness<'static, easylabs_gui::App>, Shared) {
    let (harness, log, _core) = with_guard_and_core(test);
    (harness, log)
}

fn with_guard_and_core(test: &str) -> (Harness<'static, easylabs_gui::App>, Shared, Arc<FakeCore>) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let log = Shared::default();
    let areas = Areas::standard().with(Box::new(GuardArea { log: log.clone() }));
    let mut harness = harness_with(services(Arc::clone(&core), &scratch), areas, WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num2);
    (harness, log, core)
}

fn click(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    harness
        .get_all_by_role_and_label(Role::Button, label)
        .next()
        .unwrap_or_else(|| panic!("a button {label}"))
        .click();
    // Opening and closing projects take a few frames; no settling in a fixed number.
    harness.run_steps(10);
}

fn asking(harness: &Harness<'_, easylabs_gui::App>) -> bool {
    harness
        .state()
        .state()
        .dialogs
        .contains(&Dialog::UnsavedChanges)
}

fn project_open(harness: &Harness<'_, easylabs_gui::App>) -> bool {
    harness.state().state().project.is_some()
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

#[test]
fn closing_the_project_with_unsaved_changes_asks_first() {
    let (mut harness, log) = with_guard("unsaved-close-project");
    log.get().unsaved = true;
    click(&mut harness, "Close the project");
    assert!(asking(&harness), "the question is shown");
    assert!(
        project_open(&harness),
        "nothing is closed before the answer"
    );

    click(&mut harness, "Keep working");
    assert!(project_open(&harness));

    click(&mut harness, "Close the project");
    click(&mut harness, "Save and close");
    assert_eq!(log.get().saves, 1);
    assert!(!project_open(&harness), "closed after the save");
    assert!(!closes(&harness), "the window stays");
}

#[test]
fn closing_the_project_without_saving_drops_the_changes_after_asking() {
    let (mut harness, log) = with_guard("unsaved-discard-project");
    log.get().unsaved = true;
    click(&mut harness, "Close the project");
    click(&mut harness, "Close without saving");
    harness.run();
    assert_eq!(log.get().saves, 0);
    assert!(!project_open(&harness));
}

#[test]
fn opening_another_project_with_unsaved_changes_asks_first() {
    let (mut harness, log, core) = with_guard_and_core("unsaved-open-other");
    let opened = core.calls(CoreMethod::OpenProject);
    log.get().unsaved = true;
    press(&mut harness, Modifiers::CTRL, Key::O);
    assert!(
        asking(&harness),
        "the question is shown before a folder is asked for"
    );
    click(&mut harness, "Keep working");
    // The folder dialog of the tests answers at once: a started opening would have
    // reached the core by now.
    harness.run_steps(10);
    assert_eq!(
        core.calls(CoreMethod::OpenProject),
        opened,
        "nothing was opened"
    );
    assert!(!asking(&harness));
    assert!(project_open(&harness));
}

#[test]
fn a_failed_save_does_not_close_the_window_later() {
    let (mut harness, log) = with_guard("unsaved-failed-save");
    {
        let mut log = log.get();
        log.unsaved = true;
        log.fail_save = true;
    }
    request_close(&mut harness);
    harness.run();
    click(&mut harness, "Save and close");
    for _ in 0..3 {
        harness.step();
    }
    assert_eq!(log.get().saves, 1);
    assert!(!closes(&harness), "the save failed: the window stays");

    // Later the changes are saved (or dropped) some other way: the window must not close
    // by itself.
    log.get().unsaved = false;
    for _ in 0..3 {
        harness.step();
        assert!(!closes(&harness), "nothing is armed after a failed save");
    }
}
