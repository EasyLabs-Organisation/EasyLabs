//! The geometry of collapsed groups: the box that stands for the nodes in it, where the
//! wires across its edge end, and what answers the pointer.

mod common;

use common::space::*;
use common::*;
use easylabs_api::Generator;
use easylabs_graph_model::testing::{random_edit, synthetic_graph};
use easylabs_graph_model::{
    CanvasPoint, CanvasRect, CanvasVec, Edit, GeometryCache, GraphDoc, HitTarget, NodeGroup,
    WireEnd, WireId,
};
use easylabs_ir::{NodeId, ParamValue};

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

fn input_wire(node: &str, input: &str) -> WireId {
    WireId(WireEnd::Input {
        node: id(node),
        input: input.to_owned(),
    })
}

fn output_wire(position: usize) -> WireId {
    WireId(WireEnd::GraphOutput { position })
}

fn collapsed(name: &str, members: &[&str]) -> NodeGroup {
    let mut group = NodeGroup::new(name, name, members.iter().map(|node| id(node)));
    group.collapsed = true;
    group
}

fn set_groups(doc: &mut GraphDoc, after: Vec<NodeGroup>) {
    let before = doc.groups().to_vec();
    doc.apply(&Edit::SetGroups { before, after })
        .expect("the groups fit");
}

/// The sample with `embedding_1` and `linear_1` in the collapsed group `body`. The nodes
/// stand at 0, 200 and 400, each 160 wide and 50 high, 40 from the top.
fn sample_with_body() -> GraphDoc {
    let mut doc = sample_doc();
    set_groups(
        &mut doc,
        vec![collapsed("body", &["embedding_1", "linear_1"])],
    );
    doc
}

/// Everything a person sees of the geometry is the same in both.
fn assert_same(cache: &GeometryCache, fresh: &GeometryCache, doc: &GraphDoc) {
    for node in &doc.graph().nodes {
        assert_eq!(
            cache.node(&node.id),
            fresh.node(&node.id),
            "node {}",
            node.id
        );
        assert_eq!(cache.is_hidden(&node.id), fresh.is_hidden(&node.id));
    }
    for wire in doc.wires() {
        assert_eq!(
            cache.wire(&wire.id),
            fresh.wire(&wire.id),
            "wire {:?}",
            wire.id
        );
    }
    assert_eq!(cache.groups(), fresh.groups());
    assert_eq!(cache.node_count(), fresh.node_count());
    assert_eq!(cache.wire_count(), fresh.wire_count());
    assert_eq!(cache.output_node(), fresh.output_node());
    let everywhere =
        CanvasRect::from_min_size(CanvasPoint::new(-1e6, -1e6), CanvasVec::new(2e6, 2e6));
    assert_eq!(
        cache.nodes_in_rect(everywhere),
        fresh.nodes_in_rect(everywhere)
    );
}

#[test]
fn the_box_is_as_large_as_its_text_and_stands_in_the_middle_of_its_nodes() {
    let doc = sample_with_body();
    let cache = synced_cache(&doc, &catalog());
    let group = cache.group("body").expect("the group has a box");
    assert_eq!(group.members, vec![id("embedding_1"), id("linear_1")]);
    assert_eq!(group.rect.width(), 160.0, "the smallest width");
    assert_eq!(group.rect.height(), 28.0 + 2.0 * 22.0, "two rows of text");
    assert_eq!(group.header.height(), 28.0);
    assert_eq!(group.rect.center().x, 380.0, "the middle of 200 to 560");
    for node in ["embedding_1", "linear_1"] {
        assert!(cache.is_hidden(&id(node)));
        let shape = cache.node(&id(node)).expect("placed");
        assert_eq!(shape.rect, group.rect);
        assert_eq!(shape.header, group.header);
    }
    assert!(!cache.is_hidden(&id("input_ids_1")));
}

