//! Editing in the area Design: a block goes in by pointer and by keyboard alone (with the
//! keys of the settings), a parameter changes in the inspector, a wire is made there, the
//! search does what the menus do, undo takes each step back, and saving marks the graph saved.

mod common;
mod design_support;

use design_support::{Design, MAIN, Setup, design, graph, linear_block, node, passed, template};
use easylabs_api::{BlockKind, BlockSpec, InputSpec, OutputSpec, ParamKind, ParamSpec};
use easylabs_egui_kit::a11y;
use easylabs_egui_kit::testing::region_rect;
use easylabs_graph_model::{GraphLayout, SavedView};
use easylabs_gui::{AreaContext, AreaView, DesignEvent, ShellRequest, StoreCall};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, Graph, NodeId, ParamValue, PortRef};
use easylabs_workbench::{Area, KeyChord, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

fn empty(test: &str) -> Design {
    design(test, Setup::new(graph("model", Vec::new())))
}

fn inserted(events: &[DesignEvent], block: &str) -> bool {
    events.contains(&DesignEvent::BlockInserted {
        block: BlockId::new(block),
    })
}

#[test]
fn a_click_on_a_block_inserts_it_and_undo_takes_it_away() {
    let mut design = empty("design-click-insert");
    assert!(
        design.shown("Your graph is still empty"),
        "{:#?}",
        design.labels()
    );
    design.events();
    design.click(Role::Button, "Insert Linear");
    let nodes = design.graph().nodes;
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].block, BlockId::new("std.linear"));
    assert!(inserted(&design.events(), "std.linear"));
    assert!(design.unsaved(), "the inserted block is not saved yet");
    design.press(Modifiers::CTRL, Key::Z);
    assert!(design.graph().nodes.is_empty(), "undo takes the block away");
    assert!(!design.unsaved(), "back at the saved state");
    design.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    assert_eq!(design.graph().nodes.len(), 1, "redo brings it back");
}

/// One click fills an empty graph with a small model that is wired and gives an output: the same
/// one as the template that comes with the program. One step empties the graph again.
#[test]
fn an_empty_graph_takes_a_small_model_in_one_step() {
    let template = include_str!("../../easylabs-std/templates/tiny-bytes/graph.json");
    let template = Graph::from_json(template.as_bytes()).expect("the template is a graph");
    let layer = |id: &str, input: InputSpec, params: &[&str]| {
        let number = |name: &&str| ParamSpec::required(name, ParamKind::Int, "A number.");
        passed(BlockSpec {
            params: params.iter().map(number).collect(),
            inputs: vec![input],
            outputs: vec![OutputSpec::new("out", "The result.")],
            ..BlockSpec::native(id, BlockKind::Layer, id, "A layer.")
        })
    };
    let wired = || InputSpec::wired("x", "What the layer works on.");
    let blocks = vec![
        layer(
            "std.input_ids",
            InputSpec::fed("ids", "The tokens of the batch."),
            &["vocab", "context"],
        ),
        layer("std.embedding", wired(), &["vocab", "width"]),
        layer("std.linear", wired(), &["width"]),
        layer("std.gelu", wired(), &[]),
        layer("std.head", wired(), &["vocab"]),
    ];
    let setup = Setup::new(graph("model", Vec::new())).blocks(blocks);
    let mut design = design("design-small-model", setup);
    design.click(Role::Button, "Put in a small model");
    let made = design.graph();
    assert_eq!(made.nodes, template.nodes);
    assert_eq!(made.outputs, template.outputs);
    design.press(Modifiers::CTRL, Key::Z);
    assert!(design.graph().nodes.is_empty(), "one step takes it back");
    assert!(design.graph().outputs.is_empty());
}

/// What the input `input` of the node `id` reads, as `node.port`.
fn reads(design: &Design, id: &str, input: &str) -> Option<String> {
    let graph = design.graph();
    let node = graph.nodes.iter().find(|node| node.id.as_str() == id)?;
    let from = node.inputs.get(input)?;
    Some(format!("{}.{}", from.node, from.port))
}

/// A layer `id` that reads the first output of `from`.
fn layer(id: &str, from: &str) -> easylabs_ir::Node {
    let width = [("dim", ParamValue::Int(4))];
    node(id, "std.linear", &[("x", from, "y")], &width)
}

#[test]
fn a_new_block_is_wired_to_the_chosen_one_in_one_step() {
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let mut design = design("design-insert-wired", Setup::new(first));
    design.click_node("input_1");
    design.click(Role::Button, "Insert Linear");
    let source = reads(&design, "linear_1", "x");
    assert_eq!(source.as_deref(), Some("input_1.y"));
    design.press(Modifiers::CTRL, Key::Z);
    assert_eq!(design.graph().nodes.len(), 1, "one step takes both back");
}

