//! The window as a person without experience meets it: where their first project goes, a wrong
//! folder they open, and the first two runs they want to compare.

mod common;
mod compare_support;
mod start_support;

use common::{
    FixedFolder, WIDE, fake_core, harness_with, press, project_folder, save_settings,
    scratch_folder, services,
};
use easylabs_gui::{Areas, CoreTemplates, TemplateSource};
use easylabs_i18n::Language;
use easylabs_workbench::{
    Core as _, CoreFailure, CoreMethod, FakeCore, NewProject, ProjectInfo, TaskContext,
    TemplateInfo,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use std::sync::Arc;
use std::time::Duration;

/// A new project needs an empty folder, and the core refuses any other. The texts of EasyLabs
/// explain that code; the card has to use them instead of asking to try the same again.
#[test]
fn a_folder_that_is_not_empty_is_named_as_the_reason_no_project_was_made() {
    let scratch = scratch_folder("window-folder-not-empty");
    start_support::english(&scratch, |_| {});
    let base = fake_core(Duration::ZERO);
    let core = Arc::new(
        FakeCore::builder()
            .template(base.templates().unwrap().remove(0))
            .fail(
                CoreMethod::CreateProject,
                CoreFailure::other("EL-CORE-003", "the folder is not usable"),
            )
            .build(),
    );
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let mut harness = start_support::start_with(services(core, &scratch), Some(source), WIDE);
    start_support::make_project(&mut harness, "Tiny network");
    assert!(start_support::shown(
        &harness,
        "The project could not be created"
    ));
    assert!(
        start_support::shown_containing(&harness, "not empty"),
        "the card does not say what is wrong with the folder"
    );
}

/// A person opens a folder that holds no project. The texts of EasyLabs explain the code and
/// say what to choose instead; the window has to say that, not only the message of the core.
#[test]
fn a_folder_that_is_no_project_is_explained_when_it_is_opened() {
    let scratch = scratch_folder("window-no-project");
    start_support::english(&scratch, |_| {});
    let core = Arc::new(
        FakeCore::builder()
            .fail(
                CoreMethod::OpenProject,
                CoreFailure::other("EL-CORE-002", "it has no easylabs.toml"),
            )
            .build(),
    );
    let services =
        services(core, &scratch).with_files(Arc::new(FixedFolder(project_folder(&scratch))));
    let mut harness = start_support::start_with(services, None, WIDE);
    start_support::click(&mut harness, "Open project…");
    start_support::idle(&mut harness);
    assert!(
        start_support::shown_containing(&harness, "EL-CORE-002"),
        "the failure is said"
    );
    assert!(
        start_support::shown_containing(&harness, "Choose the folder that holds easylabs.toml"),
        "the window does not say what to choose instead"
    );
}

/// The templates of the stand-in core, for folders that are empty or not there yet: it
/// refuses the others, as the core of the program does.
struct EmptyFoldersOnly(CoreTemplates);

impl TemplateSource for EmptyFoldersOnly {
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
        let taken =
            std::fs::read_dir(&request.folder).is_ok_and(|mut entries| entries.next().is_some());
        if taken {
            return Err(CoreFailure::other(
                "EL-CORE-003",
                "the folder is not usable",
            ));
        }
        self.0.create_project(request, task)
    }
}

/// Nobody has to think of a folder: a project gets one of its own in the folder all projects
/// go to. What is there already stays, and a name that is taken gets a number.
#[test]
fn a_project_gets_a_folder_of_its_own_beside_the_others() {
    let scratch = scratch_folder("window-folder-of-its-own");
    start_support::english(&scratch, |_| {});
    let projects = start_support::projects_folder(&scratch);
    std::fs::create_dir_all(projects.join("Tiny network")).unwrap();
    std::fs::write(projects.join("letter.txt"), "Dear reader").unwrap();
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> =
        Arc::new(EmptyFoldersOnly(CoreTemplates::new(core.clone())));
    let mut harness = start_support::start_with(services(core, &scratch), Some(source), WIDE);
    start_support::make_project(&mut harness, "Tiny network");
    let project = harness.state().state().project.as_ref();
    let made = project.map(|project| (project.info.folder.clone(), project.info.file.name.clone()));
    assert_eq!(
        made,
        Some((projects.join("Tiny network 2"), "Tiny network 2".to_owned())),
        "the name that is taken gets a number"
    );
    let kept = std::fs::read_to_string(projects.join("letter.txt")).unwrap();
    assert_eq!(kept, "Dear reader");
}

/// Someone who chooses a project they have, or a folder in it, as the place for a new one
/// rarely means it. The question says so, and the project goes where all projects go.
#[test]
fn a_project_is_never_made_inside_another_one() {
    for inside in ["", "data"] {
        let scratch = scratch_folder(&format!("window-folder-in-project-{inside}"));
        start_support::english(&scratch, |_| {});
        let project = project_folder(&scratch);
        let chosen = project.join(inside);
        std::fs::create_dir_all(&chosen).unwrap();
        std::fs::write(project.join("easylabs.toml"), "").unwrap();
        std::fs::write(chosen.join("text.txt"), "a text").unwrap();
        let core = fake_core(Duration::ZERO);
        let source: Arc<dyn TemplateSource> =
            Arc::new(EmptyFoldersOnly(CoreTemplates::new(core.clone())));
        let services = services(core, &scratch).with_files(Arc::new(FixedFolder(chosen.clone())));
        let mut harness = start_support::start_with(services, Some(source), WIDE);
        start_support::click(&mut harness, &start_support::create_from("Tiny network"));
        start_support::click(&mut harness, "Another folder…");
        assert!(
            start_support::shown_containing(&harness, "belongs to a project already"),
            "{chosen:?}"
        );
        start_support::click(&mut harness, "Create");
        let made = harness.state().state().project.as_ref();
        assert_eq!(
            made.map(|made| made.info.folder.clone()),
            Some(start_support::projects_folder(&scratch).join("Tiny network"))
        );
    }
}

