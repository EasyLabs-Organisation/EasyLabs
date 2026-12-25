//! The settings of the view: flow direction, wire shape, overview map and groups. Each one
//! changes the picture and keeps what is drawn and what answers the pointer in step.

mod common;

use common::{App, button, click, drag, harness, id, none, sample_graph};
use easylabs_egui_kit::testing::harness_with_theme;
use easylabs_graph_model::{
    Edit, Focus, GraphDoc, GraphLayout, ScreenVec, ViewTransform, WireEnd, WireId,
};
use easylabs_graph_view::{FlowDirection, NodeGroup, ViewSettings, WireShape, arrange};
use easylabs_ir::Graph;
use easylabs_theme::{Scale, ThemeKind};
use egui::{Key, Pos2, Vec2};
use egui_kittest::Harness;

fn top_to_bottom() -> App {
    let mut app = App::new();
    app.settings.flow = FlowDirection::TopToBottom;
    let edit = arrange(
        &app.doc,
        &app.catalog,
        &app.config,
        &app.cache,
        FlowDirection::TopToBottom,
    )
    .expect("the sample can be arranged")
    .expect("the arrangement moves nodes");
    app.history
        .commit(&mut app.doc, edit)
        .expect("the arrangement fits");
    app
}

#[test]
fn top_to_bottom_puts_inputs_on_top_and_outputs_below() {
    let harness = harness(top_to_bottom());
    let app = harness.state();
    let rect = app.node_rect("embedding_1");
    let input = app.input_at("embedding_1", "x");
    let output = app.output_at("embedding_1", "out");
    assert!((input.y - rect.top()).abs() < 0.01, "{input:?} on {rect:?}");
    assert!(
        (output.y - rect.bottom()).abs() < 0.01,
        "{output:?} on {rect:?}"
    );
    assert!(rect.width() >= rect.height(), "nodes stay wide: {rect:?}");
    let upstream = app.node_rect("input_ids_1");
    assert!(upstream.bottom() < rect.top(), "the data flows downwards");
}

#[test]
fn arranged_nodes_do_not_overlap_in_either_direction() {
    for flow in [FlowDirection::LeftToRight, FlowDirection::TopToBottom] {
        let mut app = App::new();
        app.settings.flow = flow;
        let planned = arrange(&app.doc, &app.catalog, &app.config, &app.cache, flow);
        if let Some(edit) = planned.expect("arranges") {
            app.history.commit(&mut app.doc, edit).expect("fits");
        }
        let harness = harness(app);
        let app = harness.state();
        let names = ["input_ids_1", "embedding_1", "linear_1", "relu_1"];
        for (index, first) in names.iter().enumerate() {
            for second in &names[index + 1..] {
                let (a, b) = (app.node_rect(first), app.node_rect(second));
                assert!(
                    !a.intersects(b),
                    "{flow:?}: {first} {a:?} and {second} {b:?}"
                );
            }
        }
    }
}

#[test]
fn top_to_bottom_answers_the_pointer_where_it_draws() {
    let mut harness = harness(top_to_bottom());
    let at = harness.state().node_rect("linear_1").center();
    click(&mut harness, at, none());
    assert_eq!(harness.state().state.focus, Focus::Node(id("linear_1")));
    let from = harness.state().node_rect("linear_1").center();
    drag(&mut harness, from, from + Vec2::new(30.0, 90.0), 3);
    let moved = harness.state().node_rect("linear_1").center();
    assert!(
        (moved - from - Vec2::new(30.0, 90.0)).length() < 0.01,
        "{moved:?}"
    );
}

#[test]
fn top_to_bottom_arrows_follow_the_picture() {
    let mut harness = harness(top_to_bottom());
    let at = harness.state().node_rect("input_ids_1").center();
    click(&mut harness, at, none());
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert_eq!(
        harness.state().state.focus,
        Focus::Node(id("embedding_1")),
        "down walks with the data"
    );
    harness.key_press(Key::ArrowUp);
    harness.key_press(Key::ArrowUp);
    harness.run();
    let said = harness.state().announced();
    assert!(
        said.iter().any(|key| key == "graph.focus.no_node.up"),
        "the announcement names the direction on screen: {said:?}"
    );
}

