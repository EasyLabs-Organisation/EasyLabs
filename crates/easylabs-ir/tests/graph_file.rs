//! Reading, writing and fingerprinting a graph file.

use easylabs_ir::{
    BlockId, Graph, GraphError, Node, NodeId, ParamValue, PortRef, ReadError, SCHEMA_VERSION,
};
use std::{collections::BTreeMap, fs};

const TWO_NODES: &str = r#"{
  "schema_version": 1,
  "name": "demo",
  "nodes": [
    { "id": "ids", "block": "std.input_ids" },
    {
      "id": "emb",
      "block": "std.embedding",
      "inputs": { "x": { "node": "ids", "port": "out" } },
      "params": { "vocab": 32, "scale": 0.5, "bias": true, "mode": "plain" }
    }
  ],
  "outputs": [ { "node": "emb", "port": "out" } ]
}"#;

fn two_nodes() -> Graph {
    Graph::from_json(TWO_NODES.as_bytes()).unwrap()
}

#[test]
fn a_graph_file_becomes_typed_values() {
    let graph = two_nodes();
    assert_eq!(graph.schema_version, SCHEMA_VERSION);
    assert_eq!(graph.name, "demo");
    assert_eq!(graph.nodes.len(), 2);
    assert_eq!(graph.nodes[0].id, NodeId::new("ids"));
    assert!(graph.nodes[0].inputs.is_empty());
    assert!(graph.nodes[0].params.is_empty());
    let embedding = &graph.nodes[1];
    assert_eq!(embedding.block, BlockId::new("std.embedding"));
    assert_eq!(
        embedding.inputs["x"],
        PortRef {
            node: NodeId::new("ids"),
            port: "out".into()
        }
    );
    assert_eq!(embedding.params["vocab"], ParamValue::Int(32));
    assert_eq!(embedding.params["scale"], ParamValue::Float(0.5));
    assert_eq!(embedding.params["bias"], ParamValue::Bool(true));
    assert_eq!(embedding.params["mode"], ParamValue::Text("plain".into()));
    assert_eq!(graph.outputs, [embedding_output()]);
}

fn embedding_output() -> PortRef {
    PortRef {
        node: NodeId::new("emb"),
        port: "out".into(),
    }
}

