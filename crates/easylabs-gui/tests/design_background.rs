//! The work of the area Design in the background: the result of a check counts only for
//! the document and revision it was made for, a read for a project that closed meanwhile is
//! dropped, a failed save keeps the changes and says so, arranging is one step of the
//! history, "Save and close" waits for the save of the graph, a block that another program
//! changed is taken into the open graph, and the command for an editor opens its file.

mod common;
mod design_support;

use common::settle;
use design_support::{Design, MAIN, Setup, design, graph, node, passed};
use easylabs_api::{
    BlockKind, BlockSpec, InputSpec, OutputSpec, ParamKind, ParamSpec, PlanError, Source, UseError,
};
use easylabs_egui_kit::testing::{drawn_rows, region_rect};
use easylabs_graph_model::GraphLayout;
use easylabs_gui::{DesignEvent, ExternalOpener, GuiError, StoreCall};
use easylabs_i18n::Language;
use easylabs_ir::{DType, Dim, NodeId, ParamValue, PortRef, TensorType};
use easylabs_workbench::{
    Area, Arrangement, BlockInfo, CoreFailure, CoreMethod, Dialog, GraphCheck,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand, ViewportEvent, ViewportId, vec2};
use egui_kittest::kittest::Queryable as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// A gate the check of the fake core waits at while it is closed.
#[derive(Default)]
struct Gate {
    closed: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    fn set(&self, closed: bool) {
        *self.closed.lock().unwrap() = closed;
        self.opened.notify_all();
    }

    fn pass(&self) {
        let mut closed = self.closed.lock().unwrap();
        while *closed {
            closed = self.opened.wait(closed).unwrap();
        }
    }
}

fn one_layer() -> easylabs_ir::Graph {
    graph(
        "model",
        vec![node(
            "lin_1",
            "std.linear",
            &[],
            &[("dim", ParamValue::Int(4))],
        )],
    )
}

#[test]
fn a_check_of_an_older_revision_is_dropped() {
    let gate = Arc::new(Gate::default());
    let waiting = Arc::clone(&gate);
    // An empty graph has a problem, a graph with a node has none.
    let setup = Setup::new(graph("model", Vec::new())).core(move |core| {
        core.check_rule(move |graph| {
            waiting.pass();
            let mut check = GraphCheck::default();
            if graph.nodes.is_empty() {
                check
                    .problems
                    .push(CoreFailure::other("EL-TEST-001", "The graph is empty."));
            }
            check
        })
    });
    let mut design = design("design-stale-check", setup);
    design.events();
    gate.set(true);
    design.harness.key_press(Key::F7);
    design.steps(4);
    design
        .harness
        .get_by_role_and_label(Role::Button, "Insert Linear")
        .click();
    design.steps(4);
    assert_eq!(
        design.graph().nodes.len(),
        1,
        "editing goes on while the check runs"
    );
    gate.set(false);
    design.idle();
    // The quiet moment after the edit passes: the graph as it is now is due for a check.
    design.clock.advance(easylabs_workbench::DEFAULT_QUIET_MS);
    let checked = design.signals.clone();
    settle(
        &mut design.harness,
        "the graph as it is now is checked",
        move |app| {
            use easylabs_learn::AppState as _;
            checked.facts().graph_check().is_some() && !app.is_busy()
        },
    );
    let finished: Vec<DesignEvent> = design
        .events()
        .into_iter()
        .filter(|event| matches!(event, DesignEvent::CheckFinished { .. }))
        .collect();
    assert_eq!(
        finished,
        vec![DesignEvent::CheckFinished {
            passed: true,
            problems: 0
        }],
        "the answer for the empty graph never counts"
    );
    assert!(!design.shown_containing("The graph is empty"));
    assert!(design.shown("No output yet"), "{:#?}", design.labels());
}

/// `graph` with the output "y" of `node` as the output of the model.
fn giving_out(graph: easylabs_ir::Graph, node: &str) -> easylabs_ir::Graph {
    let output = PortRef {
        node: NodeId::new(node),
        port: "y".to_owned(),
    };
    easylabs_ir::Graph {
        outputs: vec![output],
        ..graph
    }
}

/// The type of a batch of 16 positions with `width` numbers each.
fn wide(width: usize) -> TensorType {
    let batch = Dim::Symbol("batch".to_owned());
    TensorType {
        dtype: DType::F32,
        shape: vec![batch, Dim::Fixed(16), Dim::Fixed(width)],
    }
}

/// An input block and a layer that reads it, `apart` points beside each other, both in sight.
fn wired(apart: f32) -> Setup {
    let reads = [("x", "input_1", "y")];
    let model = vec![
        node("input_1", "std.input", &[], &[]),
        node(
            "lin_1",
            "std.linear",
            &reads,
            &[("dim", ParamValue::Int(128))],
        ),
    ];
    let places = [("input_1", [0.0, 0.0]), ("lin_1", [apart, 0.0])];
    let places = places.map(|(id, place)| (NodeId::new(id), place));
    let layout = GraphLayout {
        positions: places.into_iter().collect(),
        ..GraphLayout::empty()
    };
    Setup::new(graph("model", model))
        .layout(layout)
        .size(vec2(1600.0, 900.0))
}

/// What a core works out about [`wired`]: the input has no parameters, the layer 8,256.
fn worked_out(graph: &easylabs_ir::Graph) -> GraphCheck {
    let mut check = GraphCheck::default();
    for (node, width, parameters) in [("input_1", 128, 0), ("lin_1", 64, 8_256)] {
        let node = NodeId::new(node);
        if graph.nodes.iter().any(|found| found.id == node) {
            let port = "y".to_owned();
            check.node_parameters.insert(node.clone(), parameters);
            check.port_types.insert(PortRef { node, port }, wide(width));
        }
    }
    check.parameter_count = Some(8_256);
    check
}

