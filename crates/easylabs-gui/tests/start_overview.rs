//! The overview of Start: at the first start one sentence, one first step that ends in a model
//! that learns, then the lessons and the templates; later the projects and the lesson to go on
//! with come first. "Open project…" is in view in every arrangement of the panes, exactly once,
//! and in a lesson at the task that needs a project.

mod common;
mod start_support;

use common::{WIDE, create_project_in, project_folder, scratch_folder, services, settle};
use easylabs_egui_kit::testing::region_rect;
use easylabs_gui::{App, CoreTemplates, TemplateSource};
use easylabs_i18n::Language;
use easylabs_workbench::{
    Area, CoreFailure, CoreMethod, Difficulty, FakeCore, LocalizedText, TemplateInfo,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, TextStyle, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use start_support::{
    click, create_from, english, idle, keys, make_project, pointer, projects_folder, shown,
    shown_containing, steps_done, template_says,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FIRST_STEP: &str = "Your first model";
const TRAIN_NOW: &str = "Train it now";
const MORE: &str = "Or pick a template yourself";
const GO_ON: &str = "Go on";
const OPEN: &str = "Open project…";

fn template(id: &str, title: &str, own_text: bool) -> TemplateInfo {
    let same = |text: String| LocalizedText {
        en: text.clone(),
        de: text,
    };
    TemplateInfo {
        id: id.to_owned(),
        title: same(title.to_owned()),
        summary: same(format!("Learns the rule of {title}.")),
        explanation: same(format!("The long story of {title}.")),
        own_text,
        difficulty: Difficulty::Beginner,
    }
}

/// A core with three templates, the first of which takes own text.
fn three_templates() -> Arc<FakeCore> {
    Arc::new(
        FakeCore::builder()
            .template(template("tiny", "Alpha", true))
            .template(template("second", "Beta", false))
            .template(template("third", "Gamma", false))
            .build(),
    )
}

fn window(core: &Arc<FakeCore>, scratch: &Path, size: egui::Vec2) -> Harness<'static, App> {
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    start_support::start_with(services(Arc::clone(core), scratch), Some(source), size)
}

/// Where the group or heading `label` starts, from the top.
fn top_of(harness: &Harness<'_, App>, role: Role, label: &str) -> f32 {
    harness.get_by_role_and_label(role, label).rect().min.y
}

fn count(harness: &Harness<'_, App>, label: &str) -> usize {
    harness
        .query_all_by_role_and_label(Role::Button, label)
        .count()
}

#[test]
fn the_first_start_says_what_easylabs_is_and_puts_one_step_in_front() {
    let scratch = scratch_folder("overview-first");
    english(&scratch, |_| {});
    let harness = window(&three_templates(), &scratch, WIDE);
    assert!(shown_containing(
        &harness,
        "build, train and study AI models"
    ));
    assert!(!shown(&harness, GO_ON), "there is nothing to go on with");
    let first = top_of(&harness, Role::Group, FIRST_STEP);
    let lessons = top_of(&harness, Role::Group, "Lessons · 0 of 6 done");
    let more = top_of(&harness, Role::Group, MORE);
    assert!(
        first < lessons && lessons < more,
        "{first} {lessons} {more}"
    );
    let step = harness
        .get_by_role_and_label(Role::Button, TRAIN_NOW)
        .rect();
    assert!(
        harness.ctx.content_rect().contains_rect(step),
        "the first step is in view without scrolling: {step:?}"
    );
}

/// A pane that could only say that there is nothing in it would take a third of the window from
/// the first step.
#[test]
fn the_list_of_projects_takes_room_once_there_is_one() {
    for known in [false, true] {
        let scratch = scratch_folder("overview-list");
        english(&scratch, |settings| {
            if known {
                settings.recent_projects = vec!["Q:/nowhere/old-project".to_owned()];
            }
        });
        let harness = window(&three_templates(), &scratch, WIDE);
        let list = region_rect(&harness, "Recent projects");
        assert_eq!(list.is_some(), known, "{list:?}");
    }
}

/// On a large screen the page is a column in the middle of its pane that is good to read, and
/// the strip below begins where the column does.
#[test]
fn on_a_large_screen_the_page_is_a_column_in_the_middle() {
    let scratch = scratch_folder("overview-column");
    english(&scratch, |_| {});
    let harness = window(&three_templates(), &scratch, vec2(1920.0, 1080.0));
    let body = TextStyle::Body.resolve(&harness.ctx.global_style());
    let line = harness.ctx.fonts_mut(|fonts| fonts.row_height(&body));
    let pane = region_rect(&harness, "Learn and begin").expect("the main pane");
    let card = harness
        .get_by_role_and_label(Role::Group, FIRST_STEP)
        .rect();
    assert!(
        card.width() <= 46.0 * line + 1.0,
        "{card:?}, a line is {line} high"
    );
    assert!(
        (card.center().x - pane.center().x).abs() < 2.0,
        "{card:?} in {pane:?}"
    );
    let open = harness.get_by_role_and_label(Role::Button, OPEN).rect();
    assert!((open.left() - card.left()).abs() < 2.0, "{open:?} {card:?}");
}

/// The folder and the name of the open project.
fn made(harness: &Harness<'_, App>) -> Option<(PathBuf, String)> {
    let project = harness.state().state().project.as_ref()?;
    Some((project.info.folder.clone(), project.info.file.name.clone()))
}

/// One click, and no question: the project has its name and its folder, and what follows is its
/// training.
#[test]
fn the_first_step_makes_a_project_and_goes_on_to_its_training() {
    let scratch = scratch_folder("overview-train-now");
    english(&scratch, |_| {});
    let mut harness = window(&three_templates(), &scratch, WIDE);
    click(&mut harness, TRAIN_NOW);
    let name = "My first model".to_owned();
    let folder = projects_folder(&scratch).join(&name);
    assert_eq!(made(&harness), Some((folder, name)));
    assert_eq!(harness.state().state().area, Area::Train);
}

/// What stands in the folder of the projects already stays as it is.
#[test]
fn the_first_step_takes_a_free_name_beside_what_is_there() {
    let scratch = scratch_folder("overview-train-now-taken");
    std::fs::create_dir_all(projects_folder(&scratch).join("My first model")).unwrap();
    english(&scratch, |_| {});
    let mut harness = window(&three_templates(), &scratch, WIDE);
    click(&mut harness, TRAIN_NOW);
    let name = "My first model 2".to_owned();
    let folder = projects_folder(&scratch).join(&name);
    assert_eq!(made(&harness), Some((folder, name)));
}

/// A project that could not be made is explained where the button is. Both ways on, the same
/// again and another name, still end in the training.
#[test]
fn a_first_step_that_fails_is_explained_and_still_ends_in_the_training() {
    for ways_on in [
        &["Try again"][..],
        &["Another name or place…", "Create"][..],
    ] {
        let scratch = scratch_folder("overview-train-now-failed");
        english(&scratch, |_| {});
        let core = three_templates();
        let full = CoreFailure::other("EL-WB-999", "the disk is full");
        core.set_failure(CoreMethod::CreateProject, Some(full));
        let mut harness = window(&core, &scratch, WIDE);
        click(&mut harness, TRAIN_NOW);
        assert_eq!(made(&harness), None);
        assert_eq!(harness.state().state().area, Area::Start);
        let card = harness
            .get_by_role_and_label(Role::Group, FIRST_STEP)
            .rect();
        let why = harness
            .get_by_role_and_label(Role::Group, "The project could not be created")
            .rect();
        assert!(card.contains_rect(why), "{card:?} {why:?}");

        core.set_failure(CoreMethod::CreateProject, None);
        for label in ways_on {
            click(&mut harness, label);
        }
        let name = "My first model".to_owned();
        let folder = projects_folder(&scratch).join(&name);
        assert_eq!(made(&harness), Some((folder, name)), "{ways_on:?}");
        assert_eq!(harness.state().state().area, Area::Train, "{ways_on:?}");
    }
}

/// Whoever picks a template gives the project a name and sees its model first.
#[test]
fn a_template_picked_from_the_list_asks_for_nothing_but_a_name() {
    let scratch = scratch_folder("overview-first-step");
    english(&scratch, |_| {});
    let mut harness = window(&three_templates(), &scratch, WIDE);
    make_project(&mut harness, "Alpha");
    settle(&mut harness, "the project is made", |app| {
        app.state().project.is_some()
    });
    idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Design);
}

