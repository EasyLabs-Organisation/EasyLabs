//! The structure check of a graph and the order in which its nodes can run.

use easylabs_ir::{
    BlockId, Graph, GraphError, GraphLimits, IdentifierFault, LimitKind, NameKind, Node, NodeId,
    ParamValue, PortRef, SCHEMA_VERSION, check_identifier, order,
};
use std::collections::BTreeMap;

fn limits() -> GraphLimits {
    GraphLimits {
        max_nodes: 8,
        max_inputs_per_node: 3,
        max_params_per_node: 2,
        max_outputs: 2,
        max_identifier_bytes: 16,
        max_text_bytes: 24,
    }
}

fn port(node: &str) -> PortRef {
    PortRef {
        node: NodeId::new(node),
        port: "out".into(),
    }
}

/// A node `id` whose inputs `a`, `b`, ... read from `sources` in that order.
fn node(id: &str, sources: &[&str]) -> Node {
    let inputs = sources
        .iter()
        .zip('a'..='z')
        .map(|(source, name)| (name.to_string(), port(source)))
        .collect();
    Node {
        id: NodeId::new(id),
        block: BlockId::new("std.block"),
        inputs,
        params: BTreeMap::new(),
    }
}

fn graph(nodes: Vec<Node>, outputs: &[&str]) -> Graph {
    Graph {
        schema_version: SCHEMA_VERSION,
        name: "test".into(),
        nodes,
        outputs: outputs.iter().map(|id| port(id)).collect(),
    }
}

fn ids(names: &[&str]) -> Vec<NodeId> {
    names.iter().map(|name| NodeId::new(*name)).collect()
}

/// A residual block: `res` adds `emb` and `attn`, and `attn` reads `norm`, which reads `emb`.
fn residual() -> Vec<Node> {
    vec![
        node("ids", &[]),
        node("emb", &["ids"]),
        node("norm", &["emb"]),
        node("attn", &["norm"]),
        node("res", &["emb", "attn"]),
    ]
}

fn assert_sources_come_first(graph: &Graph, sorted: &[NodeId]) {
    let place = |id: &NodeId| sorted.iter().position(|other| other == id).unwrap();
    for node in &graph.nodes {
        for source in node.inputs.values() {
            assert!(
                place(&source.node) < place(&node.id),
                "{source:?} -> {}",
                node.id
            );
        }
    }
}

#[test]
fn a_valid_graph_is_sorted_so_that_every_source_comes_first() {
    let graph = graph(residual(), &["res"]);
    let sorted = order(&graph, &limits()).unwrap();
    assert_eq!(sorted, ids(&["ids", "emb", "norm", "attn", "res"]));
    assert_sources_come_first(&graph, &sorted);
}

#[test]
fn nodes_may_be_listed_after_the_nodes_that_read_them() {
    let mut nodes = residual();
    nodes.reverse();
    let graph = graph(nodes, &["res"]);
    let sorted = order(&graph, &limits()).unwrap();
    assert_eq!(sorted, ids(&["ids", "emb", "norm", "attn", "res"]));
}

#[test]
fn swapped_nodes_change_the_fingerprint_but_not_the_order() {
    let first = graph(residual(), &["res"]);
    let mut nodes = residual();
    nodes.swap(1, 3);
    let second = graph(nodes, &["res"]);
    assert_ne!(first.fingerprint().unwrap(), second.fingerprint().unwrap());
    assert_eq!(
        order(&first, &limits()).unwrap(),
        order(&second, &limits()).unwrap()
    );
}

#[test]
fn every_arrangement_of_the_node_list_gives_the_same_order() {
    // Two independent chains and a join, so that several nodes are ready at once.
    let nodes = vec![
        node("left", &[]),
        node("right", &[]),
        node("left_fc", &["left"]),
        node("right_fc", &["right"]),
        node("join", &["right_fc", "left_fc"]),
    ];
    let expected = order(&graph(nodes.clone(), &["join"]), &limits()).unwrap();
    assert_eq!(
        expected,
        ids(&["left", "left_fc", "right", "right_fc", "join"])
    );
    let mut arrangement = nodes;
    let mut seen = 0;
    // Heap's algorithm, without recursion: visits all 120 arrangements.
    let mut counters = vec![0; arrangement.len()];
    let mut index = 0;
    while index < arrangement.len() {
        if counters[index] < index {
            let other = if index % 2 == 0 { 0 } else { counters[index] };
            arrangement.swap(other, index);
            let graph = graph(arrangement.clone(), &["join"]);
            assert_eq!(order(&graph, &limits()).unwrap(), expected);
            seen += 1;
            counters[index] += 1;
            index = 0;
        } else {
            counters[index] = 0;
            index += 1;
        }
    }
    assert_eq!(seen, 119);
}

