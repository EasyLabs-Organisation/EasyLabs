//! The box of a collapsed group on the canvas: as large as its text, with the wires that
//! cross its edge, and with a word on what is in it.

mod common;

use common::{App, click, drag, drawn_shapes, harness, id, none, sample_graph, sample_layout};
use easylabs_graph_model::{Edit, Focus, GraphDoc, NodeGroup, WireEnd, WireId, wire_point};
use easylabs_graph_view::FlowDirection;
use easylabs_ir::{BlockId, ParamValue};
use egui::accesskit::Role;
use egui::{Pos2, Rect, Shape, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::collections::BTreeMap;

fn collapsed(name: &str, title: &str, members: &[&str]) -> NodeGroup {
    let mut group = NodeGroup::new(name, title, members.iter().map(|node| id(node)));
    group.collapsed = true;
    group
}

fn with_groups(mut app: App, groups: Vec<NodeGroup>) -> App {
    let edit = Edit::SetGroups {
        before: Vec::new(),
        after: groups,
    };
    app.doc.apply(&edit).expect("the groups fit");
    app
}

/// The texts on the canvas with their places.
fn texts(harness: &Harness<'_, App>) -> Vec<(String, Rect)> {
    drawn_shapes(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some((
                text.galley.text().to_owned(),
                Rect::from_min_size(text.pos, text.galley.size()),
            )),
            _ => None,
        })
        .collect()
}

fn place_of(harness: &Harness<'_, App>, wanted: &str) -> Rect {
    let found = texts(harness);
    found
        .iter()
        .find(|(text, _)| text == wanted)
        .unwrap_or_else(|| panic!("\"{wanted}\" is written: {found:?}"))
        .1
}

fn wire(node: &str) -> WireId {
    WireId(WireEnd::Input {
        node: id(node),
        input: "x".to_owned(),
    })
}

/// The middle of a wire in the window.
fn middle_of(app: &App, wire: &WireId) -> Pos2 {
    let shape = app.cache.wire(wire).expect("the wire has a shape");
    app.screen(wire_point(shape.from, shape.to, 0.5))
}

#[test]
fn a_wire_between_two_collapsed_groups_is_drawn_and_answers_a_click() {
    let app = with_groups(
        App::new(),
        vec![
            collapsed("start", "Start", &["input_ids_1", "embedding_1"]),
            collapsed("end", "End", &["linear_1", "relu_1"]),
        ],
    );
    let mut harness = harness(app);
    let app = harness.state();
    let stats = app.last().stats;
    assert_eq!(stats.wires_drawn, 2, "between the groups and to the output");
    assert_eq!(stats.nodes_drawn, 0);
    let between = wire("linear_1");
    let at = middle_of(app, &between);
    let start = app.last().group_rect("start").expect("drawn");
    let end = app.last().group_rect("end").expect("drawn");
    assert!(start.max.x < at.x && at.x < end.min.x, "{at:?}");
    click(&mut harness, at, none());
    assert_eq!(harness.state().state.focus, Focus::Wire(between));
}

#[test]
fn the_box_is_no_larger_than_its_text_and_gives_the_place_around_it_free() {
    let app = with_groups(
        App::new(),
        vec![collapsed("body", "Body", &["embedding_1", "linear_1"])],
    );
    let mut harness = harness(app);
    let app = harness.state();
    let rect = app.last().group_rect("body").expect("drawn");
    let row = app.config.metrics.row_height;
    let height = app.config.metrics.header_height + 2.0 * row;
    assert!((rect.height() - height).abs() < 0.01, "{rect:?}");
    assert!(
        rect.width() < 260.0,
        "the nodes take up 420, the box only its text: {rect:?}"
    );
    for text in ["Body", "Embedding, Linear", "2 blocks"] {
        assert!(rect.contains_rect(place_of(&harness, text)), "{text}");
    }
    // A press beside the box, where a hidden node stands, is one on the empty canvas.
    harness.state_mut().state.selection.set([id("relu_1")]);
    let beside = Pos2::new(rect.min.x - 20.0, rect.min.y + 10.0);
    click(&mut harness, beside, none());
    assert!(harness.state().state.selection.is_empty());
}

