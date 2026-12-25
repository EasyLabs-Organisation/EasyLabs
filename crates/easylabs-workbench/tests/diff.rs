//! What differs between two recipes and between two graphs.

mod forms_support;

use easylabs_ir::{BlockId, DeviceChoice, Graph, NodeId, ParamValue, PortRef};
use easylabs_workbench::{FieldDiff, InputChange, NodeDiff, graph_diff, recipe_diff};
use forms_support::{params, recipe, use_of};

fn graph(json: &str) -> Graph {
    Graph::from_json(json.as_bytes()).unwrap()
}

fn base() -> Graph {
    graph(
        r#"{"schema_version": 1, "name": "main", "nodes": [
            {"id": "ids", "block": "std.input_ids"},
            {"id": "emb", "block": "std.embedding", "inputs": {"ids": {"node": "ids", "port": "out"}}, "params": {"dim": 16}},
            {"id": "out", "block": "std.linear", "inputs": {"x": {"node": "emb", "port": "out"}}, "params": {"dim": 32, "bias": true}}
        ], "outputs": [{"node": "out", "port": "out"}]}"#,
    )
}

fn port(node: &str, port: &str) -> PortRef {
    PortRef {
        node: NodeId::new(node),
        port: port.to_owned(),
    }
}

fn field(name: &str, before: Option<ParamValue>, after: Option<ParamValue>) -> FieldDiff {
    FieldDiff {
        field: name.to_owned(),
        before,
        after,
    }
}

fn int(value: i64) -> Option<ParamValue> {
    Some(ParamValue::Int(value))
}

fn text(value: &str) -> Option<ParamValue> {
    Some(ParamValue::Text(value.to_owned()))
}

#[test]
fn equal_recipes_do_not_differ() {
    assert!(recipe_diff(&recipe(), &recipe()).is_empty());
}

#[test]
fn every_changed_field_of_a_recipe_is_listed_in_a_fixed_order() {
    let before = recipe();
    let mut after = recipe();
    after.graph = "graphs/other.json".to_owned();
    after.data = "data/big.json".to_owned();
    after.steps = 400;
    after.batch = 16;
    after.seed = 8;
    after.device = DeviceChoice::Gpu;
    after.checkpoint_every = 100;
    after.loss = use_of("std.mse");
    after.schedule = use_of("std.cosine");
    assert_eq!(
        recipe_diff(&before, &after),
        [
            field("graph", text("graphs/main.json"), text("graphs/other.json")),
            field("data", text("data/tiny.json"), text("data/big.json")),
            field("loss.id", text("std.cross_entropy"), text("std.mse")),
            field("schedule.id", text("std.constant"), text("std.cosine")),
            field("steps", int(200), int(400)),
            field("batch", int(8), int(16)),
            field("seed", int(7), int(8)),
            field("device", text("cpu"), text("gpu")),
            field("checkpoint_every", int(50), int(100)),
        ]
    );
}

#[test]
fn the_settings_of_a_block_are_compared_by_name() {
    let mut before = recipe();
    before.optimizer.params = params(&[
        ("lr", ParamValue::Float(0.1)),
        ("momentum", ParamValue::Float(0.9)),
        ("same", ParamValue::Int(1)),
    ]);
    let mut after = recipe();
    after.optimizer.params = params(&[
        ("lr", ParamValue::Float(0.01)),
        ("same", ParamValue::Int(1)),
        ("weight_decay", ParamValue::Float(0.1)),
    ]);
    assert_eq!(
        recipe_diff(&before, &after),
        [
            field(
                "optimizer.params.lr",
                Some(ParamValue::Float(0.1)),
                Some(ParamValue::Float(0.01))
            ),
            field(
                "optimizer.params.momentum",
                Some(ParamValue::Float(0.9)),
                None
            ),
            field(
                "optimizer.params.weight_decay",
                None,
                Some(ParamValue::Float(0.1))
            ),
        ]
    );
}

#[test]
fn a_whole_number_and_a_float_of_the_same_size_differ() {
    let mut before = recipe();
    before.loss.params = params(&[("scale", ParamValue::Int(1))]);
    let mut after = recipe();
    after.loss.params = params(&[("scale", ParamValue::Float(1.0))]);
    assert_eq!(recipe_diff(&before, &after).len(), 1);
}

#[test]
fn a_seed_beyond_the_range_of_a_whole_number_is_still_shown() {
    let before = recipe();
    let mut after = recipe();
    after.seed = u64::MAX;
    assert_eq!(
        recipe_diff(&before, &after),
        [field("seed", int(7), text("18446744073709551615"))]
    );
}

