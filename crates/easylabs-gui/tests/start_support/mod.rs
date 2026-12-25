//! Helpers for the tests of the area Start: a window on Start with the lessons read, ways to
//! reach a control by pointer or by keyboard alone, and the files of the progress.

#![allow(dead_code)]

use crate::common::{
    PATIENCE, WIDE, fake_core, harness_with, home, save_settings, services, settle,
};
use easylabs_gui::{
    App, AreaContext, AreaView, Areas, FileDialogs, Services, StartArea, TemplateSource,
};
use easylabs_workbench::{AppSettings, Area, Navigation, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The most Tab presses a test allows to reach one control.
const MOST_TABS: usize = 600;

/// The steps of lesson 1, in order.
pub const LESSON_ONE: [&str; 10] = [
    "areas",
    "start",
    "design",
    "data",
    "train",
    "try-out",
    "what-happened",
    "words",
    "check",
    "try-it-yourself",
];

/// The title of lesson 1 in English.
pub const LESSON_ONE_TITLE: &str = "Train your first model";

/// The folder all projects go to in a window on `scratch`.
pub fn projects_folder(scratch: &Path) -> PathBuf {
    home(scratch).root().join("projects")
}

/// The name of the button that begins a project from the template `title`.
pub fn create_from(title: &str) -> String {
    format!("Create a project from “{title}”…")
}

/// Makes a project from the template `title` with the name the question proposes.
#[track_caller]
pub fn make_project(harness: &mut Harness<'_, App>, title: &str) {
    click(harness, &create_from(title));
    click(harness, "Create");
}

/// The file of the progress in the EasyLabs folder of `scratch`.
pub fn progress_file(scratch: &Path) -> PathBuf {
    home(scratch).root().join("learning").join("progress.toml")
}

/// How many steps of lesson 1 are done, as the EasyLabs folder of `scratch` keeps them: the page
/// of a step says only where the person stands.
pub fn steps_done(scratch: &Path) -> usize {
    let kept = std::fs::read_to_string(progress_file(scratch)).unwrap_or_default();
    LESSON_ONE
        .iter()
        .filter(|step| kept.contains(&format!("\"{step}\"")))
        .count()
}

/// The file of the tasks ticked off by hand in the EasyLabs folder of `scratch`.
pub fn by_hand_file(scratch: &Path) -> PathBuf {
    home(scratch)
        .root()
        .join("learning")
        .join("ticked-off-by-hand.txt")
}

/// Writes settings with English chosen, the areas in the header, and `change`.
pub fn english(scratch: &Path, change: impl FnOnce(&mut AppSettings)) {
    save_settings(scratch, |settings| {
        settings.workspace.navigation = Navigation::TopBar;
        change(settings);
    });
}

/// A window on Start for `scratch` (settings written before), with `services` and the
/// templates of `templates`, after the lessons are read.
pub fn start_with(
    services: Services,
    templates: Option<Arc<dyn TemplateSource>>,
    size: Vec2,
) -> Harness<'static, App> {
    start_in(services, templates, Areas::standard(), size)
}

/// A window like [`start_with`] with the other areas of `areas`.
pub fn start_in(
    services: Services,
    templates: Option<Arc<dyn TemplateSource>>,
    areas: Areas,
    size: Vec2,
) -> Harness<'static, App> {
    let area = match templates {
        Some(source) => StartArea::with_templates(source),
        None => StartArea::new(),
    };
    let areas = areas.with(Box::new(area));
    let mut harness = harness_with(services, areas, size);
    idle(&mut harness);
    harness
}

/// A window on Start for `scratch`, English, wide, without templates, after the lessons are
/// read.
pub fn start(scratch: &Path) -> Harness<'static, App> {
    english(scratch, |_| {});
    start_with(services(fake_core(Duration::ZERO), scratch), None, WIDE)
}

/// Waits until no background task runs.
#[track_caller]
pub fn idle(harness: &mut Harness<'_, App>) {
    settle(harness, "the background tasks end", |app| !app.is_busy());
}

/// Whether a node with exactly `label` is shown (labels of text included).
pub fn shown(harness: &Harness<'_, App>, label: &str) -> bool {
    harness
        .root()
        .query_all_by(|node| {
            node.label().as_deref() == Some(label) || node.value().as_deref() == Some(label)
        })
        .next()
        .is_some()
}

/// Whether a node whose label contains `part` is shown (labels of text included).
pub fn shown_containing(harness: &Harness<'_, App>, part: &str) -> bool {
    harness
        .root()
        .query_all_by(|node| {
            node.label().is_some_and(|label| label.contains(part))
                || node.value().is_some_and(|value| value.contains(part))
        })
        .next()
        .is_some()
}

/// The description of the list item named `name`.
pub fn description_of(harness: &Harness<'_, App>, name: &str) -> String {
    described(harness, Role::ListItem, name)
}

/// What the tile of the template `title` says below its title.
pub fn template_says(harness: &Harness<'_, App>, title: &str) -> String {
    described(harness, Role::Button, &create_from(title))
}

/// The description of the element with `role` and `label`.
fn described(harness: &Harness<'_, App>, role: Role, label: &str) -> String {
    harness
        .get_by_role_and_label(role, label)
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned()
}

/// Clicks the button `label` and waits until the window rests.
#[track_caller]
pub fn click(harness: &mut Harness<'_, App>, label: &str) {
    pointer(harness, Role::Button, label);
    idle(harness);
}