#[test]
fn an_unknown_field_is_refused_and_named() {
    for text in [
        r#"{"schema_version":1,"name":"n","nodes":[],"outputs":[],"extra":1}"#,
        r#"{"schema_version":1,"name":"n","nodes":[{"id":"a","block":"b","note":"x"}],"outputs":[]}"#,
        r#"{"schema_version":1,"name":"n","nodes":[],"outputs":[{"node":"a","port":"out","index":0}]}"#,
    ] {
        match Graph::from_json(text.as_bytes()) {
            Err(GraphError::Format { detail }) => {
                assert!(detail.contains("unknown field"), "{detail}");
            }
            other => panic!("expected a format error, got {other:?}"),
        }
    }
    let error =
        Graph::from_json(br#"{"schema_version":1,"name":"n","nodes":[],"outputs":[],"extra":1}"#)
            .unwrap_err();
    assert!(error.to_string().contains("`extra`"), "{error}");
    assert_eq!(error.code(), "EL-IR-101");
}

#[test]
fn a_missing_field_is_refused_and_named() {
    let error = Graph::from_json(br#"{"schema_version":1,"nodes":[],"outputs":[]}"#).unwrap_err();
    assert!(matches!(error, GraphError::Format { .. }));
    assert!(error.to_string().contains("`name`"), "{error}");
    let error = Graph::from_json(br#"{"name":"n","nodes":[],"outputs":[]}"#).unwrap_err();
    assert!(error.to_string().contains("`schema_version`"), "{error}");
}

#[test]
fn a_file_that_is_not_an_object_is_a_format_error() {
    for text in ["[]", "null", "3", "\"graph\""] {
        assert!(
            matches!(
                Graph::from_json(text.as_bytes()),
                Err(GraphError::Format { .. })
            ),
            "{text}"
        );
    }
}

#[test]
fn a_file_of_another_schema_version_is_refused_with_both_versions() {
    for found in [0_u64, 2, u64::MAX] {
        let text = format!(r#"{{"schema_version":{found},"name":"n","nodes":[],"outputs":[]}}"#);
        let error = Graph::from_json(text.as_bytes()).unwrap_err();
        assert_eq!(
            error,
            GraphError::UnsupportedSchemaVersion {
                found,
                supported: SCHEMA_VERSION
            }
        );
        assert_eq!(error.code(), "EL-IR-102");
    }
}

#[test]
fn the_rules_of_the_strict_reader_apply_and_keep_their_codes() {
    let error =
        Graph::from_json(br#"{"schema_version":1,"name":"n","name":"m","nodes":[],"outputs":[]}"#)
            .unwrap_err();
    assert_eq!(
        error,
        GraphError::Read(ReadError::DuplicateKey { key: "name".into() })
    );
    assert_eq!(error.code(), "EL-IR-002");
    let error = Graph::from_json(b"{").unwrap_err();
    assert_eq!(error.code(), "EL-IR-003");
}

#[test]
fn a_parameter_of_a_kind_that_is_not_offered_is_refused() {
    for value in ["null", "[1]", "{}", "18446744073709551615"] {
        let text = format!(
            r#"{{"schema_version":1,"name":"n","nodes":[{{"id":"a","block":"b","params":{{"p":{value}}}}}],"outputs":[]}}"#
        );
        assert!(
            matches!(
                Graph::from_json(text.as_bytes()),
                Err(GraphError::Format { .. })
            ),
            "{value}"
        );
    }
}

#[test]
fn a_whole_number_and_a_number_with_a_fraction_stay_apart() {
    let text = r#"{"schema_version":1,"name":"n","nodes":[{"id":"a","block":"b","params":{"i":-3,"f":3.0,"e":1e2}}],"outputs":[]}"#;
    let graph = Graph::from_json(text.as_bytes()).unwrap();
    let params = &graph.nodes[0].params;
    assert_eq!(params["i"], ParamValue::Int(-3));
    assert_eq!(params["f"], ParamValue::Float(3.0));
    assert_eq!(params["e"], ParamValue::Float(100.0));
    let again = Graph::from_json(&graph.to_json().unwrap()).unwrap();
    assert_eq!(again, graph);
}

#[test]
fn a_written_graph_reads_back_equal() {
    let graph = two_nodes();
    let bytes = graph.to_json().unwrap();
    assert_eq!(Graph::from_json(&bytes).unwrap(), graph);
    assert!(bytes.ends_with(b"}\n"));
}

#[test]
fn a_graph_is_loaded_from_a_file_and_a_missing_file_is_reported() {
    let dir = std::env::temp_dir().join(format!("easylabs-ir-graph-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("demo.json");
    fs::write(&path, TWO_NODES).unwrap();
    assert_eq!(Graph::load(&path).unwrap(), two_nodes());
    let error = Graph::load(&dir.join("missing.json")).unwrap_err();
    assert!(matches!(error, GraphError::Read(ReadError::File { .. })));
    assert_eq!(error.code(), "EL-IR-004");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn spacing_key_order_and_left_out_empty_maps_do_not_change_the_fingerprint() {
    let compact = r#"{"outputs":[{"port":"out","node":"emb"}],"nodes":[{"block":"std.input_ids","id":"ids","params":{},"inputs":{}},{"params":{"mode":"plain","bias":true,"scale":0.5,"vocab":32},"inputs":{"x":{"port":"out","node":"ids"}},"block":"std.embedding","id":"emb"}],"name":"demo","schema_version":1}"#;
    let other = Graph::from_json(compact.as_bytes()).unwrap();
    assert_eq!(other, two_nodes());
    let fingerprint = two_nodes().fingerprint().unwrap();
    assert_eq!(other.fingerprint().unwrap(), fingerprint);
    assert_eq!(fingerprint.len(), 64);
    assert!(
        fingerprint
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
}

#[test]
fn every_part_of_the_content_changes_the_fingerprint() {
    let base = two_nodes();
    let fingerprint = base.fingerprint().unwrap();
    let mut renamed = base.clone();
    renamed.name = "other".into();
    let mut other_param = base.clone();
    other_param.nodes[1]
        .params
        .insert("vocab".into(), ParamValue::Int(33));
    let mut float_for_int = base.clone();
    float_for_int.nodes[1]
        .params
        .insert("vocab".into(), ParamValue::Float(32.0));
    let mut other_port = base.clone();
    other_port.outputs[0].port = "logits".into();
    let mut other_block = base.clone();
    other_block.nodes[0].block = BlockId::new("std.other");
    for changed in [renamed, other_param, float_for_int, other_port, other_block] {
        assert_ne!(changed.fingerprint().unwrap(), fingerprint, "{changed:?}");
    }
}

#[test]
fn the_order_of_the_node_list_is_part_of_the_fingerprint() {
    let base = two_nodes();
    let mut swapped = base.clone();
    swapped.nodes.swap(0, 1);
    assert_ne!(swapped, base);
    assert_ne!(swapped.fingerprint().unwrap(), base.fingerprint().unwrap());
}

#[test]
fn a_parameter_that_is_not_finite_is_neither_written_nor_fingerprinted() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let graph = Graph {
            schema_version: SCHEMA_VERSION,
            name: "n".into(),
            nodes: vec![Node {
                id: NodeId::new("scale"),
                block: BlockId::new("std.scale"),
                inputs: BTreeMap::new(),
                params: BTreeMap::from([("factor".to_owned(), ParamValue::Float(value))]),
            }],
            outputs: Vec::new(),
        };
        let expected = GraphError::NonFiniteParam {
            node: NodeId::new("scale"),
            param: "factor".into(),
        };
        assert_eq!(graph.to_json().unwrap_err(), expected);
        assert_eq!(graph.fingerprint().unwrap_err(), expected);
        assert_eq!(expected.code(), "EL-IR-107");
    }
}

#[test]
fn a_graph_node_or_port_written_as_a_list_of_values_is_refused() {
    for (text, named) in [
        (r#"[1,"n",[],[]]"#, "the graph"),
        (
            r#"{"schema_version":1,"name":"n","nodes":[["a","b",{},{}]],"outputs":[]}"#,
            "node 0",
        ),
        (
            r#"{"schema_version":1,"name":"n","nodes":[{"id":"a","block":"b"},{"id":"c","block":"b","inputs":{"x":["a","out"]}}],"outputs":[]}"#,
            "input \"x\" of node 1",
        ),
        (
            r#"{"schema_version":1,"name":"n","nodes":[{"id":"a","block":"b"}],"outputs":[["a","out"]]}"#,
            "output 0",
        ),
    ] {
        match Graph::from_json(text.as_bytes()) {
            Err(GraphError::Format { detail }) => assert!(detail.contains(named), "{detail}"),
            other => panic!("expected a format error for {text}, got {other:?}"),
        }
    }
}
