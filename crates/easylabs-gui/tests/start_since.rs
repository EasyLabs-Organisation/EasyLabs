//! A task of a lesson counts only what is done after its step was opened, and a task at a
//! place this version does not have is never checked: the window says so, step by step.

mod common;
mod start_support;

use common::{
    create_project, fake_core, open_project, project_folder, scratch_folder, services, settle,
};
use easylabs_egui_kit::testing::region_rect;
use easylabs_gui::{App, Areas, CoreTemplates, DesignArea, MemoryGraphStore, TemplateSource};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, BlockUse, DeviceChoice, Recipe, SCHEMA_VERSION};
use easylabs_workbench::{Area, Core, CoreFailure, CoreMethod, FakeCore};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use start_support::{
    click, create_from, enabled, english, idle, keys, press_button, shown, shown_containing,
    start_in, start_with, step_on, steps_done, with_train, without_data_and_train,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const OPEN_ONE: &str = "Open “Train your first model”";
/// What the task that asks for a project offers to do.
const MAKE_MODEL: &str = "Make the model…";
/// What a task that needs a project offers besides.
const OPEN_PROJECT: &str = "Open project…";

/// A recipe the fake core accepts.
fn recipe() -> Recipe {
    let block = |id: &str| BlockUse {
        id: BlockId::new(id),
        params: BTreeMap::new(),
    };
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: "graphs/main.json".to_owned(),
        data: "data/tiny.json".to_owned(),
        loss: block("std.cross_entropy"),
        optimizer: block("std.sgd"),
        schedule: block("std.constant"),
        steps: 3,
        batch: 4,
        seed: 1,
        device: DeviceChoice::Cpu,
        checkpoint_every: 1,
        start: None,
        adapter: None,
        preference: None,
    }
}

/// Makes a project called `name`, once `button` has asked what it is to be called.
fn make_project_called(harness: &mut Harness<'_, App>, button: &str, name: &str) {
    click(harness, button);
    // The name the question proposes is marked: what is typed takes its place.
    harness
        .get_by_role_and_label(Role::TextInput, "Name of the project")
        .type_text(name);
    harness.run();
    click(harness, "Create");
}

/// Lets the core finish one run of the project of `scratch`, outside the window.
fn finish_a_run(core: &FakeCore, scratch: &Path) {
    let project = core.open_project(&project_folder(scratch)).unwrap();
    let before = core.runs(&project).unwrap().len();
    let _ticket = core.start_run(&project, &recipe(), false).unwrap();
    while core.running_jobs() > 0 {
        core.pump();
    }
    assert_eq!(core.runs(&project).unwrap().len(), before + 1);
}

#[test]
fn a_project_made_before_the_step_opened_does_not_count_one_made_after_does() {
    let scratch = scratch_folder("since-new-project");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let mut harness = start_with(services(core, &scratch), Some(source), common::WIDE);
    // A project made from the overview, before the lesson is even opened.
    make_project_called(&mut harness, &create_from("Tiny network"), "project-1");
    settle(&mut harness, "the project is made", |app| {
        app.state().project.is_some()
    });
    idle(&mut harness);
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    click(&mut harness, OPEN_ONE);
    click(&mut harness, "Next");
    assert!(shown(&harness, "Step 2 of 10"));
    assert_eq!(steps_done(&scratch), 1);
    assert!(
        shown(
            &harness,
            "Your open project “project-1” fits this lesson. Take it, or make a new one."
        ),
        "the project made before the step opened is not taken for the task"
    );
    // Made again, now that the step is open: that counts, and the lesson stays in view.
    make_project_called(&mut harness, MAKE_MODEL, "project-2");
    idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Start);
    assert!(shown(&harness, "Step 2 of 10"));
    assert_eq!(steps_done(&scratch), 2);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
}

/// Whoever has a project already opens it at the task that asks for one, and the lesson goes on
/// with it.
#[test]
fn a_project_that_is_there_already_is_opened_at_the_task_that_needs_one() {
    let scratch = scratch_folder("since-open-here");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let mut harness = start_with(services(core, &scratch), Some(source), common::WIDE);
    click(&mut harness, OPEN_ONE);
    click(&mut harness, "Next");
    click(&mut harness, OPEN_PROJECT);
    settle(&mut harness, "the project opens", |app| {
        app.state().project.is_some()
    });
    idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Start);
    assert!(shown(&harness, "Step 2 of 10"));
    click(&mut harness, "Take this project");
    assert_eq!(steps_done(&scratch), 2);
}

