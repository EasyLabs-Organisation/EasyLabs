//! `FakeCore`: projects, graphs, data, variants and failures of the stand-in for the core.

mod common;

use common::fake::{block, fake, graph, new_project, recipe, template};
use common::{Wakes, finish, idle};
use easylabs_api::{BlockKind, DeviceInfo};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{
    BlockId, DeviceChoice, Graph, JsonFile, Language, NodeId, PortRef, Recipe, SafetyProfile,
};
use easylabs_workbench::{
    Acceptance, Clock, ComparedWith, Core, CoreFailure, CoreMethod, FailureDetail, FakeCore,
    GraphBase, GraphCheck, LayoutFile, ManualClock, Msg, NewBlock, RunId, SourceChange,
    TaskContext, TaskPoll, TaskRunner, WbError,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn a_project_is_made_from_a_template_with_progress() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    assert_eq!(core.templates().unwrap(), [template()]);

    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let shared: Arc<FakeCore> = Arc::new(core);
    let worker = Arc::clone(&shared);
    let handle = runner.spawn(Msg::new("action.new"), true, move |task| {
        worker.create_project(&new_project("work/tiny"), task)
    });
    let project = match finish(&handle) {
        TaskPoll::Done(Ok(project)) => project,
        other => panic!("expected a project, got {other:?}"),
    };
    assert_eq!(project.folder, PathBuf::from("work/tiny"));
    assert_eq!(project.file.name, "Tiny");
    assert_eq!(project.file.language, Language::De);
    assert_eq!(project.graphs, ["graphs/main.json"]);
    assert_eq!(project.recipes, ["recipes/train.json"]);
    assert_eq!(
        project.limits,
        SafetyProfile::Learning.limits(&FakeCore::HARDWARE)
    );
    idle(&runner);
    assert!(wakes.count() >= 2, "progress and end wake the window");

    let opened = shared.open_project(Path::new("work/tiny")).unwrap();
    assert_eq!(opened, project);
    let error = shared
        .create_project(&new_project("work/tiny"), &TaskContext::detached())
        .unwrap_err();
    assert_eq!(error.code, "EL-WB-102");
    assert!(
        !Path::new("work").exists(),
        "the fake core writes no file and makes no folder"
    );
}

#[test]
fn an_unknown_template_or_folder_is_a_failure_with_a_code() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let mut request = new_project("x");
    request.template = "missing".to_owned();
    let error = core
        .create_project(&request, &TaskContext::detached())
        .unwrap_err();
    assert_eq!(error.code, "EL-WB-101");
    let error = core.open_project(Path::new("nowhere")).unwrap_err();
    assert_eq!(error.code, "EL-WB-101");
    assert_eq!(*error.detail, FailureDetail::Other);
}

#[test]
fn a_cancelled_creation_leaves_no_project() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let task = TaskContext::detached();
    task.cancel();
    let error = core.create_project(&new_project("p"), &task).unwrap_err();
    assert_eq!(error.code, WbError::Cancelled.code());
    assert!(core.open_project(Path::new("p")).is_err());
}

#[test]
fn graphs_are_kept_per_project() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    assert_eq!(
        core.load_graph(&project, "graphs/main.json").unwrap(),
        graph()
    );

    let mut changed = graph();
    changed.name = "changed".to_owned();
    core.save_graph(&project, "graphs/second.json", &changed)
        .unwrap();
    assert_eq!(
        core.load_graph(&project, "graphs/second.json").unwrap(),
        changed
    );
    assert_eq!(
        core.open_project(Path::new("p")).unwrap().graphs,
        ["graphs/main.json", "graphs/second.json"]
    );
    assert_eq!(
        core.load_graph(&project, "graphs/none.json")
            .unwrap_err()
            .code,
        "EL-WB-101"
    );
}