#[test]
fn an_empty_graph_has_an_empty_order() {
    assert_eq!(order(&graph(Vec::new(), &[]), &limits()).unwrap(), []);
}

#[test]
fn one_node_may_read_the_same_source_through_two_inputs() {
    let graph = graph(
        vec![node("x", &[]), node("square", &["x", "x"])],
        &["square"],
    );
    assert_eq!(order(&graph, &limits()).unwrap(), ids(&["x", "square"]));
}

#[test]
fn an_id_used_twice_is_refused_and_named() {
    let graph = graph(vec![node("a", &[]), node("b", &["a"]), node("a", &[])], &[]);
    let error = order(&graph, &limits()).unwrap_err();
    assert_eq!(
        error,
        GraphError::DuplicateNode {
            node: NodeId::new("a")
        }
    );
    assert_eq!(error.code(), "EL-IR-108");
    assert!(error.to_string().contains("\"a\""), "{error}");
}

#[test]
fn an_input_that_names_no_node_is_refused_with_node_input_and_target() {
    let graph = graph(vec![node("a", &[]), node("b", &["a", "ghost"])], &["b"]);
    let error = order(&graph, &limits()).unwrap_err();
    assert_eq!(
        error,
        GraphError::DanglingInput {
            node: NodeId::new("b"),
            input: "b".into(),
            target: "ghost".into(),
        }
    );
    assert_eq!(error.code(), "EL-IR-109");
    let message = error.to_string();
    assert!(
        message.contains("\"b\"") && message.contains("\"ghost\""),
        "{message}"
    );
}

#[test]
fn a_node_that_reads_itself_is_refused() {
    let graph = graph(
        vec![node("a", &[]), node("loop", &["a", "loop"])],
        &["loop"],
    );
    let error = order(&graph, &limits()).unwrap_err();
    assert_eq!(
        error,
        GraphError::SelfReference {
            node: NodeId::new("loop"),
            input: "b".into(),
        }
    );
    assert_eq!(error.code(), "EL-IR-110");
}

#[test]
fn a_cycle_is_refused_and_its_nodes_are_named_in_the_direction_of_the_data() {
    // in -> a -> b -> c -> a, and c -> out. `in` and `out` are not part of the cycle.
    let graph = graph(
        vec![
            node("in", &[]),
            node("c", &["b"]),
            node("a", &["in", "c"]),
            node("b", &["a"]),
            node("out", &["c"]),
        ],
        &["out"],
    );
    let error = order(&graph, &limits()).unwrap_err();
    assert_eq!(
        error,
        GraphError::Cycle {
            nodes: ids(&["a", "b", "c"])
        }
    );
    assert_eq!(error.code(), "EL-IR-112");
    assert!(
        error
            .to_string()
            .contains("\"a\" -> \"b\" -> \"c\" -> \"a\""),
        "{error}"
    );
}

#[test]
fn of_two_cycles_the_same_one_is_reported_for_every_arrangement() {
    let nodes = vec![
        node("p", &["q"]),
        node("q", &["p"]),
        node("x", &["y"]),
        node("y", &["x"]),
    ];
    let mut reversed = nodes.clone();
    reversed.reverse();
    let expected = GraphError::Cycle {
        nodes: ids(&["p", "q"]),
    };
    assert_eq!(order(&graph(nodes, &[]), &limits()).unwrap_err(), expected);
    assert_eq!(
        order(&graph(reversed, &[]), &limits()).unwrap_err(),
        expected
    );
}

#[test]
fn an_output_that_names_no_node_is_refused() {
    let graph = graph(vec![node("a", &[])], &["a", "ghost"]);
    let error = order(&graph, &limits()).unwrap_err();
    assert_eq!(
        error,
        GraphError::DanglingOutput {
            position: 1,
            target: "ghost".into(),
        }
    );
    assert_eq!(error.code(), "EL-IR-111");
}

#[test]
fn more_nodes_than_the_limit_are_refused_and_exactly_the_limit_is_accepted() {
    let chain = |count: usize| {
        let nodes = (0..count)
            .map(|index| match index {
                0 => node("n0", &[]),
                _ => node(&format!("n{index}"), &[&format!("n{}", index - 1)]),
            })
            .collect();
        graph(nodes, &[])
    };
    assert_eq!(order(&chain(8), &limits()).unwrap().len(), 8);
    let error = order(&chain(9), &limits()).unwrap_err();
    assert_eq!(
        error,
        GraphError::TooLarge {
            what: LimitKind::Nodes,
            found: 9,
            maximum: 8,
        }
    );
    assert_eq!(error.code(), "EL-IR-103");
    assert!(
        error.to_string().contains('9') && error.to_string().contains('8'),
        "{error}"
    );
}