/// Whoever makes the project from the step that asks for it stays at that step: when they think
/// better of it, when it could not be made, and once it is there.
#[test]
fn a_project_asked_for_by_a_lesson_leaves_the_lesson_where_it_is() {
    let scratch = scratch_folder("since-in-the-lesson");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    core.set_failure(
        CoreMethod::CreateProject,
        Some(CoreFailure::other("EL-TEST-005", "The disk is full.")),
    );
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let mut harness = start_with(services(core.clone(), &scratch), Some(source), common::WIDE);
    click(&mut harness, OPEN_ONE);
    click(&mut harness, "Next");
    let open = "Step 2 of 10";
    click(&mut harness, MAKE_MODEL);
    click(&mut harness, "Cancel");
    assert!(shown(&harness, open));
    assert!(enabled(&harness, MAKE_MODEL));

    let not_made = "The project could not be created";
    click(&mut harness, MAKE_MODEL);
    click(&mut harness, "Create");
    assert!(shown(&harness, not_made), "the lesson says so");
    assert!(shown(&harness, open));
    assert_eq!(steps_done(&scratch), 1);
    // It is about this step: the ones after it are read without it.
    step_on(&mut harness);
    assert!(shown_containing(&harness, "Step 3 of 10"));
    assert!(!shown(&harness, not_made));
    click(&mut harness, "Back");

    click(&mut harness, MAKE_MODEL);
    click(&mut harness, "Create");
    core.set_failure(CoreMethod::CreateProject, None);
    click(&mut harness, "Try again");
    assert!(harness.state().state().project.is_some());
    assert_eq!(harness.state().state().area, Area::Start);
    assert!(!shown(&harness, not_made));
    assert!(shown(&harness, open));
    assert_eq!(steps_done(&scratch), 2);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
}

/// The question over a lesson leaves nothing for the overview: whoever thinks better of it does
/// not find the overview scrolled down to its templates later.
#[test]
fn a_question_cancelled_in_a_lesson_does_not_move_the_overview() {
    let scratch = scratch_folder("since-cancelled");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let mut harness = start_with(services(core, &scratch), Some(source), common::WIDE);
    let template = create_from("Tiny network");
    let focused = |harness: &Harness<'_, App>| {
        let button = harness.get_by_role_and_label(Role::Button, &template);
        button.is_focused()
    };
    // Over the list of the templates it does: the keyboard goes on where it was.
    click(&mut harness, &template);
    click(&mut harness, "Cancel");
    assert!(focused(&harness));

    click(&mut harness, OPEN_ONE);
    click(&mut harness, "Next");
    click(&mut harness, MAKE_MODEL);
    click(&mut harness, "Cancel");
    click(&mut harness, "Back to Start");
    assert!(!focused(&harness));
}

/// With the first project the list of the projects comes beside the lesson. Whoever works with
/// the keyboard goes on where they were.
#[test]
fn the_list_that_comes_beside_a_lesson_leaves_the_keyboard_where_it_is() {
    let scratch = scratch_folder("since-keyboard");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let mut harness = start_with(services(core, &scratch), Some(source), common::WIDE);
    let list = "Recent projects";
    click(&mut harness, OPEN_ONE);
    click(&mut harness, "Next");
    assert!(region_rect(&harness, list).is_none());
    press_button(&mut harness, MAKE_MODEL);
    harness.key_press(Key::Enter);
    harness.run();
    idle(&mut harness);
    assert!(region_rect(&harness, list).is_some());
    let button = harness.get_by_role_and_label(Role::Button, MAKE_MODEL);
    assert!(button.is_focused());
}

/// A window with a built Train, the project of `scratch` open, on step 5 (Train) of lesson 1.
fn on_the_train_step(
    scratch: &Path,
    core: Arc<FakeCore>,
    before: bool,
) -> egui_kittest::Harness<'static, easylabs_gui::App> {
    english(scratch, |_| {});
    create_project(&core, scratch);
    if before {
        finish_a_run(&core, scratch);
    }
    let mut harness = start_in(services(core, scratch), None, with_train(), common::WIDE);
    open_project(&mut harness);
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    click(&mut harness, OPEN_ONE);
    for _ in 0..4 {
        step_on(&mut harness);
    }
    idle(&mut harness);
    assert!(shown_containing(&harness, "Step 5 of 10"));
    harness
}