/// The tile of a template says in a sentence what its model learns. What else there is to know
/// stands in the question that follows a click on it, folded away.
#[test]
fn every_template_says_what_it_learns_and_whether_it_takes_own_text() {
    let scratch = scratch_folder("overview-templates");
    english(&scratch, |_| {});
    let mut harness = window(&three_templates(), &scratch, WIDE);
    for (title, data) in [
        ("Alpha", "Also learns from any text of your own."),
        ("Beta", "Learns only from the examples it brings."),
        ("Gamma", "Learns only from the examples it brings."),
    ] {
        let summary = format!("Learns the rule of {title}.");
        assert_eq!(template_says(&harness, title), summary);
        let story = format!("The long story of {title}.");
        click(&mut harness, &create_from(title));
        assert!(
            !shown(&harness, &story),
            "the long explanation of {title} waits"
        );
        pointer(
            &mut harness,
            Role::DisclosureTriangle,
            "More about this template",
        );
        for line in ["Level: for beginners", data, story.as_str()] {
            assert!(shown(&harness, line), "{title}: {line}");
        }
        click(&mut harness, "Cancel");
    }
}

#[test]
fn ctrl_n_goes_to_the_first_template_in_both_shapes() {
    for known in [false, true] {
        let scratch = scratch_folder("overview-ctrl-n");
        let core = three_templates();
        let folder = project_folder(&scratch);
        std::fs::create_dir_all(&folder).unwrap();
        english(&scratch, |settings| {
            if known {
                settings.recent_projects = vec![folder.display().to_string()];
            }
        });
        let mut harness = window(&core, &scratch, WIDE);
        assert_eq!(shown(&harness, GO_ON), known);
        keys(&mut harness, Modifiers::CTRL, Key::N);
        let label = create_from("Alpha");
        let create = harness.get_by_role_and_label(Role::Button, &label);
        assert!(create.accesskit_node().is_focused(), "known: {known}");
    }
}

