//! The graphs of a project through the gateway with the real core and the real worker: a
//! graph is read and saved with where its nodes stand, no work of another program is
//! replaced without being asked for, and a run computes with what was saved.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::{Scratch, follow, live, new_project, new_project_from};
use easylabs_core::RunOptions;
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{
    Graph, JsonFile, ParamValue, Recipe,
    faults::{FileSystem, on_this_thread},
};
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, GraphBase, JobEnd, LayoutFile, ProjectInfo, TaskContext};
use std::{fs, io::ErrorKind};

const MAIN: &str = "graphs/main.json";
const LAYOUT: &str = "graphs/main.layout.json";

/// `graph` under another name.
fn renamed(graph: &Graph, name: &str) -> Graph {
    Graph {
        name: name.to_owned(),
        ..graph.clone()
    }
}

/// An arrangement with the first node of `graph` moved.
fn moved(graph: &Graph) -> GraphLayout {
    let mut layout = GraphLayout::empty();
    layout
        .positions
        .insert(graph.nodes[0].id.clone(), [-120.5, 64.0]);
    layout
}

/// A project from `tiny-bytes`.
fn lab(name: &str) -> (Scratch, LiveCore, ProjectInfo) {
    let scratch = Scratch::new(name);
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    (scratch, core, project)
}

/// The recipe of the template of `project`.
fn recipe(core: &LiveCore, project: &ProjectInfo) -> Recipe {
    core.load_recipe(project, "recipes/default.json").unwrap()
}

/// Trains two steps of the recipe of `project` and returns the graph the run computed.
fn graph_of_a_short_run(core: &LiveCore, project: &ProjectInfo) -> Option<Graph> {
    let options = RunOptions {
        stop_after: Some(2),
        ..RunOptions::default()
    };
    let recipe = recipe(core, project);
    let ticket = core.start_run_with(project, &recipe, options).unwrap();
    let (events, end) = follow(&ticket.feed, |_| {});
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    core.run_graph(project, &ticket.run).unwrap()
}

#[test]
fn every_template_is_saved_with_a_moved_node_and_opened_again() {
    let scratch = Scratch::new("graph-files-templates");
    let core = live(&scratch.path("home"));
    let templates = core.templates().unwrap();
    assert!(!templates.is_empty());
    for template in &templates {
        let name = &template.id;
        let project = new_project_from(&core, &scratch.path(name), name);
        let read = core.load_graph_with_layout(&project, MAIN).unwrap();
        let mine = renamed(&read.graph, "mine");
        let layout = moved(&mine);
        core.save_graph_with_layout(
            &project,
            MAIN,
            &mine,
            &layout,
            &GraphBase::Read(read.fingerprint),
        )
        .unwrap();
        let project = core.open_project(&project.folder).unwrap();
        assert_eq!(project.graphs, [MAIN], "{name}");
        let again = core.load_graph_with_layout(&project, MAIN).unwrap();
        assert_eq!(again.graph, mine, "{name}");
        assert_eq!(again.layout, LayoutFile::Read(layout), "{name}");
    }
}

#[test]
fn a_run_computes_with_the_graph_that_was_saved_and_keeps_it() {
    let (_scratch, core, project) = lab("graph-files-run");
    let read = core.load_graph_with_layout(&project, MAIN).unwrap();
    let mut wider = read.graph.clone();
    // Only the hidden layer of this template has this width; nothing around it has to follow.
    let mut changed = 0;
    for node in &mut wider.nodes {
        for value in node.params.values_mut() {
            if *value == ParamValue::Int(64) {
                *value = ParamValue::Int(48);
                changed += 1;
            }
        }
    }
    assert!(changed > 0, "the template has a width of 64: {wider:?}");
    let before = core
        .check_graph(&project, &read.graph, None, &TaskContext::detached())
        .unwrap();
    let after = core
        .check_graph(&project, &wider, None, &TaskContext::detached())
        .unwrap();
    assert!(after.problems.is_empty(), "{:?}", after.problems);
    assert_ne!(before.parameter_count, after.parameter_count);
    core.save_graph_with_layout(
        &project,
        MAIN,
        &wider,
        &moved(&wider),
        &GraphBase::Read(read.fingerprint),
    )
    .unwrap();
    let computed = graph_of_a_short_run(&core, &project);
    assert_eq!(computed.as_ref(), Some(&wider));

    // The project moves on; the run keeps its graph.
    core.save_graph(&project, MAIN, &read.graph).unwrap();
    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(core.run_graph(&project, &runs[0].run).unwrap(), Some(wider));

    // A run without its copy says so.
    let copy = format!("runs/{}/graph.json", runs[0].run);
    fs::remove_file(project.folder.join(copy)).unwrap();
    assert_eq!(core.run_graph(&project, &runs[0].run).unwrap(), None);
}

