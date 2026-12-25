//! The layout side file `graphs/<name>.layout.json`.

mod common;

use common::*;
use easylabs_graph_model::{
    FlowDirection, GraphDoc, GraphLayout, LAYOUT_SCHEMA_VERSION, LayoutError, NodeGroup, SavedView,
};
use easylabs_ir::NodeId;

#[test]
fn a_layout_survives_writing_and_reading() {
    let mut layout = layout_for(&sample_graph());
    layout.output_anchor = Some([800.0, 40.5]);
    layout.view = Some(SavedView {
        center: [10.0, -20.0],
        zoom: 0.75,
    });
    let bytes = layout.to_json().unwrap();
    assert_eq!(bytes.last(), Some(&b'\n'));
    assert_eq!(GraphLayout::from_json(&bytes).unwrap(), layout);
}

#[test]
fn optional_parts_may_be_left_out() {
    let layout = GraphLayout::from_json(br#"{"schema_version": 1}"#).unwrap();
    assert_eq!(layout, GraphLayout::empty());
    assert_eq!(layout.schema_version, LAYOUT_SCHEMA_VERSION);
}

#[test]
fn unknown_fields_are_refused() {
    for text in [
        r#"{"schema_version": 1, "colour": "red"}"#,
        r#"{"schema_version": 1, "view": {"center": [0, 0], "zoom": 1, "tilt": 3}}"#,
    ] {
        let error = GraphLayout::from_json(text.as_bytes()).unwrap_err();
        assert!(
            matches!(error, LayoutError::Format { .. }),
            "{text}: {error:?}"
        );
        assert_eq!(error.code(), "EL-GRAPH-101");
    }
}

#[test]
fn structures_written_as_lists_are_refused() {
    for text in [
        r#"[1, {}, null, null]"#,
        r#"{"schema_version": 1, "view": [[0, 0], 1]}"#,
    ] {
        let error = GraphLayout::from_json(text.as_bytes()).unwrap_err();
        assert_eq!(error.code(), "EL-GRAPH-101", "{text}");
    }
}

#[test]
fn another_schema_version_is_refused() {
    for found in [0, 3] {
        let text = format!(r#"{{"schema_version": {found}}}"#);
        let error = GraphLayout::from_json(text.as_bytes()).unwrap_err();
        assert_eq!(
            error,
            LayoutError::UnsupportedSchemaVersion {
                found,
                supported: 2
            }
        );
        assert_eq!(error.code(), "EL-GRAPH-102");
    }
}

#[test]
fn a_file_of_version_1_is_read_as_version_2() {
    let text = br#"{"schema_version": 1, "positions": {"a": [1, 2]}, "output_anchor": [5, 6]}"#;
    let layout = GraphLayout::from_json(text).unwrap();
    assert_eq!(layout.schema_version, 2);
    assert_eq!(layout.positions[&NodeId::new("a")], [1.0, 2.0]);
    assert!(layout.groups.is_empty());
    assert_eq!(layout.flow, FlowDirection::LeftToRight);
    let written = String::from_utf8(layout.to_json().unwrap()).unwrap();
    assert!(written.contains("\"schema_version\": 2"), "{written}");
    assert!(
        !written.contains("groups"),
        "empty parts are left out: {written}"
    );
    assert_eq!(GraphLayout::from_json(written.as_bytes()).unwrap(), layout);
}

#[test]
fn a_file_of_version_1_may_not_hold_parts_of_version_2() {
    for text in [
        r#"{"schema_version": 1, "groups": []}"#,
        r#"{"schema_version": 1, "flow": "top_to_bottom"}"#,
        r#"{"schema_version": 1, "other_flows": {}}"#,
    ] {
        let error = GraphLayout::from_json(text.as_bytes()).unwrap_err();
        assert_eq!(error.code(), "EL-GRAPH-101", "{text}");
    }
}

#[test]
fn groups_survive_writing_and_reading() {
    let mut layout = layout_for(&sample_graph());
    let mut outer = NodeGroup::new("body", "Body", [NodeId::new("embedding_1")]);
    outer.note = Some("2 layers".to_owned());
    let mut inner = NodeGroup::new("head", "Head", [NodeId::new("linear_1")]);
    inner.parent = Some("body".to_owned());
    inner.collapsed = true;
    layout.groups = vec![outer, inner];
    let bytes = layout.to_json().unwrap();
    assert_eq!(GraphLayout::from_json(&bytes).unwrap(), layout);
}

#[test]
fn broken_groups_in_a_file_are_refused() {
    for text in [
        r#"{"schema_version": 2, "groups": [{"id": "a", "title": "A", "members": []}]}"#,
        r#"{"schema_version": 2, "groups": [{"id": "a", "title": "A", "members": ["n"], "parent": "a"}]}"#,
        r#"{"schema_version": 2, "groups": [{"id": "a", "title": "A", "members": ["n"]}, {"id": "b", "title": "B", "members": ["n"]}]}"#,
    ] {
        let error = GraphLayout::from_json(text.as_bytes()).unwrap_err();
        assert!(
            matches!(error, LayoutError::InvalidGroups { .. }),
            "{text}: {error:?}"
        );
        assert_eq!(error.code(), "EL-GRAPH-104");
    }
    let text = br#"{"schema_version": 2, "groups": [{"id": "a", "title": "A", "colour": 1}]}"#;
    assert_eq!(
        GraphLayout::from_json(text).unwrap_err().code(),
        "EL-GRAPH-101"
    );
}

#[test]
fn the_places_of_the_current_direction_are_not_stored_twice() {
    let text =
        br#"{"schema_version": 2, "flow": "top_to_bottom", "other_flows": {"top_to_bottom": {}}}"#;
    assert_eq!(
        GraphLayout::from_json(text).unwrap_err().code(),
        "EL-GRAPH-101"
    );
    let text = br#"{"schema_version": 2, "other_flows": {"top_to_bottom": {"positions": {"a": [1e40, 0]}}}}"#;
    assert_eq!(
        GraphLayout::from_json(text).unwrap_err().code(),
        "EL-GRAPH-103"
    );
}

#[test]
fn reading_passes_on_the_code_of_the_strict_reader() {
    let error =
        GraphLayout::from_json(br#"{"schema_version": 1, "schema_version": 1}"#).unwrap_err();
    assert_eq!(error.code(), "EL-IR-002");
}

#[test]
fn numbers_that_do_not_fit_are_refused() {
    let text = br#"{"schema_version": 1, "positions": {"a": [1e40, 0]}}"#;
    let error = GraphLayout::from_json(text).unwrap_err();
    assert!(matches!(error, LayoutError::NotFinite { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-GRAPH-103");
    let text = br#"{"schema_version": 1, "view": {"center": [0, 0], "zoom": 0}}"#;
    assert_eq!(
        GraphLayout::from_json(text).unwrap_err().code(),
        "EL-GRAPH-103"
    );
}

#[test]
fn a_position_that_is_not_finite_is_not_written() {
    let mut layout = GraphLayout::empty();
    layout.positions.insert(NodeId::new("a"), [f32::NAN, 0.0]);
    assert_eq!(layout.to_json().unwrap_err().code(), "EL-GRAPH-103");
}

#[test]
fn positions_of_missing_nodes_are_dropped_and_reported() {
    let graph = sample_graph();
    let mut layout = layout_for(&graph);
    layout.positions.remove(&NodeId::new("linear_1"));
    layout.positions.insert(NodeId::new("gone_1"), [1.0, 1.0]);
    layout.positions.insert(NodeId::new("gone_2"), [2.0, 2.0]);
    let (doc, report) = GraphDoc::new(graph, layout).unwrap();
    assert_eq!(
        report.dropped,
        vec![NodeId::new("gone_1"), NodeId::new("gone_2")]
    );
    assert_eq!(report.unplaced, vec![NodeId::new("linear_1")]);
    assert_eq!(doc.layout().positions.len(), 2);
    assert!(doc.position(&NodeId::new("gone_1")).is_none());
}