/// A block says how many parameters it has, and behind the same line which shapes it gets and
/// gives. The line is open at first only for experts.
#[test]
fn a_block_says_its_parameters_and_the_shapes_it_gets_and_gives() {
    let english = [
        "Details, Parameters: 8,256",
        "Input x: batch × 16 × 128",
        "Output y: batch × 16 × 64",
        "Parameters: 8,256",
    ];
    let german = [
        "Einzelheiten, Parameter: 8.256",
        "Eingang x: batch × 16 × 128",
        "Ausgang y: batch × 16 × 64",
        "Parameter: 8.256",
    ];
    for (language, arrangement, says) in [
        (Language::En, Arrangement::Simple, english),
        (Language::En, Arrangement::Expert, english),
        (Language::De, Arrangement::Simple, german),
    ] {
        let setup = wired(240.0)
            .settings(move |settings| {
                settings.workspace.arrangement = arrangement;
                settings.language = Some(language);
            })
            .core(|core| core.check_rule(worked_out));
        let mut design = design("design-details", setup);
        design.press(Modifiers::NONE, Key::F7);
        let [line, gets, gives, of_model] = says;
        let case = format!("{language:?} {arrangement:?}");
        // With no block chosen the inspector shows the model.
        assert!(design.shown(of_model), "{case}: {:#?}", design.labels());
        let open = arrangement == Arrangement::Expert;
        let blocks = design.shown("Blocks: 2") || design.shown("Bausteine: 2");
        assert_eq!(blocks, open, "{case}");

        design.click_node("lin_1");
        assert!(design.shown(line), "{case}: {:#?}", design.labels());
        assert_eq!(design.shown(gets), open, "{case}");
        assert_eq!(design.shown(gives), open, "{case}");
        design.click(Role::Button, line);
        assert_eq!(design.shown(gets), !open, "{case}");
        assert_eq!(design.shown(gives), !open, "{case}");
    }
}

/// Beside the state of a graph without problems experts read how large the model is, in short.
#[test]
fn experts_read_the_size_of_the_model_beside_the_state_of_the_check() {
    for (arrangement, parameters, says) in [
        (Arrangement::Simple, 209_920, "No problems"),
        (
            Arrangement::Expert,
            209_920,
            "No problems · 0.21 M parameters",
        ),
        (Arrangement::Expert, 8_256, "No problems · 8,256 parameters"),
    ] {
        let mut setup = wired(240.0)
            .settings(move |settings| settings.workspace.arrangement = arrangement)
            .core(move |core| {
                core.check_rule(move |graph| GraphCheck {
                    parameter_count: Some(parameters),
                    ..worked_out(graph)
                })
            });
        setup.graph = giving_out(setup.graph, "lin_1");
        let mut design = design("design-model-size", setup);
        design.press(Modifiers::NONE, Key::F7);
        assert!(design.shown(says), "{says}: {:#?}", design.labels());
    }
}

/// The shape of what goes along a wire stands at the wire as it stands in the inspector, where
/// there is room for it.
#[test]
fn a_wire_says_the_shape_of_what_goes_along_it() {
    let setup = wired(400.0).core(|core| core.check_rule(worked_out));
    let mut design = design("design-wire-shape", setup);
    let says = |design: &Design| {
        let rows = drawn_rows(&design.harness, |_| false);
        rows.iter().any(|row| row.text == "batch × 16 × 128")
    };
    assert!(!says(&design), "nothing was checked yet");
    design.press(Modifiers::NONE, Key::F7);
    assert!(says(&design), "{:#?}", design.labels());
}

/// A shape is promised only until a check ended: after one that says nothing of any block the
/// inspector leaves the part away instead of asking for a check that was made.
#[test]
fn shapes_are_promised_only_until_a_check_said_none() {
    const UNKNOWN: &str = "Output y: not known yet";
    for (test, says) in [("design-shapes", true), ("design-no-shapes", false)] {
        let setup = wired(240.0)
            .settings(|settings| settings.workspace.arrangement = Arrangement::Expert)
            .core(move |core| {
                core.check_rule(move |graph| {
                    if says {
                        worked_out(graph)
                    } else {
                        GraphCheck::default()
                    }
                })
            });
        let mut design = design(test, setup);
        design.click_node("lin_1");
        assert!(design.shown("Details"), "{:#?}", design.labels());
        assert!(design.shown(UNKNOWN), "{:#?}", design.labels());

        design.press(Modifiers::NONE, Key::F7);
        assert!(!design.shown(UNKNOWN), "{test}");
        assert_eq!(design.shown("Output y: batch × 16 × 64"), says, "{test}");
        assert_eq!(design.shown_containing("Details"), says, "{test}");
    }
}

/// A problem no click can fill in is counted and shown, and the button above the graph says that
/// it only shows it.
#[test]
fn a_problem_that_a_check_finds_is_counted_and_shown() {
    let mut setup = wired(240.0).core(|core| {
        core.check_result(GraphCheck {
            problems: vec![CoreFailure::worker(
                "EL-TEST-002",
                "The widths do not fit.",
                Some(NodeId::new("lin_1")),
            )],
            ..GraphCheck::default()
        })
    });
    setup.graph = giving_out(setup.graph, "lin_1");
    let mut design = design("design-problems", setup);
    design.press(Modifiers::NONE, Key::F7);
    assert!(design.shown("Problems: 1"), "{:#?}", design.labels());
    assert!(design.events().contains(&DesignEvent::CheckFinished {
        passed: false,
        problems: 1
    }));

    let before = design.graph();
    design.click_node("input_1");
    assert!(!design.shown("lin_1"), "{:#?}", design.labels());
    design.click(Role::Button, "Show the problem");
    assert!(design.shown("lin_1"), "{:#?}", design.labels());
    assert_eq!(design.graph(), before, "it was only shown");
}

/// What a check finds in `graph`: every layer whose input "x" nothing is wired to.
fn open_inputs(graph: &easylabs_ir::Graph) -> GraphCheck {
    let mut check = GraphCheck::default();
    for node in &graph.nodes {
        if node.block.as_str() == "std.linear" && !node.inputs.contains_key("x") {
            let failure = PlanError::MissingInput {
                node: node.id.clone(),
                block: node.block.as_str().to_owned(),
                input: "x".to_owned(),
            };
            check.problems.push(CoreFailure::from(failure));
        }
    }
    check
}