#[test]
fn a_graph_changed_by_someone_else_is_told_apart_from_every_other_failure() {
    let (_scratch, core, project) = lab("graph-files-changed");
    let read = core.load_graph_with_layout(&project, MAIN).unwrap();
    let theirs = renamed(&read.graph, "theirs");
    fs::write(project.folder.join(MAIN), theirs.to_json().unwrap()).unwrap();
    let mine = renamed(&read.graph, "mine");
    let layout = moved(&mine);
    for base in [GraphBase::Read(read.fingerprint), GraphBase::New] {
        let failure = core
            .save_graph_with_layout(&project, MAIN, &mine, &layout, &base)
            .unwrap_err();
        assert!(failure.is_graph_changed(), "{base:?}: {failure}");
        assert!(failure.message.contains(MAIN), "{failure}");
        let shown = project.folder.display().to_string();
        assert!(!failure.message.contains(&shown), "{failure}");
    }
    assert_eq!(core.load_graph(&project, MAIN).unwrap(), theirs);
    core.save_graph_with_layout(&project, MAIN, &mine, &layout, &GraphBase::Any)
        .unwrap();
    assert_eq!(core.load_graph(&project, MAIN).unwrap(), mine);

    let failure = core
        .load_graph_with_layout(&project, "graphs/none.json")
        .unwrap_err();
    assert!(!failure.is_graph_changed(), "{failure}");
}

#[test]
fn an_arrangement_that_cannot_be_used_is_named_and_kept() {
    let (_scratch, core, project) = lab("graph-files-unusable");
    let cases = [
        ("half a file", "EL-IR-003"),
        ("{\"schema_version\": 77}", "EL-GRAPH-102"),
    ];
    for (number, (text, code)) in cases.into_iter().enumerate() {
        fs::write(project.folder.join(LAYOUT), text).unwrap();
        let read = core.load_graph_with_layout(&project, MAIN).unwrap();
        let LayoutFile::Unusable(failure) = &read.layout else {
            panic!("{code}: {:?}", read.layout);
        };
        assert_eq!(failure.code, code, "{failure}");
        let layout = moved(&read.graph);
        let base = GraphBase::Read(read.fingerprint);
        let saved = core
            .save_graph_with_layout(&project, MAIN, &read.graph, &layout, &base)
            .unwrap();
        let aside = saved.set_aside.expect("the old file is kept");
        assert_eq!(aside, format!("{LAYOUT}.old-{}", number + 1));
        assert_eq!(
            fs::read_to_string(project.folder.join(aside)).unwrap(),
            text
        );
    }
}

#[test]
fn a_full_disk_at_the_arrangement_is_said_and_the_graph_is_saved() {
    let (_scratch, core, project) = lab("graph-files-full");
    let read = core.load_graph_with_layout(&project, MAIN).unwrap();
    let mine = renamed(&read.graph, "mine");
    let layout = moved(&mine);
    // The disk is full for the arrangement, and its temporary file is held by a scanner.
    let full = FileSystem {
        rename: Box::new(|from, to| {
            if to.to_string_lossy().ends_with(".layout.json") {
                Err(ErrorKind::StorageFull.into())
            } else {
                fs::rename(from, to)
            }
        }),
        ..FileSystem::keeping_temporary_files("held open")
    };
    let base = GraphBase::Read(read.fingerprint);
    let saved = on_this_thread(full, || {
        core.save_graph_with_layout(&project, MAIN, &mine, &layout, &base)
    })
    .unwrap();
    let failure = saved.layout_failure.expect("the failed write is reported");
    assert_eq!(failure.code, "EL-IR-223", "{failure}");
    assert_eq!(core.load_graph(&project, MAIN).unwrap(), mine);
    assert!(!project.folder.join(LAYOUT).exists());
    // The window learns of the temporary file that stays.
    let left = core.take_left_behind();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left[0].file.starts_with("graphs/.main.layout.json."),
        "{left:?}"
    );
}

#[test]
fn a_recipe_is_saved_and_one_changed_by_someone_else_is_told_apart() {
    let (_scratch, core, project) = lab("recipe-files");
    let path = "recipes/default.json";
    let read = recipe(&core, &project);
    let stepping = |steps| Recipe {
        steps,
        ..read.clone()
    };
    let saved = core
        .save_recipe(
            &project,
            path,
            &stepping(7),
            &GraphBase::Read(read.fingerprint().unwrap()),
        )
        .unwrap();
    assert_eq!(recipe(&core, &project), stepping(7));
    fs::write(project.folder.join(path), stepping(8).to_json().unwrap()).unwrap();
    for base in [GraphBase::Read(saved), GraphBase::New] {
        let failure = core
            .save_recipe(&project, path, &stepping(9), &base)
            .unwrap_err();
        assert!(failure.is_recipe_changed(), "{base:?}: {failure}");
        assert!(!failure.is_graph_changed(), "{base:?}: {failure}");
        assert!(failure.message.contains(path), "{failure}");
    }
    assert_eq!(recipe(&core, &project), stepping(8));
}
