//! How the area Start looks: every control named in every theme and preset, text kept
//! inside its pane at the largest size, a small window, rest without input, and comparison
//! pictures of the main states in light and dark.

mod common;
mod start_support;

use common::{
    FixedFolder, WIDE, create_project_in, fake_core, open_project, press, scratch_folder, services,
};
use easylabs_egui_kit::testing::{assert_idle, assert_named, region_rect};
use easylabs_gui::{App, CoreTemplates, Preset, TemplateSource};
use easylabs_i18n::Language;
use easylabs_theme::Scale;
use easylabs_workbench::{AppSettings, CoreFailure, CoreMethod, FakeCore, ThemeChoice};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use egui_kittest::{Harness, SnapshotResults};
use start_support::{
    click, english, make_project, pointer, progress_file, shown, start_with, step_on, type_into,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The name of the main pane of Start.
const MAIN: &str = "Learn and begin";

fn window(
    scratch: &Path,
    size: Vec2,
    change: impl FnOnce(&mut AppSettings),
) -> Harness<'static, App> {
    english(scratch, change);
    start_with(services(fake_core(Duration::ZERO), scratch), None, size)
}

/// Fails if a text or control inside the region `name` reaches past its right edge.
#[track_caller]
fn assert_inside(harness: &Harness<'_, App>, name: &str) {
    let region = region_rect(harness, name).expect("the region is shown");
    let outside: Vec<String> = harness
        .root()
        .query_all_by(|node| node.bounding_box().is_some())
        .filter_map(|node| {
            let rect = node.rect();
            let inside = region.intersects(rect) && rect.min.x >= region.min.x - 1.0;
            (inside && rect.max.x > region.max.x + 1.0).then(|| {
                format!(
                    "{:?} {:?} {rect:?}",
                    node.accesskit_node().role(),
                    node.accesskit_node().label()
                )
            })
        })
        .collect();
    assert!(
        outside.is_empty(),
        "past the edge of {name}:\n{}",
        outside.join("\n")
    );
}

#[test]
fn every_control_is_named_in_every_theme_and_preset() {
    for theme in [
        ThemeChoice::Dark,
        ThemeChoice::Light,
        ThemeChoice::HighContrast,
    ] {
        for preset in [Preset::Calm, Preset::Balanced, Preset::Dense] {
            let scratch = scratch_folder("look-named");
            let mut harness = window(&scratch, WIDE, |settings| {
                preset.apply(settings);
                settings.appearance.theme = theme;
            });
            assert_named(&harness);
            click(&mut harness, "Open “Train your first model”");
            assert_named(&harness);
            click(&mut harness, "Back to Start");
            click(&mut harness, "Open the glossary");
            assert_named(&harness);
        }
    }
}

#[test]
fn text_stays_inside_its_pane_at_the_largest_size() {
    let scratch = scratch_folder("look-largest");
    let mut harness = window(&scratch, WIDE, |settings| {
        settings.appearance.scale_percent = Scale::MAX;
        settings.appearance.text_size_percent = Scale::MAX;
        settings.recent_projects = vec!["Q:/nowhere/old-project".to_owned()];
    });
    assert_inside(&harness, MAIN);
    assert_inside(&harness, "Recent projects");
    click(&mut harness, "Open “Train your first model”");
    assert_inside(&harness, MAIN);
    click(&mut harness, "Back to Start");
    click(&mut harness, "Open the glossary");
    assert_inside(&harness, MAIN);
}

#[test]
fn a_small_window_shows_the_panes_as_tabs_and_keeps_everything_reachable() {
    let scratch = scratch_folder("look-small");
    let mut harness = window(&scratch, vec2(480.0, 360.0), |_| {});
    assert_named(&harness);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Open “Train your first model”")
            .is_some()
    );
    click(&mut harness, "Open “Train your first model”");
    assert!(shown(&harness, "Step 1 of 10"));
    assert_named(&harness);
}

#[test]
fn the_area_rests_without_input() {
    let scratch = scratch_folder("look-rest");
    let mut harness = window(&scratch, WIDE, |_| {});
    assert_idle(&mut harness);
    click(&mut harness, "Open “Train your first model”");
    assert_idle(&mut harness);
    click(&mut harness, "Back to Start");
    click(&mut harness, "Open the glossary");
    assert_idle(&mut harness);
}

/// Takes the picture `name` without the pointer in it.
fn snap(results: &mut SnapshotResults, harness: &mut Harness<'static, App>, name: String) {
    harness.remove_cursor();
    harness.run();
    common::pictures::compare(results, harness, &name);
}

/// Takes the pictures of the main states in `theme` as `start_<state>_<name>`.
fn pictures(results: &mut SnapshotResults, theme: ThemeChoice, name: &str) {
    let scratch = scratch_folder("look-pictures");
    // A folder that is nowhere, the same on every computer, so that the picture is too.
    let mut harness = window(&scratch, WIDE, |settings| {
        settings.appearance.theme = theme;
        settings.recent_projects = vec!["Q:/nowhere/old-project".to_owned()];
    });
    snap(results, &mut harness, format!("start_overview_{name}"));

    click(&mut harness, "Open “Train your first model”");
    click(&mut harness, "Next");
    snap(results, &mut harness, format!("start_task_{name}"));

    for _ in 0..7 {
        step_on(&mut harness);
    }
    pointer(
        &mut harness,
        Role::RadioButton,
        "It trains the model a little more on your input.",
    );
    snap(results, &mut harness, format!("start_question_{name}"));

    click(&mut harness, "Back to Start");
    click(&mut harness, "Open the glossary");
    type_into(&mut harness, "Search the glossary", "loss");
    pointer(&mut harness, Role::Button, "Loss");
    snap(results, &mut harness, format!("start_glossary_{name}"));
}