/// The button `label` in the pane `pane`.
#[track_caller]
fn button_in<'a>(design: &'a Design, pane: &str, label: &'a str) -> egui_kittest::Node<'a> {
    let pane = region_rect(&design.harness, pane).expect("the pane is shown");
    let harness = &design.harness;
    let mut buttons = harness.query_all_by_role_and_label(Role::Button, label);
    let found = buttons.find(|button| pane.x_range().contains(button.rect().center().x));
    found.expect("the button is there")
}

/// Clicks the button `label` in the pane `pane`: the first button in the list of the problems
/// stands above the graph once more.
#[track_caller]
fn click_in(design: &mut Design, pane: &str, label: &str) {
    button_in(design, pane, label).scroll_to_me();
    design.harness.run();
    button_in(design, pane, label).click();
    design.harness.run();
    design.idle();
}

/// An input block and `layer`, which reads nothing yet, and a core that names only open inputs.
fn unwired(layer: easylabs_ir::Node) -> Setup {
    let input = node("input_1", "std.input", &[], &[]);
    let model = graph("model", vec![input, layer]);
    Setup::new(model).core(|core| core.check_rule(open_inputs))
}

/// An input nothing is wired to is one sentence with a button that wires it, and the main button
/// above the graph is that button once more. The card is gone as soon as the input is wired,
/// before the next check, and one step takes the wire back.
#[test]
fn an_open_input_is_wired_with_one_click_on_its_problem() {
    for pane in ["Inspector", "Graph"] {
        let layer = node("lin_1", "std.linear", &[], &[("dim", ParamValue::Int(4))]);
        let mut design = design("design-open-input", unwired(layer));
        design.press(Modifiers::NONE, Key::F7);
        design.click_node("lin_1");
        let says = "“Linear” gets no data at the input “x” yet.";
        assert!(design.shown(says), "{:#?}", design.labels());
        let rows = drawn_rows(&design.harness, |_| false);
        assert!(
            rows.iter().any(|row| row.text == "x is open"),
            "the node says it in a few words"
        );

        let checks = design.core.calls(CoreMethod::CheckGraph);
        click_in(&mut design, pane, "Connect to “Input”");
        let wired = |design: &Design| design.graph().nodes[1].inputs.get("x").cloned();
        let from = PortRef {
            node: NodeId::new("input_1"),
            port: "y".to_owned(),
        };
        assert_eq!(wired(&design), Some(from), "{pane}");
        assert!(!design.shown(says), "{pane}: {:#?}", design.labels());
        assert_eq!(
            design.core.calls(CoreMethod::CheckGraph),
            checks,
            "it is gone without waiting for a check"
        );
        design.press(Modifiers::CTRL, Key::Z);
        assert_eq!(wired(&design), None, "{pane}: one step takes it back");
    }
}

/// All that is missing counts and stands in the list, also what the core does not name: here an
/// input without data, a field without a value and the output of the model. What is filled in
/// counts no more at once.
#[test]
fn everything_a_model_lacks_counts_and_stands_in_the_list() {
    let layer = node("lin_1", "std.linear", &[], &[]);
    let mut design = design("design-all-missing", unwired(layer));
    design.press(Modifiers::NONE, Key::F7);
    let value = "“Linear” still needs a value for “dim”.";
    let input = "“Linear” gets no data at the input “x” yet.";
    let output = "The model output is not connected yet.";
    let listed = |design: &Design| [value, input, output].map(|says| design.shown(says));
    assert!(design.shown("Problems: 3"), "{:#?}", design.labels());
    assert_eq!(listed(&design), [true; 3], "{:#?}", design.labels());
    let ended = DesignEvent::CheckFinished {
        passed: false,
        problems: 3,
    };
    assert!(design.events().contains(&ended));

    // Beside a block stand its own problems, and a way to all of them.
    design.click_node("lin_1");
    assert_eq!(listed(&design), [true, true, false]);
    design.click(Role::Link, "Show all 3 problems");
    assert_eq!(listed(&design), [true; 3], "{:#?}", design.labels());

    // The keys go through all of them, too, the one of the whole model last.
    for expected in [[true, true, false], [true, true, false], [true; 3]] {
        design.press(Modifiers::NONE, Key::F8);
        assert_eq!(listed(&design), expected, "{:#?}", design.labels());
    }

    click_in(&mut design, "Inspector", "Connect the output");
    assert_eq!(design.graph().outputs.len(), 1);
    assert_eq!(listed(&design), [true, true, false]);
    assert!(design.shown("Problems: 2"), "{:#?}", design.labels());
    click_in(&mut design, "Inspector", "Connect to “Input”");
    assert_eq!(listed(&design), [true, false, false]);
    assert!(design.shown("Problems: 1"), "{:#?}", design.labels());
}

/// The main button does what it says: it shows a problem, or it is called like the button beside
/// the problem and does the same. After the last one it goes on to what comes next.
#[test]
fn the_main_button_fills_in_only_what_it_names() {
    const CONNECT: &str = "Connect to “Input”";
    let layer = node("lin_1", "std.linear", &[], &[("dim", ParamValue::Int(4))]);
    let mut design = design("design-main-button", unwired(layer.clone()));
    design.press(Modifiers::NONE, Key::F7);
    // The problem is at another block than the one the inspector shows.
    design.click_node("input_1");
    assert!(!design.shown(CONNECT), "{:#?}", design.labels());
    let before = design.graph();
    design.click(Role::Button, "Show the problem");
    assert_eq!(design.graph(), before, "it was only shown");
    click_in(&mut design, "Graph", CONNECT);
    assert_eq!(design.graph().nodes[1].inputs.len(), 1);
    // The output alone is no fault of a model, only its last step.
    assert!(design.shown("No output yet"), "{:#?}", design.labels());
    design.click(Role::Button, "Connect the output");
    assert!(design.shown("Start training"), "{:#?}", design.labels());

    // A name with no room above the graph stays in the list.
    let mut long = design_support::input_block();
    long.spec.title = format!(
        "Takes in {}",
        "all measurements of the last ten years, ".repeat(3)
    );
    let setup = unwired(layer).blocks(vec![long, design_support::linear_block()]);
    let mut design = self::design("design-main-button-long", setup);
    design.press(Modifiers::NONE, Key::F7);
    design.click_node("lin_1");
    assert!(
        design.shown_containing("Connect to “Takes in"),
        "{:#?}",
        design.labels()
    );
    design.click(Role::Button, "Show the problem");
    assert_eq!(design.graph(), before, "it was only shown");
}