/// People keep their work where they like: a project can go there too. Its name gets a number
/// if it is taken in that place, and the question says so before anything is made.
#[test]
fn a_project_can_go_to_the_folder_a_person_keeps_their_work_in() {
    let scratch = scratch_folder("window-folder-elsewhere");
    start_support::english(&scratch, |_| {});
    let work = project_folder(&scratch);
    std::fs::create_dir_all(work.join("Tiny network")).unwrap();
    std::fs::write(work.join("letter.txt"), "Dear reader").unwrap();
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> =
        Arc::new(EmptyFoldersOnly(CoreTemplates::new(core.clone())));
    let mut harness = start_support::start_with(services(core, &scratch), Some(source), WIDE);
    start_support::click(&mut harness, &start_support::create_from("Tiny network"));
    assert!(!start_support::shown_containing(&harness, "Tiny network 2"));
    start_support::click(&mut harness, "Another folder…");
    assert!(start_support::shown_containing(
        &harness,
        "The project is then called “Tiny network 2”."
    ));
    start_support::click(&mut harness, "Create");
    let project = harness.state().state().project.as_ref();
    assert_eq!(
        project.map(|project| project.info.folder.clone()),
        Some(work.join("Tiny network 2"))
    );
    let kept = std::fs::read_to_string(work.join("letter.txt")).unwrap();
    assert_eq!(kept, "Dear reader");
}

/// The message of the core is English in every language: the window says the explanation of
/// the code, wherever the person is.
#[test]
fn a_failure_is_said_in_the_language_of_the_window() {
    let scratch = scratch_folder("window-failure-german");
    save_settings(&scratch, |settings| settings.language = Some(Language::De));
    let core = fake_core(Duration::ZERO);
    core.set_failure(
        CoreMethod::OpenProject,
        Some(CoreFailure::other("EL-CORE-002", "it has no easylabs.toml")),
    );
    let mut harness = harness_with(services(core, &scratch), Areas::standard(), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Num6);
    press(&mut harness, Modifiers::CTRL, Key::O);
    let notices = harness.state().notices().to_vec();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("EL-CORE-002"), "{notices:?}");
    assert!(
        notices[0].contains("Wähle den Ordner, der easylabs.toml enthält"),
        "{notices:?}"
    );
    assert!(!notices[0].contains("it has no"), "{notices:?}");
    assert!(!start_support::shown_containing(
        &harness,
        "it has no easylabs.toml"
    ));
    start_support::pointer(
        &mut harness,
        Role::DisclosureTriangle,
        "Technische Einzelheiten",
    );
    assert!(start_support::shown_containing(
        &harness,
        "it has no easylabs.toml"
    ));
}

/// Comparing begins with ticking two runs: both can be reached in a window of
/// 1280 by 800 points without scrolling.
#[test]
fn two_runs_to_tick_are_in_sight_in_a_common_window() {
    use compare_support::{Setup, open, recipe, run, wait};
    let runs = vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run("b-1", recipe(1, 0.003), &[4.0, 3.5, 3.0, 2.5]),
    ];
    let (mut harness, _core) = open("window-compare-room", Setup::new(runs));
    harness.set_size(WIDE);
    wait(&mut harness);
    let table_ends = harness
        .query_all_by_label("Curves")
        .map(|node| node.rect().top())
        .fold(f32::INFINITY, f32::min);
    assert!(table_ends.is_finite(), "the pane below the table is shown");
    for name in ["a-1", "b-1"] {
        let row = harness.get_by_role_and_label(Role::CheckBox, name).rect();
        assert!(
            row.bottom() <= table_ends,
            "{name} ends at {}, the table at {table_ends}",
            row.bottom()
        );
    }
}

/// Until two runs are ticked, four of them are in view, and the pane below begins under the
/// last of them.
#[test]
fn four_runs_are_in_sight_until_two_are_ticked() {
    use compare_support::{Setup, choose, open, recipe, run, wait};
    let names = ["a-1", "b-1", "c-1", "d-1"];
    let runs = names
        .iter()
        .map(|name| run(name, recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]))
        .collect();
    let (mut harness, _core) = open("window-compare-four", Setup::new(runs));
    harness.set_size(WIDE);
    wait(&mut harness);
    let curves = |harness: &egui_kittest::Harness<'_, easylabs_gui::App>| {
        harness
            .query_all_by_label("Curves")
            .map(|node| node.rect().top())
            .fold(f32::INFINITY, f32::min)
    };
    let table_ends = curves(&harness);
    for name in names {
        let row = harness.get_by_role_and_label(Role::CheckBox, name).rect();
        assert!(
            row.bottom() <= table_ends,
            "{name} ends at {}",
            row.bottom()
        );
    }
    choose(&mut harness, "a-1");
    assert_eq!(
        curves(&harness),
        table_ends,
        "one run is nothing to compare"
    );
    choose(&mut harness, "b-1");
    assert!(curves(&harness) < table_ends, "the curves take the room");
}

/// What helps against an error has to be possible in the window: it has no place where codes
/// are looked up.
#[test]
fn a_run_without_its_limit_is_not_answered_with_a_code_to_look_up() {
    let texts = easylabs_i18n::Texts::builtin().unwrap();
    for (language, word) in [(Language::En, "Look up"), (Language::De, "Schlage")] {
        let explained = texts.translator(language).explain("EL-CORE-010", &[]);
        assert!(explained.known);
        assert!(!explained.fix.contains(word), "{}", explained.fix);
    }
}