#[test]
fn orthogonal_wires_answer_where_they_are_drawn() {
    let mut app = App::new();
    app.settings.wire_shape = WireShape::Orthogonal;
    // Move linear_1 down, so that the wire from embedding_1 has two corners.
    let edit = app
        .doc
        .plan_move(&[(
            id("linear_1"),
            easylabs_graph_model::CanvasPoint::new(520.0, 160.0),
        )])
        .expect("plans");
    app.history
        .commit(
            &mut app.doc,
            easylabs_graph_model::Entry {
                edit,
                label: easylabs_graph_model::EditLabel::MoveNodes { count: 1 },
                merge: None,
            },
        )
        .expect("fits");
    let mut harness = harness(app);
    let from = harness.state().output_at("embedding_1", "out");
    let to = harness.state().input_at("linear_1", "x");
    // The vertical piece in the middle, a little below where it starts: the curve of the
    // model does not pass there.
    let on_corner_piece = Pos2::new((from.x + to.x) / 2.0, from.y + 0.75 * (to.y - from.y));
    click(&mut harness, on_corner_piece, none());
    let wire = WireId(WireEnd::Input {
        node: id("linear_1"),
        input: "x".to_owned(),
    });
    assert_eq!(harness.state().state.focus, Focus::Wire(wire));
}

#[test]
fn the_overview_map_moves_the_view() {
    let mut app = App::new();
    app.settings.minimap = true;
    let mut harness = harness(app);
    let map = harness
        .state()
        .last()
        .minimap
        .expect("the overview map is shown");
    let pan = harness.state().state.view.pan;
    click(
        &mut harness,
        map.right_bottom() - Vec2::new(4.0, 4.0),
        none(),
    );
    let after = harness.state().state.view.pan;
    assert_ne!(pan, after, "a click on the map moves the view");
    assert!(harness.state().state.selection.is_empty());
    assert_eq!(harness.state().doc.revision(), 0);
}

#[test]
fn the_overview_map_covers_at_most_half_of_a_low_canvas() {
    for (height, shown) in [(60.0, false), (200.0, true), (400.0, true)] {
        let mut app = App::new();
        app.settings.minimap = true;
        let mut harness = harness_with_theme(
            ThemeKind::Dark,
            Scale::default(),
            [600.0, height],
            app,
            |ui, app: &mut App| app.show(ui),
        );
        harness.run();
        let last = harness.state().last();
        assert_eq!(last.minimap.is_some(), shown, "in a window {height} high");
        if let Some(map) = last.minimap {
            assert!(
                map.height() <= last.rect.height() / 2.0 + 0.01 && last.rect.contains_rect(map),
                "in a window {height} high: {map:?} on {:?}",
                last.rect
            );
        }
    }
}

/// The map shows the way; the canvas belongs to the graph.
#[test]
fn the_overview_map_takes_little_of_the_canvas() {
    let mut app = App::new();
    app.settings.minimap = true;
    // As large as the canvas is between the panes of a usual window.
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [600.0, 560.0],
        app,
        |ui, app: &mut App| app.show(ui),
    );
    harness.run();
    let last = harness.state().last();
    let map = last.minimap.expect("the overview map is shown");
    let share = map.area() / last.rect.area();
    assert!(share < 0.05, "{share} of the canvas");
}