#[test]
fn a_run_finished_before_the_step_opened_does_not_count_one_finished_after_does() {
    let scratch = scratch_folder("since-runs");
    let core = fake_core(Duration::ZERO);
    let mut harness = on_the_train_step(&scratch, core.clone(), true);
    assert!(
        shown(
            &harness,
            "Your open project “Demo” already has a finished run. Take it for this lesson, or start another."
        ),
        "the run finished before the step opened is not taken for the task"
    );
    click(&mut harness, "Check again");
    idle(&mut harness);
    assert!(shown(
        &harness,
        "Your open project “Demo” already has a finished run. Take it for this lesson, or start another."
    ));
    finish_a_run(&core, &scratch);
    click(&mut harness, "Check again");
    idle(&mut harness);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
}

#[test]
fn without_a_run_before_the_step_one_run_after_it_is_enough() {
    let scratch = scratch_folder("since-runs-fresh");
    let core = fake_core(Duration::ZERO);
    let mut harness = on_the_train_step(&scratch, core.clone(), false);
    assert!(shown(&harness, "Not done yet: 0 of 1 runs finished."));
    finish_a_run(&core, &scratch);
    click(&mut harness, "Check again");
    idle(&mut harness);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
}

/// Whoever comes back to the lesson after the training must not read that no run is finished.
#[test]
fn a_run_that_ends_while_the_window_is_open_counts_without_checking_again() {
    let scratch = scratch_folder("since-runs-watched");
    let core = fake_core(Duration::ZERO);
    let mut harness = on_the_train_step(&scratch, core.clone(), false);
    assert!(shown(&harness, "Not done yet: 0 of 1 runs finished."));
    keys(&mut harness, Modifiers::CTRL, Key::Num4);
    let project = core.open_project(&project_folder(&scratch)).unwrap();
    let _ticket = core.start_run(&project, &recipe(), false).unwrap();
    // The window sees the run while it goes on.
    harness.step();
    idle(&mut harness);
    while core.running_jobs() > 0 {
        core.pump();
    }
    harness.step();
    idle(&mut harness);
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
}

#[test]
fn a_task_at_a_place_that_is_not_built_is_never_checked() {
    let scratch = scratch_folder("since-missing-place");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    // A window of a version without Data and Train.
    let mut harness = start_in(
        services(core.clone(), &scratch),
        None,
        without_data_and_train(),
        common::WIDE,
    );
    open_project(&mut harness);
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    click(&mut harness, OPEN_ONE);
    // The lesson says at once which of its places this version does not have.
    assert!(shown(
        &harness,
        "This version of EasyLabs does not have these places yet: Design, Data, Train. Steps there are a preview: you can read them, but not do them here."
    ));
    for _ in 0..3 {
        step_on(&mut harness);
    }
    assert!(shown_containing(&harness, "Step 4 of 10"));
    assert!(shown(
        &harness,
        "Preview: this version of EasyLabs does not have Data yet. You can read this step, but not do it here."
    ));
    click(&mut harness, "Next");
    assert!(shown_containing(&harness, "Step 5 of 10"));
    let missing = "EasyLabs cannot check this task: Train is not in this version yet. Tick it off by hand to go on; it then counts as ticked off by you, not as checked by EasyLabs.";
    assert!(shown(&harness, missing));
    assert!(
        !shown(&harness, "Go to Train"),
        "nothing leads to a placeholder"
    );
    assert!(!shown(&harness, "Check again"));
    // A run that finishes now would meet the condition; it is still not checked.
    finish_a_run(&core, &scratch);
    for _ in 0..3 {
        harness.step();
    }
    idle(&mut harness);
    assert!(shown(&harness, missing));
    assert!(!shown(&harness, "Done: EasyLabs checked it."));
    // The three steps that are only read count, this one does not.
    assert_eq!(steps_done(&scratch), 3);
    // By hand it goes on, marked as such.
    assert!(enabled(&harness, "Tick off by hand"));
    click(&mut harness, "Tick off by hand");
    assert!(shown(
        &harness,
        "Ticked off by hand, not checked by EasyLabs."
    ));
}