/// The inspector shares its place with the source text. The way to a problem brings it to the
/// front: what is wrong stands there, with the button that helps.
#[test]
fn the_way_to_a_problem_leads_past_the_source_text() {
    let layer = node("lin_1", "std.linear", &[], &[("dim", ParamValue::Int(4))]);
    let mut design = design("design-problem-behind-source", unwired(layer));
    design.press(Modifiers::NONE, Key::F7);
    design.click_node("input_1");
    design.click(Role::Button, "Source");
    let inspector = region_rect(&design.harness, "Inspector");
    assert!(inspector.is_none(), "the source text covers it");
    design.click(Role::Button, "Show the problem");
    click_in(&mut design, "Inspector", "Connect to “Input”");
    assert_eq!(design.graph().nodes[1].inputs.len(), 1);
}

/// In a narrow window the list of the problems covers the graph. The way from a problem to its
/// block leads to the graph itself.
#[test]
fn the_way_from_a_problem_to_its_block_shows_the_graph() {
    let layer = node("lin_1", "std.linear", &[], &[("dim", ParamValue::Int(4))]);
    let setup = unwired(layer).size(vec2(640.0, 700.0));
    let mut design = design("design-problem-to-block", setup);
    design.press(Modifiers::NONE, Key::F7);
    design.click(Role::Button, "Inspector");
    let graph = region_rect(&design.harness, "Graph");
    assert!(graph.is_none(), "the list covers the graph");
    let way = "Go to the block “lin_1” in the graph";
    click_in(&mut design, "Inspector", way);
    let graph = region_rect(&design.harness, "Graph");
    assert!(graph.is_some(), "{:#?}", design.labels());
    assert!(design.place("lin_1").is_some(), "the block is in sight");
}

/// A block of the project does not keep to its description. The button for it in the card of the
/// problem shows that block, with its source, and not only the area Library.
#[test]
fn the_card_of_a_problem_shows_its_block_in_the_library() {
    let broken = PlanError::Contract {
        node: NodeId::new("mix"),
        block: "my_mix".to_owned(),
        reason: "it gives no output".to_owned(),
    };
    let check = GraphCheck {
        problems: vec![CoreFailure::from(broken)],
        ..GraphCheck::default()
    };
    let model = graph("model", vec![node("mix", "my_mix", &[], &[])]);
    let setup = Setup::new(model);
    let setup = setup.core(|core| core.block(own_layer(&["x"])).check_result(check));
    let mut design = design("design-problem-to-library", setup);
    design.press(Modifiers::NONE, Key::F7);
    let way = "Show the block “my_mix” in the library";
    click_in(&mut design, "Inspector", way);
    assert_eq!(design.harness.state().state().area, Area::Library);
    let harness = &design.harness;
    let title = harness.query_by_role_and_label(Role::Heading, "My mix");
    assert!(title.is_some(), "{:#?}", design.labels());
}

/// What a check finds in `graph`: every "my_mix" whose "width" has no value.
fn open_widths(graph: &easylabs_ir::Graph) -> GraphCheck {
    let mut check = GraphCheck::default();
    for node in &graph.nodes {
        if node.block.as_str() == "my_mix" && !node.params.contains_key("width") {
            let failure = PlanError::Block {
                node: node.id.clone(),
                source: UseError::MissingParam {
                    block: node.block.clone(),
                    param: "width".to_owned(),
                },
            };
            check.problems.push(CoreFailure::from(failure));
        }
    }
    check
}

/// Right after a change the window knows only what the check before it found. The way to a
/// problem waits for the next one then, and leads to the first of those that are left.
#[test]
fn a_problem_is_shown_also_right_after_a_change() {
    let mut own = own_layer(&["x"]);
    let summary = "How many numbers it gives out.";
    own.spec.params = vec![ParamSpec::required("width", ParamKind::Int, summary)];
    let mut nodes = vec![node("input_1", "std.input", &[], &[])];
    for id in ["mix_1", "mix_2", "mix_3", "mix_4"] {
        nodes.push(node(id, "my_mix", &[("x", "input_1", "y")], &[]));
    }
    let setup = Setup::new(graph("model", nodes));
    let setup = setup.core(|core| core.block(own).check_rule(open_widths));
    let mut design = design("design-shown-after-a-change", setup);
    design.press(Modifiers::NONE, Key::F7);
    design.press(Modifiers::NONE, Key::F8);
    for next in ["mix_2", "mix_3", "mix_4"] {
        click_in(&mut design, "Graph", "Use 32");
        // This block is in order now; what is wrong is at another one.
        design.click(Role::Button, "Show the problem");
        let says = format!("“My mix ({next})” still needs a value for “width”.");
        assert!(design.shown(&says), "{next}: {:#?}", design.labels());
    }
}

/// Of many problems the first few stand there. A line says how many others there are, and one
/// click shows them. A single other one stands there too: the line would save no room.
#[test]
fn of_many_problems_the_others_are_counted_and_come_with_one_click() {
    for (layers, others) in [(6, None), (9, Some("and 4 more"))] {
        let nodes = (1..=layers).map(|number| {
            let dim = [("dim", ParamValue::Int(4))];
            node(&format!("lin_{number}"), "std.linear", &[], &dim)
        });
        let model = giving_out(graph("model", nodes.collect()), "lin_1");
        let setup = Setup::new(model).core(|core| core.check_rule(open_inputs));
        let mut design = design(&format!("design-many-problems-{layers}"), setup);
        design.press(Modifiers::NONE, Key::F7);
        let cards = |design: &Design| {
            let is_there = |number: &usize| {
                let layer = format!("“Linear (lin_{number})”");
                design.shown(&format!("{layer} gets no data at the input “x” yet."))
            };
            (1..=layers).filter(is_there).count()
        };
        match others {
            None => {
                assert_eq!(cards(&design), layers, "{:#?}", design.labels());
                assert!(!design.shown("and 1 more"));
            }
            Some(line) => {
                assert_eq!(cards(&design), 5, "{:#?}", design.labels());
                design.click(Role::Button, line);
                assert_eq!(cards(&design), layers, "{:#?}", design.labels());
            }
        }
    }
}

