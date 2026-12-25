//! The window on the real core and the real worker, wired as the program wires it: a
//! project made from the first template of the core in the area Start, a short run started with
//! Ctrl+Enter, its result shown in the window and the same as the core keeps. The graph of
//! every template is changed in the area Design, saved and there again when the project is
//! opened again; a run computes with what was saved, and the area Compare shows the graph
//! each run was computed from, also after the project moved on.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::real::{RECIPE, few_steps, set_steps};
use common::{
    FixedFolder, WIDE, harness_with, home, project_folder, save_settings, scratch_folder,
};
use easylabs_core::{CoreConfig, WorkerProgram};
use easylabs_gui::{
    Areas, CompareArea, CoreDatasets, CoreGraphStore, CoreRunGraphs, CoreTemplates, DataArea,
    DesignArea, NoFonts, Services, StartArea,
};
use easylabs_i18n::Language;
use easylabs_ir::{Graph, Hardware, NodeId, ParamValue, SafetyProfile};
use easylabs_live::{LiveCore, TIMES};
use easylabs_workbench::{
    Area, Core, JobKind, LayoutFile, NewProject, ProjectInfo, RunId, RunState, TaskContext,
};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

/// How long the window may take for what the real worker computes; only a bound for a
/// test that fails, never a reason to pass.
const RUN_PATIENCE: Duration = Duration::from_secs(300);

fn worker() -> std::path::PathBuf {
    let own = std::env::current_exe().unwrap();
    let path = own
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join(format!("easylabs-worker{}", std::env::consts::EXE_SUFFIX));
    assert!(
        path.is_file(),
        "the worker {} is missing; build it first with `cargo build -p easylabs-worker` \
         (`cargo test --workspace` builds it)",
        path.display()
    );
    path
}

fn shown_containing(harness: &Harness<'_, easylabs_gui::App>, part: &str) -> Option<String> {
    let found = std::cell::RefCell::new(None);
    let _ = harness
        .root()
        .query_all_by(|node| {
            let text = [node.label(), node.value()]
                .into_iter()
                .flatten()
                .find(|text| text.contains(part));
            let matched = text.is_some();
            if matched {
                *found.borrow_mut() = text.map(|text| text.to_string());
            }
            matched
        })
        .next();
    found.into_inner()
}