#[test]
fn a_check_answers_with_the_prepared_result() {
    let clock = Arc::new(ManualClock::new(0));
    let problem = CoreFailure::from(easylabs_api::PlanError::MissingInput {
        node: NodeId::new("linear_1"),
        block: "std.linear".to_owned(),
        input: "x".to_owned(),
    });
    let mut port_types = BTreeMap::new();
    port_types.insert(
        PortRef {
            node: NodeId::new("ids"),
            port: "out".to_owned(),
        },
        easylabs_ir::TensorType {
            dtype: easylabs_ir::DType::I64,
            shape: vec![easylabs_ir::Dim::Symbol("batch".to_owned())],
        },
    );
    let check = GraphCheck {
        port_types,
        node_parameters: BTreeMap::from([(NodeId::new("emb"), 1_056)]),
        problems: vec![problem.clone()],
        parameter_count: Some(1_056),
    };
    let core = FakeCore::builder()
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .template(template())
        .check_result(check.clone())
        .build();
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let answer = core
        .check_graph(&project, &graph(), None, &TaskContext::detached())
        .unwrap();
    assert_eq!(answer, check);
    assert_eq!(answer.problems[0].code, "EL-API-232");
    assert!(matches!(*answer.problems[0].detail, FailureDetail::Plan(_)));
}

#[test]
fn without_a_prepared_result_a_graph_has_no_problems() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    assert_eq!(
        core.check_graph(&project, &graph(), None, &TaskContext::detached())
            .unwrap(),
        GraphCheck::default()
    );
}

#[test]
fn a_forced_failure_is_returned_and_calls_are_counted() {
    let clock = Arc::new(ManualClock::new(0));
    let failure = CoreFailure::other("EL-TEST-001", "the disk is gone");
    let core = FakeCore::builder()
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .fail(CoreMethod::Templates, failure.clone())
        .build();
    assert_eq!(core.templates().unwrap_err(), failure);
    assert_eq!(core.templates().unwrap_err(), failure);
    assert_eq!(core.calls(CoreMethod::Templates), 2);
    core.set_failure(CoreMethod::Templates, None);
    assert!(core.templates().unwrap().is_empty());
    assert_eq!(core.calls(CoreMethod::Templates), 3);
    assert_eq!(core.calls(CoreMethod::Devices), 0);
}

/// The delay of a slow core: far beyond the polls of the test, so that it is still running
/// whenever the test looks, however busy the computer is.
const HELD: Duration = Duration::from_secs(30);

/// Far below [`HELD`]: a poll or a cancel that waited for the core takes longer.
const SHORT: Duration = Duration::from_secs(10);

#[test]
fn a_slow_core_never_holds_up_the_window_and_can_be_cancelled() {
    let clock = Arc::new(ManualClock::new(0));
    let core: Arc<FakeCore> = Arc::new(
        FakeCore::builder()
            .clock(Arc::clone(&clock) as Arc<dyn Clock>)
            .template(template())
            .delay(HELD)
            .build(),
    );
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let worker = Arc::clone(&core);
    let handle = runner.spawn(Msg::new("action.new"), true, move |task| {
        worker.create_project(&new_project("slow"), task)
    });
    // Twenty "frames": none of them waits for the core. The core is still in its delay, so
    // each poll that comes back proves it; the limit lies far below the delay and only makes
    // a poll that waited fail, whatever the load of the computer.
    for _ in 0..20 {
        let frame = Instant::now();
        assert!(matches!(handle.poll(), TaskPoll::Running(_)));
        let _ = runner.active();
        assert!(frame.elapsed() < SHORT);
    }
    let asked = Instant::now();
    assert!(handle.cancel());
    assert_eq!(finish(&handle), TaskPoll::Cancelled);
    assert!(asked.elapsed() < SHORT, "the cancel cuts the delay short");
    // Nothing waits any more, so the last look at the core need not wait either.
    core.set_delay(Duration::ZERO);
    let looked = Instant::now();
    assert!(core.open_project(Path::new("slow")).is_err());
    assert!(
        looked.elapsed() < SHORT,
        "a delay set later applies at once"
    );
}

/// The time one frame of the window may take.
const FRAME_BUDGET: Duration = Duration::from_millis(16);