/// What the button of a problem offers follows the graph: what one click has just connected is
/// not offered to the next open input any more.
#[test]
fn the_next_open_input_is_offered_an_output_that_is_still_free() {
    const INPUT: &str = "Connect to “Input”";
    let layer = |id: &str| node(id, "std.linear", &[], &[("dim", ParamValue::Int(4))]);
    let input = node("input_1", "std.input", &[], &[]);
    let model = graph("model", vec![input, layer("lin_1"), layer("lin_2")]);
    // The input is nearer to each of the layers than the other layer is.
    let places = [
        ("input_1", [0.0, 0.0]),
        ("lin_1", [900.0, 0.0]),
        ("lin_2", [400.0, 1500.0]),
    ];
    let places = places.map(|(id, place)| (NodeId::new(id), place));
    let setup = Setup::new(model).layout(GraphLayout {
        positions: places.into_iter().collect(),
        ..GraphLayout::empty()
    });
    let setup = setup.core(|core| core.check_rule(open_inputs));
    let mut design = design("design-next-offer", setup);
    design.press(Modifiers::NONE, Key::F7);
    let offers = |design: &Design| {
        let buttons = design
            .harness
            .query_all_by_role_and_label(Role::Button, INPUT);
        buttons.count()
    };
    // Two in the list and the main button, which is the first of them once more.
    assert_eq!(offers(&design), 3, "{:#?}", design.labels());
    // One of them, wherever it stands in its pane.
    design
        .harness
        .get_all_by_role_and_label(Role::Button, INPUT)
        .next()
        .unwrap()
        .click_accesskit();
    design.harness.run();
    design.idle();
    assert_eq!(offers(&design), 0, "{:#?}", design.labels());
    assert!(
        design.shown_containing("Connect to “Linear ("),
        "{:#?}",
        design.labels()
    );
}

/// Blocks of one kind have the same title on the canvas. Those a card speaks of say the name the
/// card gives them, without anything chosen, so that a reader finds them.
#[test]
fn the_blocks_a_problem_speaks_of_say_their_names_in_the_graph() {
    let layer = |id: &str, inputs: &[(&str, &str, &str)]| {
        node(id, "std.linear", inputs, &[("dim", ParamValue::Int(4))])
    };
    let nodes = vec![
        node("input_1", "std.input", &[], &[]),
        layer("lin_1", &[("x", "input_1", "y")]),
        layer("lin_2", &[("x", "lin_1", "y")]),
        layer("lin_3", &[]),
    ];
    let setup = Setup::new(graph("model", nodes)).core(|core| core.check_rule(open_inputs));
    let mut design = design("design-named-blocks", setup);
    let said = |design: &Design| {
        let rows = drawn_rows(&design.harness, |_| false);
        let graph = region_rect(&design.harness, "Graph").expect("the graph is shown");
        let names = ["lin_1", "lin_2", "lin_3"];
        names.map(|name| {
            let mut rows = rows.iter().filter(|row| graph.contains_rect(row.ink));
            rows.any(|row| row.text == name)
        })
    };
    assert_eq!(said(&design), [false; 3], "nothing was checked yet");

    design.press(Modifiers::NONE, Key::F7);
    let card = "“Linear (lin_3)” gets no data at the input “x” yet.";
    assert!(design.shown(card), "{:#?}", design.labels());
    let offer = "Connect to “Linear (lin_2)”";
    assert!(design.shown(offer), "{:#?}", design.labels());
    assert_eq!(said(&design), [false, true, true]);

    click_in(&mut design, "Inspector", offer);
    assert_eq!(said(&design), [false; 3], "nobody speaks of them any more");
}

/// A value nobody gave is one sentence with a button that puts in one that works.
#[test]
fn a_missing_value_is_filled_in_with_one_click_on_its_problem() {
    let mut own = own_layer(&["x"]);
    let summary = "How many numbers it gives out.";
    own.spec.params = vec![ParamSpec::required("width", ParamKind::Int, summary)];
    let model = graph("model", vec![node("mix", "my_mix", &[], &[])]);
    let setup = Setup::new(model).core(|core| core.block(own).check_rule(open_widths));
    let mut design = design("design-missing-value", setup);
    design.press(Modifiers::NONE, Key::F7);
    design.click_node("mix");
    let says = "“My mix” still needs a value for “width”.";
    assert!(design.shown(says), "{:#?}", design.labels());
    click_in(&mut design, "Inspector", "Use 32");
    let width = design.graph().nodes[0].params.get("width").cloned();
    assert_eq!(width, Some(ParamValue::Int(32)));
    assert!(!design.shown(says), "{:#?}", design.labels());
}

