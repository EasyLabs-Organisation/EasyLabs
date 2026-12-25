//! The shapes and problems of one document are never shown as current for another one, even
//! when both are at the same revision (every new document starts at revision 0).

mod common;

use common::editor::*;
use common::*;
use easylabs_graph_model::describe_node;
use easylabs_ir::NodeId;

#[test]
fn annotations_of_one_document_are_stale_for_another_at_the_same_revision() {
    let checked = sample_doc();
    let mut graph = sample_graph();
    graph.name = "another".to_owned();
    let other = doc_of(graph);
    assert_eq!(checked.revision(), other.revision());

    let annotations = annotated(checked.stamp());
    assert!(annotations.is_current(&checked));
    assert!(!annotations.is_current(&other));
    let description = describe_node(
        &other,
        &catalog(),
        Some(&annotations),
        &NodeId::new("linear_1"),
        false,
    )
    .expect("the node is there");
    assert!(
        description
            .details
            .iter()
            .any(|detail| detail.key == "graph.annotations.stale"),
        "{description:?}"
    );
}

#[test]
fn a_copy_of_a_document_shares_its_identity_and_a_new_one_does_not() {
    let doc = sample_doc();
    let copy = doc.clone();
    assert_eq!(doc.id(), copy.id());
    assert_eq!(doc.stamp(), copy.stamp());
    let (graph, layout) = copy.into_parts();
    let (reopened, _) = easylabs_graph_model::GraphDoc::new(graph, layout).expect("valid");
    assert_ne!(doc.id(), reopened.id());
    assert_ne!(doc.stamp(), reopened.stamp());
}