/// Behind a block with one reader a new one goes in between, also before the output of the model.
#[test]
fn a_new_block_goes_between_the_chosen_one_and_its_only_reader() {
    let mut chain = graph(
        "model",
        vec![
            node("input_1", "std.input", &[], &[]),
            layer("first", "input_1"),
            layer("last", "first"),
        ],
    );
    let end = |id: &str| PortRef {
        node: NodeId::new(id),
        port: "y".to_owned(),
    };
    chain.outputs = vec![end("last")];
    let mut design = design("design-insert-between", Setup::new(chain.clone()));
    design.click_node("first");
    design.click(Role::Button, "Insert Linear");
    let source = |design: &Design, id: &str| reads(design, id, "x").unwrap_or_default();
    assert_eq!(source(&design, "linear_1"), "first.y");
    assert_eq!(source(&design, "last"), "linear_1.y");
    design.click_node("last");
    design.click(Role::Button, "Insert Linear");
    assert_eq!(source(&design, "linear_2"), "last.y");
    assert_eq!(design.graph().outputs, [end("linear_2")]);
    design.press(Modifiers::CTRL, Key::Z);
    design.press(Modifiers::CTRL, Key::Z);
    assert_eq!(design.graph(), chain, "each block is one step");
}

/// With several readers nobody could say which one is meant: the new block only branches off.
#[test]
fn a_new_block_behind_several_readers_takes_no_wire_away() {
    let model = graph(
        "model",
        vec![
            node("input_1", "std.input", &[], &[]),
            layer("one", "input_1"),
            layer("two", "input_1"),
        ],
    );
    let mut design = design("design-insert-branch", Setup::new(model));
    design.click_node("input_1");
    design.click(Role::Button, "Insert Linear");
    for id in ["one", "two", "linear_1"] {
        let source = reads(&design, id, "x");
        assert_eq!(source.as_deref(), Some("input_1.y"), "{id}");
    }
}

/// The lesson on tensor shapes puts three blocks into the network of its template. The first two
/// clicks wire a block as its steps say. By the last one two blocks read the first linear block,
/// so the click wires the new block at its input alone: that step sends the reader to the
/// inspector, where the only GELU on offer is the new one.
#[test]
fn the_blocks_of_the_lesson_on_shapes_are_wired_as_its_steps_say() {
    let (network, layers) = template("tiny-mlp", Language::En);
    let setup = Setup::new(network).blocks(layers);
    let mut design = design("design-lesson-on-shapes", setup);
    let choose = |design: &mut Design, id: &str| {
        design.click(Role::Button, "Show the whole graph");
        design.click_node(id);
    };
    let wired = |design: &Design, wires: &[(&str, &str, &str)]| {
        for (id, input, from) in wires {
            let source = reads(design, id, input);
            assert_eq!(source.as_deref(), Some(*from), "{id} {input}");
        }
    };
    choose(&mut design, "l1");
    design.click(Role::Button, "Insert Linear");
    wired(
        &design,
        &[("linear_1", "x", "l1.out"), ("act", "x", "linear_1.out")],
    );
    choose(&mut design, "linear_1");
    design.click(Role::Button, "Insert Add");
    wired(
        &design,
        &[("add_1", "a", "linear_1.out"), ("act", "x", "add_1.out")],
    );
    choose(&mut design, "add_1");
    design.click(Role::ComboBox, "Input b");
    design.click(Role::Button, "Linear (l1)");
    choose(&mut design, "l1");
    design.click(Role::Button, "Insert GELU");
    let by_hand = [("linear_1", "x"), ("add_1", "b")];
    wired(&design, &[("gelu_1", "x", "l1.out")]);
    for (id, input) in by_hand {
        wired(&design, &[(id, input, "l1.out")]);
        choose(&mut design, id);
        design.click(Role::ComboBox, &format!("Input {input}"));
        assert!(!design.shown("GELU (act)"), "{id}: {:#?}", design.labels());
        design.click(Role::Button, "GELU (gelu_1)");
        wired(&design, &[(id, input, "gelu_1.out")]);
    }
}

/// With nothing chosen a new block is wired only where there is one open end.
#[test]
fn a_new_block_is_wired_by_itself_only_to_the_one_open_end() {
    let input = || node("input_1", "std.input", &[], &[]);
    for (test, nodes, wired) in [
        ("design-insert-one-end", vec![input()], Some("input_1.y")),
        (
            "design-insert-two-ends",
            vec![input(), layer("one", "input_1"), layer("two", "input_1")],
            None,
        ),
    ] {
        let mut design = design(test, Setup::new(graph("model", nodes)));
        design.click(Role::Button, "Insert Linear");
        let source = reads(&design, "linear_1", "x");
        assert_eq!(source.as_deref(), wired, "{test}");
    }
}

