//! A finished arrangement is put in place only into the document it was made from: another
//! document at the same revision (every new document starts at revision 0) stays as it is.

mod common;

use common::{App, harness, sample_doc};
use easylabs_graph_model::GraphDoc;
use easylabs_graph_model::testing::{GraphShape, shaped_graph};
use easylabs_graph_view::{FlowDirection, LayoutJob};

#[test]
fn an_arrangement_is_not_installed_into_another_document_at_the_same_revision() {
    let synthetic = shaped_graph(GraphShape::Dense, 40, 3);
    let (arranged, _) = GraphDoc::new(synthetic.graph, synthetic.layout).expect("valid");
    let mut app = App::with_doc(arranged);
    app.catalog = synthetic.catalog;
    app.limits.max_nodes = 80;
    let mut shown = harness(app);
    shown.run();
    let app = shown.state();
    let job = LayoutJob::arrange(
        &app.doc,
        &app.catalog,
        &app.config,
        &app.cache,
        FlowDirection::LeftToRight,
    );
    let prepared = std::thread::spawn(move || job.run())
        .join()
        .expect("the worker finishes")
        .expect("the job runs");
    assert!(
        !prepared.changes_nothing(),
        "the grid is not the arrangement"
    );

    // Meanwhile another document was opened: it is at revision 0 as well.
    let mut other = sample_doc();
    let mut other_cache = app.cache.empty_like();
    assert_eq!(other.revision(), app.doc.revision());
    let before = other.graph().clone();
    let before_layout = other.layout().clone();

    assert!(prepared.install(&mut other, &mut other_cache).is_none());
    assert_eq!(other.graph(), &before);
    assert_eq!(other.layout(), &before_layout);
}

#[test]
fn an_arrangement_is_still_installed_into_a_copy_of_its_document() {
    let synthetic = shaped_graph(GraphShape::Dense, 40, 3);
    let (arranged, _) = GraphDoc::new(synthetic.graph, synthetic.layout).expect("valid");
    let mut app = App::with_doc(arranged);
    app.catalog = synthetic.catalog;
    app.limits.max_nodes = 80;
    let mut shown = harness(app);
    shown.run();
    let app = shown.state_mut();
    let job = LayoutJob::arrange(
        &app.doc,
        &app.catalog,
        &app.config,
        &app.cache,
        FlowDirection::LeftToRight,
    );
    let prepared = job.run().expect("the job runs");
    let mut copy = app.doc.clone();
    let mut cache = app.cache.clone();
    assert!(prepared.install(&mut copy, &mut cache).is_some());
}