#[test]
fn wires_across_the_edge_end_at_the_box_and_the_first_keeps_its_height() {
    let mut doc = sample_doc();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let open = cache.wire(&input_wire("embedding_1", "x")).unwrap().to;
    set_groups(
        &mut doc,
        vec![collapsed("body", &["embedding_1", "linear_1"])],
    );
    cache.sync(&doc, &catalog);
    let rect = cache.group("body").unwrap().rect;
    let into = cache.wire(&input_wire("embedding_1", "x")).unwrap();
    assert_eq!(into.to, CanvasPoint::new(rect.min.x, open.y));
    let out = cache.wire(&output_wire(0)).unwrap();
    assert_eq!(out.from.x, rect.max.x);
    assert!(rect.min.y < out.from.y && out.from.y < rect.max.y);
    assert!(
        cache.wire(&input_wire("linear_1", "x")).is_none(),
        "a wire inside the box has no shape"
    );
    assert_eq!(cache.wire_count(), 2);
}

#[test]
fn a_wire_between_two_collapsed_groups_runs_from_box_to_box() {
    let mut doc = sample_doc();
    set_groups(
        &mut doc,
        vec![
            collapsed("start", &["input_ids_1", "embedding_1"]),
            collapsed("end", &["linear_1"]),
        ],
    );
    let cache = synced_cache(&doc, &catalog());
    let wire = cache
        .wire(&input_wire("linear_1", "x"))
        .expect("the wire between the groups is there");
    assert_eq!(wire.from.x, cache.group("start").unwrap().rect.max.x);
    assert_eq!(wire.to.x, cache.group("end").unwrap().rect.min.x);
    assert!(cache.wire(&input_wire("embedding_1", "x")).is_none());
}

#[test]
fn nodes_in_a_box_answer_no_click_and_the_frame_finds_them_at_the_box() {
    let doc = sample_with_body();
    let cache = synced_cache(&doc, &catalog());
    let rect = cache.group("body").unwrap().rect;
    assert_eq!(cache.hit_test(rect.center(), 0.0), HitTarget::Empty);
    let edge = cache.wire(&input_wire("embedding_1", "x")).unwrap().to;
    assert!(!matches!(
        cache.hit_test(edge, 0.0),
        HitTarget::InputPort(_) | HitTarget::OutputPort(_)
    ));
    // Where `embedding_1` stands while the group is open, left of the box.
    let own = CanvasPoint::new(205.0, 45.0);
    assert!(!rect.contains(own), "test setup");
    assert_eq!(cache.hit_test(own, 0.0), HitTarget::Empty);
    let small = |at: CanvasPoint| CanvasRect::from_corners(at, at).expand(2.0);
    assert!(cache.nodes_in_rect(small(own)).is_empty());
    assert_eq!(
        cache.nodes_in_rect(small(rect.center())),
        vec![id("embedding_1"), id("linear_1")]
    );
}

#[test]
fn a_source_read_twice_has_one_row_and_many_wires_make_the_box_higher() {
    let mut graph = sample_graph();
    graph.nodes.push(node(
        "add_1",
        "std.add",
        &[
            ("a", port("linear_1", "out")),
            ("b", port("input_ids_1", "out")),
        ],
        &[],
    ));
    graph.nodes.push(node(
        "add_2",
        "std.add",
        &[
            ("a", port("embedding_1", "out")),
            ("b", port("input_ids_1", "out")),
        ],
        &[],
    ));
    let mut doc = doc_of(graph);
    set_groups(&mut doc, vec![collapsed("sums", &["add_1", "add_2"])]);
    let cache = synced_cache(&doc, &catalog());
    let group = cache.group("sums").unwrap();
    assert_eq!(group.inputs.len(), 3, "one row for each source");
    assert!(group.outputs.is_empty());
    assert_eq!(group.rect.height(), 28.0 + 3.0 * 22.0);
    let ends: Vec<f32> = group.inputs.iter().map(|(_, at)| at.y).collect();
    assert_eq!(ends[1] - ends[0], 22.0);
    assert_eq!(ends[2] - ends[1], 22.0);
    assert_eq!(
        cache.wire(&input_wire("add_1", "b")).unwrap().to,
        cache.wire(&input_wire("add_2", "b")).unwrap().to
    );
}