/// A block that asks for a width gets the one of the block it reads, so that it works at once.
#[test]
fn a_new_block_takes_the_width_of_what_it_reads() {
    let mut wide = linear_block();
    wide.spec.id = BlockId::new("std.wide");
    wide.spec.title = "Wide".to_owned();
    wide.spec.params = vec![ParamSpec::required(
        "width",
        ParamKind::Int,
        "How many numbers it gives out.",
    )];
    let width = [("width", ParamValue::Int(48))];
    let setup = Setup::new(graph("model", vec![node("begin", "std.wide", &[], &width)]))
        .core(|core| core.block(wide));
    let mut design = design("design-insert-width", setup);
    design.click(Role::Button, "Insert Wide");
    let nodes = design.graph().nodes;
    assert_eq!(nodes[1].params.get("width"), Some(&ParamValue::Int(48)));
}

/// An empty graph guides through the first steps on the canvas, and the inspector does not say
/// the same beside it. In space there is no canvas: there the inspector says it.
#[test]
fn the_first_steps_of_an_empty_graph_are_shown_once() {
    let mut design = empty("design-first-steps");
    let steps = |design: &Design| {
        let step = "An input for your data";
        let found = design
            .harness
            .query_all_by_role_and_label(Role::CheckBox, step);
        found.count()
    };
    assert_eq!(steps(&design), 1, "{:#?}", design.labels());
    design.click(Role::Button, "3D view: look at the graph in space");
    assert_eq!(steps(&design), 1, "{:#?}", design.labels());
}

/// The name of the control that has the keyboard.
fn focused_name(design: &Design) -> Option<String> {
    design
        .harness
        .root()
        .children_recursive()
        .find(|node| node.accesskit_node().is_focused())
        .and_then(|node| node.accesskit_node().label())
}

#[test]
fn the_keyboard_alone_inserts_a_block() {
    let mut design = empty("design-keyboard-insert");
    let mut reached = false;
    let mut way = Vec::new();
    for _ in 0..200 {
        reached = design
            .harness
            .query_by_role_and_label(Role::Button, "Search blocks")
            .is_some_and(|button| button.is_focused());
        if reached {
            break;
        }
        design.harness.key_press(Key::Tab);
        design.harness.run();
        way.push(focused_name(&design));
    }
    assert!(
        reached,
        "Tab goes past the button of the empty graph: {way:?}"
    );
    design.press(Modifiers::NONE, Key::Enter);
    let field = design
        .harness
        .get_by_role_and_label(Role::TextInput, "Search blocks");
    assert!(field.is_focused(), "the search has the focus");
    field.type_text("lin");
    design.harness.run();
    design.press(Modifiers::NONE, Key::Enter);
    let nodes = design.graph().nodes;
    assert_eq!(nodes.len(), 1, "Enter inserts the first match");
    assert_eq!(nodes[0].block, BlockId::new("std.linear"));
}

#[test]
fn the_key_to_add_a_block_comes_from_the_settings() {
    let mut design = design(
        "design-rebound-key",
        Setup::new(graph("model", vec![node("lin_1", "std.linear", &[], &[])])).settings(
            |settings| {
                settings
                    .shortcuts
                    .bindings
                    .insert("add_node".to_owned(), vec![KeyChord::parse("N").unwrap()]);
            },
        ),
    );
    design.focus_canvas("model");
    design.press(Modifiers::NONE, Key::A);
    let field = design
        .harness
        .get_by_role_and_label(Role::TextInput, "Search blocks");
    assert!(!field.is_focused(), "the old key does nothing");
    design.focus_canvas("model");
    design.press(Modifiers::NONE, Key::N);
    let field = design
        .harness
        .get_by_role_and_label(Role::TextInput, "Search blocks");
    assert!(
        field.is_focused(),
        "the key of the settings opens the search"
    );
    assert!(
        design.shown_containing("press N"),
        "the tip names the key of the settings: {:#?}",
        design.labels()
    );
}

#[test]
fn a_parameter_changes_in_the_inspector_and_undo_restores_it() {
    let mut design = design(
        "design-parameter",
        Setup::new(graph(
            "model",
            vec![node(
                "lin_1",
                "std.linear",
                &[],
                &[("dim", ParamValue::Int(4))],
            )],
        )),
    );
    design.click_node("lin_1");
    let field = design
        .harness
        .query_by_role_and_label(Role::TextInput, "dim")
        .unwrap_or_else(|| panic!("the field dim is shown: {:#?}", design.labels()));
    field.focus();
    design.harness.run();
    design.press(Modifiers::NONE, Key::End);
    design.press(Modifiers::NONE, Key::Backspace);
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "dim")
        .type_text("16");
    design.harness.run();
    design.press(Modifiers::NONE, Key::Enter);
    let params = &design.graph().nodes[0].params;
    assert_eq!(params.get("dim"), Some(&ParamValue::Int(16)));
    assert!(design.unsaved());
    design.focus_canvas("model");
    design.press(Modifiers::CTRL, Key::Z);
    let params = &design.graph().nodes[0].params;
    assert_eq!(
        params.get("dim"),
        Some(&ParamValue::Int(4)),
        "one undo for the change"
    );
}

