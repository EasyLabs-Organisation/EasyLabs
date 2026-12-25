//! A graph and where its nodes stand, read and saved together: the graph is the file that
//! matters, the arrangement never keeps it from being opened or saved, and no work of
//! another program is replaced without being asked for.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{Core, GraphBase, GraphWrite, LayoutFile, Project};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{
    Graph, NodeId, ParamValue, SafetyProfile,
    faults::{FileSystem, on_this_thread},
};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const MAIN: &str = "graphs/main.json";
const LAYOUT: &str = "graphs/main.layout.json";
const OLD: &str = "graphs/main.layout.json.old-1";

struct Lab {
    _scratch: Scratch,
    core: Core,
    project: Project,
    folder: PathBuf,
}

fn lab(name: &str) -> Lab {
    let scratch = Scratch::new(name);
    let core = Core::new(config(&scratch.path("settings"), no_worker()));
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    Lab {
        _scratch: scratch,
        core,
        project,
        folder,
    }
}

impl Lab {
    fn bytes(&self, relative: &str) -> Vec<u8> {
        fs::read(self.folder.join(relative)).unwrap()
    }

    fn has(&self, relative: &str) -> bool {
        self.folder.join(relative).exists()
    }

    /// The names in `graphs/`, sorted.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.folder.join("graphs"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

/// `graph` with another name, so that its content differs.
fn renamed(graph: &Graph, name: &str) -> Graph {
    Graph {
        name: name.to_owned(),
        ..graph.clone()
    }
}

/// An arrangement with the first node of `graph` at `x`.
fn placed(graph: &Graph, x: f32) -> GraphLayout {
    let mut layout = GraphLayout::empty();
    layout
        .positions
        .insert(graph.nodes[0].id.clone(), [x, 12.25]);
    layout
}

/// A file system that refuses every new name `refused` says yes to, as a full disk does.
fn full_disk(refused: fn(&Path) -> bool) -> FileSystem {
    FileSystem {
        rename: Box::new(move |from, to| {
            if refused(to) {
                Err(ErrorKind::StorageFull.into())
            } else {
                fs::rename(from, to)
            }
        }),
        ..FileSystem::default()
    }
}

fn is_layout(path: &Path) -> bool {
    path.to_string_lossy().ends_with(".layout.json")
}

#[test]
fn a_moved_node_and_a_changed_value_are_there_when_the_project_is_opened_again() {
    let lab = lab("layout-round");
    let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    assert_eq!(read.layout, LayoutFile::Missing);
    let mut graph = read.graph.clone();
    graph.nodes[1]
        .params
        .insert("note".to_owned(), ParamValue::Float(0.1));
    let layout = placed(&graph, 480.5);
    let saved = lab
        .core
        .save_graph_with_layout(
            &lab.project,
            MAIN,
            &graph,
            &layout,
            &GraphBase::Read(read.fingerprint.clone()),
        )
        .unwrap();
    assert_eq!(saved.layout_error, None);
    assert_eq!(saved.set_aside, None);
    assert!(saved.left_over.is_empty());
    assert_ne!(saved.fingerprint, read.fingerprint);

    let project = lab.core.open_project(&lab.folder).unwrap();
    // The arrangement is no graph of the project.
    assert_eq!(project.graphs, [MAIN]);
    let again = lab.core.load_graph_with_layout(&project, MAIN).unwrap();
    assert_eq!(again.graph, graph);
    assert_eq!(again.layout, LayoutFile::Read(layout));
    // What the save said is what the next read finds, so the next save goes through.
    assert_eq!(again.fingerprint, saved.fingerprint);
    assert_eq!(lab.names(), ["main.json", "main.layout.json"]);
}

#[test]
fn a_name_that_belongs_to_an_arrangement_is_no_name_of_a_graph() {
    let lab = lab("layout-name");
    let graph = lab.core.load_graph(&lab.project, MAIN).unwrap();
    for path in [LAYOUT, "graphs/main.LAYOUT.json"] {
        let refused = [
            lab.core.load_graph(&lab.project, path).unwrap_err(),
            lab.core
                .save_graph(&lab.project, path, &graph, GraphWrite::New)
                .unwrap_err(),
            lab.core
                .load_graph_with_layout(&lab.project, path)
                .unwrap_err(),
            lab.core
                .save_graph_with_layout(
                    &lab.project,
                    path,
                    &graph,
                    &GraphLayout::empty(),
                    &GraphBase::Any,
                )
                .unwrap_err(),
        ];
        for error in refused {
            assert_eq!(error.code(), "EL-CORE-022", "{path}: {error}");
        }
    }
    assert_eq!(lab.names(), ["main.json"]);
}

#[test]
fn an_arrangement_that_cannot_be_used_never_keeps_the_graph_from_opening() {
    let lab = lab("layout-unusable");
    let too_large = vec![b' '; easylabs_ir::MAX_JSON_BYTES + 1];
    let cases: [(&[u8], &str); 4] = [
        (b"{ not json", "EL-IR-003"),
        (b"{\"schema_version\": 99, \"new\": true}", "EL-GRAPH-102"),
        (b"{\"schema_version\": 2, \"colour\": 1}", "EL-GRAPH-101"),
        (&too_large, "EL-IR-001"),
    ];
    for (number, (bytes, code)) in cases.into_iter().enumerate() {
        fs::write(lab.folder.join(LAYOUT), bytes).unwrap();
        let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
        assert_eq!(read.graph.nodes.len(), 6, "{code}");
        match &read.layout {
            LayoutFile::Unusable(error) => assert_eq!(error.code(), code, "{error}"),
            other => panic!("{code}: {other:?}"),
        }
        // Reading changes nothing.
        assert_eq!(lab.bytes(LAYOUT), bytes, "{code}");

        // Saving replaces it, and what was there stays under another name.
        let layout = placed(&read.graph, 7.0);
        let saved = lab
            .core
            .save_graph_with_layout(
                &lab.project,
                MAIN,
                &read.graph,
                &layout,
                &GraphBase::Read(read.fingerprint),
            )
            .unwrap();
        let aside = format!("{LAYOUT}.old-{}", number + 1);
        assert_eq!(saved.layout_error, None, "{code}");
        assert_eq!(saved.set_aside, Some(aside.clone()), "{code}");
        assert_eq!(lab.bytes(&aside), bytes, "{code}");
        let again = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
        assert_eq!(again.layout, LayoutFile::Read(layout), "{code}");
    }
    // The arrangements set aside are no graphs either.
    let project = lab.core.open_project(&lab.folder).unwrap();
    assert_eq!(project.graphs, [MAIN]);
}

#[test]
fn an_arrangement_that_can_be_used_is_replaced_without_a_copy() {
    let lab = lab("layout-usable");
    let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    let mut layout = placed(&read.graph, 1.0);
    // A node the graph does not have is no reason to call the file damaged.
    layout.positions.insert(NodeId::new("gone"), [3.0, 4.0]);
    for _ in 0..2 {
        let saved = lab
            .core
            .save_graph_with_layout(
                &lab.project,
                MAIN,
                &read.graph,
                &layout,
                &GraphBase::Read(read.fingerprint.clone()),
            )
            .unwrap();
        assert_eq!(saved.set_aside, None);
    }
    assert_eq!(lab.names(), ["main.json", "main.layout.json"]);
}

#[test]
fn a_graph_someone_else_changed_is_not_replaced_unless_the_user_says_so() {
    let lab = lab("layout-changed");
    let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    let base = GraphBase::Read(read.fingerprint.clone());
    let mine = renamed(&read.graph, "mine");
    let layout = placed(&mine, 5.0);
    let others: [Vec<u8>; 2] = [
        renamed(&read.graph, "theirs").to_json().unwrap(),
        b"half a graph".to_vec(),
    ];
    for theirs in others {
        fs::write(lab.folder.join(MAIN), &theirs).unwrap();
        for base in [&base, &GraphBase::New] {
            let error = lab
                .core
                .save_graph_with_layout(&lab.project, MAIN, &mine, &layout, base)
                .unwrap_err();
            assert_eq!(error.code(), "EL-CORE-028", "{base:?}: {error}");
            assert!(error.to_string().contains(MAIN), "{error}");
        }
        assert_eq!(lab.bytes(MAIN), theirs);
        // Nothing of a refused save reaches the disk, the arrangement neither.
        assert_eq!(lab.names(), ["main.json"]);
    }
    let saved = lab
        .core
        .save_graph_with_layout(&lab.project, MAIN, &mine, &layout, &GraphBase::Any)
        .unwrap();
    assert_eq!(lab.core.load_graph(&lab.project, MAIN).unwrap(), mine);
    // From here on the usual save goes through again.
    lab.core
        .save_graph_with_layout(
            &lab.project,
            MAIN,
            &renamed(&mine, "mine again"),
            &layout,
            &GraphBase::Read(saved.fingerprint),
        )
        .unwrap();
}

#[test]
fn a_graph_file_that_says_the_same_in_other_words_was_not_changed() {
    let lab = lab("layout-same");
    let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    // Written again without indentation, as another program may do.
    let text = String::from_utf8(lab.bytes(MAIN)).unwrap();
    let flat: String = text.lines().map(str::trim_start).collect();
    assert_ne!(flat, text);
    fs::write(lab.folder.join(MAIN), flat).unwrap();
    let mine = renamed(&read.graph, "mine");
    let layout = GraphLayout::empty();
    lab.core
        .save_graph_with_layout(
            &lab.project,
            MAIN,
            &mine,
            &layout,
            &GraphBase::Read(read.fingerprint.clone()),
        )
        .unwrap();
    // The file holds what is to be saved already: the same save again is no conflict.
    lab.core
        .save_graph_with_layout(
            &lab.project,
            MAIN,
            &mine,
            &layout,
            &GraphBase::Read(read.fingerprint),
        )
        .unwrap();
}

#[test]
fn a_graph_file_that_is_gone_is_made_again() {
    let lab = lab("layout-gone");
    let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    fs::remove_dir_all(lab.folder.join("graphs")).unwrap();
    lab.core
        .save_graph_with_layout(
            &lab.project,
            MAIN,
            &read.graph,
            &GraphLayout::empty(),
            &GraphBase::Read(read.fingerprint),
        )
        .unwrap();
    assert_eq!(lab.names(), ["main.json", "main.layout.json"]);
}

#[test]
fn a_new_graph_gets_a_file_of_its_own() {
    let lab = lab("layout-new");
    let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    let second = renamed(&read.graph, "second");
    let layout = placed(&second, 9.0);
    lab.core
        .save_graph_with_layout(
            &lab.project,
            "graphs/second.json",
            &second,
            &layout,
            &GraphBase::New,
        )
        .unwrap();
    let project = lab.core.open_project(&lab.folder).unwrap();
    assert_eq!(project.graphs, [MAIN, "graphs/second.json"]);
    let found = lab
        .core
        .load_graph_with_layout(&project, "graphs/second.json")
        .unwrap();
    assert_eq!(found.graph, second);
    assert_eq!(found.layout, LayoutFile::Read(layout));
}

#[test]
fn a_file_made_in_the_moment_of_saving_a_new_graph_is_not_replaced() {
    let lab = lab("layout-race");
    let graph = lab.core.load_graph(&lab.project, MAIN).unwrap();
    let path = lab.folder.join("graphs/second.json");
    let taken = path.clone();
    // Another program takes the name right before the new file gets it.
    let racing = FileSystem {
        link: Box::new(move |from, to| {
            fs::write(&taken, b"theirs")?;
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    };
    let error = on_this_thread(racing, || {
        lab.core.save_graph_with_layout(
            &lab.project,
            "graphs/second.json",
            &graph,
            &GraphLayout::empty(),
            &GraphBase::New,
        )
    })
    .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-028", "{error}");
    assert_eq!(fs::read(&path).unwrap(), b"theirs");
    assert_eq!(lab.names(), ["main.json", "second.json"]);
}

#[test]
fn a_full_disk_at_the_arrangement_leaves_the_graph_saved_and_says_so() {
    let lab = lab("layout-full");
    let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    let old = placed(&read.graph, 1.0);
    let first = lab
        .core
        .save_graph_with_layout(
            &lab.project,
            MAIN,
            &read.graph,
            &old,
            &GraphBase::Read(read.fingerprint),
        )
        .unwrap();
    let mine = renamed(&read.graph, "mine");
    let new = placed(&mine, 2.0);
    let saved = on_this_thread(full_disk(is_layout), || {
        lab.core.save_graph_with_layout(
            &lab.project,
            MAIN,
            &mine,
            &new,
            &GraphBase::Read(first.fingerprint.clone()),
        )
    })
    .unwrap();
    let error = saved.layout_error.expect("the failed write is reported");
    assert_eq!(error.code(), "EL-IR-223", "{error}");
    let found = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    assert_eq!(found.graph, mine);
    assert_eq!(found.layout, LayoutFile::Read(old), "the old one is whole");
    assert_eq!(lab.names(), ["main.json", "main.layout.json"]);
    // With room again, the next save writes both.
    let again = lab
        .core
        .save_graph_with_layout(
            &lab.project,
            MAIN,
            &mine,
            &new,
            &GraphBase::Read(saved.fingerprint),
        )
        .unwrap();
    assert_eq!(again.layout_error, None);
    let found = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    assert_eq!(found.layout, LayoutFile::Read(new));
}

#[test]
fn a_full_disk_never_costs_the_arrangement_that_was_set_aside() {
    let lab = lab("layout-full-aside");
    let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    fs::write(lab.folder.join(LAYOUT), b"from the future").unwrap();
    let saved = on_this_thread(full_disk(is_layout), || {
        lab.core.save_graph_with_layout(
            &lab.project,
            MAIN,
            &read.graph,
            &GraphLayout::empty(),
            &GraphBase::Read(read.fingerprint.clone()),
        )
    })
    .unwrap();
    assert!(saved.layout_error.is_some());
    assert_eq!(saved.set_aside.as_deref(), Some(OLD));
    assert_eq!(lab.bytes(OLD), b"from the future");
    assert!(!lab.has(LAYOUT));
}

#[test]
fn a_full_disk_at_the_graph_changes_neither_file() {
    let lab = lab("layout-full-graph");
    let read = lab.core.load_graph_with_layout(&lab.project, MAIN).unwrap();
    let before = lab.bytes(MAIN);
    let refused = on_this_thread(full_disk(|_| true), || {
        lab.core.save_graph_with_layout(
            &lab.project,
            MAIN,
            &renamed(&read.graph, "mine"),
            &GraphLayout::empty(),
            &GraphBase::Read(read.fingerprint.clone()),
        )
    });
    assert_eq!(refused.unwrap_err().code(), "EL-IR-223");
    assert_eq!(lab.bytes(MAIN), before);
    assert_eq!(lab.names(), ["main.json"]);
}

#[test]
fn a_temporary_file_that_stays_beside_a_new_graph_is_named() {
    let lab = lab("layout-left");
    let graph = lab.core.load_graph(&lab.project, MAIN).unwrap();
    let held = FileSystem::keeping_temporary_files("held open");
    let saved = on_this_thread(held, || {
        lab.core.save_graph_with_layout(
            &lab.project,
            "graphs/second.json",
            &graph,
            &GraphLayout::empty(),
            &GraphBase::New,
        )
    })
    .unwrap();
    assert_eq!(saved.left_over.len(), 1, "{:?}", saved.left_over);
    let shown = &saved.left_over[0].shown;
    assert!(shown.starts_with("graphs/.second.json."), "{shown}");
    assert_eq!(saved.layout_error, None);
}

#[test]
fn a_folder_open_for_reading_only_opens_with_its_arrangement_and_is_not_changed() {
    let scratch = Scratch::new("layout-read-only");
    let maker = Core::new(config(&scratch.path("maker"), no_worker()));
    let folder = scratch.path("lab");
    let made = maker.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let graph = maker.load_graph(&made, MAIN).unwrap();
    let layout = placed(&graph, 3.0);
    maker
        .save_graph_with_layout(&made, MAIN, &graph, &layout, &GraphBase::Any)
        .unwrap();
    let other = Core::new(config(&scratch.path("other"), no_worker()));
    let project = other.open_project(&folder).unwrap();
    let read = other.load_graph_with_layout(&project, MAIN).unwrap();
    assert_eq!(read.layout, LayoutFile::Read(layout.clone()));
    let refused = other.save_graph_with_layout(&project, MAIN, &graph, &layout, &GraphBase::Any);
    assert_eq!(refused.unwrap_err().code(), "EL-IR-321");
    other
        .trust_project(&folder, SafetyProfile::Learning)
        .unwrap();
    other
        .save_graph_with_layout(&project, MAIN, &graph, &layout, &GraphBase::Any)
        .unwrap();
}