/// The old measurement of the test above: twenty polls of a slow core each within one
/// frame, and a cancel within a second. It depends on the load of the computer.
#[test]
#[ignore = "measures time with the wall clock, which depends on the load of the machine; run it alone with `--ignored --nocapture` to see the numbers"]
fn polls_of_a_slow_core_stay_within_a_frame() {
    let clock = Arc::new(ManualClock::new(0));
    let core: Arc<FakeCore> = Arc::new(
        FakeCore::builder()
            .clock(Arc::clone(&clock) as Arc<dyn Clock>)
            .template(template())
            .delay(Duration::from_secs(2))
            .build(),
    );
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let worker = Arc::clone(&core);
    let handle = runner.spawn(Msg::new("action.new"), true, move |task| {
        worker.create_project(&new_project("slow"), task)
    });
    let mut slowest = Duration::ZERO;
    for _ in 0..20 {
        let frame = Instant::now();
        assert!(matches!(handle.poll(), TaskPoll::Running(_)));
        let _ = runner.active();
        slowest = slowest.max(frame.elapsed());
    }
    let asked = Instant::now();
    assert!(handle.cancel());
    assert_eq!(finish(&handle), TaskPoll::Cancelled);
    let cancel = asked.elapsed();
    println!("slowest poll {slowest:?}, cancel {cancel:?}");
    assert!(slowest < FRAME_BUDGET, "slowest poll {slowest:?}");
    assert!(cancel < Duration::from_secs(1), "cancel {cancel:?}");
}

#[test]
fn every_call_that_takes_a_task_ends_when_the_task_is_cancelled() {
    let clock = Arc::new(ManualClock::new(0));
    let quick = fake(&clock);
    let project = quick
        .create_project(&new_project("lab"), &TaskContext::detached())
        .unwrap();
    let slow = FakeCore::builder()
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .template(template())
        .delay(Duration::from_secs(30))
        .build();
    let cancelled = TaskContext::detached();
    cancelled.cancel();
    let asked = Instant::now();
    let codes = [
        slow.blocks(&project, &cancelled).map(drop),
        slow.check_graph(&project, &graph(), None, &cancelled)
            .map(drop),
        slow.datasets(&project, &cancelled).map(drop),
        slow.devices(&cancelled).map(drop),
        slow.create_project(&new_project("other"), &cancelled)
            .map(drop),
    ]
    .map(|answer| answer.map_err(|failure| failure.code));
    let cancelled_code = Err(WbError::Cancelled.code().to_owned());
    assert_eq!(codes, [(); 5].map(|()| cancelled_code.clone()));
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "{:?}",
        asked.elapsed()
    );
}

#[test]
fn variants_are_made_from_blocks_and_discarded() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let variant = core
        .create_variant(&project, &BlockId::new("std.mse"))
        .unwrap();
    assert_eq!(variant.origin, BlockId::new("std.mse"));
    assert_ne!(variant.block, variant.origin);
    easylabs_ir::check_identifier(
        variant.block.as_str(),
        project.limits.graph.max_identifier_bytes,
    )
    .unwrap();

    let blocks = core.blocks(&project, &TaskContext::detached()).unwrap();
    let made = blocks
        .iter()
        .find(|info| info.spec.id == variant.block)
        .unwrap();
    assert_eq!(made.spec.origin, Some(BlockId::new("std.mse")));
    assert_eq!(made.spec.source, block("std.mse").spec.source);

    assert_eq!(
        core.discard_variant(&project, &BlockId::new("std.mse"))
            .unwrap_err()
            .code,
        "EL-WB-104"
    );
    core.discard_variant(&project, &variant.block).unwrap();
    assert_eq!(
        core.blocks(&project, &TaskContext::detached())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        core.create_variant(&project, &BlockId::new("std.none"))
            .unwrap_err()
            .code,
        "EL-WB-101"
    );
}

