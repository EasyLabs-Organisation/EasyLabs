//! Reading the three file formats of the earlier application.

use easylabs_ir::{
    BlockId, Graph, Hardware, ImportError, NodeId, ParamValue, PortRef, SCHEMA_VERSION,
    SafetyProfile, import_legacy, order, parse,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn sample(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/legacy")
        .join(name);
    parse(&fs::read(path).unwrap()).unwrap()
}

fn port(node: &str, port: &str) -> PortRef {
    PortRef {
        node: NodeId::new(node),
        port: port.into(),
    }
}

fn ids(nodes: &[NodeId]) -> Vec<&str> {
    nodes.iter().map(NodeId::as_str).collect()
}

fn blocks(graph: &Graph) -> Vec<&str> {
    graph.nodes.iter().map(|node| node.block.as_str()).collect()
}

/// Checks what every imported graph has to hold: the current version, a structure that
/// `order` accepts under the standard profile, and a form that survives writing and reading.
fn run_order(graph: &Graph) -> Vec<NodeId> {
    assert_eq!(graph.schema_version, SCHEMA_VERSION);
    let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
    let order = order(graph, &limits.graph).unwrap();
    assert_eq!(Graph::from_json(&graph.to_json().unwrap()).unwrap(), *graph);
    order
}

#[test]
fn every_sample_file_is_imported() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/legacy");
    let mut count = 0;
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let graph = import_legacy(&parse(&fs::read(&path).unwrap()).unwrap())
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            run_order(&graph);
            count += 1;
        }
    }
    assert_eq!(count, 8);
}

#[test]
fn a_platform_project_becomes_a_graph_with_the_model_as_a_node() {
    let graph = import_legacy(&sample("platform_text.json")).unwrap();
    assert_eq!(graph.name, "Plattform: erster lokaler Modelllauf");
    assert_eq!(ids(&run_order(&graph)), ["text", "modell", "antwort"]);
    assert_eq!(
        blocks(&graph),
        ["legacy.input", "legacy.model", "legacy.output"]
    );

    let input = &graph.nodes[0];
    assert_eq!(input.params["data_type"], ParamValue::Text("text".into()));
    assert_eq!(
        input.params["value"],
        ParamValue::Text("Wie viele Tage hat eine Woche? Antworte kurz.".into())
    );
    let model = &graph.nodes[1];
    assert_eq!(
        model.params["model"],
        ParamValue::Text("qwen35_text".into())
    );
    assert_eq!(model.inputs["prompt"], port("text", "out"));
    let output = &graph.nodes[2];
    assert_eq!(output.inputs["in"], port("modell", "answer"));
    assert_eq!(graph.outputs, [port("antwort", "out")]);
}

#[test]
fn a_platform_project_keeps_every_edge_and_asset() {
    let graph = import_legacy(&sample("platform_vision.json")).unwrap();
    assert_eq!(graph.nodes.len(), 4);
    let model = &graph.nodes[1];
    assert_eq!(model.inputs["prompt"], port("text", "out"));
    assert_eq!(model.inputs["frame"], port("bild", "out"));
    let image = &graph.nodes[3];
    assert_eq!(image.params["data_type"], ParamValue::Text("image".into()));
    assert_eq!(image.params["asset"], ParamValue::Text("rot_test".into()));
    assert!(!image.params.contains_key("value"));
}

#[test]
fn an_architecture_file_becomes_a_chain_from_the_token_input() {
    let graph = import_legacy(&sample("architecture_transformer.json")).unwrap();
    assert_eq!(graph.name, "Kleiner Transformer von Grund auf");
    assert_eq!(
        ids(&run_order(&graph)),
        [
            "tokens", "layer_01", "layer_02", "layer_03", "layer_04", "layer_05", "layer_06"
        ]
    );
    assert_eq!(
        blocks(&graph),
        [
            "std.input_ids",
            "std.embedding",
            "std.position",
            "std.attention",
            "std.ffn",
            "std.rmsnorm",
            "std.head"
        ]
    );
    for (position, node) in graph.nodes.iter().enumerate().skip(1) {
        assert_eq!(node.inputs.len(), 1);
        assert_eq!(
            node.inputs["x"],
            port(graph.nodes[position - 1].id.as_str(), "out")
        );
    }
    assert_eq!(graph.nodes[0].params["vocab"], ParamValue::Int(16));
    assert_eq!(graph.nodes[0].params["context"], ParamValue::Int(16));
    assert_eq!(graph.nodes[1].params["width"], ParamValue::Int(48));
    assert_eq!(graph.nodes[1].params["vocab"], ParamValue::Int(16));
    assert_eq!(graph.nodes[2].params["context"], ParamValue::Int(16));
    assert_eq!(graph.nodes[3].params["heads"], ParamValue::Int(4));
    assert_eq!(graph.nodes[4].params["ratio"], ParamValue::Int(2));
    assert!(graph.nodes[5].params.is_empty());
    assert_eq!(graph.nodes[6].params["vocab"], ParamValue::Int(16));
    assert_eq!(graph.outputs, [port("layer_06", "out")]);
}

