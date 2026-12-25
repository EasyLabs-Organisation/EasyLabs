//! A geometry cache that is synced with another document at the same revision builds the
//! geometry of that document instead of keeping the one before.

mod common;

use common::space::*;
use common::*;
use easylabs_ir::NodeId;

#[test]
fn syncing_with_another_document_at_the_same_revision_builds_its_geometry() {
    let first = sample_doc();
    let mut cache = synced_cache(&first, &catalog());
    let graph = sample_graph();
    let mut layout = layout_for(&graph);
    let moved = NodeId::new("linear_1");
    layout.positions.insert(moved.clone(), [1000.0, 600.0]);
    let (second, _) = easylabs_graph_model::GraphDoc::new(graph, layout).expect("valid");
    assert_eq!(first.revision(), second.revision());

    cache.sync(&second, &catalog());

    let fresh = synced_cache(&second, &catalog());
    assert_eq!(
        cache.node(&moved).map(|geometry| geometry.rect),
        fresh.node(&moved).map(|geometry| geometry.rect)
    );
}