/// The core makes the id of the letters of the name, with a number where it is taken.
#[test]
fn a_new_block_works_at_once_and_is_no_variant() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    for (kind, ids) in NewBlock::KINDS.into_iter().zip([
        ["my_block", "my_block_2"],
        ["my_block_3", "my_block_4"],
        ["my_block_5", "my_block_6"],
        ["my_block_7", "my_block_8"],
    ]) {
        for id in ids {
            let wanted = NewBlock {
                name: "My block!".to_owned(),
                kind,
                language: Language::En,
            };
            let made = core.create_block(&project, &wanted).unwrap();
            assert_eq!(made.block, BlockId::new(id));
            let blocks = core.blocks(&project, &TaskContext::detached()).unwrap();
            let block = blocks.iter().find(|info| info.spec.id == made.block);
            let block = block.unwrap_or_else(|| panic!("{id} is not listed"));
            assert_eq!(block.spec.title, "My block!");
            assert_eq!(block.spec.kind, kind);
            assert_eq!(block.spec.origin, None);
            assert_eq!(block.file.as_ref(), Some(&made.file));
            assert!(block.is_own());
            assert!(matches!(block.acceptance, Acceptance::Passed { .. }));
        }
    }
    let nameless = NewBlock {
        name: "  ".to_owned(),
        kind: BlockKind::Loss,
        language: Language::En,
    };
    let failure = core.create_block(&project, &nameless).unwrap_err();
    assert_eq!(failure.code, "EL-CORE-022");
}

#[test]
fn datasets_devices_and_commands_come_from_the_builder() {
    let clock = Arc::new(ManualClock::new(0));
    let core = FakeCore::builder()
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .template(template())
        .dataset_preview("tiny", "train", vec!["a".into(), "b".into(), "c".into()])
        .device(DeviceInfo {
            kind: DeviceChoice::Gpu,
            name: "Test GPU".to_owned(),
            repeats_exactly: false,
        })
        .build();
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let datasets = core.datasets(&project, &TaskContext::detached()).unwrap();
    assert_eq!(datasets.len(), 1);
    assert_eq!(datasets[0].manifest.name, "tiny");
    let preview = core.preview_dataset(&project, "tiny", "train", 2).unwrap();
    assert_eq!(preview.items, ["a", "b"]);
    assert_eq!(preview.total, Some(3));
    assert_eq!(
        core.preview_dataset(&project, "tiny", "test", 2)
            .unwrap_err()
            .code,
        "EL-WB-101"
    );
    assert_eq!(
        core.devices(&TaskContext::detached()).unwrap()[0].name,
        "Test GPU"
    );
    assert!(core.commands().is_empty());

    let imported = core
        .import_dataset(
            &project,
            Path::new("more.txt"),
            None,
            &TaskContext::detached(),
        )
        .unwrap();
    assert_eq!(imported.dataset.manifest.name, "more");
    assert_eq!(imported.held_out, None);
    assert_eq!(
        core.datasets(&project, &TaskContext::detached())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn without_a_device_list_the_processor_is_offered() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let devices = core.devices(&TaskContext::detached()).unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].kind, DeviceChoice::Cpu);
}

#[test]
fn a_failure_keeps_the_error_it_came_from() {
    let graph_error = easylabs_ir::GraphError::SelfReference {
        node: NodeId::new("a"),
        input: "x".to_owned(),
    };
    let failure = CoreFailure::from(graph_error.clone());
    assert_eq!(failure.code, graph_error.code());
    assert!(failure.to_string().contains(graph_error.code()));
    assert_eq!(*failure.detail, FailureDetail::Graph(graph_error));
    let from_wb = CoreFailure::from(WbError::Cancelled);
    assert_eq!(from_wb.code, "EL-WB-106");
    let worker = CoreFailure::worker("EL-ENGINE-001", "out of memory", Some(NodeId::new("b")));
    assert_eq!(
        *worker.detail,
        FailureDetail::Worker {
            node: Some(NodeId::new("b"))
        }
    );
}

