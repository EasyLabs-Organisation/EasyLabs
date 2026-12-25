//! Recent projects and templates of the area Start: a project opened again, a folder that
//! is gone, an entry removed, names from outside shown with their hidden characters, the
//! honest note while there are no templates, and a project made from a template.

mod common;
mod start_support;

use common::{
    FixedFolder, WIDE, create_project, create_project_in, fake_core, home, project_folder,
    scratch_folder, services, settle,
};
use easylabs_egui_kit::testing::region_rect;
use easylabs_gui::{App, AreaContext, AreaView, Areas, CoreTemplates, TemplateSource};
use easylabs_workbench::{
    AppSettings, Area, Core as _, CoreFailure, CoreMethod, FakeCore, NewProject, PaneKind,
    ProjectInfo, SettingsLoad, TaskContext, TemplateInfo,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use start_support::{
    click, create_from, description_of, enabled, english, idle, keys, make_project, pointer,
    press_button, projects_folder, shown, shown_containing, start, start_in, start_with, step_on,
    steps_done, template_says, with_train,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The pane with the projects opened last.
const LIST: &str = "Recent projects";

fn saved_recent(scratch: &std::path::Path) -> Vec<String> {
    match AppSettings::load(&home(scratch)) {
        SettingsLoad::Loaded(settings) => settings.recent_projects,
        _ => panic!("the settings are not readable"),
    }
}

#[test]
fn recent_projects_show_which_folders_are_gone() {
    let scratch = scratch_folder("recent-missing");
    let there = project_folder(&scratch);
    std::fs::create_dir_all(&there).unwrap();
    let gone = scratch.join("gone-project");
    english(&scratch, |settings| {
        settings.recent_projects = vec![there.display().to_string(), gone.display().to_string()];
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = start_with(services(core, &scratch), None, WIDE);
    let missing = description_of(&harness, "gone-project");
    assert!(
        missing.contains("Not found: the folder is no longer there."),
        "{missing}"
    );
    assert!(!enabled(&harness, "Open gone-project"));
    let found = description_of(&harness, "project");
    assert!(!found.contains("Not found"), "{found}");
    click(&mut harness, "Open project");
    settle(&mut harness, "the project opens", |app| {
        app.state().project.is_some()
    });
    assert_eq!(
        harness
            .state()
            .state()
            .project
            .as_ref()
            .unwrap()
            .info
            .folder,
        there
    );
}

#[test]
fn an_entry_is_removed_from_the_list_by_keyboard() {
    let scratch = scratch_folder("recent-remove");
    let gone = scratch.join("gone-project");
    english(&scratch, |settings| {
        settings.recent_projects = vec![gone.display().to_string()];
    });
    let mut harness = start_with(services(fake_core(Duration::ZERO), &scratch), None, WIDE);
    assert!(region_rect(&harness, LIST).is_some());
    press_button(&mut harness, "Remove gone-project from the list");
    assert!(!shown(&harness, "gone-project"));
    assert!(
        region_rect(&harness, LIST).is_none(),
        "a list without a project takes no room"
    );
    idle(&mut harness);
    assert!(saved_recent(&scratch).is_empty());
}

#[test]
fn names_from_outside_show_their_hidden_characters() {
    let scratch = scratch_folder("recent-hidden");
    let tricky = scratch.join("invoice\u{202e}fdp.exe");
    english(&scratch, |settings| {
        settings.recent_projects = vec![tricky.display().to_string()];
    });
    let harness = start_with(services(fake_core(Duration::ZERO), &scratch), None, WIDE);
    assert!(shown(&harness, "invoice[U+202E]fdp.exe"));
    assert!(!shown_containing(&harness, "\u{202e}"));
}

#[test]
fn opening_a_project_by_the_button_of_the_list_uses_the_dialog_of_the_window() {
    let scratch = scratch_folder("recent-open-folder");
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    english(&scratch, |_| {});
    let mut harness = start_with(services(core, &scratch), None, WIDE);
    let buttons = harness.query_all_by_role_and_label(Role::Button, "Open project…");
    assert_eq!(buttons.count(), 1);
    click(&mut harness, "Open project…");
    settle(&mut harness, "the project opens", |app| {
        app.state().project.is_some()
    });
    idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Start);
    assert!(shown(&harness, "Open project"));
}

/// In a narrow window the projects stand behind a tab of their own, beside the page. Why one of
/// them did not open and the templates of a new one are seen on the page: it comes to the front.
#[test]
fn in_a_narrow_window_the_page_comes_in_front_of_the_projects() {
    let scratch = scratch_folder("recent-narrow");
    let there = project_folder(&scratch);
    std::fs::create_dir_all(&there).unwrap();
    english(&scratch, |settings| {
        settings.recent_projects = vec![there.display().to_string()];
    });
    let core = fake_core(Duration::ZERO);
    let refused = CoreFailure::other("EL-CORE-001", "reading the project file failed");
    core.set_failure(CoreMethod::OpenProject, Some(refused));
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let small = vec2(480.0, 640.0);
    let mut harness = start_with(services(core, &scratch), Some(source), small);

    click(&mut harness, LIST);
    assert!(
        region_rect(&harness, LIST).is_some(),
        "the list is in front"
    );
    click(&mut harness, "Open project");
    assert!(shown(&harness, "The project could not be opened"));

    click(&mut harness, LIST);
    assert!(
        region_rect(&harness, LIST).is_some(),
        "the list is in front"
    );
    keys(&mut harness, Modifiers::CTRL, Key::N);
    let label = create_from("Tiny network");
    let first = harness.get_by_role_and_label(Role::Button, &label);
    assert!(first.is_focused(), "Ctrl+N shows the templates");
}

#[test]
fn without_templates_the_area_says_they_come_with_the_core() {
    let scratch = scratch_folder("templates-none");
    let mut harness = start(&scratch);
    assert!(shown(&harness, "Templates come with the computing core"));
    keys(&mut harness, Modifiers::CTRL, Key::N);
    assert_eq!(harness.state().state().area, Area::Start);
    assert!(!shown_containing(&harness, "not built yet"));
}

#[test]
fn a_project_is_made_from_a_template_by_keyboard() {
    let scratch = scratch_folder("templates-create");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let mut harness = start_with(services(core, &scratch), Some(source), WIDE);
    assert_eq!(template_says(&harness, "Tiny network"), "Learns a pattern.");
    keys(&mut harness, Modifiers::CTRL, Key::N);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, &create_from("Tiny network"))
            .is_focused(),
        "Ctrl+N puts the keyboard on the first template"
    );
    harness.key_press(Key::Enter);
    harness.run();
    let name = harness.get_by_role_and_label(Role::TextInput, "Name of the project");
    assert!(name.is_focused(), "the question takes the keyboard");
    harness.key_press(Key::Enter);
    harness.run();
    settle(&mut harness, "the project is made", |app| {
        app.state().project.is_some()
    });
    idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Design);
    let made = projects_folder(&scratch).join("Tiny network");
    assert_eq!(saved_recent(&scratch), vec![made.display().to_string()]);
}