#[test]
fn the_selection_frame_takes_a_group_where_its_box_is() {
    let app = with_groups(
        App::new(),
        vec![collapsed("body", "Body", &["embedding_1", "linear_1"])],
    );
    let mut harness = harness(app);
    let rect = harness.state().last().group_rect("body").expect("drawn");
    let below = Pos2::new(rect.center().x - 10.0, rect.max.y + 40.0);
    drag(
        &mut harness,
        below,
        Pos2::new(rect.center().x + 10.0, rect.max.y - 4.0),
        3,
    );
    let selection = &harness.state().state.selection;
    assert!(selection.contains(&id("embedding_1")) && selection.contains(&id("linear_1")));
    assert!(!selection.contains(&id("input_ids_1")) && !selection.contains(&id("relu_1")));
}

#[test]
fn the_box_says_what_is_in_it_to_the_eye_and_to_a_screen_reader() {
    let mut graph = sample_graph();
    graph.nodes[1].block = BlockId::new("std.linear");
    let (doc, _) = GraphDoc::new(graph, sample_layout()).expect("a valid document");
    let mut group = collapsed("all", "All", &["embedding_1", "linear_1", "relu_1"]);
    group.note = Some("my note".to_owned());
    let harness = harness(with_groups(App::with_doc(doc), vec![group]));
    let rect = harness.state().last().group_rect("all").expect("drawn");
    let blocks = place_of(&harness, "2 \u{d7} Linear, ReLU");
    let number = place_of(&harness, "3 blocks, my note");
    assert!(rect.contains_rect(blocks) && rect.contains_rect(number));
    assert!(blocks.max.y <= number.min.y + 0.5, "one below the other");
    let described = harness
        .get_by_role_and_label(Role::Group, "All, collapsed, 3 blocks")
        .accesskit_node()
        .description()
        .expect("the box has a description");
    assert!(
        described.contains("2 \u{d7} Linear, ReLU") && described.contains("my note"),
        "{described}"
    );
}

#[test]
fn a_changed_block_changes_what_the_box_says() {
    let app = with_groups(
        App::new(),
        vec![collapsed("body", "Body", &["linear_1", "relu_1"])],
    );
    let mut harness = harness(app);
    let _ = place_of(&harness, "Linear, ReLU");
    let state = harness.state_mut();
    let edit = state
        .doc
        .plan_replace_block(
            &id("relu_1"),
            BlockId::new("std.linear"),
            BTreeMap::from([("dim".to_owned(), ParamValue::Int(8))]),
            &state.catalog,
        )
        .expect("the block fits");
    state.doc.apply(&edit).expect("the edit fits");
    harness.run();
    let _ = place_of(&harness, "2 \u{d7} Linear");
    let described = harness
        .get_by_role_and_label(Role::Group, "Body, collapsed, 2 blocks")
        .accesskit_node()
        .description()
        .expect("the box has a description");
    assert!(described.contains("2 \u{d7} Linear"), "{described}");
}

#[test]
fn from_top_to_bottom_the_wires_enter_at_the_top_of_the_box() {
    let mut app = with_groups(
        App::new(),
        vec![collapsed("body", "Body", &["embedding_1", "linear_1"])],
    );
    app.settings.flow = FlowDirection::TopToBottom;
    let harness = harness(app);
    let app = harness.state();
    let rect = app.last().group_rect("body").expect("drawn");
    let into = app.cache.wire(&wire("embedding_1")).expect("drawn").to;
    let at = app.screen(into);
    assert!((at.y - rect.min.y).abs() < 0.01 && rect.x_range().contains(at.x));
    for text in ["Body", "Embedding, Linear", "2 blocks"] {
        let place = place_of(&harness, text);
        assert!(
            rect.expand2(Vec2::splat(0.5)).contains_rect(place),
            "{text}: {place:?} in {rect:?}"
        );
    }
}