/// Steps frames until `done` gives a value.
fn until<T>(
    harness: &mut Harness<'_, easylabs_gui::App>,
    what: &str,
    done: impl Fn(&Harness<'_, easylabs_gui::App>) -> Option<T>,
) -> T {
    let started = Instant::now();
    loop {
        harness.step();
        if let Some(value) = done(harness) {
            return value;
        }
        assert!(started.elapsed() < RUN_PATIENCE, "gave up waiting: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The real core with its settings in `scratch`.
fn live(scratch: &Path) -> Arc<dyn Core> {
    Arc::new(LiveCore::new(CoreConfig {
        settings: home(scratch).root().to_path_buf(),
        hardware: Hardware { memory_mib: 8_192 },
        worker: WorkerProgram::new(worker()),
        times: TIMES,
    }))
}

#[test]
fn a_project_from_a_template_runs_in_the_window_on_the_real_core() {
    let scratch = scratch_folder("real-core");
    save_settings(&scratch, |_| {});
    let core = live(&scratch);
    let templates = Arc::new(CoreTemplates::new(Arc::clone(&core)));
    let datasets = Arc::new(CoreDatasets::new(Arc::clone(&core)));
    let areas = Areas::standard()
        .with(Box::new(StartArea::with_templates(templates)))
        .with(Box::new(DataArea::with_source(datasets)));
    let services = Services::new(Arc::clone(&core), home(&scratch)).with_fonts(Arc::new(NoFonts));
    let mut harness = harness_with(services, areas, WIDE);
    common::wait_until_idle(&mut harness);

    // The first template of the core, with its title from the texts of the gateway.
    let first = core.templates().unwrap().remove(0);
    let title = first.title.get(Language::En);
    until(&mut harness, "the templates are read", |harness| {
        shown_containing(harness, title)
    });
    let create = format!("Create a project from “{title}”…");
    common::press(&mut harness, Modifiers::CTRL, Key::N);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, &create)
            .is_focused(),
        "Ctrl+N puts the keyboard on the template"
    );
    harness.key_press(Key::Enter);
    harness.run();
    // The question proposes a name; Enter takes it.
    harness.get_by_role_and_label(Role::TextInput, "Name of the project");
    harness.key_press(Key::Enter);
    harness.run();
    common::wait_until_idle(&mut harness);
    if harness.state().state().project.is_none() {
        let texts = std::cell::RefCell::new(Vec::new());
        let _ = harness
            .root()
            .query_all_by(|node| {
                texts
                    .borrow_mut()
                    .extend(node.label().map(|text| text.to_string()));
                false
            })
            .next();
        panic!("no project; the window shows: {:?}", texts.into_inner());
    }
    until(&mut harness, "the project is made", |harness| {
        harness.state().state().project.is_some().then_some(())
    });
    common::wait_until_idle(&mut harness);
    let project = harness
        .state()
        .state()
        .project
        .as_ref()
        .unwrap()
        .info
        .clone();
    assert_eq!(project.recipes, [RECIPE]);
    assert_eq!(project.file.name, title);
    let folder = home(&scratch).root().join("projects").join(title);
    assert!(folder.join("easylabs.toml").is_file());

    // A short run from the window, followed to its end.
    common::press(&mut harness, Modifiers::CTRL, Key::Num4);
    assert_eq!(harness.state().state().area, Area::Train);
    let steps = few_steps(&core.load_recipe(&project, RECIPE).unwrap());
    set_steps(&mut harness, steps);
    common::press(&mut harness, Modifiers::CTRL, Key::Enter);
    let ended = format!("finished after {steps} steps");
    let finished = until(&mut harness, "the run finishes", |harness| {
        shown_containing(harness, &ended)
    });
    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state, RunState::Finished);
    assert_eq!(runs[0].last_step, Some(steps));
    assert!(runs[0].last_loss.unwrap().is_finite());
    let texts = harness.state().texts();
    let called = texts.run_in_sentence(runs[0].run.as_str());
    assert!(
        finished.contains(&format!("Run {called} {ended}")),
        "{finished}"
    );
    // The model may answer by itself now; nothing trains any more.
    let mut jobs = core.active_jobs().into_iter();
    assert!(!jobs.any(|job| job.kind == JobKind::Run));
}

const MAIN: &str = "graphs/main.json";

type Window = Harness<'static, easylabs_gui::App>;

/// A project from `template` in `folder`.
fn new_project(core: &Arc<dyn Core>, folder: &Path, template: &str) -> ProjectInfo {
    let request = NewProject {
        template: template.to_owned(),
        folder: folder.to_path_buf(),
        name: "Lab".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    core.create_project(&request, &TaskContext::detached())
        .unwrap()
}

/// A window wired as the program wires it, with the project in `folder` open and its graph
/// in front.
fn window_on(core: &Arc<dyn Core>, scratch: &Path, folder: &Path) -> Window {
    let graphs = Arc::new(CoreGraphStore::new(Arc::clone(core)));
    let run_graphs = Arc::new(CoreRunGraphs::new(Arc::clone(core)));
    let areas = Areas::standard()
        .with(Box::new(DesignArea::with_store(graphs)))
        .with(Box::new(CompareArea::with_graphs(run_graphs)));
    let services = Services::new(Arc::clone(core), home(scratch))
        .with_files(Arc::new(FixedFolder(folder.to_path_buf())))
        .with_fonts(Arc::new(NoFonts));
    // Tall enough for the tables of the area Compare.
    let mut harness = harness_with(services, areas, egui::vec2(1400.0, 1600.0));
    common::open_project(&mut harness);
    to_design(&mut harness);
    harness
}

/// Goes to the area Design and waits for its graph.
fn to_design(harness: &mut Window) {
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num2);
    common::settle(harness, "the graph opens", |app| {
        let project = app.state().project.as_ref();
        project.is_some_and(|open| open.graph.is_some()) && !app.is_busy()
    });
}

fn unsaved(harness: &Window) -> bool {
    let project = harness.state().state().project.as_ref();
    project.is_some_and(|open| open.unsaved)
}

fn click_node(harness: &mut Window, id: &str) {
    let prefix = format!("{id} ");
    harness
        .root()
        .query_all_by(|node| {
            node.role() == Role::Group
                && node.label().is_some_and(|label| label.starts_with(&prefix))
        })
        .next()
        .unwrap_or_else(|| panic!("the node {id} is on the canvas"))
        .click();
    harness.run();
    common::wait_until_idle(harness);
}

/// Types `width` over the width of the node `id`, which has two digits now.
fn set_width(harness: &mut Window, id: &str, width: i64) {
    click_node(harness, id);
    harness
        .get_by_role_and_label(Role::TextInput, "Width")
        .focus();
    harness.run();
    for key in [Key::End, Key::Backspace, Key::Backspace] {
        common::press(harness, Modifiers::NONE, key);
    }
    harness
        .get_by_role_and_label(Role::TextInput, "Width")
        .type_text(&width.to_string());
    harness.run();
    common::press(harness, Modifiers::NONE, Key::Enter);
}

/// Moves the node `id` of the graph called `graph` one step to the right.
fn move_node(harness: &mut Window, graph: &str, id: &str) {
    click_node(harness, id);
    let canvas = easylabs_graph_view::canvas_id(graph).accesskit_id();
    harness
        .root()
        .query_by(|node| node.locate().0 == canvas)
        .expect("the canvas is shown")
        .focus();
    harness.run();
    common::press(harness, Modifiers::CTRL, Key::ArrowRight);
}

/// Saves with Ctrl+S and gives the graph and the place of the node `id` as the core reads
/// them from the files.
fn saved(
    harness: &mut Window,
    core: &Arc<dyn Core>,
    project: &ProjectInfo,
    id: &str,
) -> (Graph, [f32; 2]) {
    assert!(unsaved(harness), "there is something to save");
    common::press(harness, Modifiers::CTRL, Key::S);
    assert!(!unsaved(harness), "saved");
    let read = core.load_graph_with_layout(project, MAIN).unwrap();
    let LayoutFile::Read(layout) = read.layout else {
        panic!("the places are saved: {:?}", read.layout);
    };
    (read.graph, layout.positions[&NodeId::new(id)])
}

fn width(graph: &Graph, id: &str) -> Option<ParamValue> {
    let node = graph.nodes.iter().find(|node| node.id.as_str() == id)?;
    node.params.get("width").cloned()
}

#[test]
fn the_graph_of_every_template_is_changed_saved_and_there_again() {
    let scratch = scratch_folder("real-core-graphs");
    save_settings(&scratch, |_| {});
    let core = live(&scratch);
    let templates = core.templates().unwrap();
    assert!(!templates.is_empty());
    for template in templates {
        let name = template.id;
        let folder = scratch.join(&name);
        let project = new_project(&core, &folder, &name);
        let first = core.load_graph(&project, MAIN).unwrap();

        // Every template has an embedding `emb` with a width of two digits.
        let mut window = window_on(&core, &scratch, &folder);
        set_width(&mut window, "emb", 24);
        let (graph, place) = saved(&mut window, &core, &project, "emb");
        assert_eq!(width(&graph, "emb"), Some(ParamValue::Int(24)), "{name}");
        assert_ne!(graph, first, "{name}");
        move_node(&mut window, &first.name, "emb");
        let (again, moved) = saved(&mut window, &core, &project, "emb");
        assert_eq!(again, graph, "{name}: only the place changed");
        assert!(moved[0] > place[0], "{name}: {place:?} to {moved:?}");
        drop(window);

        // Another window, as after a new start of the program.
        let mut window = window_on(&core, &scratch, &folder);
        assert!(!unsaved(&window), "{name}");
        click_node(&mut window, "emb");
        let field = window.get_by_role_and_label(Role::TextInput, "Width");
        assert_eq!(field.value().as_deref(), Some("24"), "{name}");
        set_width(&mut window, "emb", 40);
        let (graph, place) = saved(&mut window, &core, &project, "emb");
        assert_eq!(width(&graph, "emb"), Some(ParamValue::Int(40)), "{name}");
        assert_eq!(place, moved, "{name}: the window had read the place");
    }
}

/// Trains the recipe of the project to its end in the window and gives the new run.
fn train(harness: &mut Window, core: &Arc<dyn Core>, project: &ProjectInfo) -> RunId {
    let before: Vec<RunId> = runs(core, project);
    common::press(harness, Modifiers::CTRL, Key::Num4);
    common::press(harness, Modifiers::CTRL, Key::Enter);
    let run = until(harness, "the run finishes", |_| {
        let all = core.runs(project).unwrap();
        all.into_iter()
            .find(|run| run.state == RunState::Finished && !before.contains(&run.run))
            .map(|run| run.run)
    });
    until(harness, "the window sees that nothing runs", |harness| {
        (core.active_jobs().is_empty() && !harness.state().is_busy()).then_some(())
    });
    run
}

fn runs(core: &Arc<dyn Core>, project: &ProjectInfo) -> Vec<RunId> {
    let all = core.runs(project).unwrap();
    all.into_iter().map(|run| run.run).collect()
}

/// What the window calls `runs`, all runs of the project, where they stand together.
fn called(harness: &Window, runs: &[&RunId]) -> Vec<String> {
    let runs: Vec<&str> = runs.iter().map(|run| run.as_str()).collect();
    harness.state().texts().run_names(&runs)
}

/// Goes to the area Compare, chooses `runs`, all runs of the project, and waits until `shown`
/// stands there. The area chooses the newest run by itself, and that one stays chosen.
fn compare(harness: &mut Window, runs: &[&RunId], shown: &str) {
    common::press(harness, Modifiers::CTRL, Key::Num5);
    for name in called(harness, runs) {
        let chosen = until(harness, "the run is listed", |harness| {
            let row = harness.query_by_role_and_label(Role::CheckBox, &name)?;
            Some(row.accesskit_node().toggled() == Some(Toggled::True))
        });
        if !chosen {
            harness.get_by_role_and_label(Role::CheckBox, &name).click();
            harness.step();
        }
    }
    until(harness, shown, |harness| shown_containing(harness, shown));
}

#[test]
fn a_run_computes_the_saved_graph_and_compare_shows_it_later() {
    let scratch = scratch_folder("real-core-run-graphs");
    save_settings(&scratch, |_| {});
    let core = live(&scratch);
    let folder = project_folder(&scratch);
    let project = new_project(&core, &folder, "tiny-bytes");
    let mut window = window_on(&core, &scratch, &folder);
    // The hidden layer may have any width; nothing around it has to follow.
    set_width(&mut window, "hidden", 48);
    let (first_graph, _) = saved(&mut window, &core, &project, "hidden");
    let first = train(&mut window, &core, &project);
    to_design(&mut window);
    set_width(&mut window, "hidden", 40);
    let (second_graph, _) = saved(&mut window, &core, &project, "hidden");
    let second = train(&mut window, &core, &project);
    assert_ne!(first_graph, second_graph);
    for (run, graph) in [(&first, &first_graph), (&second, &second_graph)] {
        let kept = core.run_graph(&project, run).unwrap();
        assert_eq!(kept.as_ref(), Some(graph), "{run}");
    }

    // The project moves on, so its graph file is that of neither run.
    to_design(&mut window);
    set_width(&mut window, "hidden", 32);
    saved(&mut window, &core, &project, "hidden");
    let names = called(&window, &[&first, &second]);
    let kept = |name: &str| format!("Graph of {name}: the copy kept with the run.");
    compare(&mut window, &[&first, &second], &kept(&names[1]));
    assert!(shown_containing(&window, &kept(&names[0])).is_some());
    drop(window);

    // A run that lost its copy is damaged: nothing proves any more what it was computed from.
    // The area says that it cannot be loaded, and shows the other one as before.
    let copy = format!("runs/{first}/graph.json");
    std::fs::remove_file(folder.join(copy)).unwrap();
    let all = core.runs(&project).unwrap();
    let damaged = all.iter().find(|run| run.run == first).unwrap();
    assert_eq!(damaged.state, RunState::Damaged);
    let mut window = window_on(&core, &scratch, &folder);
    // The name of a run begins with the word the sentence says itself.
    let lost = format!("{} could not be loaded", names[0]);
    compare(&mut window, &[&first, &second], &lost);
    until(&mut window, "the other run is shown", |window| {
        shown_containing(window, &kept(&names[1]))
    });
    let named = format!("Graph of {}", names[0]);
    assert_eq!(shown_containing(&window, &named), None);
}