#[test]
fn the_weights_a_run_starts_from_are_a_difference_of_a_recipe() {
    let before = recipe();
    let mut after = recipe();
    after.start = Some(easylabs_ir::StartWeights::Run {
        run: "run-0001".to_owned(),
        step: Some(6),
    });
    assert_eq!(
        recipe_diff(&before, &after),
        [field(
            "start",
            None,
            text(r#"{"from":"run","run":"run-0001","step":6}"#)
        )]
    );
}

#[test]
fn an_adapter_or_preference_pairs_are_a_difference_of_a_recipe() {
    let before = recipe();
    let mut after = recipe();
    after.adapter = Some(easylabs_ir::LoraSpec {
        rank: 4,
        alpha: 8.0,
        targets: vec![easylabs_ir::LoraTarget {
            tensor: "l*_attn/query".to_owned(),
            block: None,
        }],
    });
    assert_eq!(
        recipe_diff(&before, &after),
        [field(
            "adapter",
            None,
            text(r#"{"rank":4,"alpha":8.0,"targets":[{"tensor":"l*_attn/query"}]}"#)
        )]
    );
    let mut other = after.clone();
    other.preference = Some(easylabs_ir::PreferenceSpec { beta: 0.1 });
    assert_eq!(
        recipe_diff(&after, &other),
        [field("preference", None, text(r#"{"beta":0.1}"#))]
    );
    let mut weaker = other.clone();
    weaker.preference = Some(easylabs_ir::PreferenceSpec { beta: 0.5 });
    assert_eq!(
        recipe_diff(&other, &weaker),
        [field(
            "preference",
            text(r#"{"beta":0.1}"#),
            text(r#"{"beta":0.5}"#)
        )]
    );
}

#[test]
fn equal_graphs_do_not_differ() {
    assert!(graph_diff(&base(), &base()).is_empty());
}

#[test]
fn the_order_of_the_node_list_is_not_a_difference() {
    let mut other = base();
    other.nodes.reverse();
    assert!(graph_diff(&base(), &other).is_empty());
}

#[test]
fn added_and_removed_nodes_are_listed() {
    let mut after = base();
    let removed = after.nodes.remove(1);
    let mut extra = removed.clone();
    extra.id = NodeId::new("emb_2");
    after.nodes.push(extra);
    let diff = graph_diff(&base(), &after);
    assert!(diff.contains(&NodeDiff::Removed(NodeId::new("emb"))));
    assert!(diff.contains(&NodeDiff::Added(NodeId::new("emb_2"))));
}

#[test]
fn a_node_that_runs_another_block_is_listed_with_both_blocks() {
    let mut after = base();
    after.nodes[2].block = BlockId::new("std.mlp");
    assert_eq!(
        graph_diff(&base(), &after),
        [NodeDiff::BlockChanged {
            node: NodeId::new("out"),
            before: BlockId::new("std.linear"),
            after: BlockId::new("std.mlp"),
        }]
    );
}

#[test]
fn changed_added_and_removed_parameters_are_listed_by_name() {
    let mut after = base();
    after.nodes[2]
        .params
        .insert("dim".to_owned(), ParamValue::Int(64));
    after.nodes[2].params.remove("bias");
    after.nodes[2]
        .params
        .insert("init".to_owned(), ParamValue::Text("zeros".to_owned()));
    assert_eq!(
        graph_diff(&base(), &after),
        [NodeDiff::ParamsChanged {
            node: NodeId::new("out"),
            changes: vec![
                field("bias", Some(ParamValue::Bool(true)), None),
                field("dim", int(32), int(64)),
                field("init", None, text("zeros")),
            ],
        }]
    );
}

#[test]
fn an_input_that_reads_from_elsewhere_is_listed_as_rewired() {
    let mut after = base();
    after.nodes[2]
        .inputs
        .insert("x".to_owned(), port("ids", "out"));
    after.nodes[2]
        .inputs
        .insert("mask".to_owned(), port("ids", "mask"));
    assert_eq!(
        graph_diff(&base(), &after),
        [NodeDiff::Rewired {
            node: NodeId::new("out"),
            changes: vec![
                InputChange {
                    input: "mask".to_owned(),
                    before: None,
                    after: Some(port("ids", "mask")),
                },
                InputChange {
                    input: "x".to_owned(),
                    before: Some(port("emb", "out")),
                    after: Some(port("ids", "out")),
                },
            ],
        }]
    );
    let mut cut = base();
    cut.nodes[2].inputs.clear();
    assert_eq!(
        graph_diff(&base(), &cut),
        [NodeDiff::Rewired {
            node: NodeId::new("out"),
            changes: vec![InputChange {
                input: "x".to_owned(),
                before: Some(port("emb", "out")),
                after: None,
            }],
        }]
    );
}

#[test]
fn a_change_of_the_outputs_of_the_graph_is_not_lost() {
    let mut after = base();
    after.outputs = vec![port("emb", "out"), port("out", "out")];
    assert_eq!(
        graph_diff(&base(), &after),
        [NodeDiff::OutputsChanged {
            before: vec![port("out", "out")],
            after: vec![port("emb", "out"), port("out", "out")],
        }]
    );
}

#[test]
fn several_changes_come_in_the_order_of_the_nodes_then_the_kind() {
    let mut after = base();
    after.nodes[1]
        .params
        .insert("dim".to_owned(), ParamValue::Int(8));
    after.nodes[2].block = BlockId::new("std.mlp");
    after.nodes[2].params.clear();
    after.nodes.push(easylabs_ir::Node {
        id: NodeId::new("aux"),
        block: BlockId::new("std.linear"),
        inputs: Default::default(),
        params: Default::default(),
    });
    let diff = graph_diff(&base(), &after);
    let kinds: Vec<(&str, &str)> = diff
        .iter()
        .map(|entry| match entry {
            NodeDiff::Added(node) => (node.as_str(), "added"),
            NodeDiff::Removed(node) => (node.as_str(), "removed"),
            NodeDiff::BlockChanged { node, .. } => (node.as_str(), "block"),
            NodeDiff::ParamsChanged { node, .. } => (node.as_str(), "params"),
            NodeDiff::Rewired { node, .. } => (node.as_str(), "rewired"),
            NodeDiff::OutputsChanged { .. } => ("", "outputs"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("aux", "added"),
            ("emb", "params"),
            ("out", "block"),
            ("out", "params")
        ]
    );
}
