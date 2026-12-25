//! What the person decides in the window "Agents", on the real core: an accepted proposal is
//! in its file and in the areas that show the file, one whose file was changed meanwhile
//! touches nothing, and what the person changed in the window stays.

mod common;

#[path = "../../easylabs-core/tests/common/by_agent.rs"]
mod by_agent;

use by_agent::propose;
use common::real::gateway;
use common::{
    WIDE, harness_with, press, project_folder, save_settings, scratch_folder, services_of,
    wait_until_idle,
};
use easylabs_gui::{App, Areas, CoreGraphStore, DesignArea, Services};
use easylabs_i18n::Language;
use easylabs_ir::{Graph, JsonFile, Recipe, SafetyProfile};
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, ManualClock, NewProject, TaskContext};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

const GRAPH: &str = "graphs/main.json";
const RECIPE: &str = "recipes/default.json";

struct Window {
    harness: Harness<'static, App>,
    core: Arc<LiveCore>,
    folder: PathBuf,
}

impl Window {
    /// A window on a new project that is open to agents.
    fn open(test: &str) -> Self {
        Self::open_with(test, |services| services)
    }

    /// The same, but time stands still for the window: it does not look every few seconds
    /// whether a file was changed, so nothing comes between two steps of the test.
    fn open_while_time_stands_still(test: &str) -> Self {
        Self::open_with(test, |services| {
            services.with_clock(Arc::new(ManualClock::new(1_000)))
        })
    }

    fn open_with(test: &str, change: impl FnOnce(Services) -> Services) -> Self {
        let scratch = scratch_folder(test);
        save_settings(&scratch, |_| {});
        let core = gateway(&scratch);
        let folder = project_folder(&scratch);
        let request = NewProject {
            template: "tiny-bytes".to_owned(),
            folder: folder.clone(),
            name: "Demo".to_owned(),
            profile: SafetyProfile::Learning,
            language: Language::En,
        };
        let task = TaskContext::detached();
        let project = core.create_project(&request, &task).unwrap();
        core.open_to_agents(&project, None, &Default::default(), &task)
            .unwrap();
        let shared = Arc::clone(&core) as Arc<dyn Core>;
        let graphs = Arc::new(CoreGraphStore::new(Arc::clone(&shared)));
        let areas = Areas::standard().with(Box::new(DesignArea::with_store(graphs)));
        let mut harness = harness_with(change(services_of(shared, &scratch)), areas, WIDE);
        common::open_project(&mut harness);
        Self {
            harness,
            core,
            folder,
        }
    }

    /// Lets an agent propose `content` for `file`.
    fn propose(&self, file: &str, content: &str) {
        propose(self.core.core(), &self.folder, "helper", file, content);
    }

    /// Goes to the area with the number `key` and waits until it has read what it shows.
    fn go_to(&mut self, key: Key) {
        press(&mut self.harness, Modifiers::CTRL, key);
        wait_until_idle(&mut self.harness);
    }

    fn shows(&self, part: &str) -> bool {
        self.harness
            .root()
            .query_all_by(|node| {
                node.label().is_some_and(|label| label.contains(part))
                    || node.value().is_some_and(|value| value.contains(part))
            })
            .next()
            .is_some()
    }

    #[track_caller]
    fn click(&mut self, label: &str) {
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .scroll_to_me();
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .click();
        wait_until_idle(&mut self.harness);
    }

    /// Opens the window "Agents" through the settings, which close.
    #[track_caller]
    fn open_agents(&mut self) {
        press(&mut self.harness, Modifiers::CTRL, Key::Comma);
        if self.shows("Show all settings") {
            self.click("Show all settings");
        }
        self.click("Agents of this project…");
    }

    fn close_agents(&mut self) {
        press(&mut self.harness, Modifiers::NONE, Key::Escape);
        assert!(!self.shows("Look again"));
    }

    /// What the field "Steps" of the recipe shows.
    fn steps(&self) -> Option<String> {
        self.harness
            .get_by_role_and_label(Role::TextInput, "Steps")
            .value()
    }
}

/// The graph of the project in `folder` under the name `name`, as the text of its file.
fn graph_called(folder: &Path, name: &str) -> String {
    let mut graph = Graph::load(&folder.join(GRAPH)).unwrap();
    graph.name = name.to_owned();
    String::from_utf8(graph.to_json().unwrap()).unwrap()
}