/// Where EasyLabs has nothing to put into a gap, the card says what to do in place of a button.
/// Here everything else reads the layer that lacks its input, as after the first block of a model
/// was deleted, and "mode" is a name EasyLabs has no value for.
#[test]
fn a_problem_without_a_button_says_what_to_do() {
    let mut own = own_layer(&["x"]);
    own.spec.params = vec![ParamSpec::required("mode", ParamKind::Int, "How it mixes.")];
    let model = graph(
        "model",
        vec![
            node("lin_1", "std.linear", &[], &[("dim", ParamValue::Int(4))]),
            node("mix", "my_mix", &[("x", "lin_1", "y")], &[]),
        ],
    );
    let open = PlanError::MissingInput {
        node: NodeId::new("lin_1"),
        block: "std.linear".to_owned(),
        input: "x".to_owned(),
    };
    let unset = PlanError::Block {
        node: NodeId::new("mix"),
        source: UseError::MissingParam {
            block: own.spec.id.clone(),
            param: "mode".to_owned(),
        },
    };
    let check = GraphCheck {
        problems: vec![CoreFailure::from(open), CoreFailure::from(unset)],
        ..GraphCheck::default()
    };
    let setup = Setup::new(model).core(|core| core.block(own).check_result(check));
    let mut design = design("design-nothing-to-put-in", setup);
    design.press(Modifiers::NONE, Key::F7);
    for (node, says, advice) in [
        (
            "lin_1",
            "“Linear” gets no data at the input “x” yet.",
            "Connect the input to the output of another block, or remove the block if you do not \
             need it.",
        ),
        (
            "mix",
            "“My mix” still needs a value for “mode”.",
            "Set “mode” in the settings of the block or in the recipe.",
        ),
    ] {
        design.click_node(node);
        assert!(design.shown(says), "{:#?}", design.labels());
        assert!(design.shown(advice), "{:#?}", design.labels());
    }
}

/// A layer of the project's own that mixes `inputs`.
fn own_layer(inputs: &[&str]) -> BlockInfo {
    let wired = |name: &&str| InputSpec::wired(name, "What it mixes.");
    passed(BlockSpec {
        inputs: inputs.iter().map(wired).collect(),
        outputs: vec![OutputSpec::new("out", "The mixture.")],
        ..BlockSpec::native("my_mix", BlockKind::Layer, "My mix", "Mixes its inputs.")
    })
}

/// Writes `block` into the project, as an editor would, and comes back to the window.
fn edited_elsewhere(design: &mut Design, block: BlockInfo) {
    design.harness.input_mut().focused = false;
    design.harness.step();
    assert!(design.core.add_own_block(&design.folder, block));
    design.harness.input_mut().focused = true;
    design.harness.step();
    design.idle();
}

#[test]
fn a_block_that_another_program_changed_is_taken_into_the_open_graph() {
    let model = graph("model", vec![node("mix", "my_mix", &[], &[])]);
    let mut design = design("design-edited-block", Setup::new(model));
    edited_elsewhere(&mut design, own_layer(&["x"]));
    design.quiet_moment_passes();
    let added = "Input aux of mix";
    assert!(
        design.shown("Input x of mix"),
        "the block is known: {:#?}",
        design.labels()
    );
    assert!(!design.shown(added));
    let checks = design.core.calls(CoreMethod::CheckGraph);

    edited_elsewhere(&mut design, own_layer(&["x", "aux"]));
    assert!(design.shown(added), "{:#?}", design.labels());
    // The graph is the same, but what was found out about it was about the block before.
    design.quiet_moment_passes();
    assert_eq!(design.core.calls(CoreMethod::CheckGraph), checks + 1);

    // Nothing changed: the graph is not checked once more.
    edited_elsewhere(&mut design, own_layer(&["x", "aux"]));
    design.quiet_moment_passes();
    assert_eq!(design.core.calls(CoreMethod::CheckGraph), checks + 1);
}

/// The inspector shows the settings of the block as it is, not as it was when its node was
/// chosen: a parameter that was added in an editor can be set at once.
#[test]
fn the_inspector_follows_a_block_that_another_program_changed() {
    let with = |params: &[&str]| {
        let mut own = own_layer(&["x"]);
        let half = |name: &&str| {
            let default = ParamValue::Float(0.5);
            ParamSpec::optional(name, ParamKind::Float, default, "How much of it.")
        };
        own.spec.params = params.iter().map(half).collect();
        own
    };
    let value = |design: &Design, name: &str| {
        let field = design
            .harness
            .query_by_role_and_label(Role::TextInput, name)?;
        field.value()
    };
    let model = graph("model", vec![node("mix_1", "my_mix", &[], &[])]);
    let mut design = design("design-edited-params", Setup::new(model));
    edited_elsewhere(&mut design, with(&["share"]));
    design.click_node("mix_1");
    assert_eq!(value(&design, "share").as_deref(), Some("0.5"));
    assert_eq!(value(&design, "shift"), None);

    edited_elsewhere(&mut design, with(&["share", "shift"]));
    assert_eq!(value(&design, "shift").as_deref(), Some("0.5"));

    // Numbers are written and read in the language of the window, also in a field that is
    // shown already.
    design.click(Role::Button, "View");
    design.click(Role::Button, "Deutsch");
    assert_eq!(value(&design, "shift").as_deref(), Some("0,5"));
}

/// Notes which files it is asked to open in an editor.
#[derive(Debug, Default)]
struct NotingOpener(Mutex<Vec<PathBuf>>);

impl ExternalOpener for NotingOpener {
    fn open_in_editor(&self, _project: &Path, path: &Path) -> Result<(), GuiError> {
        self.0.lock().unwrap().push(path.to_owned());
        Ok(())
    }
}

#[test]
fn the_command_for_an_editor_opens_the_file_of_the_block_of_the_chosen_node() {
    let opener = Arc::new(NotingOpener::default());
    let nodes = vec![
        node("in_1", "std.input", &[], &[]),
        node("mix_1", "my_mix", &[], &[]),
    ];
    let setup = Setup::new(graph("model", nodes));
    let setup = setup.opener(Arc::clone(&opener) as Arc<dyn ExternalOpener>);
    let mut design = design("design-external-editor", setup);
    let file = PathBuf::from("blocks/my_mix.toml");
    let mut own = own_layer(&["x"]);
    own.file = Some(file.clone());
    edited_elsewhere(&mut design, own);

    // A block of EasyLabs has no file here; the palette says so and stays open.
    for (chosen, opened) in [("in_1", Vec::new()), ("mix_1", vec![file])] {
        design.click_node(chosen);
        design.press(Modifiers::CTRL, Key::K);
        design
            .harness
            .event(egui::Event::Text("external editor".to_owned()));
        design.harness.run();
        design.press(Modifiers::NONE, Key::Enter);
        assert_eq!(*opener.0.lock().unwrap(), opened, "{chosen}");
        design.press(Modifiers::NONE, Key::Escape);
    }
}

