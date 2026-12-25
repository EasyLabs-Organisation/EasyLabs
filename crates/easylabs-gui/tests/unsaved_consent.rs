//! The answer "drop the changes" holds for exactly the state it was given for. When the
//! changes change afterwards (an edit, a save followed by an edit, a result of background
//! work, the flag of the project), the answer no longer holds and the window asks again,
//! whichever way the project is left: another project opened with Ctrl+O while the folder
//! is still being chosen, an opening that ended without a project, or the window closing.
//! Without a change, the answer is used as given.

mod common;

use common::{
    WIDE, create_project, fake_core, harness_with, open_project, project_folder, save_settings,
    scratch_folder, services,
};
use easylabs_gui::{AreaContext, AreaView, Areas, FileDialogs, ShellRequest};
use easylabs_workbench::{ActionId, Area, Dialog, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Debug, Default)]
struct Log {
    unsaved: bool,
    mark: u64,
    /// A result of background work that changes the document, taken in the next update.
    background_edit: bool,
    /// A value for the unsaved flag of the project, set in the next update.
    project_flag: Option<bool>,
    /// An edit the area makes while it draws next, as an edit by the keyboard or the mouse
    /// does.
    edit_on_draw: bool,
}

#[derive(Debug, Clone, Default)]
struct Shared(Arc<Mutex<Log>>);

impl Shared {
    fn get(&self) -> MutexGuard<'_, Log> {
        self.0.lock().unwrap()
    }

    fn edit(&self) {
        let mut log = self.get();
        log.unsaved = true;
        log.mark += 1;
    }
}

/// An area whose changes the test makes. With `marks`, it reports every change through
/// [`AreaView::unsaved_mark`]; without, only whether something is unsaved.
struct ConsentArea {
    log: Shared,
    marks: bool,
    other: PathBuf,
}

impl AreaView for ConsentArea {
    fn area(&self) -> Area {
        Area::Design
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        let mut log = self.log.get();
        if std::mem::take(&mut log.background_edit) {
            log.unsaved = true;
            log.mark += 1;
        }
        if let Some(flag) = log.project_flag.take()
            && let Some(project) = ctx.state.project.as_mut()
        {
            project.unsaved = flag;
        }
    }

    fn pane_ui(&mut self, ui: &mut Ui, _pane: PaneKind, ctx: &mut AreaContext<'_>) {
        let on_draw = std::mem::take(&mut self.log.get().edit_on_draw);
        if ui.button("Edit now").clicked() || on_draw {
            self.log.edit();
        }
        if ui.button("Close the project").clicked() {
            ctx.request(ShellRequest::Run(ActionId::CloseProject));
        }
        if ui.button("Open the other").clicked() {
            ctx.request(ShellRequest::OpenProjectAt(self.other.clone()));
        }
    }

    fn has_unsaved(&self) -> bool {
        self.log.get().unsaved
    }

    fn unsaved_mark(&self) -> u64 {
        if self.marks { self.log.get().mark } else { 0 }
    }

    fn project_changed(&mut self, _ctx: &mut AreaContext<'_>) {
        // Another project: what the area held is gone.
        let mut log = self.log.get();
        log.unsaved = false;
        log.mark += 1;
    }
}

/// A folder dialog that answers when the test says so; `None` is "cancelled".
struct HeldFolder(Mutex<Receiver<Option<PathBuf>>>);

impl FileDialogs for HeldFolder {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        // When the test ends, the sender is gone and the dialog gives up.
        self.0.lock().unwrap().recv().ok().flatten()
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }
}

/// How the unsaved changes change after the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    /// Nothing changes: the answer is used.
    None,
    /// One more edit on top of the changes (seen through the mark).
    Edit,
    /// The changes are saved, a frame passes, and a new edit follows (seen without marks).
    SaveThenEdit,
    /// Background work changes the document (seen through the mark).
    Background,
    /// The flag of the project says "unsaved" now.
    ProjectFlag,
}

const CHANGES: [Change; 5] = [
    Change::None,
    Change::Edit,
    Change::SaveThenEdit,
    Change::Background,
    Change::ProjectFlag,
];