/// The recipe of the project in `folder` with `steps` steps, as the text of its file.
fn recipe_with(folder: &Path, steps: u64) -> String {
    let mut recipe = Recipe::load(&folder.join(RECIPE)).unwrap();
    recipe.steps = steps;
    String::from_utf8(recipe.to_json().unwrap()).unwrap()
}

#[test]
fn accepting_in_the_window_writes_the_file_and_the_canvas_shows_it() {
    let mut window = Window::open("real-agents-graph");
    window.go_to(Key::Num2);
    let content = graph_called(&window.folder, "wider");
    window.propose(GRAPH, &content);
    window.open_agents();
    assert!(window.shows("From your agent"));
    assert!(window.shows("helper wants another graph."));
    let path = window.folder.join(GRAPH);
    assert_ne!(Graph::load(&path).unwrap().name, "wider", "not yet");
    window.click("Accept");
    assert_eq!(Graph::load(&path).unwrap().name, "wider");
    assert!(window.shows("The proposal was accepted: graphs/main.json was written."));
    window.close_agents();
    assert!(
        window.shows("wider"),
        "the canvas shows the graph of the file"
    );
    let project = window.harness.state().state().project.as_ref().unwrap();
    assert!(!project.unsaved);
    assert_eq!(project.graph.as_deref(), Some(GRAPH));
    assert!(window.harness.state().notices().is_empty());
}

#[test]
fn a_file_changed_after_the_agent_read_it_stays_and_the_window_says_so() {
    let mut window = Window::open_while_time_stands_still("real-agents-late");
    let content = graph_called(&window.folder, "wider");
    window.propose(GRAPH, &content);
    window.open_agents();
    // Between the look and the click, another program saves the file.
    let mine = graph_called(&window.folder, "mine");
    let path = window.folder.join(GRAPH);
    fs::write(&path, &mine).unwrap();
    window.click("Accept");
    assert_eq!(fs::read_to_string(&path).unwrap(), mine);
    assert!(window.shows("The proposal was not accepted"));
    assert!(window.shows("The file was changed after the agent read it"));
    let accept = window.harness.get_by_role_and_label(Role::Button, "Accept");
    assert!(accept.accesskit_node().is_disabled());
    window.click("Reject…");
    window.click("Reject it");
    assert!(window.shows("No proposal waits for you."));
    assert_eq!(fs::read_to_string(&path).unwrap(), mine);
}

#[test]
fn an_accepted_recipe_is_in_the_form_unless_the_person_changed_the_form() {
    let mut window = Window::open("real-agents-recipe");
    window.go_to(Key::Num4);
    assert_eq!(window.steps().as_deref(), Some("30"));
    let content = recipe_with(&window.folder, 77);
    window.propose(RECIPE, &content);
    window.open_agents();
    window.click("Accept");
    window.close_agents();
    assert_eq!(window.steps().as_deref(), Some("77"));

    let field = window
        .harness
        .get_by_role_and_label(Role::TextInput, "Steps");
    field.focus();
    window.harness.run();
    for key in [Key::End, Key::Backspace] {
        press(&mut window.harness, Modifiers::NONE, key);
    }
    assert_eq!(window.steps().as_deref(), Some("7"));
    let content = recipe_with(&window.folder, 90);
    window.propose(RECIPE, &content);
    window.open_agents();
    window.click("Accept");
    window.close_agents();
    let written = Recipe::load(&window.folder.join(RECIPE)).unwrap();
    assert_eq!(written.steps, 90);
    assert_eq!(window.steps().as_deref(), Some("7"), "what was typed stays");
    let notices = window.harness.state().notices();
    assert!(
        notices
            .iter()
            .any(|notice| notice.contains("the form keeps your values")),
        "{notices:?}"
    );

    // Saving asks which of the two is to stay, as the notice says.
    window.click("Save recipe");
    assert!(window.shows("The recipe file was changed by another program"));
    let written = Recipe::load(&window.folder.join(RECIPE)).unwrap();
    assert_eq!(written.steps, 90, "nothing is replaced without an answer");
    assert!(window.shows("Replace the file with mine"));
    window.click("Take the recipe of the file, drop mine");
    // The form is there again once the file is read.
    wait_until_idle(&mut window.harness);
    assert_eq!(window.steps().as_deref(), Some("90"));
}