#[test]
fn the_notes_of_places_not_built_speak_german_too() {
    let scratch = scratch_folder("since-missing-place-de");
    english(&scratch, |settings| settings.language = Some(Language::De));
    let mut harness = start_in(
        services(fake_core(Duration::ZERO), &scratch),
        None,
        without_data_and_train(),
        common::WIDE,
    );
    click(&mut harness, "„Dein erstes Modell trainieren“ öffnen");
    assert!(shown(
        &harness,
        "Diese Version von EasyLabs hat diese Orte noch nicht: Entwerfen, Daten, Trainieren. Schritte dort sind eine Vorschau: Du kannst sie lesen, aber hier noch nicht ausführen."
    ));
    for _ in 0..3 {
        step_on(&mut harness);
    }
    assert!(shown(
        &harness,
        "Vorschau: Diese Version von EasyLabs hat Daten noch nicht. Du kannst diesen Schritt lesen, aber hier noch nicht ausführen."
    ));
    click(&mut harness, "Weiter");
    assert!(shown(
        &harness,
        "EasyLabs kann diese Aufgabe nicht prüfen: Trainieren gibt es in dieser Version noch nicht. Hake sie von Hand ab, um weiterzumachen; sie gilt dann als von dir abgehakt, nicht als von EasyLabs geprüft."
    ));
    // The list leaves it to the lesson to say what does not work.
    click(&mut harness, "Zurück zu Start");
    assert!(!shown_containing(&harness, "Vorschau"));
}

/// Goes on from step 2 of lesson 1, which is done, to the end of the lesson.
fn finish_lesson_one_from_step_two(
    harness: &mut egui_kittest::Harness<'static, easylabs_gui::App>,
) {
    click(harness, "Next");
    // Design and Data are explained; Data is a preview.
    click(harness, "Next");
    click(harness, "Next");
    // Train is not built: ticked off by hand.
    click(harness, "Tick off by hand");
    click(harness, "Next");
    for _ in 0..3 {
        click(harness, "Next");
    }
    start_support::pointer(
        harness,
        egui::accesskit::Role::RadioButton,
        "It lets the trained model continue your input and changes nothing in the model.",
    );
    click(harness, "Next");
    click(harness, "Finish the lesson");
    assert!(shown(harness, "You finished this lesson."));
}

#[test]
fn starting_a_lesson_over_forgets_what_its_steps_saw_when_they_were_opened() {
    let scratch = scratch_folder("since-start-over");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let areas = without_data_and_train();
    let services = services(core, &scratch);
    let mut harness = start_in(services, Some(source), areas, common::WIDE);
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    click(&mut harness, OPEN_ONE);
    click(&mut harness, "Next");
    // The project is made after step 2 opened: it counts.
    make_project_called(&mut harness, MAKE_MODEL, "project-1");
    idle(&mut harness);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
    finish_lesson_one_from_step_two(&mut harness);
    click(&mut harness, "Start the lesson over");
    assert!(shown(&harness, "Step 1 of 10"));
    assert_eq!(steps_done(&scratch), 0);
    click(&mut harness, "Next");
    assert!(shown(&harness, "Step 2 of 10"));
    assert_eq!(steps_done(&scratch), 1);
    assert!(
        shown(
            &harness,
            "Your open project “project-1” fits this lesson. Take it, or make a new one."
        ),
        "the project made before the lesson started over is not taken for the task"
    );
    assert!(!shown(&harness, "Done: EasyLabs checked it."));
    // Made again, now that the step is open again: that counts.
    make_project_called(&mut harness, MAKE_MODEL, "project-2");
    idle(&mut harness);
    assert!(shown(&harness, "Step 2 of 10"));
    assert_eq!(steps_done(&scratch), 2);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
}

