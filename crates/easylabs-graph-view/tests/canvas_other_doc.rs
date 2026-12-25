//! A canvas that is handed another document with the same name, at the same revision, shows
//! that document: nothing it kept for the one before (names for screen readers, measured
//! sizes) is taken for the new one.

mod common;

use common::{App, harness, sample_graph, sample_layout};
use easylabs_graph_model::GraphDoc;
use easylabs_ir::{BlockId, ParamValue};
use egui_kittest::kittest::Queryable;

fn has_label(harness: &egui_kittest::Harness<'_, App>, name: &str) -> bool {
    harness.query_by_label(name).is_some()
}

#[test]
fn another_document_with_the_same_name_is_described_anew() {
    let mut harness = harness(App::new());
    harness.run();
    assert!(has_label(&harness, "relu_1 \u{2013} ReLU"));

    // Another document of the same name: relu_1 is a linear layer there.
    let mut graph = sample_graph();
    let relu = graph
        .nodes
        .iter_mut()
        .find(|node| node.id.as_str() == "relu_1")
        .expect("in the sample");
    relu.block = BlockId::new("std.linear");
    relu.params.insert("dim".to_owned(), ParamValue::Int(8));
    let (other, _) = GraphDoc::new(graph, sample_layout()).expect("valid");
    let fresh = App::with_doc(other);
    assert_eq!(fresh.doc.revision(), harness.state().doc.revision());
    {
        let app = harness.state_mut();
        app.doc = fresh.doc;
        app.cache = fresh.cache;
    }
    harness.run();

    assert!(has_label(&harness, "relu_1 \u{2013} Linear"));
    assert!(!has_label(&harness, "relu_1 \u{2013} ReLU"));
}
