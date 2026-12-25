//! Helpers shared by the tests of the window: a scratch folder, a prepared `FakeCore`,
//! services, a harness, and a recording area that stands in for a real one.

#![allow(dead_code)]

pub mod asking;
pub mod filled;
pub mod gated;
pub mod pictures;
pub mod real;
pub mod recording;

use easylabs_gui::{App, AppOptions, Areas, FileDialogs, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use easylabs_update::Version;
use easylabs_workbench::{
    AppSettings, Core, Difficulty, EasyLabsHome, FakeCore, FakeCoreBuilder, LocalizedText,
    NewProject, TaskContext, TemplateInfo,
};
use egui::{Key, Modifiers, Pos2, Vec2, vec2};
use egui_kittest::Harness;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

/// How long a test waits for a background task before it gives up.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// How many frames `Harness::run` may take before it counts as restless.
pub const MAX_STEPS: u64 = 16;

/// The size of a laptop window.
pub const WIDE: Vec2 = vec2(1280.0, 800.0);

/// The Ctrl key as Windows and Linux hand it to egui: held as Ctrl and as the key for commands.
/// The window takes either for a shortcut, a text field (select all) listens to the second one.
pub const CTRL: Modifiers = Modifiers {
    ctrl: true,
    command: true,
    ..Modifiers::NONE
};

/// A fresh, empty folder for one test, inside the target folder of the build (never in a
/// folder of the user).
pub fn scratch_folder(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "easylabs-gui-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A folder for projects that is nowhere: the same on every computer, for a picture that shows
/// where new projects go.
pub const PROJECTS_NOWHERE: &str = "Q:/nowhere/EasyLabs";

/// The EasyLabs folder inside `scratch`.
pub fn home(scratch: &Path) -> EasyLabsHome {
    EasyLabsHome::at(scratch.join("home"))
}

/// The folder of the test project inside `scratch`.
pub fn project_folder(scratch: &Path) -> PathBuf {
    scratch.join("project")
}

/// Settings as a user leaves them who already chose English, changed by `change`, written
/// to the EasyLabs folder of `scratch`.
pub fn save_settings(scratch: &Path, change: impl FnOnce(&mut AppSettings)) {
    let mut settings = AppSettings {
        language: Some(Language::En),
        ..AppSettings::default()
    };
    change(&mut settings);
    settings.save(&home(scratch)).unwrap();
}

fn text(en: &str, de: &str) -> LocalizedText {
    LocalizedText {
        en: en.to_owned(),
        de: de.to_owned(),
    }
}

/// A fake core with one template, answering after `delay`.
pub fn fake_core(delay: Duration) -> Arc<FakeCore> {
    Arc::new(fake_core_builder().delay(delay).build())
}

/// What makes a fake core with one template, for a test that adds more to it.
pub fn fake_core_builder() -> FakeCoreBuilder {
    FakeCore::builder().template(TemplateInfo {
        id: "tiny".to_owned(),
        title: text("Tiny network", "Kleines Netz"),
        summary: text("Learns a pattern.", "Lernt ein Muster."),
        explanation: text("A small example.", "Ein kleines Beispiel."),
        own_text: false,
        difficulty: Difficulty::Beginner,
    })
}

/// Makes the project of `scratch` in `core`, so that it can be opened.
pub fn create_project(core: &FakeCore, scratch: &Path) {
    create_project_in(core, &project_folder(scratch));
}

/// Makes a project in `folder` in `core`, a folder that needs not exist: the fake core
/// keeps its projects in memory.
pub fn create_project_in(core: &FakeCore, folder: &Path) {
    let request = NewProject {
        template: "tiny".to_owned(),
        folder: folder.to_path_buf(),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    core.create_project(&request, &TaskContext::detached())
        .unwrap();
}

/// File dialogs that always choose the same folder at once.
#[derive(Debug)]
pub struct FixedFolder(pub PathBuf);

impl FileDialogs for FixedFolder {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        Some(self.0.clone())
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

/// Services for `core` and the folders of `scratch`; a folder dialog chooses the project.
pub fn services(core: Arc<FakeCore>, scratch: &Path) -> Services {
    services_of(core, scratch)
}

/// The version the window names in the tests. It stays when the program gets its next one, and
/// with it stay the comparison pictures that show it.
pub const VERSION: &str = "0.1.0-dev.0";

/// Services for any `core` and the folders of `scratch`; a folder dialog chooses the
/// project.
pub fn services_of(core: Arc<dyn Core>, scratch: &Path) -> Services {
    Services::new(core, home(scratch))
        .with_version(Version::parse(VERSION).unwrap())
        .with_files(Arc::new(FixedFolder(project_folder(scratch))))
        .with_fonts(Arc::new(NoFonts))
}

/// A harness of `size` with the standard areas, after its first frames and the background
/// work they started.
pub fn harness(services: Services, size: Vec2) -> Harness<'static, App> {
    harness_with(services, Areas::standard(), size)
}

/// A harness of `size` with `areas`, after its first frames and the background work they
/// started (the window reads the commands of the command line at once).
pub fn harness_with(services: Services, areas: Areas, size: Vec2) -> Harness<'static, App> {
    let mut harness = harness_started(services, areas, size);
    wait_until_idle(&mut harness);
    harness
}

/// A harness of `size` with `areas`, right after it was built, while the background work
/// of its start may still run.
pub fn harness_started(services: Services, areas: Areas, size: Vec2) -> Harness<'static, App> {
    // Every frame of a harness counts as a quarter of a second, and how many frames a test takes
    // depends on its background work.
    harness_started_as(services, areas, size, true)
}

/// As [`harness_started`]; without `messages_stay`, what the window said last goes after its
/// time, as in the program.
pub fn harness_started_as(
    services: Services,
    areas: Areas,
    size: Vec2,
    messages_stay: bool,
) -> Harness<'static, App> {
    let options = AppOptions {
        messages_stay,
        ..still()
    };
    harness_with_options(services, areas, size, options)
}