#[test]
fn someone_with_a_project_is_one_click_away_from_it() {
    let scratch = scratch_folder("overview-go-on");
    let core = three_templates();
    let last = scratch.join("last-one");
    let older = scratch.join("older-one");
    let gone = scratch.join("gone-one");
    for folder in [&last, &older] {
        std::fs::create_dir_all(folder).unwrap();
        create_project_in(&core, folder);
    }
    english(&scratch, |settings| {
        settings.recent_projects = [&last, &gone, &older]
            .map(|folder| folder.display().to_string())
            .to_vec();
    });
    let mut harness = window(&core, &scratch, WIDE);
    assert!(!shown(&harness, FIRST_STEP));
    let go_on = top_of(&harness, Role::Group, GO_ON);
    let new = top_of(&harness, Role::Group, "New project from a template");
    assert!(go_on < new, "going on comes first: {go_on} {new}");
    assert_eq!(count(&harness, "Go on with “older-one”"), 1);
    assert_eq!(
        count(&harness, "Go on with “gone-one”"),
        0,
        "a folder that is gone is not offered"
    );

    click(&mut harness, "Go on with “last-one”");
    settle(&mut harness, "the project opens", |app| {
        app.state().project.is_some()
    });
    idle(&mut harness);
    let state = harness.state().state();
    assert_eq!(state.project.as_ref().unwrap().info.folder, last);
    assert_eq!(state.area, Area::Design);

    // Back on Start, the open project is named as open and is still one click away.
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    assert!(shown(&harness, "This project is open."));
    click(&mut harness, "Go on with “last-one”");
    assert_eq!(harness.state().state().area, Area::Design);
}