/// Whoever reads the source of a block of the project in the inspector can change it from there.
#[test]
fn the_inspector_opens_the_source_of_a_block_of_the_project_in_an_editor() {
    let opener = Arc::new(NotingOpener::default());
    let setup = Setup::new(graph("model", vec![node("mix_1", "my_mix", &[], &[])]));
    let setup = setup.opener(Arc::clone(&opener) as Arc<dyn ExternalOpener>);
    let mut design = design("design-inspector-editor", setup);
    let file = PathBuf::from("blocks/my_mix.formula");
    let mut own = own_layer(&["x"]);
    own.spec.source = Source::Formula("x * 2".to_owned());
    own.file = Some(file.clone());
    edited_elsewhere(&mut design, own);

    design.click_node("mix_1");
    design.click(Role::Button, "Source, formula");
    assert!(
        design.shown_containing("This block belongs to your project."),
        "{:#?}",
        design.labels()
    );
    assert!(design.shown("Make a variant"), "{:#?}", design.labels());
    design.click(Role::Button, "Open in an editor");
    assert_eq!(*opener.0.lock().unwrap(), [file]);
}

/// Most of what is read is there within a moment; a line with a bar that comes and goes again
/// would be seen as a flash.
#[test]
fn a_pane_says_that_it_reads_only_once_that_takes_longer_than_a_moment() {
    let mut setup = Setup::new(one_layer());
    setup.hold_load = true;
    // The keys alone take several frames, and each lasts a quarter of a second here.
    setup.shown_after = Duration::from_secs(3);
    let mut design = design("design-late-reading", setup);
    design.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    design.wait_for("the project opens and its graph is read", |design| {
        design.harness.state().state().project.is_some() && design.store.calls(StoreCall::Load) == 1
    });
    design
        .harness
        .key_press_modifiers(Modifiers::CTRL, Key::Num2);
    let says_so = |design: &Design| {
        drawn_rows(&design.harness, |_| false)
            .iter()
            .any(|row| row.text == "Reading the graph graphs/main.json")
    };
    let mut without = 0;
    while !says_so(&design) {
        without += 1;
        assert!(without < 30, "what takes longer is said");
        design.steps(1);
    }
    assert!(without > 4, "it said so at once: {without}");
    design.store.release(StoreCall::Load);
    design.idle();
}

#[test]
fn a_graph_read_for_a_project_that_closed_is_dropped() {
    let mut setup = Setup::new(one_layer());
    setup.hold_load = true;
    let mut design = design("design-closed-project", setup);
    design.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    design.wait_for("the project opens and its graph is read", |design| {
        design.harness.state().state().project.is_some() && design.store.calls(StoreCall::Load) == 1
    });
    assert_eq!(design.store.calls(StoreCall::Load), 1, "the read started");
    design
        .harness
        .key_press_modifiers(Modifiers::CTRL, Key::Num2);
    design.steps(3);
    assert!(
        design.shown("Reading the graph graphs/main.json"),
        "{:#?}",
        design.labels()
    );
    // Closing the project through the palette.
    design.harness.key_press_modifiers(Modifiers::CTRL, Key::K);
    design.steps(3);
    design
        .harness
        .get_all_by_role(Role::TextInput)
        .find(|field| field.is_focused())
        .expect("the palette has the focus")
        .type_text("Close project");
    design.steps(3);
    design.harness.key_press(Key::Enter);
    design.wait_for("the project closes", |design| {
        design.harness.state().state().project.is_none()
    });
    design.store.release(StoreCall::Load);
    design.idle();
    use easylabs_learn::AppState as _;
    assert!(design.signals.facts().current_graph().is_none());
    assert!(
        !design
            .events()
            .iter()
            .any(|event| matches!(event, DesignEvent::GraphOpened { .. })),
        "the late read opens nothing"
    );
}

/// Cancelling the read of the graph is no dead end: the area says what happened and offers to
/// read it again, also when the project has no other graph to choose.
#[test]
fn a_cancelled_read_of_the_graph_can_be_started_again() {
    let mut setup = Setup::new(one_layer());
    setup.hold_load = true;
    let mut design = design("design-cancelled-read", setup);
    design.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    design.wait_for("the project opens and its graph is read", |design| {
        design.harness.state().state().project.is_some() && design.store.calls(StoreCall::Load) == 1
    });
    design
        .harness
        .key_press_modifiers(Modifiers::CTRL, Key::Num2);
    design.steps(3);
    // What else the open project started has ended: the only "Cancel" is that of the read.
    design.wait_for("only the read of the graph is under way", |design| {
        design.harness.state().running_tasks() == ["task.design_load"]
    });
    design.steps(3);
    let reading = "Reading the graph graphs/main.json";
    assert!(design.shown(reading), "{:#?}", design.labels());
    design
        .harness
        .get_all_by_role_and_label(Role::Button, "Cancel")
        .next()
        .expect("the read can be cancelled")
        .click();
    design.steps(2);
    design.idle();
    assert!(!design.shown(reading), "nothing is read any more");
    assert!(
        design.shown("The graph graphs/main.json could not be read"),
        "{:#?}",
        design.labels()
    );
    design.store.release(StoreCall::Load);
    design.click(Role::Button, "Try again");
    assert_eq!(design.graph(), one_layer());
}

#[test]
fn a_failed_save_keeps_the_changes_and_says_so() {
    let mut design = design("design-save-fails", Setup::new(one_layer()));
    design.click(Role::Button, "Insert Linear");
    design.store.set_failure(
        StoreCall::Save,
        Some(CoreFailure::other("EL-TEST-003", "The disk is full.")),
    );
    design.press(Modifiers::CTRL, Key::S);
    assert!(design.unsaved(), "nothing counts as saved");
    assert!(
        design.shown("The graph could not be saved"),
        "{:#?}",
        design.labels()
    );
    design.store.set_failure(StoreCall::Save, None);
    design.press(Modifiers::CTRL, Key::S);
    assert!(!design.unsaved(), "the second try saves");
}