/// A harness like [`harness_started`] with the window made as `options` say.
pub fn harness_with_options(
    services: Services,
    areas: Areas,
    size: Vec2,
    options: AppOptions,
) -> Harness<'static, App> {
    // A background task that ends during a run wakes the window, and a new widget or a scroll
    // bar that appears asks for one frame more; rest itself is checked with `assert_idle`.
    harness_of_steps(services, areas, size, options, MAX_STEPS)
}

/// A harness like [`harness_started`] that drew two frames and no more, whatever the window
/// still wants to do. The test draws every further one with [`Harness::step`].
pub fn harness_after_two_frames(
    services: Services,
    areas: Areas,
    size: Vec2,
) -> Harness<'static, App> {
    // The first frame is drawn while the harness is made, and the second one looks whether the
    // window rests.
    harness_of_steps(services, areas, size, still(), 0)
}

/// A window without motion that shows every background task at once and keeps what it said last.
fn still() -> AppOptions {
    AppOptions {
        reduce_motion: true,
        messages_stay: true,
        task_rows_after: Duration::ZERO,
        ..AppOptions::default()
    }
}

fn harness_of_steps(
    services: Services,
    areas: Areas,
    size: Vec2,
    options: AppOptions,
    steps: u64,
) -> Harness<'static, App> {
    Harness::builder()
        .with_size(size)
        .with_max_steps(steps)
        .renderer(pictures::software_renderer())
        .build_eframe(move |cc| App::with_areas(cc, services, areas, options).unwrap())
}