/// Every key changes the graph at once, and the graph is checked again. The field stays where
/// it is and keeps the keyboard all the while, so that the rest of the number gets into it.
#[test]
fn a_number_is_typed_key_by_key_without_moving_its_field() {
    let width = ("dim", ParamValue::Int(32));
    let layer = node("lin_1", "std.linear", &[], &[width]);
    let mut design = design(
        "design-parameter-keys",
        Setup::new(graph("model", vec![layer])),
    );
    design.press(Modifiers::NONE, Key::F7);
    design.click_node("lin_1");
    let dim = |design: &Design| design.graph().nodes[0].params.get("dim").cloned();
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "dim")
        .focus();
    design.harness.run();
    let place = |design: &Design| {
        let field = design.harness.get_by_role_and_label(Role::TextInput, "dim");
        assert!(field.is_focused(), "the field lost the keyboard");
        field.rect().center()
    };
    let first = place(&design);
    // The edge of a refused value is a little thicker.
    let stays = |at: egui::Pos2| at.distance(first) < 2.0;
    design.press(Modifiers::NONE, Key::End);
    design.press(Modifiers::NONE, Key::Backspace);
    assert_eq!(dim(&design), Some(ParamValue::Int(3)));
    assert!(stays(place(&design)), "the field moved");
    design.press(Modifiers::NONE, Key::Backspace);
    assert!(stays(place(&design)), "the field moved");
    let field = design.harness.get_by_role_and_label(Role::TextInput, "dim");
    field.type_text("24");
    design.harness.run();
    assert!(stays(place(&design)), "the field moved");
    design.press(Modifiers::NONE, Key::Enter);
    assert_eq!(dim(&design), Some(ParamValue::Int(24)));
}

/// The inspector deletes and copies the block it shows, as the keys of the canvas do, each in
/// one step of the history.
#[test]
fn the_inspector_deletes_and_duplicates_the_block_it_shows() {
    let input = node("input_1", "std.input", &[], &[]);
    let model = graph("model", vec![input, layer("lin_1", "input_1")]);
    let mut design = design("design-inspector-delete", Setup::new(model.clone()));
    design.click_node("lin_1");
    design.click(Role::Button, "Delete");
    let left = design.graph().nodes;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, NodeId::new("input_1"));
    design.press(Modifiers::CTRL, Key::Z);
    assert_eq!(design.graph(), model, "one step brings it back, wired");
    design.click_node("lin_1");
    design.click(Role::Button, "Duplicate");
    assert_eq!(design.graph().nodes.len(), 3);
    design.press(Modifiers::CTRL, Key::Z);
    assert_eq!(design.graph(), model);
}

#[test]
fn an_input_is_wired_in_the_inspector() {
    let mut design = design(
        "design-connect",
        Setup::new(graph(
            "model",
            vec![
                node("input_1", "std.input", &[], &[]),
                node("lin_1", "std.linear", &[], &[("dim", ParamValue::Int(4))]),
            ],
        )),
    );
    design.click_node("lin_1");
    design.click(Role::ComboBox, "Input x");
    design.click(Role::Button, "Input");
    let wired = design.graph().nodes[1].inputs.get("x").cloned();
    assert_eq!(wired.map(|port| port.node), Some(NodeId::new("input_1")));
}

/// The lists of the inspector call a block what the canvas calls it: with the name of its node
/// where the graph has several of the kind, else by its title alone.
#[test]
fn the_inspector_calls_a_block_what_the_canvas_calls_it() {
    let input = node("input_1", "std.input", &[], &[]);
    let nodes = vec![input, layer("lin_1", "input_1"), layer("lin_2", "lin_1")];
    let setup = Setup::new(graph("model", nodes));
    let mut design = design("design-inspector-names", setup);
    design.click_node("lin_2");
    design.click(Role::ComboBox, "Input x");
    assert!(design.shown("Linear (lin_1)"), "{:#?}", design.labels());
    design.click(Role::Button, "Input");
    assert_eq!(reads(&design, "lin_2", "x").as_deref(), Some("input_1.y"));
    assert!(
        !design.shown_containing("(input_1)"),
        "{:#?}",
        design.labels()
    );
}

