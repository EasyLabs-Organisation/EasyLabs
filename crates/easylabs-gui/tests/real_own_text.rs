//! The way every beginner goes, on the real core and the real worker: add a text of one's
//! own, train with it, see the run finish, and measure it on the part held back, without
//! typing a path or a number.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::real::live_core;
use common::{WIDE, harness_with, home, press, project_folder, save_settings, scratch_folder};
use easylabs_gui::{Areas, CoreDatasets, DataArea, FileDialogs, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{Area, Core, NewProject, ProjectInfo, RunId, RunState, TaskContext};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// How long the window may take for what the real worker computes; only a bound for a
/// test that fails, never a reason to pass.
const RUN_PATIENCE: Duration = Duration::from_secs(300);

/// Dialogs that choose the project for a folder and the text of the person for a file.
#[derive(Debug)]
struct Chosen {
    project: PathBuf,
    text: PathBuf,
}

impl FileDialogs for Chosen {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        Some(self.project.clone())
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        Some(self.text.clone())
    }
}

fn shows(harness: &Harness<'_, easylabs_gui::App>, part: &str) -> bool {
    harness.query_all_by_label_contains(part).next().is_some()
}

/// Steps frames until the window shows `part`.
#[track_caller]
fn until_shown(harness: &mut Harness<'_, easylabs_gui::App>, part: &str) {
    let started = Instant::now();
    while !shows(harness, part) {
        assert!(started.elapsed() < RUN_PATIENCE, "never shown: {part}");
        std::thread::sleep(Duration::from_millis(20));
        harness.step();
    }
}

/// Brings the button `label` into view, clicks it and draws one frame. More is not awaited:
/// the click may start what takes long.
#[track_caller]
fn press_button(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    common::control(harness, Role::Button, label).scroll_to_me();
    harness.run();
    common::control(harness, Role::Button, label).click();
    harness.step();
}

#[track_caller]
fn click(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    press_button(harness, label);
    common::wait_until_idle(harness);
}

/// A window with a new project open, whose file dialog gives the file "My story.txt" with
/// `story`; and the core and the project behind it.
fn window_with(
    test: &str,
    story: &str,
) -> (
    Harness<'static, easylabs_gui::App>,
    Arc<dyn Core>,
    ProjectInfo,
) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |_| {});
    let text = scratch.join("My story.txt");
    std::fs::write(&text, story).unwrap();
    let core = live_core(&scratch);
    let request = NewProject {
        template: "tiny-bytes".to_owned(),
        folder: project_folder(&scratch),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    let project = core
        .create_project(&request, &TaskContext::detached())
        .unwrap();
    let datasets = Arc::new(CoreDatasets::new(Arc::clone(&core)));
    let areas = Areas::standard().with(Box::new(DataArea::with_source(datasets)));
    let services = Services::new(Arc::clone(&core), home(&scratch))
        .with_files(Arc::new(Chosen {
            project: project_folder(&scratch),
            text,
        }))
        .with_fonts(Arc::new(NoFonts));
    let mut harness = harness_with(services, areas, WIDE);
    common::open_project(&mut harness);
    (harness, core, project)
}

/// From the recipe to its file dialog. Choosing the file is all there is to do: the recipe
/// learns from it then, and the area stays on screen. What came of the file stands in the area
/// Data, which is in front afterwards.
#[track_caller]
fn add_from_the_recipe(harness: &mut Harness<'_, easylabs_gui::App>) {
    press(harness, Modifiers::CTRL, Key::Num4);
    until_shown(harness, "Suits the model.");
    click(harness, "Add a text file…");
    let started = Instant::now();
    while !is_chosen(harness, "my_story") {
        assert!(started.elapsed() < RUN_PATIENCE, "the text is not chosen");
        std::thread::sleep(Duration::from_millis(20));
        harness.step();
    }
    common::wait_until_idle(harness);
    assert_eq!(harness.state().state().area, Area::Train);
    press(harness, Modifiers::CTRL, Key::Num3);
    until_shown(harness, "my_story");
    assert_eq!(harness.state().state().area, Area::Data);
    common::wait_until_idle(harness);
}