#[test]
fn a_graph_is_kept_with_its_places_and_not_over_the_work_of_someone_else() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let main = "graphs/main.json";
    let read = core.load_graph_with_layout(&project, main).unwrap();
    assert_eq!(read.graph, graph());
    assert_eq!(read.layout, LayoutFile::Missing);
    let mut layout = GraphLayout::empty();
    layout.positions.insert(NodeId::new("ids"), [3.0, 4.0]);
    let mine = Graph {
        name: "mine".to_owned(),
        ..graph()
    };
    let base = GraphBase::Read(read.fingerprint);
    let saved = core
        .save_graph_with_layout(&project, main, &mine, &layout, &base)
        .unwrap();
    assert_eq!(saved.layout_failure, None);
    assert_eq!(saved.set_aside, None);
    let again = core.load_graph_with_layout(&project, main).unwrap();
    assert_eq!(again.graph, mine);
    assert_eq!(again.layout, LayoutFile::Read(layout.clone()));
    assert_eq!(again.fingerprint, saved.fingerprint);

    // Someone else changes the file: nothing is replaced until the user says so.
    let theirs = Graph {
        name: "theirs".to_owned(),
        ..graph()
    };
    assert!(core.change_from_outside(&project.folder, main, theirs.clone()));
    let newer = Graph {
        name: "newer".to_owned(),
        ..graph()
    };
    for base in [GraphBase::Read(saved.fingerprint), GraphBase::New] {
        let failure = core
            .save_graph_with_layout(&project, main, &newer, &layout, &base)
            .unwrap_err();
        assert!(failure.is_graph_changed(), "{base:?}: {failure}");
        assert_eq!(core.load_graph(&project, main).unwrap(), theirs);
    }
    core.save_graph_with_layout(&project, main, &newer, &layout, &GraphBase::Any)
        .unwrap();
    assert_eq!(core.load_graph(&project, main).unwrap(), newer);
}

#[test]
fn a_recipe_is_kept_and_not_over_the_work_of_someone_else() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let path = project.recipes[0].clone();
    let read = core.load_recipe(&project, &path).unwrap();
    let stepping = |steps| Recipe {
        steps,
        ..read.clone()
    };
    let base = GraphBase::Read(read.fingerprint().unwrap());
    let saved = core
        .save_recipe(&project, &path, &stepping(7), &base)
        .unwrap();
    assert_eq!(core.load_recipe(&project, &path).unwrap(), stepping(7));

    assert!(core.change_recipe_from_outside(&project.folder, &path, stepping(8)));
    for base in [GraphBase::Read(saved), GraphBase::New] {
        let failure = core
            .save_recipe(&project, &path, &stepping(9), &base)
            .unwrap_err();
        assert!(failure.is_recipe_changed(), "{base:?}: {failure}");
        assert_eq!(core.load_recipe(&project, &path).unwrap(), stepping(8));
    }
    core.save_recipe(&project, &path, &stepping(9), &GraphBase::Any)
        .unwrap();
    assert_eq!(core.load_recipe(&project, &path).unwrap(), stepping(9));

    core.save_recipe(&project, "recipes/new.json", &read, &GraphBase::New)
        .unwrap();
    let opened = core.open_project(&project.folder).unwrap();
    assert!(opened.recipes.contains(&"recipes/new.json".to_owned()));
}

#[test]
fn an_arrangement_can_be_unusable_or_fail_to_be_saved_without_touching_the_graph() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let main = "graphs/main.json";
    let broken = CoreFailure::other("EL-GRAPH-102", "a newer version");
    assert!(core.set_layout(&project.folder, main, Err(broken.clone())));
    let read = core.load_graph_with_layout(&project, main).unwrap();
    assert_eq!(read.layout, LayoutFile::Unusable(broken));

    let full = CoreFailure::other("EL-IR-223", "no space left");
    core.set_layout_save_failure(Some(full.clone()));
    let mine = Graph {
        name: "mine".to_owned(),
        ..graph()
    };
    let layout = GraphLayout::empty();
    let saved = core
        .save_graph_with_layout(
            &project,
            main,
            &mine,
            &layout,
            &GraphBase::Read(read.fingerprint),
        )
        .unwrap();
    assert_eq!(saved.layout_failure, Some(full));
    assert_eq!(core.load_graph(&project, main).unwrap(), mine);
    assert_eq!(core.layout(&project.folder, main), None);

    core.set_layout_save_failure(None);
    let base = GraphBase::Read(saved.fingerprint);
    let saved = core
        .save_graph_with_layout(&project, main, &mine, &layout, &base)
        .unwrap();
    assert_eq!(
        saved.set_aside.as_deref(),
        Some("graphs/main.layout.json.old-1")
    );
    assert_eq!(core.layout(&project.folder, main), Some(layout));
}