#[test]
fn more_outputs_than_the_limit_are_refused() {
    let graph = graph(vec![node("a", &[])], &["a", "a", "a"]);
    assert_eq!(
        order(&graph, &limits()).unwrap_err(),
        GraphError::TooLarge {
            what: LimitKind::Outputs,
            found: 3,
            maximum: 2,
        }
    );
}

#[test]
fn a_graph_name_over_the_text_limit_is_refused() {
    let mut graph = graph(Vec::new(), &[]);
    graph.name = "n".repeat(25);
    assert_eq!(
        order(&graph, &limits()).unwrap_err(),
        GraphError::TooLarge {
            what: LimitKind::TextBytes,
            found: 25,
            maximum: 24,
        }
    );
}

#[test]
fn more_inputs_or_parameters_than_the_limit_are_refused_with_the_node() {
    let wide = graph(
        vec![node("a", &[]), node("wide", &["a", "a", "a", "a"])],
        &[],
    );
    let error = order(&wide, &limits()).unwrap_err();
    assert_eq!(
        error,
        GraphError::NodeTooLarge {
            node: NodeId::new("wide"),
            what: LimitKind::InputsPerNode,
            found: 4,
            maximum: 3,
        }
    );
    assert_eq!(error.code(), "EL-IR-104");

    let mut many = node("many", &[]);
    for name in ["p", "q", "r"] {
        many.params.insert(name.into(), ParamValue::Int(1));
    }
    assert_eq!(
        order(&graph(vec![many], &[]), &limits()).unwrap_err(),
        GraphError::NodeTooLarge {
            node: NodeId::new("many"),
            what: LimitKind::ParamsPerNode,
            found: 3,
            maximum: 2,
        }
    );
}

#[test]
fn a_text_parameter_over_the_limit_is_refused_with_the_node() {
    let mut long = node("long", &[]);
    long.params
        .insert("text".into(), ParamValue::Text("x".repeat(25)));
    assert_eq!(
        order(&graph(vec![long], &[]), &limits()).unwrap_err(),
        GraphError::NodeTooLarge {
            node: NodeId::new("long"),
            what: LimitKind::TextBytes,
            found: 25,
            maximum: 24,
        }
    );
}

#[test]
fn a_parameter_that_is_not_finite_is_refused_with_node_and_parameter() {
    let mut scale = node("scale", &[]);
    scale
        .params
        .insert("factor".into(), ParamValue::Float(f64::NAN));
    assert_eq!(
        order(&graph(vec![scale], &[]), &limits()).unwrap_err(),
        GraphError::NonFiniteParam {
            node: NodeId::new("scale"),
            param: "factor".into(),
        }
    );
}

#[test]
fn a_node_id_that_breaks_the_rule_is_refused_with_its_position() {
    for (id, reason) in [
        ("", IdentifierFault::Empty),
        ("1st", IdentifierFault::InvalidStart { character: '1' }),
        ("a b", IdentifierFault::InvalidCharacter { character: ' ' }),
        ("a/b", IdentifierFault::InvalidCharacter { character: '/' }),
        (
            "a2345678901234567",
            IdentifierFault::TooLong {
                found: 17,
                maximum: 16,
            },
        ),
    ] {
        let graph = graph(vec![node("ok", &[]), node(id, &[])], &[]);
        let error = order(&graph, &limits()).unwrap_err();
        assert_eq!(
            error,
            GraphError::InvalidNodeId {
                position: 1,
                id: id.into(),
                reason,
            }
        );
        assert_eq!(error.code(), "EL-IR-105");
    }
}

#[test]
fn a_block_input_port_or_parameter_name_that_breaks_the_rule_is_refused_with_the_node() {
    let invalid = |kind, name: &str| GraphError::InvalidName {
        node: NodeId::new("b"),
        kind,
        name: name.into(),
        reason: IdentifierFault::InvalidCharacter { character: ' ' },
    };
    let base = || vec![node("a", &[]), node("b", &["a"])];

    let mut nodes = base();
    nodes[1].block = BlockId::new("std block");
    let error = order(&graph(nodes, &[]), &limits()).unwrap_err();
    assert_eq!(error, invalid(NameKind::Block, "std block"));
    assert_eq!(error.code(), "EL-IR-106");

    let mut nodes = base();
    nodes[1].inputs = BTreeMap::from([("in put".to_owned(), port("a"))]);
    assert_eq!(
        order(&graph(nodes, &[]), &limits()).unwrap_err(),
        invalid(NameKind::Input, "in put")
    );

    let mut nodes = base();
    nodes[1].inputs = BTreeMap::from([(
        "x".to_owned(),
        PortRef {
            node: NodeId::new("a"),
            port: "o ut".into(),
        },
    )]);
    assert_eq!(
        order(&graph(nodes, &[]), &limits()).unwrap_err(),
        invalid(NameKind::SourcePort, "o ut")
    );

    let mut nodes = base();
    nodes[1].params.insert("p q".into(), ParamValue::Bool(true));
    assert_eq!(
        order(&graph(nodes, &[]), &limits()).unwrap_err(),
        invalid(NameKind::Parameter, "p q")
    );

    let mut graph = graph(base(), &["b"]);
    graph.outputs[0].port = "o ut".into();
    assert_eq!(
        order(&graph, &limits()).unwrap_err(),
        invalid(NameKind::OutputPort, "o ut")
    );
}