#[test]
fn a_check_that_ends_takes_the_failure_of_the_one_before_away() {
    let mut design = design("design-check-fails", Setup::new(one_layer()));
    let broken = CoreFailure::other("EL-TEST-004", "The drive is gone.");
    design
        .core
        .set_failure(CoreMethod::CheckGraph, Some(broken));
    design.press(Modifiers::NONE, Key::F7);
    let said = "The graph could not be checked";
    assert!(design.shown(said), "{:#?}", design.labels());
    design.core.set_failure(CoreMethod::CheckGraph, None);
    design.press(Modifiers::NONE, Key::F7);
    assert!(!design.shown(said), "it was checked now");
}

#[test]
fn arranging_is_one_step_of_the_history() {
    let mut design = design(
        "design-arrange",
        Setup::new(graph(
            "model",
            vec![
                node("input_1", "std.input", &[], &[]),
                node(
                    "lin_1",
                    "std.linear",
                    &[("x", "input_1", "y")],
                    &[("dim", ParamValue::Int(4))],
                ),
            ],
        ))
        .layout({
            let mut layout = GraphLayout::empty();
            layout.positions.insert(NodeId::new("lin_1"), [0.0, 0.0]);
            layout
                .positions
                .insert(NodeId::new("input_1"), [640.0, 480.0]);
            layout
        }),
    );
    assert!(!design.unsaved());
    design.click(Role::Button, "More tools");
    design.click(Role::Button, "Arrange");
    assert!(design.unsaved(), "the new places are a change");
    design.press(Modifiers::CTRL, Key::Z);
    assert!(!design.unsaved(), "one undo takes the arrangement back");
}

#[test]
fn save_and_close_waits_for_the_save_of_the_graph() {
    let mut design = design("design-save-close", Setup::new(one_layer()));
    design.click(Role::Button, "Insert Linear");
    design.store.hold(StoreCall::Save);
    design
        .harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    design.steps(3);
    assert!(
        design
            .harness
            .state()
            .state()
            .dialogs
            .contains(&Dialog::UnsavedChanges),
        "closing asks first"
    );
    design
        .harness
        .get_by_role_and_label(Role::Button, "Save and close")
        .click();
    design.steps(6);
    let closes = |design: &Design| {
        design
            .harness
            .output()
            .viewport_output
            .get(&ViewportId::ROOT)
            .is_some_and(|viewport| viewport.commands.contains(&ViewportCommand::Close))
    };
    assert!(
        !closes(&design),
        "the window waits while the graph is saved"
    );
    design.store.release(StoreCall::Save);
    design.wait_for("the window closes once the graph is saved", closes);
    assert!(
        design
            .store
            .stored(&design.folder, MAIN)
            .is_some_and(|stored| stored.graph.nodes.len() == 2)
    );
}

/// The state of the check in the toolbar is a button. A click on it checks the graph, and that
/// check counts for the lessons as one that was asked for with the key.
#[test]
fn a_click_on_the_state_of_the_check_counts_for_the_lessons() {
    use easylabs_learn::AppState as _;
    let mut design = design("design-asked-click", Setup::new(one_layer()));
    let ended = |design: &Design| {
        let asked = design.signals.facts().checks_asked();
        asked.expect("a graph is open").ended
    };
    let before = ended(&design);
    design.click(Role::Button, "Not checked yet: Check");
    assert_eq!(ended(&design), before + 1);
    design.click(Role::Button, "No output yet: Check");
    assert_eq!(ended(&design), before + 2);
}

#[test]
fn only_a_check_the_user_asks_for_counts_for_the_lessons() {
    use easylabs_learn::{AppState as _, AskedChecks, Condition, ConditionStatus, Opened};
    let mut design = design("design-asked-check", Setup::new(one_layer()));
    let task = Condition::GraphCheck { passes: true };
    // The step of a task is opened while the graph is open and not checked yet.
    let facts = design.signals.facts();
    let mut opened = Opened::take(&facts);
    let before = facts.checks_asked().expect("a graph is open").ended;
    // The area checks the graph by itself once the quiet moment after the opening passed.
    design.clock.advance(easylabs_workbench::DEFAULT_QUIET_MS);
    let checked = design.signals.clone();
    settle(
        &mut design.harness,
        "the area checks by itself",
        move |app| checked.facts().graph_check().is_some() && !app.is_busy(),
    );
    let facts = design.signals.facts();
    opened.catch_up(&facts);
    assert_eq!(facts.graph_check(), Some(true), "the graph passes");
    assert_eq!(
        facts.checks_asked(),
        Some(AskedChecks {
            ended: before,
            last: None
        }),
        "the area's own check is not one the user asked for"
    );
    assert_eq!(
        task.evaluate_since(&facts, &opened),
        ConditionStatus::NotMet
    );
    // The user asks for a check: that counts.
    design.press(Modifiers::NONE, Key::F7);
    let facts = design.signals.facts();
    assert_eq!(
        facts.checks_asked(),
        Some(AskedChecks {
            ended: before + 1,
            last: Some(true)
        })
    );
    assert_eq!(task.evaluate_since(&facts, &opened), ConditionStatus::Met);
    // After an edit, the user's check was of the graph before it; the area's own check of
    // the edited graph changes nothing of that.
    design
        .harness
        .get_by_role_and_label(Role::Button, "Insert Linear")
        .click();
    design.steps(4);
    design.clock.advance(easylabs_workbench::DEFAULT_QUIET_MS);
    let checked = design.signals.clone();
    settle(
        &mut design.harness,
        "the area checks the edited graph by itself",
        move |app| checked.facts().graph_check().is_some() && !app.is_busy(),
    );
    let facts = design.signals.facts();
    assert_eq!(
        facts.checks_asked(),
        Some(AskedChecks {
            ended: before + 1,
            last: None
        })
    );
    assert_eq!(
        task.evaluate_since(&facts, &opened),
        ConditionStatus::NotMet
    );
}