#[test]
fn a_run_keeps_the_graph_it_was_started_with() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let ticket = core.start_run(&project, &recipe(), false).unwrap();
    let changed = Graph {
        name: "changed".to_owned(),
        ..graph()
    };
    core.save_graph(&project, "graphs/main.json", &changed)
        .unwrap();
    assert_eq!(
        core.run_graph(&project, &ticket.run).unwrap(),
        Some(graph())
    );
    assert!(core.forget_run_graph(&project.folder, &ticket.run));
    assert_eq!(core.run_graph(&project, &ticket.run).unwrap(), None);
    let failure = core
        .run_graph(&project, &RunId::new("run-of-nobody".to_owned()))
        .unwrap_err();
    assert_eq!(failure.code, "EL-WB-101");
}

/// An editor saves the source of a variant: the mark differs, the block is refused until the
/// change is taken over, and the difference to the original shows it.
#[test]
fn a_source_changed_in_an_editor_is_seen_refused_and_taken_over() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let task = TaskContext::detached();
    let project = core.create_project(&new_project("p"), &task).unwrap();
    let mark = || core.blocks_mark(&project).unwrap();
    let before = mark();
    assert_eq!(mark(), before);
    let variant = core
        .create_variant(&project, &BlockId::new("std.mse"))
        .unwrap()
        .block;
    let made = mark();
    assert_ne!(made, before);
    assert!(core.variant_changes(&project, &variant).unwrap().same);
    let acceptance = || {
        core.blocks(&project, &TaskContext::detached())
            .unwrap()
            .into_iter()
            .find(|info| info.spec.id == variant)
            .unwrap()
            .acceptance
    };

    assert!(core.edit_source(&project.folder, &variant, "mean(abs(prediction))"));
    assert_ne!(mark(), made);
    let Acceptance::Failed { code, .. } = acceptance() else {
        panic!("a changed source is refused");
    };
    assert_eq!(code, "EL-BLOCKS-007");
    assert_eq!(
        core.accept_edited_blocks(&project, &task).unwrap(),
        std::slice::from_ref(&variant)
    );
    assert!(matches!(acceptance(), Acceptance::Passed { .. }));
    assert_eq!(core.accept_edited_blocks(&project, &task).unwrap(), []);
    let changes = core.variant_changes(&project, &variant).unwrap();
    assert_eq!(changes.with, ComparedWith::Original);
    let lines: Vec<(SourceChange, &str)> = changes
        .lines
        .iter()
        .map(|line| (line.change, line.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (SourceChange::Removed, "mean((prediction - target)^2)"),
            (SourceChange::Added, "mean(abs(prediction))"),
        ]
    );

    // A fault in the source is shown with its place.
    assert!(core.edit_source(&project.folder, &variant, "!"));
    core.accept_edited_blocks(&project, &task).unwrap();
    let Acceptance::Failed { place, fault, .. } = acceptance() else {
        panic!("a source with a fault is refused");
    };
    assert_eq!(place.unwrap().line, Some(1));
    assert_eq!(fault.unwrap().values["character"], "!");

    // In a folder the user has not allowed nothing is checked and nothing taken over.
    core.withdraw_approval(&project.folder);
    assert_eq!(acceptance(), Acceptance::NotChecked);
    let error = core.accept_edited_blocks(&project, &task).unwrap_err();
    assert_eq!(error.code, "EL-IR-321");
}
