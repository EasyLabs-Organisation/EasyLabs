//! Differences between recipes, graphs and run manifests, one test per kind of difference.

mod common;

use common::*;
use easylabs_compare::{
    BlockCountChange, BlockRole, CompareError, ConnectionChange, DiffOptions, IdChange, NodeChange,
    NodeSummary, ParamChange, PortChange, SettingChange, SourceChange, SourceDiff, ValueChange,
    diff_graphs, diff_manifests, diff_recipes,
};
use easylabs_ir::{
    BlockId, DeviceChoice, Graph, Node, NodeId, ParamValue, PortRef, Recipe, SafetyProfile,
};
use std::collections::BTreeMap;

fn keep_seed() -> DiffOptions {
    DiffOptions { ignore_seed: false }
}

fn port(node: &str, port: &str) -> PortRef {
    PortRef {
        node: NodeId::new(node),
        port: port.into(),
    }
}

fn node(
    id: &str,
    block: &str,
    input: Option<(&str, PortRef)>,
    params: &[(&str, ParamValue)],
) -> Node {
    Node {
        id: NodeId::new(id),
        block: BlockId::new(block),
        inputs: input
            .into_iter()
            .map(|(name, source)| (name.to_owned(), source))
            .collect::<BTreeMap<_, _>>(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    }
}

fn setting(name: &str, old: &str, new: &str) -> SettingChange {
    SettingChange {
        name: name.into(),
        old: old.into(),
        new: new.into(),
    }
}

#[test]
fn identical_recipes_have_no_difference() {
    assert!(diff_recipes(&recipe(), &recipe(), &keep_seed()).is_empty());
}

#[test]
fn a_changed_learning_rate_is_one_parameter_of_the_optimizer() {
    let mut other = recipe();
    other
        .optimizer
        .params
        .insert("lr".into(), ParamValue::Float(0.003));
    let diff = diff_recipes(&recipe(), &other, &keep_seed());
    assert!(diff.settings.is_empty());
    assert_eq!(diff.blocks.len(), 1);
    assert_eq!(diff.blocks[0].role, BlockRole::Optimizer);
    assert_eq!(diff.blocks[0].block, None);
    assert_eq!(
        diff.blocks[0].params,
        [ParamChange {
            name: "lr".into(),
            change: ValueChange::Changed {
                old: ParamValue::Float(0.001),
                new: ParamValue::Float(0.003)
            }
        }]
    );
}

#[test]
fn an_added_and_a_removed_parameter_are_told_apart() {
    let mut other = recipe();
    other.optimizer.params.remove("weight_decay");
    other
        .optimizer
        .params
        .insert("beta1".into(), ParamValue::Float(0.9));
    let diff = diff_recipes(&recipe(), &other, &keep_seed());
    // Parameters come in the order of their names.
    assert_eq!(
        diff.blocks[0].params,
        [
            ParamChange {
                name: "beta1".into(),
                change: ValueChange::Added {
                    new: ParamValue::Float(0.9)
                }
            },
            ParamChange {
                name: "weight_decay".into(),
                change: ValueChange::Removed {
                    old: ParamValue::Float(0.01)
                }
            },
        ]
    );
}

#[test]
fn a_whole_number_and_a_number_with_a_fraction_are_different_values() {
    let mut before = recipe();
    before
        .schedule
        .params
        .insert("warmup".into(), ParamValue::Int(1));
    let mut after = recipe();
    after
        .schedule
        .params
        .insert("warmup".into(), ParamValue::Float(1.0));
    let diff = diff_recipes(&before, &after, &keep_seed());
    assert_eq!(diff.blocks[0].role, BlockRole::Schedule);
    assert!(matches!(
        diff.blocks[0].params[0].change,
        ValueChange::Changed { .. }
    ));
}

#[test]
fn a_swapped_block_is_named_with_its_old_and_new_id() {
    let mut other = recipe();
    other.loss.id = BlockId::new("my.loss");
    let diff = diff_recipes(&recipe(), &other, &keep_seed());
    assert_eq!(diff.blocks.len(), 1);
    assert_eq!(diff.blocks[0].role, BlockRole::Loss);
    assert_eq!(
        diff.blocks[0].block,
        Some(IdChange {
            old: "std.cross_entropy".into(),
            new: "my.loss".into()
        })
    );
    assert!(diff.blocks[0].params.is_empty());
}

#[test]
fn every_setting_of_the_recipe_is_compared() {
    let mut other: Recipe = recipe();
    other.graph = "graphs/other.json".into();
    other.data = "data/other.json".into();
    other.steps = 20;
    other.batch = 16;
    other.seed = 2;
    other.device = DeviceChoice::Gpu;
    other.checkpoint_every = 10;
    let diff = diff_recipes(&recipe(), &other, &keep_seed());
    assert_eq!(
        diff.settings,
        [
            setting("graph", "graphs/tiny.json", "graphs/other.json"),
            setting("data", "data/tiny.json", "data/other.json"),
            setting("steps", "10", "20"),
            setting("batch", "8", "16"),
            setting("seed", "1", "2"),
            setting("device", "cpu", "gpu"),
            setting("checkpoint_every", "5", "10"),
        ]
    );
    assert!(diff.blocks.is_empty());
}

#[test]
fn the_seed_can_be_left_out_when_variants_have_many_seeds() {
    let mut other = recipe();
    other.seed = 99;
    assert!(diff_recipes(&recipe(), &other, &DiffOptions { ignore_seed: true }).is_empty());
    assert_eq!(
        diff_recipes(&recipe(), &other, &keep_seed()).settings.len(),
        1
    );
}

#[test]
fn a_seed_beyond_what_a_signed_number_holds_is_compared_exactly() {
    let mut before = recipe();
    before.seed = u64::MAX;
    let mut after = recipe();
    after.seed = u64::MAX - 1;
    let diff = diff_recipes(&before, &after, &keep_seed());
    assert_eq!(
        diff.settings,
        [setting(
            "seed",
            "18446744073709551615",
            "18446744073709551614"
        )]
    );
}

#[test]
fn identical_graphs_have_no_difference() {
    let diff = diff_graphs(&graph(), &graph(), &compare_limits()).unwrap();
    assert!(diff.is_empty());
}

#[test]
fn a_changed_node_parameter_and_a_swapped_node_block() {
    let mut other = graph();
    other.nodes[1]
        .params
        .insert("width".into(), ParamValue::Int(32));
    other.nodes[2].block = BlockId::new("my.head");
    let diff = diff_graphs(&graph(), &other, &compare_limits()).unwrap();
    assert!(diff.nodes_added.is_empty() && diff.nodes_removed.is_empty());
    assert_eq!(
        diff.nodes_changed,
        [
            NodeChange {
                id: "emb".into(),
                block: None,
                params: vec![ParamChange {
                    name: "width".into(),
                    change: ValueChange::Changed {
                        old: ParamValue::Int(16),
                        new: ParamValue::Int(32)
                    }
                }]
            },
            NodeChange {
                id: "head".into(),
                block: Some(IdChange {
                    old: "std.head".into(),
                    new: "my.head".into()
                }),
                params: Vec::new()
            },
        ]
    );
    assert_eq!(
        diff.blocks,
        [
            BlockCountChange {
                block: "my.head".into(),
                old: 0,
                new: 1
            },
            BlockCountChange {
                block: "std.head".into(),
                old: 1,
                new: 0
            },
        ]
    );
}

fn with_layer_norm() -> Graph {
    let mut graph = graph();
    graph.nodes[2].inputs.insert("x".into(), port("ln", "out"));
    graph.nodes.push(node(
        "ln",
        "std.layernorm",
        Some(("x", port("emb", "out"))),
        &[],
    ));
    graph
}

#[test]
fn an_inserted_node_shows_as_a_node_and_as_rewired_connections() {
    let diff = diff_graphs(&graph(), &with_layer_norm(), &compare_limits()).unwrap();
    assert_eq!(
        diff.nodes_added,
        [NodeSummary {
            id: "ln".into(),
            block: "std.layernorm".into()
        }]
    );
    assert!(diff.nodes_removed.is_empty() && diff.nodes_changed.is_empty());
    assert_eq!(
        diff.connections,
        [
            ConnectionChange {
                node: "head".into(),
                input: "x".into(),
                change: PortChange::Changed {
                    old: port("emb", "out"),
                    new: port("ln", "out")
                }
            },
            ConnectionChange {
                node: "ln".into(),
                input: "x".into(),
                change: PortChange::Added {
                    source: port("emb", "out")
                }
            },
        ]
    );
    assert_eq!(
        diff.blocks,
        [BlockCountChange {
            block: "std.layernorm".into(),
            old: 0,
            new: 1
        }]
    );
    assert!(!diff.nodes_reordered);
}

#[test]
fn a_removed_node_is_the_mirror_image() {
    let diff = diff_graphs(&with_layer_norm(), &graph(), &compare_limits()).unwrap();
    assert_eq!(
        diff.nodes_removed,
        [NodeSummary {
            id: "ln".into(),
            block: "std.layernorm".into()
        }]
    );
    assert!(diff.nodes_added.is_empty());
    assert_eq!(
        diff.connections,
        [
            ConnectionChange {
                node: "head".into(),
                input: "x".into(),
                change: PortChange::Changed {
                    old: port("ln", "out"),
                    new: port("emb", "out")
                }
            },
            ConnectionChange {
                node: "ln".into(),
                input: "x".into(),
                change: PortChange::Removed {
                    source: port("emb", "out")
                }
            },
        ]
    );
    assert_eq!(
        diff.blocks,
        [BlockCountChange {
            block: "std.layernorm".into(),
            old: 1,
            new: 0
        }]
    );
}

#[test]
fn changed_outputs_and_a_changed_name() {
    let mut other = graph();
    other.outputs = vec![port("emb", "out"), port("head", "out")];
    other.name = "tiny v2".into();
    let diff = diff_graphs(&graph(), &other, &compare_limits()).unwrap();
    let outputs = diff.outputs.unwrap();
    assert_eq!(outputs.old, [port("head", "out")]);
    assert_eq!(outputs.new, [port("emb", "out"), port("head", "out")]);
    assert_eq!(
        diff.name,
        Some(IdChange {
            old: "tiny".into(),
            new: "tiny v2".into()
        })
    );
}

#[test]
fn the_order_of_the_node_list_alone_is_reported_as_such() {
    let mut other = graph();
    other.nodes.swap(0, 1);
    let diff = diff_graphs(&graph(), &other, &compare_limits()).unwrap();
    assert!(diff.nodes_reordered);
    assert!(diff.nodes_added.is_empty() && diff.nodes_removed.is_empty());
    assert!(diff.nodes_changed.is_empty() && diff.connections.is_empty());
    assert!(diff.blocks.is_empty() && diff.outputs.is_none() && diff.name.is_none());
    assert!(!diff.is_empty());
}

#[test]
fn a_graph_that_names_a_node_twice_is_refused() {
    let mut twice = graph();
    twice.nodes.push(twice.nodes[0].clone());
    for (old, new) in [(&graph(), &twice), (&twice, &graph())] {
        let error = diff_graphs(old, new, &compare_limits()).unwrap_err();
        assert_eq!(error, CompareError::DuplicateNode { node: "ids".into() });
        assert_eq!(error.code(), "EL-CMP-013");
    }
}

#[test]
fn a_graph_beyond_the_node_limit_is_refused() {
    let mut limits = compare_limits();
    limits.max_graph_nodes = 2;
    let error = diff_graphs(&graph(), &graph(), &limits).unwrap_err();
    assert_eq!(
        error,
        CompareError::GraphTooLarge {
            found: 3,
            maximum: 2
        }
    );
    assert_eq!(error.code(), "EL-CMP-012");
    limits.max_graph_nodes = 3;
    assert!(diff_graphs(&graph(), &graph(), &limits).is_ok());
}

#[test]
fn engine_device_profile_and_data_are_compared_in_the_manifest() {
    let before = manifest("run-a");
    let mut after = manifest("run-b");
    after.engine.version = "0.23.0".into();
    after.device = "NVIDIA GeForce".into();
    after.profile = SafetyProfile::Standard;
    after.dataset_sha256 = SHA_B.into();
    let diff = diff_manifests(&before, &after);
    assert_eq!(
        diff.settings,
        [
            setting("engine.version", "0.22.1", "0.23.0"),
            setting("device", "cpu", "NVIDIA GeForce"),
            setting("profile", "learning", "standard"),
            setting("dataset_sha256", SHA_A, SHA_B),
        ]
    );
    assert!(diff.block_sources.is_empty());
}

#[test]
fn the_name_and_the_time_of_a_run_are_not_differences() {
    let before = manifest("run-a");
    let mut after = manifest("run-b");
    after.created_utc = "2027-01-01T00:00:00Z".into();
    assert!(diff_manifests(&before, &after).is_empty());
}

#[test]
fn block_sources_are_told_by_their_checksum() {
    let mut before = manifest("run-a");
    before.blocks = vec![
        block_source("my.kept", SHA_A),
        block_source("my.edited", SHA_A),
        block_source("my.dropped", SHA_A),
    ];
    let mut after = manifest("run-b");
    after.blocks = vec![
        block_source("my.kept", SHA_A),
        block_source("my.edited", SHA_B),
        block_source("my.new", SHA_B),
    ];
    let diff = diff_manifests(&before, &after);
    assert_eq!(
        diff.block_sources,
        [
            SourceChange {
                block: "my.dropped".into(),
                change: SourceDiff::Removed {
                    file: "blocks/my.dropped.formula".into(),
                    sha256: SHA_A.into()
                }
            },
            SourceChange {
                block: "my.edited".into(),
                change: SourceDiff::Changed {
                    old_file: "blocks/my.edited.formula".into(),
                    new_file: "blocks/my.edited.formula".into(),
                    old_sha256: SHA_A.into(),
                    new_sha256: SHA_B.into()
                }
            },
            SourceChange {
                block: "my.new".into(),
                change: SourceDiff::Added {
                    file: "blocks/my.new.formula".into(),
                    sha256: SHA_B.into()
                }
            },
        ]
    );
}

#[test]
fn a_difference_serializes_with_its_kind_and_reads_back() {
    let mut other = recipe();
    other
        .optimizer
        .params
        .insert("lr".into(), ParamValue::Float(0.003));
    other
        .optimizer
        .params
        .insert("beta1".into(), ParamValue::Float(0.9));
    other.optimizer.params.remove("weight_decay");
    let diff = diff_recipes(&recipe(), &other, &keep_seed());
    let json = serde_json::to_string(&diff).unwrap();
    assert!(json.contains(r#""kind":"changed""#), "{json}");
    assert!(json.contains(r#""role":"optimizer""#), "{json}");
    let again: easylabs_compare::RecipeDiff = serde_json::from_str(&json).unwrap();
    assert_eq!(again, diff);
    assert!(
        serde_json::from_str::<easylabs_compare::RecipeDiff>(
            r#"{"settings":[],"blocks":[],"extra":1}"#
        )
        .is_err()
    );
}