#[test]
fn a_very_long_refused_name_is_shortened_in_the_error() {
    let long = "x".repeat(10_000);
    let graph = graph(vec![node(&long, &[])], &[]);
    match order(&graph, &limits()).unwrap_err() {
        GraphError::InvalidNodeId { id, .. } => {
            assert!(id.chars().count() < 100, "{}", id.len());
            assert!(id.ends_with("..."));
        }
        other => panic!("expected an invalid node id, got {other:?}"),
    }
}

#[test]
fn the_identifier_rule_accepts_the_names_in_use() {
    for name in ["ids", "std.cross_entropy", "_hidden", "layer-2", "Out", "x"] {
        assert_eq!(check_identifier(name, 32), Ok(()), "{name}");
    }
    assert_eq!(
        check_identifier("é", 32),
        Err(IdentifierFault::InvalidStart { character: 'é' })
    );
    assert_eq!(
        check_identifier("aé", 32),
        Err(IdentifierFault::InvalidCharacter { character: 'é' })
    );
    assert_eq!(
        check_identifier(".a", 32),
        Err(IdentifierFault::InvalidStart { character: '.' })
    );
    assert_eq!(check_identifier("abc", 3), Ok(()));
}

#[test]
fn a_chain_of_fifty_thousand_nodes_is_sorted_without_deep_recursion() {
    let count = 50_000;
    let mut nodes = Vec::with_capacity(count);
    // Listed from the last node to the first, so that no node is ready when it is listed.
    for index in (0..count).rev() {
        nodes.push(match index {
            0 => node("n0", &[]),
            _ => node(&format!("n{index}"), &[&format!("n{}", index - 1)]),
        });
    }
    let graph = graph(nodes, &[]);
    let wide = GraphLimits {
        max_nodes: count,
        ..limits()
    };
    let sorted = order(&graph, &wide).unwrap();
    assert_eq!(sorted.len(), count);
    assert_eq!(sorted[0], NodeId::new("n0"));
    assert_eq!(sorted[count - 1], NodeId::new("n49999"));

    // The same chain closed to a ring is one cycle of all nodes.
    let mut ring = graph;
    ring.nodes[count - 1].inputs = BTreeMap::from([("a".to_owned(), port("n49999"))]);
    match order(&ring, &wide).unwrap_err() {
        GraphError::Cycle { nodes } => assert_eq!(nodes.len(), count),
        other => panic!("expected a cycle, got {other:?}"),
    }
}

#[test]
fn every_graph_error_has_its_own_stable_code() {
    let node = NodeId::new("a");
    let errors = [
        GraphError::Format {
            detail: String::new(),
        },
        GraphError::UnsupportedSchemaVersion {
            found: 2,
            supported: 1,
        },
        GraphError::TooLarge {
            what: LimitKind::Nodes,
            found: 2,
            maximum: 1,
        },
        GraphError::NodeTooLarge {
            node: node.clone(),
            what: LimitKind::InputsPerNode,
            found: 2,
            maximum: 1,
        },
        GraphError::InvalidNodeId {
            position: 0,
            id: String::new(),
            reason: IdentifierFault::Empty,
        },
        GraphError::InvalidName {
            node: node.clone(),
            kind: NameKind::Block,
            name: String::new(),
            reason: IdentifierFault::Empty,
        },
        GraphError::NonFiniteParam {
            node: node.clone(),
            param: "p".into(),
        },
        GraphError::DuplicateNode { node: node.clone() },
        GraphError::DanglingInput {
            node: node.clone(),
            input: "x".into(),
            target: "b".into(),
        },
        GraphError::SelfReference {
            node: node.clone(),
            input: "x".into(),
        },
        GraphError::DanglingOutput {
            position: 0,
            target: "b".into(),
        },
        GraphError::Cycle { nodes: vec![node] },
    ];
    let codes: Vec<&str> = errors.iter().map(GraphError::code).collect();
    let expected: Vec<String> = (101..=112)
        .map(|number| format!("EL-IR-{number}"))
        .collect();
    assert_eq!(codes, expected);
    for error in &errors {
        assert!(!error.to_string().is_empty());
    }
}