#[test]
fn the_box_stays_within_the_height_of_its_nodes() {
    let mut doc = sample_doc();
    // `linear_1` far below; the wire comes in at `embedding_1` on top.
    let edit = doc
        .plan_move(&[(id("linear_1"), point(400.0, 900.0))])
        .unwrap();
    doc.apply(&edit).unwrap();
    set_groups(
        &mut doc,
        vec![collapsed("body", &["embedding_1", "linear_1"])],
    );
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let rect = cache.group("body").unwrap().rect;
    assert!(40.0 <= rect.min.y && rect.max.y <= 950.0, "{rect:?}");
    assert_eq!(rect.min.y, 40.0, "the first wire keeps its height");
    // A group whose wire comes in at the lowest node ends with that node.
    let edit = doc
        .plan_move(&[(id("embedding_1"), point(200.0, 1500.0))])
        .unwrap();
    doc.apply(&edit).unwrap();
    cache.sync(&doc, &catalog);
    let rect = cache.group("body").unwrap().rect;
    assert_eq!(rect.max.y, 1550.0);
}

#[test]
fn a_measured_width_widens_the_box_around_its_middle() {
    let doc = sample_with_body();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    cache.set_group_width("body", 300.0);
    cache.sync(&doc, &catalog);
    let rect = cache.group("body").unwrap().rect;
    assert_eq!(rect.width(), 300.0);
    assert_eq!(rect.center().x, 380.0);
    let into = cache.wire(&input_wire("embedding_1", "x")).unwrap();
    assert_eq!(into.to.x, rect.min.x, "the wire follows the edge");
    // A cache for a worker thread knows the width, too.
    let mut empty = cache.empty_like();
    empty.sync(&doc, &catalog);
    assert_eq!(empty.group("body"), cache.group("body"));
    cache.clear_widths();
    cache.sync(&doc, &catalog);
    assert_eq!(cache.group("body").unwrap().rect.width(), 160.0);
}

#[test]
fn the_box_moves_with_its_nodes_and_not_with_others() {
    let mut doc = sample_with_body();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let before = cache.group("body").unwrap().rect;
    let edit = doc
        .plan_move(&[(id("input_ids_1"), point(-300.0, 700.0))])
        .unwrap();
    doc.apply(&edit).unwrap();
    cache.sync(&doc, &catalog);
    assert_eq!(cache.group("body").unwrap().rect, before);
    let by = CanvasVec::new(64.0, 32.0);
    let edit = doc.plan_move_group("body", by).unwrap();
    doc.apply(&edit).unwrap();
    cache.sync(&doc, &catalog);
    assert_eq!(cache.group("body").unwrap().rect, before.translate(by));
}

#[test]
fn collapsing_leaves_the_model_output_and_opening_restores_everything() {
    let mut doc = sample_doc();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let open = cache.clone();
    assert!(doc.output_anchor().is_none(), "test setup");
    set_groups(
        &mut doc,
        vec![collapsed("body", &["embedding_1", "linear_1"])],
    );
    cache.sync(&doc, &catalog);
    assert_eq!(cache.output_node(), open.output_node(), "nothing jumps");
    let fresh = synced_cache(&doc, &catalog);
    assert_same(&cache, &fresh, &doc);
    set_groups(&mut doc, Vec::new());
    cache.sync(&doc, &catalog);
    assert_same(&cache, &open, &doc);
    assert!(cache.groups().is_empty());
}

