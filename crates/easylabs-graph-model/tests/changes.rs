//! What changed since a revision, for drawing layers with their own caches, and the
//! description of a port read through the geometry cache.

mod common;

use common::*;
use easylabs_api::Generator;
use easylabs_graph_model::testing::{random_edit, synthetic_graph};
use easylabs_graph_model::{
    DEFAULT_CELL, Entry, GeometryCache, History, NodeMetrics, PortAddr, describe_port,
    describe_port_in, ports_of_node,
};
use easylabs_ir::NodeId;
use std::collections::BTreeSet;

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

fn metrics() -> NodeMetrics {
    NodeMetrics {
        header_height: 28.0,
        row_height: 28.0,
        min_width: 160.0,
        port_radius: 6.0,
        port_hit_radius: 14.0,
    }
}

#[test]
fn nothing_changed_since_the_current_revision() {
    let doc = sample_doc();
    let changes = doc.changes_since(doc.revision());
    assert!(changes.is_empty(), "{changes:?}");
}

#[test]
fn a_move_changes_only_the_moved_node() {
    let mut doc = sample_doc();
    let before = doc.revision();
    let edit = doc
        .plan_move(&[(id("linear_1"), point(400.0, 80.0))])
        .unwrap();
    doc.apply(&edit).unwrap();
    let changes = doc.changes_since(before);
    assert_eq!(changes.nodes, vec![id("linear_1")]);
    assert!(
        changes.edited.is_empty(),
        "a move edits nothing but the place: {changes:?}"
    );
    assert!(!changes.structure && !changes.wiring && !changes.groups);
    assert!(doc.changes_since(doc.revision()).is_empty());
}

#[test]
fn a_wire_changes_the_wiring_and_its_target() {
    let mut doc = sample_doc();
    let before = doc.revision();
    let to = easylabs_graph_model::WireEnd::Input {
        node: id("linear_1"),
        input: "x".to_owned(),
    };
    let edit = doc.plan_connect(port("input_ids_1", "out"), to).unwrap();
    doc.apply(&edit).unwrap();
    let changes = doc.changes_since(before);
    assert!(changes.wiring && !changes.structure);
    assert!(changes.nodes.contains(&id("linear_1")), "{changes:?}");
    assert!(changes.edited.contains(&id("linear_1")), "{changes:?}");
}

#[test]
fn removing_a_node_changes_the_structure() {
    let mut doc = sample_doc();
    let before = doc.revision();
    let edit = doc.plan_remove(&BTreeSet::from([id("linear_1")])).unwrap();
    doc.apply(&edit).unwrap();
    assert!(doc.changes_since(before).structure);
}

#[test]
fn a_revision_the_document_never_had_counts_as_everything_changed() {
    let doc = sample_doc();
    let changes = doc.changes_since(doc.revision() + 5);
    assert!(changes.structure && changes.wiring && changes.groups && changes.anchor);
    assert_eq!(changes.nodes.len(), doc.graph().nodes.len());
    assert_eq!(changes.edited, changes.nodes);
}

/// Every port of a randomly edited graph is described the same way, whether the readers of
/// an output are counted in the graph or through the geometry cache.
#[test]
fn a_port_read_through_the_cache_is_described_as_in_the_graph() {
    let synthetic = synthetic_graph(60, 3, 11);
    let (mut doc, _) = easylabs_graph_model::GraphDoc::new(synthetic.graph, synthetic.layout)
        .expect("a valid synthetic graph");
    let catalog = synthetic.catalog;
    let mut history = History::new(1000);
    let mut generator = Generator::new(5);
    let mut limits = limits();
    limits.max_nodes = 400;
    let mut cache = GeometryCache::new(metrics(), DEFAULT_CELL);
    for step in 0..120 {
        if let Some((edit, label)) = random_edit(&doc, &catalog, &mut generator, &limits) {
            let entry = Entry {
                edit,
                label,
                merge: None,
            };
            history.commit(&mut doc, entry).unwrap();
        }
        if step % 20 != 0 {
            continue;
        }
        cache.sync(&doc, &catalog);
        let mut ports = 0;
        for node in &doc.graph().nodes {
            for port in ports_of_node(&doc, &catalog, &node.id) {
                let PortAddr::Output { .. } = port else {
                    continue;
                };
                let direct = describe_port(&doc, &catalog, None, &port);
                let cached = describe_port_in(&doc, &catalog, None, &cache, &port);
                assert_eq!(direct, cached, "step {step}, {port:?}");
                ports += 1;
            }
        }
        assert!(ports > 0);
    }
}

/// After random edits the nodes whose content changed are among the changed nodes, and a
/// node moved since is changed but not edited.
#[test]
fn edited_nodes_are_changed_nodes_and_a_move_edits_none() {
    let synthetic = synthetic_graph(40, 3, 17);
    let (mut doc, _) = easylabs_graph_model::GraphDoc::new(synthetic.graph, synthetic.layout)
        .expect("a valid synthetic graph");
    let catalog = synthetic.catalog;
    let mut generator = Generator::new(9);
    let limits = limits();
    let start = doc.revision();
    for _ in 0..60 {
        if let Some((edit, _)) = random_edit(&doc, &catalog, &mut generator, &limits) {
            doc.apply(&edit).unwrap();
        }
    }
    let changes = doc.changes_since(start);
    for node in &changes.edited {
        assert!(
            changes.nodes.contains(node),
            "{node} edited but not changed"
        );
    }
    let moved = doc.graph().nodes[0].id.clone();
    let at = doc.position(&moved).unwrap();
    let before = doc.revision();
    let edit = doc
        .plan_move(&[(moved.clone(), point(at.x + 48.0, at.y))])
        .unwrap();
    doc.apply(&edit).unwrap();
    let changes = doc.changes_since(before);
    assert_eq!(changes.nodes, vec![moved]);
    assert!(changes.edited.is_empty(), "{changes:?}");
}