/// A right click on a block opens a menu with what can be done to it. Escape closes the menu and
/// nothing else, and the keyboard is on the canvas again.
#[test]
fn a_right_click_on_a_block_offers_what_can_be_done_to_it() {
    let input = node("input_1", "std.input", &[], &[]);
    let model = graph("model", vec![input, layer("lin_1", "input_1")]);
    let mut design = design("design-canvas-menu", Setup::new(model.clone()));
    let after = "Add a block after it…";
    design.right_click_node("lin_1");
    assert!(design.shown(after), "{:#?}", design.labels());
    design.press(Modifiers::NONE, Key::Escape);
    assert!(!design.shown(after), "{:#?}", design.labels());
    let canvas = easylabs_graph_view::canvas_id("model");
    let focused = design.harness.ctx.memory(|memory| memory.focused());
    assert_eq!(focused, Some(canvas), "the canvas has the keyboard");
    assert!(design.shown("dim"), "the block is still chosen");

    design.right_click_node("lin_1");
    {
        // The inspector has a button of the same name.
        let line = design.harness.get_by_role_and_label(Role::Button, after);
        let left = line.rect().left();
        let delete = design
            .harness
            .query_all_by_role_and_label(Role::Button, "Delete")
            .find(|line| (line.rect().left() - left).abs() < 1.0);
        delete.expect("the menu can delete the block").click();
    }
    design.harness.run();
    design.idle();
    assert_eq!(design.graph().nodes.len(), 1);
    assert!(!design.shown(after), "a choice closes the menu");
    design.press(Modifiers::CTRL, Key::Z);
    assert_eq!(design.graph(), model, "one step brings it back");

    design.right_click_node("lin_1");
    design.click(Role::Button, after);
    let search = design
        .harness
        .get_by_role_and_label(Role::TextInput, "Search blocks");
    assert!(search.is_focused(), "the search has the keyboard");
    design.click(Role::Button, "Insert Linear");
    assert_eq!(
        reads(&design, "linear_1", "x").as_deref(),
        Some("lin_1.y"),
        "the new block reads the one it goes after"
    );
}

/// Whether the button `label` has the keyboard.
fn has_the_keyboard(design: &Design, label: &str) -> bool {
    design
        .harness
        .query_by_role_and_label(Role::Button, label)
        .is_some_and(|button| button.is_focused())
}

/// Shift+F10 on the canvas offers what a right click does, for the chosen block, and the first
/// line has the keyboard. Escape gives it back to the canvas.
#[test]
fn shift_f10_opens_the_menu_of_the_chosen_block() {
    let input = node("input_1", "std.input", &[], &[]);
    let model = graph("model", vec![input, layer("lin_1", "input_1")]);
    let mut design = design("design-menu-key", Setup::new(model));
    let after = "Add a block after it…";
    design.click_node("lin_1");
    design.focus_canvas("model");
    design.press(Modifiers::SHIFT, Key::F10);
    assert!(has_the_keyboard(&design, after), "{:#?}", design.labels());
    design.press(Modifiers::NONE, Key::Escape);
    assert!(!design.shown(after), "{:#?}", design.labels());
    let canvas = easylabs_graph_view::canvas_id("model");
    let focused = design.harness.ctx.memory(|memory| memory.focused());
    assert_eq!(focused, Some(canvas), "the canvas has the keyboard again");
}

/// With no block to choose, Shift+F10 offers what can be done to the canvas itself.
#[test]
fn shift_f10_on_an_empty_canvas_opens_its_menu() {
    let mut design = empty("design-menu-key-empty");
    design.focus_canvas("model");
    design.press(Modifiers::SHIFT, Key::F10);
    let here = "Add a block here…";
    assert!(has_the_keyboard(&design, here), "{:#?}", design.labels());
}

/// Opens the search and types `words`; what is said then is the line Enter would run.
fn search_for(design: &mut Design, words: &str) -> String {
    design.press(Modifiers::CTRL, Key::K);
    design
        .harness
        .get_all_by_role(Role::TextInput)
        .find(|field| field.is_focused())
        .expect("the search has the keyboard")
        .type_text(words);
    design.harness.run();
    a11y::announcement(&design.harness.ctx).unwrap_or_default()
}

/// Runs the first line the search has for `words`; gives what is said then.
fn run_from_search(design: &mut Design, words: &str) -> String {
    search_for(design, words);
    design.press(Modifiers::NONE, Key::Enter);
    a11y::announcement(&design.harness.ctx).unwrap_or_default()
}