/// A stand-in for the area Train whose recipe has changes that are not saved.
struct ChangedRecipe(Arc<AtomicBool>);

impl AreaView for ChangedRecipe {
    fn area(&self) -> Area {
        Area::Train
    }

    fn pane_ui(&mut self, ui: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {
        ui.label("Recipe");
    }

    fn has_unsaved(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    fn project_changed(&mut self, _: &mut AreaContext<'_>) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A second project from a template, while the recipe of the first has changes: until the
/// person has answered what becomes of them, nothing says that the new project is open, and
/// no notice stays. After the answer its model is shown, as with the first one.
#[test]
fn a_project_made_beside_unsaved_changes_opens_as_any_other_after_the_answer() {
    let scratch = scratch_folder("templates-unsaved");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let unsaved = Arc::new(AtomicBool::new(false));
    let areas = Areas::standard().with(Box::new(ChangedRecipe(Arc::clone(&unsaved))));
    let mut harness = start_in(services(core, &scratch), Some(source), areas, WIDE);
    let make = |harness: &mut Harness<'_, App>, name: &str| {
        keys(harness, Modifiers::CTRL, Key::Num1);
        click(harness, &create_from("Tiny network"));
        harness
            .get_by_role_and_label(Role::TextInput, "Name of the project")
            .type_text(name);
        harness.run();
        click(harness, "Create");
    };
    let open = |harness: &Harness<'_, App>| {
        let project = harness.state().state().project.as_ref();
        project.map(|project| project.info.file.name.clone())
    };
    make(&mut harness, "First");
    assert_eq!(open(&harness).as_deref(), Some("First"));

    unsaved.store(true, Ordering::SeqCst);
    make(&mut harness, "Second");
    assert!(shown(&harness, "Save your changes?"));
    assert_eq!(open(&harness).as_deref(), Some("First"));
    let said = "Project “Second” created and opened";
    assert!(!shown_containing(&harness, said), "it is not open");
    let notices = harness.state().notices();
    assert!(
        notices.is_empty(),
        "nobody passed the question: {notices:?}"
    );

    click(&mut harness, "Close without saving");
    assert_eq!(open(&harness).as_deref(), Some("Second"));
    assert_eq!(harness.state().state().area, Area::Design);
    assert!(shown_containing(&harness, said));
}

#[test]
fn a_failed_template_shows_a_card_and_can_be_tried_again() {
    let scratch = scratch_folder("templates-failed");
    english(&scratch, |_| {});
    let base = fake_core(Duration::ZERO);
    let failing = Arc::new(
        FakeCore::builder()
            .template(base.templates().unwrap().remove(0))
            .fail(
                CoreMethod::CreateProject,
                CoreFailure::other("EL-WB-999", "the disk is full"),
            )
            .build(),
    );
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(failing.clone()));
    let mut harness = start_with(services(failing.clone(), &scratch), Some(source), WIDE);
    make_project(&mut harness, "Tiny network");
    assert!(shown(&harness, "The project could not be created"));
    assert!(enabled(&harness, "Try again"));
    assert!(harness.state().state().project.is_none());

    failing.set_failure(CoreMethod::CreateProject, None);
    click(&mut harness, "Try again");
    let project = harness.state().state().project.as_ref();
    assert_eq!(
        project.map(|project| project.info.folder.clone()),
        Some(projects_folder(&scratch).join("Tiny network")),
        "the name does not have to be given twice"
    );
}

/// The explanation of a known error says what went wrong, but not with which project and where.
/// The card says that after it, for the usual folder and for one chosen for this project alone.
#[test]
fn a_project_that_could_not_be_made_is_named_with_its_place() {
    let scratch = scratch_folder("templates-failed-place");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let refused = CoreFailure::other("EL-CORE-001", "creating the folder failed");
    core.set_failure(CoreMethod::CreateProject, Some(refused));
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let mut harness = start_with(services(core, &scratch), Some(source), WIDE);
    let said = |folder: &std::path::Path| {
        format!(
            "EasyLabs could not make the project “Tiny network” in this folder: {}",
            folder.display()
        )
    };
    make_project(&mut harness, "Tiny network");
    let failed = "A step on a file or folder failed.";
    let line = format!("{failed} {}", said(&projects_folder(&scratch)));
    assert!(shown(&harness, &line), "{line}");
    // Why that can be stands with the technical details.
    pointer(&mut harness, Role::DisclosureTriangle, "Technical details");
    assert!(shown_containing(
        &harness,
        "The operating system refused the step"
    ));
    click(&mut harness, "Another name or place…");
    click(&mut harness, "Another folder…");
    click(&mut harness, "Create");
    let line = format!("{failed} {}", said(&project_folder(&scratch)));
    assert!(shown(&harness, &line), "{line}");
}

#[test]
fn a_lesson_task_is_checked_once_the_window_can_see_it() {
    let scratch = scratch_folder("templates-lesson");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    // Train counts as built here, so that its task can be checked.
    let mut harness = start_in(services(core, &scratch), Some(source), with_train(), WIDE);
    click(&mut harness, "Open “Train your first model”");
    click(&mut harness, "Next");
    assert!(shown(&harness, "Not done yet."));
    click(&mut harness, "Make the model…");
    click(&mut harness, "Create");
    settle(&mut harness, "the project is made", |app| {
        app.state().project.is_some()
    });
    idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Start);
    assert!(shown(&harness, "Step 2 of 10"));
    assert_eq!(steps_done(&scratch), 2);
    assert!(shown(&harness, "Done: EasyLabs checked it."));
    for _ in 0..3 {
        step_on(&mut harness);
    }
    assert!(shown(&harness, "Not done yet: 0 of 1 runs finished."));
}