#[test]
fn a_group_in_a_collapsed_group_has_no_box_of_its_own() {
    let mut doc = sample_doc();
    let mut inner = collapsed("inner", &["linear_1"]);
    inner.parent = Some("outer".to_owned());
    set_groups(&mut doc, vec![inner, collapsed("outer", &["embedding_1"])]);
    let cache = synced_cache(&doc, &catalog());
    assert!(cache.group("inner").is_none());
    let outer = cache.group("outer").unwrap();
    assert_eq!(outer.members, vec![id("embedding_1"), id("linear_1")]);
    assert_eq!(
        cache.box_of(&id("linear_1")).map(|group| &group.id),
        Some(&outer.id)
    );
}

#[test]
fn a_new_node_covers_neither_the_box_nor_the_nodes_in_it() {
    let doc = sample_with_body();
    let cache = synced_cache(&doc, &catalog());
    let size = CanvasVec::new(160.0, 50.0);
    // Right of the box, where `linear_1` stands while the group is open.
    let wanted = CanvasRect::from_min_size(CanvasPoint::new(480.0, 40.0), size);
    let at = cache.free_place(&doc, wanted, 8.0);
    let place = CanvasRect::from_min_size(at, size);
    let linear = CanvasRect::from_min_size(CanvasPoint::new(400.0, 40.0), size);
    assert!(!place.intersects(&linear), "{place:?}");
    assert!(!place.intersects(&cache.group("body").unwrap().rect));
}

#[test]
fn the_incremental_boxes_equal_fresh_ones_after_random_edits() {
    let synthetic = synthetic_graph(60, 2, 5);
    let (mut doc, _) = GraphDoc::new(synthetic.graph, synthetic.layout).unwrap();
    let catalog = synthetic.catalog;
    let names: Vec<NodeId> = doc
        .graph()
        .nodes
        .iter()
        .map(|node| node.id.clone())
        .collect();
    let groups = names
        .chunks(10)
        .enumerate()
        .map(|(index, members)| {
            let name = format!("g{index}");
            let mut group = NodeGroup::new(name.as_str(), name.as_str(), members.iter().cloned());
            group.collapsed = index % 2 == 0;
            group
        })
        .collect();
    set_groups(&mut doc, groups);
    let mut cache = synced_cache(&doc, &catalog);
    let mut limits = limits();
    limits.max_nodes = 200;
    let mut generator = Generator::new(77);
    let mut applied = 0;
    while applied < 300 {
        let Some((edit, _)) = random_edit(&doc, &catalog, &mut generator, &limits) else {
            continue;
        };
        doc.apply(&edit).unwrap();
        applied += 1;
        if applied % 7 == 0
            && let Some(group) = doc.groups().get(applied % doc.groups().len().max(1))
        {
            let (name, folded) = (group.id.clone(), group.collapsed);
            if let Some(edit) = doc.plan_collapse(&name, !folded).unwrap() {
                doc.apply(&edit).unwrap();
            }
        }
        if applied % 3 == 0 {
            cache.sync(&doc, &catalog);
        }
        if applied % 50 == 0 {
            cache.sync(&doc, &catalog);
            assert_same(&cache, &synced_cache(&doc, &catalog), &doc);
        }
    }
}

#[test]
fn moving_a_node_beside_a_box_computes_that_node_only() {
    let mut doc = sample_with_body();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let edit = doc
        .plan_set_param(&id("embedding_1"), "dim", Some(ParamValue::Int(64)))
        .unwrap();
    doc.apply(&edit).unwrap();
    cache.sync(&doc, &catalog);
    assert_same(&cache, &synced_cache(&doc, &catalog), &doc);
    let before = cache.recomputed_nodes();
    let edit = doc
        .plan_move(&[(id("input_ids_1"), point(-40.0, 40.0))])
        .unwrap();
    doc.apply(&edit).unwrap();
    cache.sync(&doc, &catalog);
    assert_eq!(cache.recomputed_nodes() - before, 1);
}
