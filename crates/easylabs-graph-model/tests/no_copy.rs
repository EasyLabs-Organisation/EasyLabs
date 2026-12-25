//! An edit and its undo on 4,096 nodes copy no graph.
//!
//! Checked through the copy counters of the `testing` feature, not through time: every
//! path of this crate that copies a whole graph or a node out of the document counts.

mod common;

use common::*;
use easylabs_graph_model::testing::{graph_copies, node_copies, synthetic_graph};
use easylabs_graph_model::{EditLabel, Entry, GraphDoc, History, WireEnd};
use easylabs_ir::{NodeId, ParamValue};
use std::collections::BTreeSet;

#[test]
fn edits_on_a_large_graph_copy_no_graph() {
    let synthetic = synthetic_graph(4096, 2, 11);
    let (mut doc, report) = GraphDoc::new(synthetic.graph, synthetic.layout).unwrap();
    assert!(report.unplaced.is_empty());
    let mut limits = limits();
    limits.max_nodes = 8192;
    let mut history = History::new(16);
    let middle = doc.graph().nodes[2048].id.clone();
    let last = doc.graph().nodes[4095].id.clone();

    let graphs_before = graph_copies();
    let nodes_before = node_copies();
    let edits = vec![
        doc.plan_set_param(&middle, "scale", Some(ParamValue::Float(0.5)))
            .unwrap(),
        doc.plan_move(&[(middle.clone(), point(1.0, 2.0))]).unwrap(),
        doc.plan_remove(&BTreeSet::from([middle.clone()])).unwrap(),
        doc.plan_connect(
            easylabs_ir::PortRef {
                node: doc.graph().nodes[0].id.clone(),
                port: "out".to_owned(),
            },
            WireEnd::Input {
                node: last.clone(),
                input: "in0".to_owned(),
            },
        )
        .unwrap(),
        doc.plan_rename(&middle, &NodeId::new("renamed"), &limits)
            .unwrap(),
    ];
    let start = snapshot(&doc);
    for edit in edits {
        let entry = Entry {
            edit,
            label: EditLabel::Connect,
            merge: None,
        };
        history.commit(&mut doc, entry).unwrap();
        history.undo(&mut doc).unwrap();
    }
    assert_eq!(graph_copies(), graphs_before, "no whole graph was copied");
    assert_eq!(
        node_copies() - nodes_before,
        1,
        "only the removed node was copied, into its edit"
    );
    assert_eq!(snapshot(&doc), start);
}