#[test]
fn a_count_of_runs_that_failed_says_so_and_is_asked_again_on_request() {
    let scratch = scratch_folder("since-runs-failed");
    let core = fake_core(Duration::ZERO);
    english(&scratch, |_| {});
    create_project(&core, &scratch);
    let mut harness = start_in(
        services(core.clone(), &scratch),
        None,
        with_train(),
        common::WIDE,
    );
    open_project(&mut harness);
    core.set_failure(
        CoreMethod::Runs,
        Some(CoreFailure::other(
            "EL-TEST-004",
            "The runs could not be listed.",
        )),
    );
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    click(&mut harness, OPEN_ONE);
    for _ in 0..4 {
        step_on(&mut harness);
    }
    idle(&mut harness);
    assert!(shown_containing(&harness, "Step 5 of 10"));
    assert!(
        shown(
            &harness,
            "EasyLabs could not count the runs of this project. Choose “Check again” to try \
             once more, or tick it off by hand."
        ),
        "a count that failed is not shown as one still going"
    );
    assert!(!shown(&harness, "Checking…"));
    // Asked again, the count arrives; what it finds is what was there before, and a run
    // that finishes after it counts.
    core.set_failure(CoreMethod::Runs, None);
    click(&mut harness, "Check again");
    idle(&mut harness);
    assert!(shown(&harness, "Not done yet: 0 of 1 runs finished."));
    finish_a_run(&core, &scratch);
    click(&mut harness, "Check again");
    idle(&mut harness);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
}

/// Lesson 1 begins with the project a person has already made, once they say so.
#[test]
fn lesson_one_takes_the_open_project_and_its_run_when_asked() {
    let scratch = scratch_folder("since-take-project");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    finish_a_run(&core, &scratch);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let areas = with_train();
    let mut harness = start_in(services(core, &scratch), Some(source), areas, common::WIDE);
    // Opened, not made, in this window: the project was made another day.
    open_project(&mut harness);
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    click(&mut harness, OPEN_ONE);
    click(&mut harness, "Next");
    assert!(shown(&harness, "Step 2 of 10"));
    assert_eq!(steps_done(&scratch), 1);
    click(&mut harness, "Take this project");
    assert!(shown(&harness, "Step 2 of 10"));
    assert_eq!(steps_done(&scratch), 2);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
    for _ in 0..3 {
        click(&mut harness, "Next");
    }
    idle(&mut harness);
    // Not even the status bar still says so of the step before: it names the step shown.
    assert!(!shown(&harness, "Done: EasyLabs checked it."));
    let said = easylabs_egui_kit::a11y::announcement(&harness.ctx);
    assert_eq!(said.as_deref(), Some("Step 5 of 10"));
    click(&mut harness, "Take this project");
    assert_eq!(steps_done(&scratch), 5);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
}

/// Every other lesson counts only what is done after its step was opened.
#[test]
fn a_later_lesson_does_not_take_what_was_done_before() {
    let scratch = scratch_folder("since-later-lesson");
    english(&scratch, |_| {});
    let progress = start_support::progress_file(&scratch);
    std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
    std::fs::write(
        &progress,
        "schema_version = 1\ncompleted = [\"first-model\", \"loss-curve\"]\n\n[done]\n",
    )
    .unwrap();
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    finish_a_run(&core, &scratch);
    finish_a_run(&core, &scratch);
    let mut harness = start_in(services(core, &scratch), None, with_train(), common::WIDE);
    open_project(&mut harness);
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    click(&mut harness, "Open “Change a setting and compare two runs”");
    step_on(&mut harness);
    idle(&mut harness);
    assert!(shown(
        &harness,
        "Not done yet. Only what you do after opening this step counts."
    ));
    assert!(!shown(&harness, "Take this project"));
}

/// A step to read names its place and leads there, and the list counts the lessons, because
/// texts name them by number.
#[test]
fn a_step_to_read_leads_to_its_place_and_the_list_shows_the_numbers() {
    let scratch = scratch_folder("since-go-to-place");
    english(&scratch, |_| {});
    // Design is a place of the window where graphs can be opened, as in the program.
    let design = DesignArea::with_store(Arc::new(MemoryGraphStore::new()));
    let mut harness = start_in(
        services(fake_core(Duration::ZERO), &scratch),
        None,
        Areas::standard().with(Box::new(design)),
        common::WIDE,
    );
    assert!(shown(&harness, "Lesson 1: Train your first model"));
    assert!(shown_containing(&harness, "Lesson 6: "));
    click(&mut harness, OPEN_ONE);
    step_on(&mut harness);
    step_on(&mut harness);
    assert!(shown_containing(&harness, "Step 3 of 10"));
    click(&mut harness, "Go to Design");
    assert_eq!(harness.state().state().area, Area::Design);
}