/// A folder of own lessons whose only one cannot be read. Its name starts at the folder of this
/// crate, where the tests run: the page shows it, and with a name that is as long as the place
/// where the source lies the page would not be equally long on every computer.
const BROKEN_LESSONS: &str = "tests/broken-lessons";

/// The picture of the problems: a damaged progress file and a broken own lesson.
fn problems(results: &mut SnapshotResults, theme: ThemeChoice, name: &str) {
    let scratch = scratch_folder("look-problems");
    let file = progress_file(&scratch);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "not progress").unwrap();
    let own = file.with_file_name("own-lessons-folder.txt");
    std::fs::write(own, BROKEN_LESSONS).unwrap();
    let mut harness = window(&scratch, WIDE, |settings| {
        settings.appearance.theme = theme;
    });
    harness.run();
    assert!(shown(&harness, "broken.toml was not read"));
    snap(results, &mut harness, format!("start_problems_{name}"));
}

/// A folder that is nowhere, the same on every computer, so that a picture is too. It is
/// written with `/`, which every system reads as the end of a folder name.
const NOWHERE: &str = "Q:/nowhere/my-texts";

/// The folder all projects go to in the pictures. The folder of a project in it is written the
/// same way on every system, because nothing but its name follows.
const PROJECTS: &str = "Q:/nowhere/EasyLabs/";

/// A window on `core` whose folder dialog chooses [`NOWHERE`], with projects in [`PROJECTS`].
fn window_nowhere(
    scratch: &Path,
    core: &Arc<FakeCore>,
    change: impl FnOnce(&mut AppSettings),
) -> Harness<'static, App> {
    english(scratch, change);
    let templates: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let services = services(core.clone(), scratch)
        .with_files(Arc::new(FixedFolder(PathBuf::from(NOWHERE))))
        .with_projects_folder(PROJECTS);
    start_with(services, Some(templates), WIDE)
}

/// What a person meets on the first day: the question what a new project is to be called, a
/// project that could not be made, a folder that holds no project, and lesson 1 beside a
/// project they already have.
#[test]
fn pictures_of_the_first_day() {
    let mut results = SnapshotResults::new();

    for (theme, language, name) in [
        (ThemeChoice::Light, Language::En, "start_naming_light"),
        (ThemeChoice::Dark, Language::De, "start_naming_dark_de"),
    ] {
        let scratch = scratch_folder("look-naming");
        let core = fake_core(Duration::ZERO);
        let mut harness = window_nowhere(&scratch, &core, |settings| {
            settings.appearance.theme = theme;
            settings.language = Some(language);
        });
        click(
            &mut harness,
            match language {
                Language::En => "Create a project from “Tiny network”…",
                Language::De => "Projekt aus „Kleines Netz“ anlegen …",
            },
        );
        snap(&mut results, &mut harness, name.to_owned());
    }

    let core = fake_core(Duration::ZERO);
    let refused = CoreFailure::other("EL-CORE-003", "the folder is not usable");
    core.set_failure(CoreMethod::CreateProject, Some(refused));
    let scratch = scratch_folder("look-not-made");
    let mut harness = window_nowhere(&scratch, &core, |settings| {
        settings.appearance.theme = ThemeChoice::Light;
    });
    make_project(&mut harness, "Tiny network");
    harness
        .get_by_role_and_label(Role::Button, "Another name or place…")
        .scroll_to_me();
    let name = "start_not_made_light".to_owned();
    snap(&mut results, &mut harness, name);

    let core = fake_core(Duration::ZERO);
    let refused = CoreFailure::other("EL-CORE-002", "it has no easylabs.toml");
    core.set_failure(CoreMethod::OpenProject, Some(refused));
    let scratch = scratch_folder("look-wrong-folder");
    let mut harness = window_nowhere(&scratch, &core, |settings| {
        settings.appearance.theme = ThemeChoice::Dark;
        settings.language = Some(Language::De);
    });
    press(&mut harness, Modifiers::CTRL, Key::O);
    let name = "start_wrong_folder_dark_de".to_owned();
    snap(&mut results, &mut harness, name);

    let core = fake_core(Duration::ZERO);
    create_project_in(&core, Path::new(NOWHERE));
    let scratch = scratch_folder("look-take-project");
    let mut harness = window_nowhere(&scratch, &core, |settings| {
        settings.appearance.theme = ThemeChoice::Light;
    });
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num1);
    click(&mut harness, "Open “Train your first model”");
    click(&mut harness, "Next");
    let name = "start_take_project_light".to_owned();
    snap(&mut results, &mut harness, name);
}

#[test]
fn pictures_of_the_main_states_in_light_and_dark() {
    let mut results = SnapshotResults::new();
    for (theme, name) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        pictures(&mut results, theme, name);
        problems(&mut results, theme, name);
    }
}