/// The search offers the same, and the menu keeps the keyboard when the search closes.
#[test]
fn the_search_opens_the_menu_of_the_canvas_too() {
    let input = node("input_1", "std.input", &[], &[]);
    let model = graph("model", vec![input, layer("lin_1", "input_1")]);
    let mut design = design("design-menu-search", Setup::new(model));
    design.click_node("lin_1");
    design.focus_canvas("model");
    run_from_search(&mut design, "right-click");
    let after = "Add a block after it…";
    assert!(has_the_keyboard(&design, after), "{:#?}", design.labels());
}

/// The rarer tools of the toolbar, by their names in English and in German.
const TOOLS: [(&str, &str); 5] = [
    ("Arrange", "Anordnen"),
    ("Left to right", "Von links nach rechts"),
    ("Top to bottom", "Von oben nach unten"),
    ("Group", "Gruppieren"),
    ("Show at full size", "In Originalgröße zeigen"),
];

/// An input and two layers, in places nobody would arrange them in, shown at half their size.
fn scattered() -> Setup {
    let input = node("input_1", "std.input", &[], &[]);
    let chain = vec![input, layer("lin_1", "input_1"), layer("lin_2", "lin_1")];
    let mut layout = GraphLayout::empty();
    for (id, place) in [
        ("lin_2", [0.0, 0.0]),
        ("input_1", [320.0, 240.0]),
        ("lin_1", [640.0, 480.0]),
    ] {
        layout.positions.insert(NodeId::new(id), place);
    }
    layout.view = Some(SavedView {
        center: [400.0, 300.0],
        zoom: 0.5,
    });
    Setup::new(graph("model", chain)).layout(layout)
}

/// Whoever types the name a tool has in its menu finds that tool first, in both languages.
#[test]
fn the_search_finds_the_rarer_tools_by_their_names_in_the_menu() {
    for (language, more, names) in [
        (Language::En, "More tools", TOOLS.map(|(name, _)| name)),
        (Language::De, "Mehr Werkzeuge", TOOLS.map(|(_, name)| name)),
    ] {
        let setup = scattered().settings(move |settings| settings.language = Some(language));
        let mut design = design("design-tools-names", setup);
        design.click(Role::Button, more);
        for name in names {
            // The menu says beside the full size how large the graph is shown now.
            let size = format!("{name} (");
            let mut lines = design.harness.query_all_by_role(Role::Button);
            let stands = lines.any(|line| {
                line.accesskit_node()
                    .label()
                    .is_some_and(|label| label == name || label.starts_with(&size))
            });
            assert!(stands, "{name}: {:#?}", design.labels());
        }
        design.press(Modifiers::NONE, Key::Escape);
        for name in names {
            assert_eq!(search_for(&mut design, name), name);
            design.press(Modifiers::NONE, Key::Escape);
        }
    }
}

/// The places, the groups and the direction of the graph as they are saved after `act`, which
/// finds every node chosen.
fn saved_after(test: &str, act: impl FnOnce(&mut Design)) -> GraphLayout {
    let mut design = design(test, scattered());
    design.focus_canvas("model");
    design.press(Modifiers::CTRL, Key::A);
    act(&mut design);
    assert!(design.unsaved(), "nothing changed: {:#?}", design.labels());
    design.press(Modifiers::CTRL, Key::S);
    let stored = design.store.stored(&design.folder, MAIN).expect("saved");
    stored.layout.expect("the places are saved with the graph")
}

/// A tool does the same from the search as from its menu, and the menu of a right click groups the
/// chosen nodes the same way.
#[test]
fn the_search_does_with_a_tool_what_its_menu_does() {
    for name in ["Arrange", "Top to bottom", "Group"] {
        let from_menu = saved_after("design-tools-menu", |design| {
            design.click(Role::Button, "More tools");
            design.click(Role::Button, name);
        });
        let from_search = saved_after("design-tools-search", |design| {
            run_from_search(design, name);
        });
        assert_eq!(from_search, from_menu, "{name}");
        if name == "Group" {
            let from_canvas = saved_after("design-tools-canvas", |design| {
                design.press(Modifiers::SHIFT, Key::F10);
                design.click(Role::Button, name);
            });
            assert_eq!(from_canvas, from_menu, "{name}");
        }
    }
}

/// The full size changes only what is seen, and the menu says how large that is now. A graph that
/// was never on screen comes at its full size as well.
#[test]
fn the_search_shows_the_graph_at_its_full_size() {
    for seen in [true, false] {
        let mut setup = scattered();
        setup.hold_load = !seen;
        let mut design = design("design-tools-full-size", setup);
        if seen {
            design.click(Role::Button, "More tools");
            let half = design.shown("Show at full size (now 50 %)");
            assert!(half, "{:#?}", design.labels());
            design.press(Modifiers::NONE, Key::Escape);
        } else {
            design.store.release(StoreCall::Load);
            common::open_project(&mut design.harness);
            assert_ne!(design.harness.state().state().area, Area::Design);
        }
        run_from_search(&mut design, "Show at full size");
        design.click(Role::Button, "More tools");
        let full = design.shown("Show at full size (now 100 %)");
        assert!(full, "seen before: {seen}, {:#?}", design.labels());
        assert!(!design.unsaved(), "the graph is as it was");
    }
}