#[test]
fn layers_without_a_standard_block_keep_their_name_and_options() {
    let gru = import_legacy(&sample("architecture_gru.json")).unwrap();
    assert_eq!(gru.nodes[2].block, BlockId::new("legacy.gru"));
    assert_eq!(gru.nodes[2].params["layers"], ParamValue::Int(1));

    let custom = import_legacy(&sample("architecture_custom_activation.json")).unwrap();
    assert_eq!(
        custom.nodes[6].block,
        BlockId::new("legacy.custom_activation")
    );
    assert_eq!(
        custom.nodes[6].params["expression"],
        ParamValue::Text("x + 0.2*tanh(x)".into())
    );
}

#[test]
fn a_tensor_graph_keeps_its_wiring() {
    let graph = import_legacy(&sample("tensor_graph_causal.json")).unwrap();
    assert_eq!(
        ids(&run_order(&graph)),
        [
            "ids",
            "emb",
            "positions",
            "attn",
            "res1",
            "ff",
            "res2",
            "head"
        ]
    );
    let node = |id: &str| {
        graph
            .nodes
            .iter()
            .find(|node| node.id.as_str() == id)
            .unwrap()
    };
    assert_eq!(node("res1").block, BlockId::new("std.add"));
    assert_eq!(node("res1").inputs["a"], port("positions", "out"));
    assert_eq!(node("res1").inputs["b"], port("attn", "out"));
    assert_eq!(node("res2").inputs["a"], port("res1", "out"));
    assert_eq!(node("res2").inputs["b"], port("ff", "out"));
    assert_eq!(node("emb").params["vocab"], ParamValue::Int(259));
    assert_eq!(node("positions").params["context"], ParamValue::Int(32));
    assert_eq!(graph.outputs, [port("head", "out")]);
}

#[test]
fn the_tensor_graph_of_the_old_tests_is_imported() {
    let graph = import_legacy(&sample("tensor_graph_embedding_head.json")).unwrap();
    assert_eq!(ids(&run_order(&graph)), ["tokens", "layer_01", "layer_02"]);
    assert_eq!(
        blocks(&graph),
        ["std.input_ids", "std.embedding", "std.head"]
    );
    assert_eq!(graph.nodes[1].params["width"], ParamValue::Int(8));
}

#[test]
fn importing_twice_gives_the_same_fingerprint() {
    let first = import_legacy(&sample("tensor_graph_causal.json")).unwrap();
    let second = import_legacy(&sample("tensor_graph_causal.json")).unwrap();
    assert_eq!(first.fingerprint().unwrap(), second.fingerprint().unwrap());
}

#[test]
fn a_file_of_no_known_format_is_refused() {
    for (file, found) in [
        (
            json!({"schema": "easy-labs-tensor-graph-v2"}),
            Some("easy-labs-tensor-graph-v2"),
        ),
        (json!({"name": "Qwen", "nodes": [], "edges": []}), None),
        (json!({"schema": 1}), None),
        (json!([]), None),
    ] {
        let error = import_legacy(&file).unwrap_err();
        assert_eq!(
            error,
            ImportError::UnknownFormat {
                found: found.map(str::to_owned)
            }
        );
        assert_eq!(error.code(), "EL-IR-241");
    }
    let error = import_legacy(&json!({"schema": "x"})).unwrap_err();
    for known in [
        "ai-studio-project-v1",
        "easy-labs-tensor-graph-v1",
        "studio-architecture-a01",
    ] {
        assert!(error.to_string().contains(known), "{error}");
    }
}

#[test]
fn a_damaged_file_of_a_known_format_is_refused_with_the_format() {
    let mut extra = sample("tensor_graph_causal.json");
    extra["nodes"][1]["weights"] = json!([1, 2, 3]);
    let mut missing = sample("architecture_gru.json");
    missing.as_object_mut().unwrap().remove("layers");
    let mut mistyped = sample("platform_text.json");
    mistyped["edges"] = json!("none");
    let mut positional = sample("platform_text.json");
    positional["edges"][0] = json!(["text", "out", "modell", "prompt"]);
    let mut nested = sample("tensor_graph_causal.json");
    nested["nodes"][1]["options"]["width"] = json!({"value": 16});
    for (file, format) in [
        (extra, "easy-labs-tensor-graph-v1"),
        (missing, "studio-architecture-a01"),
        (mistyped, "ai-studio-project-v1"),
        (positional, "ai-studio-project-v1"),
        (nested, "easy-labs-tensor-graph-v1"),
    ] {
        let error = import_legacy(&file).unwrap_err();
        assert!(
            matches!(&error, ImportError::Malformed { format: found, .. } if *found == format),
            "{error:?}"
        );
        assert_eq!(error.code(), "EL-IR-242");
    }
}