/// Whether the recipe learns from the dataset `name`.
fn is_chosen(harness: &Harness<'_, easylabs_gui::App>, name: &str) -> bool {
    harness
        .query_by_role_and_label(Role::RadioButton, name)
        .is_some_and(|row| row.accesskit_node().toggled() == Some(Toggled::True))
}

/// Back to the recipe with the new dataset, and one run with it until it is finished.
#[track_caller]
fn train_with_it(
    harness: &mut Harness<'_, easylabs_gui::App>,
    core: &Arc<dyn Core>,
    project: &ProjectInfo,
) -> RunId {
    press(harness, Modifiers::CTRL, Key::Num4);
    until_shown(harness, "Suits the model.");
    assert!(is_chosen(harness, "my_story"));

    // The window is busy as long as the run goes on, so nothing waits for it to rest.
    press_button(harness, "Start training");
    until_shown(harness, "finished after 30 steps");
    let runs = core.runs(project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state, RunState::Finished);
    let detail = core.run_detail(project, &runs[0].run).unwrap();
    assert_eq!(detail.recipe.data, "data/my_story.json");
    runs[0].run.clone()
}

/// The names of the parts of the dataset "my_story" and the text of each.
fn parts(core: &Arc<dyn Core>, project: &ProjectInfo) -> Vec<(String, String)> {
    let datasets = core.datasets(project, &TaskContext::detached()).unwrap();
    let story = datasets
        .into_iter()
        .find(|dataset| dataset.manifest.name == "my_story")
        .unwrap();
    let splits = story.manifest.splits.into_iter();
    splits
        .map(|split| {
            let text = std::fs::read_to_string(project.folder.join(&split.file)).unwrap();
            (split.name, text)
        })
        .collect()
}

#[test]
fn a_text_that_repeats_itself_is_added_in_one_part_trained_with_and_finished() {
    let story = "Once upon a time a fox lived at the edge of a wood.\n".repeat(20);
    let (mut harness, core, project) = window_with("real-own-text", &story);
    add_from_the_recipe(&mut harness);
    // One line again and again cannot be divided: it is added all the same, and that is said.
    until_shown(&mut harness, "Too small to divide");
    let parts = parts(&core, &project);
    assert_eq!(parts, [("train".to_owned(), story)]);
    train_with_it(&mut harness, &core, &project);
}

#[test]
fn a_text_of_ones_own_is_measured_on_the_part_held_back() {
    // Forty paragraphs of two lines; no line is there twice.
    let paragraph = |day: u32| {
        format!(
            "On day {day} the fox walked {day} miles along the river.\n\
             There it met {day} frogs and asked them for the way home.\n"
        )
    };
    let story = (1..=40).map(paragraph).collect::<Vec<_>>().join("\n");
    let (mut harness, core, project) = window_with("real-own-text-parts", &story);
    add_from_the_recipe(&mut harness);
    until_shown(&mut harness, "72 entries, ");
    until_shown(&mut harness, "8 entries, ");
    let parts = parts(&core, &project);
    let names: Vec<&str> = parts.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["train", "validation"]);
    // Every paragraph is in one of the parts as a whole.
    for day in 1..=40 {
        let whole = paragraph(day);
        let holding = parts.iter().filter(|(_, text)| text.contains(&whole));
        assert_eq!(holding.count(), 1, "paragraph {day}");
    }

    train_with_it(&mut harness, &core, &project);
    common::wait_until_idle(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    // The newest finished run is chosen by itself.
    until_shown(&mut harness, "1 of 1 selected");
    common::wait_until_idle(&mut harness);
    click(&mut harness, "More for the runs");
    click(&mut harness, "Check on unseen data…");
    // The part held back is preselected: nothing has to be chosen.
    until_shown(&mut harness, "Unseen data is the part of the dataset");
    common::wait_until_idle(&mut harness);
    // The worker computes: only what it finds is waited for.
    press_button(&mut harness, "Check now (1)");
    let measured = "On the part “For checking” of the dataset “my_story”.";
    until_shown(&mut harness, measured);
    until_shown(&mut harness, "The model guessed right in ");
    assert!(!shows(&harness, "This is the data the run was trained on"));
}