/// A tool that cannot work now says why, and the search stays open. All of them work on the flat
/// canvas alone.
#[test]
fn the_search_says_why_a_tool_cannot_work_now() {
    let mut design = design("design-tools-reasons", scattered());
    let refused = |design: &mut Design, name: &str, why: &str| {
        let said = run_from_search(design, name);
        assert_eq!(said, format!("{name}: {why}"));
        design.press(Modifiers::NONE, Key::Escape);
    };
    refused(&mut design, "Group", "Select at least two blocks first.");
    let flows = "The data flows this way already.";
    refused(&mut design, "Left to right", flows);
    design.click(Role::Button, "3D view: look at the graph in space");
    for (name, _) in TOOLS {
        refused(&mut design, name, "This works in the 2D view.");
    }
    assert!(!design.unsaved(), "nothing was done");
}

/// The search has the tools in every area, and shows the graph with what they did.
#[test]
fn a_tool_from_the_search_shows_the_graph() {
    let mut design = design("design-tools-elsewhere", scattered());
    design.press(Modifiers::CTRL, Key::Num4);
    assert_eq!(design.harness.state().state().area, Area::Train);
    run_from_search(&mut design, "Arrange");
    assert_eq!(design.harness.state().state().area, Area::Design);
    assert!(design.unsaved(), "the nodes have new places");
}

/// The area Library with a button that asks for the layer Linear in the graph.
struct Asks;

impl AreaView for Asks {
    fn area(&self) -> Area {
        Area::Library
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        if pane == PaneKind::BlockList && ui.button("Ask").clicked() {
            ctx.request(ShellRequest::PutIntoGraph {
                block: BlockId::new("std.linear"),
            });
        }
    }
}

/// Asks for the layer in the area Library and expects the area Design after it.
#[track_caller]
fn ask_for_the_layer(design: &mut Design) {
    design.press(Modifiers::CTRL, Key::Num6);
    design.click(Role::Button, "Ask");
    assert_eq!(design.harness.state().state().area, Area::Design);
}

/// A layer of the library goes into the graph as one from the list beside it does: wired, chosen
/// and with the keyboard on the canvas, all in one step.
#[test]
fn a_layer_another_area_asks_for_goes_into_the_graph_and_is_chosen() {
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let mut design = design("design-asked", Setup::new(first).other_view(Asks));
    ask_for_the_layer(&mut design);
    let source = reads(&design, "linear_1", "x");
    assert_eq!(source.as_deref(), Some("input_1.y"));
    assert!(design.shown_containing("Block Linear inserted and connected"));
    // What is chosen is what the keys on the canvas work on.
    design.press(Modifiers::NONE, Key::Delete);
    let left: Vec<String> = design
        .graph()
        .nodes
        .iter()
        .map(|node| node.id.to_string())
        .collect();
    assert_eq!(left, ["input_1"]);
}

/// Whoever asks for a layer in a project without a graph wants to begin one.
#[test]
fn a_layer_another_area_asks_for_begins_the_graph_of_a_project_without_one() {
    let setup = Setup::new(graph("model", Vec::new()))
        .without_graph()
        .other_view(Asks);
    let mut design = design("design-asked-first", setup);
    assert!(design.shown("This project has no graph yet"));
    ask_for_the_layer(&mut design);
    let nodes = design.graph().nodes;
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].block, BlockId::new("std.linear"));
    assert_eq!(design.store.calls(StoreCall::Save), 0, "nobody saved it");
    assert!(design.unsaved());
}

/// A narrow window shows one pane at a time, and of Design the graph at first. A layer asked for
/// elsewhere is seen there at once, also where Design was never on screen before.
#[test]
fn a_layer_another_area_asks_for_is_seen_at_once_in_a_narrow_window() {
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let mut setup = Setup::new(first).other_view(Asks).size(vec2(640.0, 700.0));
    setup.hold_load = true;
    let mut design = design("design-asked-narrow", setup);
    design.store.release(StoreCall::Load);
    common::open_project(&mut design.harness);
    assert_ne!(design.harness.state().state().area, Area::Design);
    ask_for_the_layer(&mut design);
    let shown = region_rect(&design.harness, "Graph");
    assert!(shown.is_some(), "{:#?}", design.labels());
    let source = reads(&design, "linear_1", "x");
    assert_eq!(source.as_deref(), Some("input_1.y"));
}