/// How the button that leads on from a step of a lesson is called, in both languages: "Next"
/// once the step is done or only has to be read, "Skip" while its task or question is open.
const LEADS_ON: [&str; 4] = ["Next", "Skip", "Weiter", "Überspringen"];

/// Clicks the button that leads on from the step of a lesson shown, whatever it is called there.
#[track_caller]
pub fn step_on(harness: &mut Harness<'_, App>) {
    let shown = |label: &&str| {
        harness
            .query_by_role_and_label(Role::Button, label)
            .is_some()
    };
    let label = LEADS_ON
        .into_iter()
        .find(shown)
        .expect("a step that another one follows");
    click(harness, label);
}

/// Scrolls the control with `role` and `label` into view, as a person would, and clicks it.
#[track_caller]
pub fn pointer(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(role, label).click();
    harness.run();
    idle(harness);
}

/// Whether the button `label` can be used.
pub fn enabled(harness: &Harness<'_, App>, label: &str) -> bool {
    !harness
        .get_by_role_and_label(Role::Button, label)
        .accesskit_node()
        .is_disabled()
}

/// Presses Tab until the control with `role` and `label` has the keyboard focus; fails if
/// it is never reached.
#[track_caller]
pub fn tab_to(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    for _ in 0..MOST_TABS {
        let focused = harness
            .query_by_role_and_label(role, label)
            .is_some_and(|node| node.is_focused());
        if focused {
            return;
        }
        harness.key_press(Key::Tab);
        harness.run();
    }
    panic!("Tab never reached {role:?} “{label}”");
}

/// Reaches the button `label` with Tab and presses Enter, then waits until the window
/// rests.
#[track_caller]
pub fn press_button(harness: &mut Harness<'_, App>, label: &str) {
    tab_to(harness, Role::Button, label);
    harness.key_press(Key::Enter);
    harness.run();
    idle(harness);
}

/// Reaches the control with `role` and `label` with Tab and presses Space.
#[track_caller]
pub fn press_space(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    tab_to(harness, role, label);
    harness.key_press(Key::Space);
    harness.run();
    idle(harness);
}

/// Presses `key` with `modifiers` and waits until the window rests.
pub fn keys(harness: &mut Harness<'_, App>, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    harness.run();
    idle(harness);
}

/// Puts the keyboard focus into the text field `label` and types `text` there.
pub fn type_into(harness: &mut Harness<'_, App>, label: &str, text: &str) {
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .type_text(text);
    harness.run();
}

/// A small stand-in for the area Train: a view that counts as built and draws no
/// placeholder. Lessons in a window with it treat Train as a place that exists.
pub struct TrainStandIn;

impl AreaView for TrainStandIn {
    fn area(&self) -> Area {
        Area::Train
    }

    fn pane_ui(&mut self, ui: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {
        ui.label("Recipe, devices and runs");
    }
}

/// The standard areas with [`TrainStandIn`] in place of the placeholder of Train.
pub fn with_train() -> Areas {
    Areas::standard().with(Box::new(TrainStandIn))
}

/// An area that is not built: it says so and draws the placeholder "not built yet".
pub struct NotBuilt(pub Area);

impl AreaView for NotBuilt {
    fn area(&self) -> Area {
        self.0
    }

    fn built(&self) -> bool {
        false
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        easylabs_gui::not_built_yet(ui, pane, ctx);
    }
}

/// The standard areas with the placeholder in place of each area of `missing`: a window of
/// a version that does not have these places yet.
pub fn without(missing: &[Area]) -> Areas {
    missing.iter().fold(Areas::standard(), |areas, area| {
        areas.with(Box::new(NotBuilt(*area)))
    })
}

/// The standard areas with Data and Train as placeholders: lesson 1 is then a preview at
/// Data and Train.
pub fn without_data_and_train() -> Areas {
    without(&[Area::Data, Area::Train])
}

/// A folder dialog of the system that hears of a cancel only when it is asked with
/// `pick_folder_until`; asked with `pick_folder`, it waits longer than any test does.
pub struct DialogThatHearsCancels;

impl FileDialogs for DialogThatHearsCancels {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        std::thread::sleep(PATIENCE * 3);
        None
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }

    fn pick_folder_until(&self, _title: &str, cancelled: &dyn Fn() -> bool) -> Option<PathBuf> {
        while !cancelled() {
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

/// Waits until the one background task that can be cancelled shows in the status bar,
/// cancels it there and waits until the window has no work left.
pub fn cancel_the_task_shown(harness: &mut Harness<'_, App>) {
    // The task waits for the dialog, so the window does not become idle: wait for its
    // cancel in the status bar instead.
    let started = Instant::now();
    let cancel_shown = |harness: &Harness<'_, App>| {
        harness
            .query_by_role_and_label(Role::Group, "Running tasks")
            .is_some_and(|tasks| {
                tasks
                    .query_by_role_and_label(Role::Button, "Cancel")
                    .is_some()
            })
    };
    while !cancel_shown(harness) {
        harness.step();
        assert!(
            started.elapsed() < PATIENCE,
            "the task shows in the status bar"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // The status bar takes its height in the frames after the task shows; a click is a
    // pointer at the place of the button, so it waits until the button stays put.
    harness.run();
    harness
        .get_by_role_and_label(Role::Group, "Running tasks")
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    settle(harness, "the cancelled task stops waiting", |app| {
        !app.is_busy()
    });
}