#[test]
fn an_operator_without_a_counterpart_is_refused_with_its_node() {
    let mut graph = sample("tensor_graph_causal.json");
    graph["nodes"][3]["op"] = "rotary".into();
    let error = import_legacy(&graph).unwrap_err();
    assert_eq!(
        error,
        ImportError::UnsupportedOperator {
            node: "attn".into(),
            operator: "rotary".into()
        }
    );
    assert_eq!(error.code(), "EL-IR-243");

    let mut draft = sample("architecture_gru.json");
    draft["layers"][1]["type"] = "lstm".into();
    let error = import_legacy(&draft).unwrap_err();
    assert_eq!(
        error,
        ImportError::UnsupportedOperator {
            node: "layer_02".into(),
            operator: "lstm".into()
        }
    );
}

#[test]
fn a_module_node_is_refused_with_its_node() {
    let mut project = sample("platform_text.json");
    project["nodes"][1] = json!({
        "id": "modell", "kind": "module",
        "inputs": {"prompt": "text"}, "outputs": {"answer": "text"}, "code": "return prompt"
    });
    let error = import_legacy(&project).unwrap_err();
    assert_eq!(
        error,
        ImportError::UnsupportedNode {
            node: "modell".into(),
            kind: "module".into()
        }
    );
    assert_eq!(error.code(), "EL-IR-244");
}

#[test]
fn broken_wiring_is_refused_with_the_node() {
    let mut twice = sample("tensor_graph_causal.json");
    twice["nodes"][2]["id"] = "emb".into();
    assert_eq!(
        import_legacy(&twice).unwrap_err(),
        ImportError::DuplicateNode { node: "emb".into() }
    );

    let mut dangling = sample("tensor_graph_causal.json");
    dangling["nodes"][1]["inputs"] = json!(["nowhere"]);
    let error = import_legacy(&dangling).unwrap_err();
    assert_eq!(
        error,
        ImportError::UnknownNode {
            node: "emb".into(),
            target: "nowhere".into()
        }
    );
    assert_eq!(error.code(), "EL-IR-246");

    let mut output = sample("tensor_graph_causal.json");
    output["output"] = "nowhere".into();
    assert_eq!(
        import_legacy(&output).unwrap_err(),
        ImportError::UnknownNode {
            node: "output".into(),
            target: "nowhere".into()
        }
    );

    let mut arity = sample("tensor_graph_causal.json");
    arity["nodes"][4]["inputs"] = json!(["positions"]);
    let error = import_legacy(&arity).unwrap_err();
    assert_eq!(
        error,
        ImportError::WrongInputCount {
            node: "res1".into(),
            operator: "add".into(),
            expected: 2,
            found: 1
        }
    );
    assert_eq!(error.code(), "EL-IR-248");

    let mut taken = sample("platform_vision.json");
    taken["edges"][2]["in"] = "prompt".into();
    let error = import_legacy(&taken).unwrap_err();
    assert_eq!(
        error,
        ImportError::InputTaken {
            node: "modell".into(),
            input: "prompt".into()
        }
    );
    assert_eq!(error.code(), "EL-IR-247");

    let mut edge = sample("platform_text.json");
    edge["edges"][0]["from"] = "nowhere".into();
    assert_eq!(
        import_legacy(&edge).unwrap_err(),
        ImportError::UnknownNode {
            node: "modell".into(),
            target: "nowhere".into()
        }
    );
}

#[test]
fn names_the_new_format_does_not_allow_are_rewritten() {
    let mut graph = sample("tensor_graph_embedding_head.json");
    graph["nodes"][1]["id"] = "1st-layer".into();
    graph["nodes"][2]["inputs"] = json!(["1st-layer"]);
    let imported = import_legacy(&graph).unwrap();
    assert_eq!(
        ids(&run_order(&imported)),
        ["tokens", "_1st-layer", "layer_02"]
    );
    assert_eq!(imported.nodes[2].inputs["x"], port("_1st-layer", "out"));
}

#[test]
fn a_rewritten_name_that_meets_an_existing_one_is_refused() {
    let mut graph = sample("tensor_graph_embedding_head.json");
    graph["nodes"][1]["id"] = "-a".into();
    graph["nodes"][2]["id"] = "_-a".into();
    graph["nodes"][2]["inputs"] = json!(["-a"]);
    graph["output"] = "_-a".into();
    assert_eq!(
        import_legacy(&graph).unwrap_err(),
        ImportError::DuplicateNode { node: "_-a".into() }
    );
}

#[test]
fn a_name_that_cannot_be_rewritten_is_refused() {
    for id in ["", "zwei worte", "größe"] {
        let mut graph = sample("tensor_graph_embedding_head.json");
        graph["nodes"][1]["id"] = id.into();
        let error = import_legacy(&graph).unwrap_err();
        assert!(
            matches!(&error, ImportError::InvalidName { name, .. } if name == id),
            "{error:?}"
        );
        assert_eq!(error.code(), "EL-IR-245");
    }
}