/// Where the map comes only when it is needed, it is there while a part of the graph is out of
/// sight. It does not vanish under a hand that still moves the view on it.
#[test]
fn the_overview_map_can_come_only_while_a_part_of_the_graph_is_out_of_sight() {
    let mut app = App::new();
    app.settings.minimap = true;
    app.settings.minimap_when_needed = true;
    app.state.view = ViewTransform {
        pan: ScreenVec::new(40.0, 40.0),
        zoom: 0.4,
    };
    let mut harness = harness(app);
    let map = |harness: &Harness<'_, App>| harness.state().last().minimap;
    assert_eq!(map(&harness), None, "the whole graph is in sight");

    harness.state_mut().state.view.pan.x = -200.0;
    harness.run();
    let shown = map(&harness).expect("the first nodes are out of sight");
    // The graph is at the left end of what the map shows.
    let graph = shown.left_center() + Vec2::new(0.2 * shown.width(), 0.0);
    harness.hover_at(graph);
    button(&mut harness, graph, true, none());
    harness.run();
    assert!(map(&harness).is_some(), "the map stays while it is held");
    button(&mut harness, graph, false, none());
    harness.run();
    assert_eq!(map(&harness), None, "the whole graph is in sight again");
}

/// A graph without nodes needs no map, wherever the view is.
#[test]
fn an_empty_graph_has_no_overview_map_where_it_comes_only_when_needed() {
    let empty = Graph {
        nodes: Vec::new(),
        outputs: Vec::new(),
        ..sample_graph()
    };
    let (doc, _) = GraphDoc::new(empty, GraphLayout::empty()).expect("an empty graph is one");
    let mut app = App::with_doc(doc);
    app.settings.minimap = true;
    app.settings.minimap_when_needed = true;
    app.state.view.pan.x = -5000.0;
    let harness = harness(app);
    assert_eq!(harness.state().last().minimap, None);
}

fn grouped(collapsed: bool) -> App {
    let mut app = App::new();
    let mut group = NodeGroup::new("block", "Projection", [id("linear_1"), id("relu_1")]);
    group.collapsed = collapsed;
    let edit = Edit::SetGroups {
        before: Vec::new(),
        after: vec![group],
    };
    app.doc.apply(&edit).expect("the group fits");
    app
}

#[test]
fn a_collapsed_group_moves_as_one() {
    let mut harness = harness(grouped(true));
    let group = harness
        .state()
        .last()
        .group_rect("block")
        .expect("the group is drawn");
    let before = [
        harness.state().doc.position(&id("linear_1")),
        harness.state().doc.position(&id("relu_1")),
    ];
    drag(
        &mut harness,
        group.center(),
        group.center() + Vec2::new(40.0, 20.0),
        4,
    );
    let app = harness.state();
    for (node, was) in ["linear_1", "relu_1"].iter().zip(before) {
        let now = app.doc.position(&id(node)).expect("placed");
        let was = was.expect("placed");
        assert!((now.x - was.x - 40.0).abs() < 0.01 && (now.y - was.y - 20.0).abs() < 0.01);
    }
    assert_eq!(app.history.undo_len(), 1, "one step for the whole group");
}

#[test]
fn a_double_click_expands_a_collapsed_group_as_a_step_of_the_history() {
    let mut harness = harness(grouped(true));
    let center = harness
        .state()
        .last()
        .group_rect("block")
        .expect("drawn")
        .center();
    harness.hover_at(center);
    harness.run();
    for pressed in [true, false, true, false] {
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    harness.run();
    let app = harness.state();
    assert!(!app.doc.group("block").expect("still there").collapsed);
    assert_eq!(app.history.undo_len(), 1, "expanding is one step");
}

#[test]
fn an_open_group_leaves_its_nodes_alone() {
    let mut harness = harness(grouped(false));
    let at = harness.state().node_header("relu_1");
    click(&mut harness, at, none());
    let selection = &harness.state().state.selection;
    assert!(selection.contains(&id("relu_1")));
    assert!(!selection.contains(&id("linear_1")));
}

#[test]
fn every_setting_has_a_default() {
    let settings = ViewSettings::default();
    assert_eq!(settings.flow, FlowDirection::LeftToRight);
    assert_eq!(settings.wire_shape, WireShape::Curved);
}