struct Setup {
    harness: Harness<'static, easylabs_gui::App>,
    log: Shared,
    folders: Sender<Option<PathBuf>>,
    first: PathBuf,
    other: PathBuf,
}

fn setup(test: &str, marks: bool) -> Setup {
    let first = scratch_folder(&format!("{test}-first"));
    let second = scratch_folder(&format!("{test}-second"));
    save_settings(&first, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &first);
    create_project(&core, &second);
    let (folders, answers) = channel();
    folders.send(Some(project_folder(&first))).unwrap();
    let services = services(core, &first).with_files(Arc::new(HeldFolder(Mutex::new(answers))));
    let log = Shared::default();
    let other = project_folder(&second);
    let areas = Areas::standard().with(Box::new(ConsentArea {
        log: log.clone(),
        marks,
        other: other.clone(),
    }));
    let mut harness = harness_with(services, areas, WIDE);
    open_project(&mut harness);
    common::press(&mut harness, Modifiers::CTRL, Key::Num2);
    Setup {
        harness,
        log,
        folders,
        first: project_folder(&first),
        other,
    }
}

fn click(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    harness
        .get_all_by_role_and_label(Role::Button, label)
        .next()
        .unwrap_or_else(|| panic!("a button {label}"))
        .click();
    harness.run_steps(4);
}

fn asking(harness: &Harness<'_, easylabs_gui::App>) -> bool {
    harness
        .state()
        .state()
        .dialogs
        .contains(&Dialog::UnsavedChanges)
}

fn folder(harness: &Harness<'_, easylabs_gui::App>) -> Option<PathBuf> {
    harness
        .state()
        .state()
        .project
        .as_ref()
        .map(|project| project.info.folder.clone())
}

/// Makes `change` happen; the window has seen it afterwards.
fn make(change: Change, setup: &mut Setup) {
    match change {
        Change::None => {}
        Change::Edit => click(&mut setup.harness, "Edit now"),
        Change::SaveThenEdit => {
            setup.log.get().unsaved = false;
            setup.harness.run_steps(2);
            click(&mut setup.harness, "Edit now");
        }
        Change::Background => {
            setup.log.get().background_edit = true;
            setup.harness.run_steps(2);
        }
        Change::ProjectFlag => {
            setup.log.get().project_flag = Some(true);
            setup.harness.run_steps(2);
        }
    }
}

/// Waits until the opening of a project has ended, by frames and the end of the task.
fn until_opened(harness: &mut Harness<'_, easylabs_gui::App>) {
    common::wait_until_idle(harness);
    harness.run_steps(2);
}

#[test]
fn a_change_after_dropping_asks_again_before_another_project_opens() {
    for marks in [true, false] {
        for change in CHANGES {
            if !marks && matches!(change, Change::Edit | Change::Background) {
                // Without marks, a change on top of changes is not seen; the area says so in
                // its contract. These changes are covered with marks.
                continue;
            }
            let mut setup = setup(&format!("consent-open-{marks}"), marks);
            setup.log.edit();
            // Ctrl+O asks first; the answer "drop" comes before the folder is chosen.
            setup.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
            setup.harness.run_steps(2);
            assert!(
                asking(&setup.harness),
                "{change:?}: the question comes first"
            );
            click(&mut setup.harness, "Close without saving");
            assert!(!asking(&setup.harness));
            // The folder dialog is open now; the area stays usable.
            make(change, &mut setup);
            setup.folders.send(Some(setup.other.clone())).unwrap();
            until_opened(&mut setup.harness);
            if change == Change::None {
                assert_eq!(
                    folder(&setup.harness),
                    Some(setup.other.clone()),
                    "nothing changed: the answer holds"
                );
                assert!(!asking(&setup.harness));
            } else {
                assert_eq!(
                    folder(&setup.harness),
                    Some(setup.first.clone()),
                    "{change:?} (marks {marks}): the new changes are not dropped unasked"
                );
                assert!(asking(&setup.harness), "{change:?}: asked again");
                // The new answer is about the project that is there now.
                click(&mut setup.harness, "Close without saving");
                assert_eq!(folder(&setup.harness), Some(setup.other.clone()));
            }
        }
    }
}