#[test]
fn the_name_and_folder_of_an_open_project_show_their_hidden_characters() {
    let scratch = scratch_folder("open-hidden");
    let core = fake_core(Duration::ZERO);
    let folder = scratch.join("lab\u{202e}gpj.exe");
    core.create_project(
        &NewProject {
            template: "tiny".to_owned(),
            folder: folder.clone(),
            name: "Demo\u{202e}cod.exe".to_owned(),
            profile: easylabs_ir::SafetyProfile::Learning,
            language: easylabs_i18n::Language::En,
        },
        &TaskContext::detached(),
    )
    .unwrap();
    english(&scratch, |_| {});
    let services = services(core, &scratch).with_files(Arc::new(FixedFolder(folder)));
    let mut harness = start_with(services, None, WIDE);
    common::open_project(&mut harness);
    idle(&mut harness);
    assert!(shown_containing(&harness, "Demo[U+202E]cod.exe"));
    assert!(shown_containing(&harness, "lab[U+202E]gpj.exe"));
    assert!(!shown_containing(&harness, "\u{202e}"));
}

/// A project that was not opened lately is still there, and nobody has to look for its
/// folder.
#[test]
fn the_other_projects_of_the_folder_are_listed_and_open_with_one_click() {
    let scratch = scratch_folder("recent-others");
    let projects = projects_folder(&scratch);
    let core = fake_core(Duration::ZERO);
    for name in ["Zebra", "ant", "Lately"] {
        let folder = projects.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("easylabs.toml"), "").unwrap();
        create_project_in(&core, &folder);
    }
    std::fs::create_dir_all(projects.join("Photos")).unwrap();
    let lately = projects.join("Lately").display().to_string();
    english(&scratch, |settings| {
        settings.recent_projects = vec![lately.clone()];
    });
    let mut harness = start_with(services(core, &scratch), None, WIDE);
    let place = harness
        .get_by_role_and_label(Role::Group, "More projects")
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned();
    assert_eq!(place, projects.display().to_string());
    assert!(!shown_containing(&harness, "Photos"), "it is no project");
    let top = |harness: &Harness<'_, App>, label: &str| {
        let button = harness.get_by_role_and_label(Role::Button, label);
        button.rect().top()
    };
    let order = ["Open Lately", "Open ant", "Open Zebra"].map(|label| top(&harness, label));
    assert!(order.is_sorted(), "{order:?}");

    click(&mut harness, "Open ant");
    settle(&mut harness, "the project opens", |app| {
        app.state().project.is_some()
    });
    idle(&mut harness);
    let ant = projects.join("ant").display().to_string();
    assert_eq!(saved_recent(&scratch), [ant, lately]);
    let listed = harness.query_all_by_role_and_label(Role::ListItem, "ant");
    assert_eq!(listed.count(), 1, "it moved to the projects opened last");
    assert!(enabled(&harness, "Open Zebra"));
}