/// Steps frames until `done` holds and the window rests, waiting for background tasks in
/// between; fails after [`PATIENCE`].
///
/// `done` is asked before a frame and after it: a task that ends while a frame is drawn is
/// over for the program and still missing in the picture. The rest belongs to what is waited
/// for: what a click asks for may start with the frame after it, and the end of one task may
/// start the next. A running job wakes the window with every message, so there is no bound on
/// the number of frames; the window rests between two messages.
#[track_caller]
pub fn settle(harness: &mut Harness<'_, App>, what: &str, done: impl Fn(&App) -> bool) {
    let started = Instant::now();
    let mut quiet_frames = 0;
    while quiet_frames < 3 {
        let over = done(harness.state());
        harness.step();
        if over && done(harness.state()) && asks_no_frame(harness) {
            quiet_frames += 1;
        } else {
            quiet_frames = 0;
            assert!(started.elapsed() < PATIENCE, "gave up waiting: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Whether the last frame asked for no other one right away.
pub fn asks_no_frame(harness: &Harness<'_, App>) -> bool {
    harness
        .output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_none_or(|viewport| viewport.repaint_delay > Duration::ZERO)
}

/// Presses `key` with `modifiers` and waits until the window is idle again: a key may
/// change a setting or start a task.
#[track_caller]
pub fn press(harness: &mut Harness<'_, App>, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    wait_until_idle(harness);
}

/// Clicks at `at`, whatever lies there, and waits until what it starts has ended.
#[track_caller]
pub fn click_at(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.hover_at(at);
    harness.drag_at(at);
    harness.drop_at(at);
    wait_until_idle(harness);
}

/// The control of `role` named `label`, which is there once. Only the button that adds a text is
/// there twice in the area Train while the project has neither a run nor a text: in the recipe,
/// and where the run will be. Then it is the one in the recipe, which is drawn first.
#[track_caller]
pub fn control<'a>(
    harness: &'a Harness<'_, App>,
    role: egui::accesskit::Role,
    label: &'a str,
) -> egui_kittest::Node<'a> {
    use egui_kittest::kittest::Queryable as _;
    let offered = harness.state().texts().text("train_data.add") == label;
    let mut found = harness.get_all_by_role_and_label(role, label);
    let first = found.next();
    let more = found.count();
    assert!(
        more <= usize::from(offered),
        "“{label}” is there {} times",
        more + 1
    );
    first.unwrap()
}

/// Opens the project of the scratch folder with Ctrl+O and waits until it is open and the
/// work it started (reading its blocks, saving it as a recent project) has ended.
#[track_caller]
pub fn open_project(harness: &mut Harness<'_, App>) {
    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    settle(harness, "the project opens and its work ends", |app| {
        app.state().project.is_some() && !app.is_busy()
    });
}

/// Steps frames until no background work is under way, then lets the window come to rest;
/// saved settings are on disk then.
///
/// A test follows every click or key that may change a setting or start a task with this,
/// not with a fixed number of frames: a task that ends wakes the window, and the frames of
/// that wake would fall into whatever the test does next.
#[track_caller]
pub fn wait_until_idle(harness: &mut Harness<'_, App>) {
    settle(harness, "the background work ends", |app| !app.is_busy());
}

/// What the status bar tells a screen reader about itself: when EasyLabs uses the network.
#[track_caller]
pub fn told_with_the_status_bar(harness: &Harness<'_, App>) -> String {
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    let name = harness.state().texts().text("shell.status_bar");
    harness
        .get_by_role_and_label(egui::accesskit::Role::Region, &name)
        .accesskit_node()
        .description()
        .unwrap_or_default()
}

/// Chooses `entry` in the menu behind the name of the open project, and waits until what it
/// starts has ended.
#[track_caller]
pub fn choose_in_project_menu(harness: &mut Harness<'static, App>, entry: &str) {
    use egui_kittest::kittest::Queryable as _;
    let open = harness.state().state().project.as_ref();
    let name = open.expect("a project is open").info.file.name.clone();
    let texts = harness.state().texts();
    let menu = texts.format("shell.project", &[("name", name.as_str())]);
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, &menu)
        .click();
    wait_until_idle(harness);
    menu_entry(harness, &menu, entry).click();
    wait_until_idle(harness);
}

/// Scrolls each button of the open menu `menu` into view: the names of all of them, and what
/// stays outside the window of the program even then.
#[track_caller]
pub fn reach_the_menu(
    harness: &mut Harness<'static, App>,
    menu: &str,
) -> (Vec<String>, Vec<String>) {
    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    let names: Vec<String> = harness
        .get_by_role_and_label(Role::Menu, menu)
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    let mut outside = Vec::new();
    for name in &names {
        menu_entry(harness, menu, name).scroll_to_me();
        harness.run();
        let window = harness.ctx.content_rect().expand(0.5);
        let rect = menu_entry(harness, menu, name).rect();
        if !window.contains_rect(rect) {
            outside.push(format!("“{name}” at {rect:?} leaves {window:?}"));
        }
    }
    (names, outside)
}

#[track_caller]
fn menu_entry<'a>(
    harness: &'a Harness<'static, App>,
    menu: &'a str,
    name: &'a str,
) -> egui_kittest::Node<'a> {
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    harness
        .get_by_role_and_label(egui::accesskit::Role::Menu, menu)
        .children_recursive()
        .find(|node| node.accesskit_node().label().as_deref() == Some(name))
        .unwrap_or_else(|| panic!("the menu “{menu}” has no entry “{name}”"))
}