#[test]
fn an_opening_that_ended_without_a_project_leaves_no_answer_behind() {
    for cancel in [true, false] {
        let mut setup = setup("consent-ended", false);
        setup.log.edit();
        setup.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
        setup.harness.run_steps(2);
        click(&mut setup.harness, "Close without saving");
        if cancel {
            // The folder dialog is cancelled.
            setup.folders.send(None).unwrap();
        } else {
            // A folder without a project: the opening fails.
            setup
                .folders
                .send(Some(setup.first.join("no-project-here")))
                .unwrap();
        }
        until_opened(&mut setup.harness);
        assert_eq!(folder(&setup.harness), Some(setup.first.clone()));
        // The changes are still there; a later opening by another way asks.
        click(&mut setup.harness, "Open the other");
        until_opened(&mut setup.harness);
        assert!(
            asking(&setup.harness),
            "cancel {cancel}: the old answer was about an opening that ended"
        );
        assert_eq!(folder(&setup.harness), Some(setup.first.clone()));
    }
}

#[test]
fn leaving_by_any_way_asks_again_after_an_earlier_answer() {
    // Close the project, open another from an area: after the answer was used, new
    // changes ask again on every way.
    let mut setup = setup("consent-again", true);
    setup.log.edit();
    click(&mut setup.harness, "Close the project");
    assert!(asking(&setup.harness));
    click(&mut setup.harness, "Close without saving");
    assert_eq!(folder(&setup.harness), None);

    setup.folders.send(Some(setup.first.clone())).unwrap();
    setup.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    until_opened(&mut setup.harness);
    assert_eq!(folder(&setup.harness), Some(setup.first.clone()));
    assert!(!asking(&setup.harness), "nothing unsaved: no question");

    setup.log.edit();
    click(&mut setup.harness, "Open the other");
    until_opened(&mut setup.harness);
    assert!(asking(&setup.harness), "a new change asks again");
    click(&mut setup.harness, "Close without saving");
    until_opened(&mut setup.harness);
    assert_eq!(folder(&setup.harness), Some(setup.other.clone()));

    setup.log.edit();
    click(&mut setup.harness, "Close the project");
    assert!(asking(&setup.harness), "asked once more");
    click(&mut setup.harness, "Keep working");
    assert_eq!(folder(&setup.harness), Some(setup.other.clone()));
}

fn request_close(harness: &mut Harness<'_, easylabs_gui::App>) {
    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
}

fn commands(harness: &Harness<'_, easylabs_gui::App>) -> Vec<ViewportCommand> {
    harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default()
}

#[test]
fn a_change_in_the_frame_the_window_closes_in_keeps_it_open() {
    for change in CHANGES {
        let mut setup = setup("consent-close", true);
        setup.log.edit();
        request_close(&mut setup.harness);
        setup.harness.run_steps(2);
        assert!(asking(&setup.harness));
        setup
            .harness
            .get_all_by_role_and_label(Role::Button, "Close without saving")
            .next()
            .unwrap()
            .click();
        setup.harness.step();
        assert!(
            commands(&setup.harness).contains(&ViewportCommand::Close),
            "the window is told to close"
        );
        // The frame in which the window closes: the change happens before or in it.
        match change {
            // An edit while the area draws, in the very frame of the close.
            Change::Edit => setup.log.get().edit_on_draw = true,
            Change::SaveThenEdit => {
                setup.log.get().unsaved = false;
                setup.harness.step();
                setup.log.edit();
            }
            Change::Background => setup.log.get().background_edit = true,
            Change::ProjectFlag => setup.log.get().project_flag = Some(true),
            Change::None => {}
        }
        request_close(&mut setup.harness);
        setup.harness.step();
        let cancelled = commands(&setup.harness).contains(&ViewportCommand::CancelClose);
        if change == Change::None {
            assert!(!cancelled, "nothing changed: the window closes");
        } else {
            assert!(cancelled, "{change:?}: the window stays open");
            setup.harness.run_steps(2);
            assert!(asking(&setup.harness), "{change:?}: asked again");
        }
    }
}