/// The templates of the stand-in core, which keeps its projects in memory; the folder of each
/// new project is made on the disk, too, as the core of the program does.
struct FoldersOnDisk(CoreTemplates);

impl TemplateSource for FoldersOnDisk {
    fn available(&self) -> bool {
        self.0.available()
    }

    fn templates(&self) -> Result<Vec<TemplateInfo>, CoreFailure> {
        self.0.templates()
    }

    fn create_project(
        &self,
        request: &NewProject,
        task: &TaskContext,
    ) -> Result<ProjectInfo, CoreFailure> {
        std::fs::create_dir_all(&request.folder).unwrap();
        self.0.create_project(request, task)
    }
}

/// The list looks at the disk again when it changes. A project made in the place of a deleted
/// one that stands first in it already does not change it.
#[test]
fn a_project_made_in_the_place_of_a_deleted_one_is_not_called_gone() {
    let scratch = scratch_folder("recent-made-again");
    let folder = projects_folder(&scratch).join("Tiny network");
    let listed = vec![folder.display().to_string()];
    english(&scratch, |settings| {
        settings.recent_projects.clone_from(&listed);
    });
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(FoldersOnDisk(CoreTemplates::new(core.clone())));
    let mut harness = start_with(services(core, &scratch), Some(source), WIDE);
    assert!(!enabled(&harness, "Open Tiny network"), "it was deleted");
    make_project(&mut harness, "Tiny network");
    keys(&mut harness, Modifiers::CTRL, Key::Num1);
    assert_eq!(saved_recent(&scratch), listed);
    assert!(enabled(&harness, "Open Tiny network"));
}

/// Without a project opened lately, the ones in the folder are the way back to one's work.
#[test]
fn projects_nobody_opened_yet_are_listed_too() {
    let scratch = scratch_folder("recent-only-others");
    let folder = projects_folder(&scratch).join("Copied");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("easylabs.toml"), "").unwrap();
    let harness = start(&scratch);
    assert!(enabled(&harness, "Open Copied"));
    assert!(!shown(&harness, "No recent projects"));
}