/// A block found in the search of the window goes into the graph from every area and is seen there
/// at once: also in a narrow window, in a project without a graph, and where Design was never on
/// screen before.
#[test]
fn a_block_from_the_search_goes_into_the_graph_and_is_seen_at_once() {
    for has_graph in [true, false] {
        let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
        let mut setup = Setup::new(first).size(vec2(640.0, 700.0));
        setup.has_graph = has_graph;
        setup.hold_load = true;
        let mut design = design("design-search-block", setup);
        design.store.release(StoreCall::Load);
        common::open_project(&mut design.harness);
        assert_ne!(design.harness.state().state().area, Area::Design);
        run_from_search(&mut design, "Add a block: Linear");
        assert_eq!(design.harness.state().state().area, Area::Design);
        let shown = region_rect(&design.harness, "Graph");
        assert!(
            shown.is_some(),
            "a graph before: {has_graph}, {:#?}",
            design.labels()
        );
        let nodes = design.graph().nodes;
        let new = nodes.last().expect("the block is in the graph");
        assert_eq!(new.block, BlockId::new("std.linear"));
        assert!(design.place(new.id.as_str()).is_some(), "it is in sight");
    }
}

/// The name and the values of a block are typed in the inspector. The keys of the canvas that
/// lead there bring it to the front where another pane covers it: the source text beside the
/// graph, or in a narrow window the graph itself.
#[test]
fn the_keys_that_lead_to_the_inspector_bring_it_to_the_front() {
    for (size, front) in [(common::WIDE, "Source"), (vec2(640.0, 700.0), "Graph")] {
        for (modifiers, key) in [(Modifiers::NONE, Key::F2), (Modifiers::CTRL, Key::I)] {
            let input = node("input_1", "std.input", &[], &[]);
            let model = graph("model", vec![input, layer("lin_1", "input_1")]);
            let setup = Setup::new(model).size(size);
            let mut design = design("design-keys-to-inspector", setup);
            design.click(Role::Button, front);
            design.click_node("lin_1");
            design.focus_canvas("model");
            let covered = region_rect(&design.harness, "Inspector").is_none();
            assert!(covered, "{front} is in front");
            design.press(modifiers, key);
            let shown = region_rect(&design.harness, "Inspector").is_some();
            assert!(shown, "{key:?} behind {front}: {:#?}", design.labels());
            let mut fields = design.harness.query_all_by_role(Role::TextInput);
            let typed = fields.any(|field| field.is_focused());
            assert!(typed, "{key:?} behind {front}: a field has the keyboard");
        }
    }
}

/// The main button offers what the model lacks next: a block, an output, and then a run.
#[test]
fn the_main_button_leads_from_a_first_block_to_the_training() {
    let mut design = empty("design-next-step");
    let start = |design: &Design| {
        let button = design
            .harness
            .get_by_role_and_label(Role::Button, "Start training");
        !button.accesskit_node().is_disabled()
    };
    assert!(!start(&design), "an empty graph cannot be trained");
    design.click(Role::Button, "Insert Input");
    design.quiet_moment_passes();
    design.click(Role::Button, "Add a block");
    let field = design
        .harness
        .get_by_role_and_label(Role::TextInput, "Search blocks");
    assert!(field.is_focused(), "the search has the keyboard");

    design.click(Role::Button, "Insert Linear");
    design.quiet_moment_passes();
    design.click(Role::Button, "Connect the output");
    let end = PortRef {
        node: NodeId::new("linear_1"),
        port: "y".to_owned(),
    };
    assert_eq!(design.graph().outputs, [end]);
    design.press(Modifiers::CTRL, Key::Z);
    assert!(design.graph().outputs.is_empty(), "one step takes it back");
    design.click(Role::Button, "Connect the output");
    design.quiet_moment_passes();
    assert!(start(&design));
    design.click(Role::Button, "Start training");
    assert_eq!(design.harness.state().state().area, Area::Train);
}

#[test]
fn saving_writes_the_graph_and_marks_it_saved() {
    let mut design = empty("design-save");
    design.click(Role::Button, "Insert Linear");
    assert!(design.unsaved());
    design.events();
    design.press(Modifiers::CTRL, Key::S);
    assert_eq!(design.store.calls(StoreCall::Save), 1);
    let stored = design.store.stored(&design.folder, MAIN).expect("saved");
    assert_eq!(stored.graph.nodes.len(), 1);
    assert!(
        stored.layout.is_some(),
        "the places of the nodes are saved too"
    );
    assert!(!design.unsaved(), "saved");
    assert!(design.events().contains(&DesignEvent::GraphSaved {
        path: MAIN.to_owned()
    }));
}