#[test]
fn a_lesson_begun_is_offered_to_go_on_with() {
    let scratch = scratch_folder("overview-lesson");
    english(&scratch, |_| {});
    let mut harness = window(&three_templates(), &scratch, WIDE);
    click(&mut harness, "Open “Train your first model”");
    click(&mut harness, "Next");
    click(&mut harness, "Back to Start");
    assert!(shown(&harness, GO_ON));
    click(
        &mut harness,
        "Go on with the lesson “Train your first model”",
    );
    assert!(shown(&harness, "Step 2 of 10"));
    assert_eq!(steps_done(&scratch), 1);
}

/// In a lesson the button stands at the task that needs a project. Beside the way on from a step
/// to read it would only lead away from the lesson.
#[test]
fn open_project_is_in_view_once_in_every_arrangement_of_the_panes() {
    // Wide: both panes side by side. 640 × 427 is 960 × 640 with the text at 150 %: tabs.
    for size in [WIDE, vec2(640.0, 427.0), vec2(480.0, 360.0)] {
        let scratch = scratch_folder("overview-open");
        english(&scratch, |_| {});
        let mut harness = window(&three_templates(), &scratch, size);
        assert_eq!(count(&harness, OPEN), 1, "{size:?}");
        let button: Rect = harness.get_by_role_and_label(Role::Button, OPEN).rect();
        let window = harness.ctx.content_rect();
        assert!(window.contains_rect(button), "{size:?}: {button:?}");
        click(&mut harness, "Open “Train your first model”");
        assert_eq!(count(&harness, OPEN), 0, "{size:?}, at a step to read");
        click(&mut harness, "Next");
        assert_eq!(count(&harness, OPEN), 1, "{size:?}, at the task");
        click(&mut harness, "Skip");
        assert_eq!(count(&harness, OPEN), 0, "{size:?}, at the step after it");
    }
}

/// Where the list of the projects stands beside the lesson, the button is the one above it.
#[test]
fn a_task_does_not_offer_what_the_list_beside_it_has() {
    let scratch = scratch_folder("overview-open-beside");
    english(&scratch, |settings| {
        settings.recent_projects = vec!["Q:/nowhere/old-project".to_owned()];
    });
    let mut harness = window(&three_templates(), &scratch, WIDE);
    click(&mut harness, "Open “Train your first model”");
    assert_eq!(count(&harness, OPEN), 1, "at a step to read");
    click(&mut harness, "Next");
    assert_eq!(count(&harness, OPEN), 1, "at the task");
    let list = region_rect(&harness, "Recent projects").expect("the list is beside the lesson");
    let button = harness.get_by_role_and_label(Role::Button, OPEN).rect();
    assert!(list.contains_rect(button), "{list:?}: {button:?}");
}

#[test]
fn the_german_overview_speaks_to_the_person() {
    let scratch = scratch_folder("overview-german");
    english(&scratch, |settings| settings.language = Some(Language::De));
    let mut harness = window(&three_templates(), &scratch, WIDE);
    assert!(shown(&harness, "Willkommen bei EasyLabs"));
    assert!(shown(&harness, "Dein erstes Modell"));
    assert!(shown(&harness, "Jetzt trainieren"));
    click(&mut harness, "Projekt aus „Alpha“ anlegen …");
    let more = "Mehr zu dieser Vorlage";
    pointer(&mut harness, Role::DisclosureTriangle, more);
    assert!(shown(&harness, "Lernt auch an jedem eigenen Text."));
}
