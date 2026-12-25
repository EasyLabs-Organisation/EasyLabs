//! The automatic arrangement breaks a long model into lines, like a text, so that it fits into
//! a window and no wire runs behind a node it does not belong to.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::{
    CanvasRect, GeometryCache, LayoutSpacing, MeasuredSizes, WireEnd, WireGeometry, WireId,
    auto_layout, auto_layout_sized,
};
use easylabs_ir::{Graph, NodeId};

/// From one column to the next: the smallest width of a node and the gap.
const COLUMN: f32 = 240.0;

/// `count` nodes, each of which reads the one before.
fn chain(count: usize) -> Graph {
    let mut lines = vec!["step_1:".to_owned()];
    lines.extend((2..=count).map(|step| format!("step_{step}: step_{}", step - 1)));
    let last = format!("step_{count}");
    wired(&lines, &[last.as_str()])
}

/// A transformer with `blocks` blocks: what comes in goes around the attention and around the
/// feed-forward, and is added to what they find.
fn transformer(blocks: usize) -> Graph {
    let mut lines = ["tokens:", "embed: tokens", "place: embed"]
        .map(str::to_owned)
        .to_vec();
    let mut came = "place".to_owned();
    for block in 1..=blocks {
        let done = format!("done_{block}");
        lines.push(format!("norm_a{block}: {came}"));
        lines.push(format!("attend_{block}: norm_a{block}"));
        lines.push(format!("mixed_{block}: {came} attend_{block}"));
        lines.push(format!("norm_b{block}: mixed_{block}"));
        lines.push(format!("think_{block}: norm_b{block}"));
        lines.push(format!("{done}: mixed_{block} think_{block}"));
        came = done;
    }
    lines.push(format!("norm: {came}"));
    lines.push("head: norm".to_owned());
    wired(&lines, &["head"])
}

/// Four experts, of which a router chooses, behind an attention.
fn experts() -> Graph {
    let lines = [
        "tokens:",
        "embed: tokens",
        "place: embed",
        "norm_a: place",
        "attend: norm_a",
        "mixed: place attend",
        "norm_b: mixed",
        "router: norm_b",
        "expert_1: norm_b",
        "expert_2: norm_b",
        "expert_3: norm_b",
        "expert_4: norm_b",
        "scale_1: expert_1 router",
        "scale_2: expert_2 router",
        "scale_3: expert_3 router",
        "scale_4: expert_4 router",
        "sum_1: scale_1 scale_2",
        "sum_2: scale_3 scale_4",
        "sum: sum_1 sum_2",
        "done: mixed sum",
        "norm: done",
        "head: norm",
    ];
    wired(&lines, &["head"])
}

/// An attention built from its parts: question, key and value read the same node.
fn questions() -> Graph {
    let lines = [
        "tokens:",
        "embed: tokens",
        "norm: embed",
        "ask: norm",
        "key: norm",
        "value: norm",
        "attend: ask key value",
        "mixed: embed attend",
        "norm_b: mixed",
        "think: norm_b",
        "done: mixed think",
        "head: done",
    ];
    wired(&lines, &["head"])
}

/// A model whose head uses the table of its embedding again.
fn shared_table() -> Graph {
    let lines = [
        "tokens:",
        "embed: tokens",
        "norm_a: embed",
        "attend: norm_a",
        "mixed: embed attend",
        "norm_b: mixed",
        "think: norm_b",
        "done: mixed think",
        "norm: done",
        "head: norm embed.table",
    ];
    wired(&lines, &["head"])
}

fn rect(cache: &GeometryCache, node: &str) -> CanvasRect {
    let shape = cache.node(&NodeId::new(node));
    shape.expect("the node has a place").rect
}

fn output(cache: &GeometryCache) -> CanvasRect {
    let output = cache.output_node();
    output.expect("it always stands somewhere").rect
}

/// The wire into the input `input` of `node`.
fn wire<'a>(cache: &'a GeometryCache, node: &str, input: &str) -> &'a WireGeometry {
    let id = WireId(WireEnd::Input {
        node: NodeId::new(node),
        input: input.to_owned(),
    });
    cache.wire(&id).expect("the wire is there")
}

/// Fails unless `nodes` stand level in the first columns, one behind the other. Returns how far
/// down their line is.
#[track_caller]
fn line(cache: &GeometryCache, nodes: &[&str]) -> f32 {
    let top = rect(cache, nodes[0]).min.y;
    for (column, node) in nodes.iter().enumerate() {
        let at = rect(cache, node).min;
        assert_eq!([at.x, at.y], [column as f32 * COLUMN, top], "{node}");
    }
    top
}

#[test]
fn a_short_model_stays_in_one_line() {
    let (_, cache) = arranged(chain(3));
    let top = line(&cache, &["step_1", "step_2", "step_3"]);
    let output = output(&cache).min;
    assert_eq!([output.x, output.y], [3.0 * COLUMN, top]);
}

#[test]
fn a_long_chain_is_broken_into_lines_that_go_on_below_each_other() {
    let (doc, cache) = arranged(chain(14));
    let nodes: Vec<String> = (1..=14).map(|step| format!("step_{step}")).collect();
    let nodes: Vec<&str> = nodes.iter().map(String::as_str).collect();
    let tops: Vec<f32> = nodes.chunks(4).map(|part| line(&cache, part)).collect();
    assert_eq!(tops.len(), 4);
    let height = rect(&cache, "step_1").height();
    let below = height + LayoutSpacing::default().line_gap;
    assert!(tops.windows(2).all(|pair| pair[1] == pair[0] + below));
    // The model output ends the last line, behind the two nodes left for it.
    let output = output(&cache).min;
    assert_eq!([output.x, output.y], [2.0 * COLUMN, tops[3]]);
    assert_eq!(covered_wires(&doc, &cache), Vec::<String>::new());
}

/// The attention with what goes around it stands in one line, and so does the feed-forward.
#[test]
fn each_half_of_a_transformer_block_gets_a_line_of_its_own() {
    let (_, cache) = arranged(transformer(2));
    let tops = [
        line(&cache, &["tokens", "embed", "place"]),
        line(&cache, &["norm_a1", "attend_1", "mixed_1"]),
        line(&cache, &["norm_b1", "think_1", "done_1"]),
        line(&cache, &["norm_a2", "attend_2", "mixed_2"]),
        line(&cache, &["norm_b2", "think_2", "done_2"]),
        line(&cache, &["norm", "head"]),
    ];
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
    assert_eq!(output(&cache).min.y, tops[5]);
}

/// The lines of a large model are longer, so that it grows in both directions.
#[test]
fn a_large_model_is_not_a_long_strip() {
    for blocks in [6, 12, 30] {
        let (_, cache) = arranged(transformer(blocks));
        let content = cache.content_bounds().expect("there are nodes");
        assert_eq!(content.width(), 6.0 * COLUMN - 80.0, "{blocks} blocks");
    }
}

/// What a person sees at once: no wire ends where it seems to end but does not, and nothing
/// covers anything else.
#[test]
fn no_wire_runs_behind_a_node_it_does_not_belong_to() {
    let nested = wired(
        &[
            "start:",
            "one: start",
            "two: one",
            "three: two",
            "inner: one three",
            "four: inner",
            "outer: start four",
            "five: outer",
        ],
        &["five"],
    );
    let parted = wired(
        &[
            "start:",
            "split: start",
            "left: split.left",
            "right: split.right",
            "join: left right",
            "last: join",
        ],
        &["last"],
    );
    let two_ends = wired(
        &[
            "tokens:",
            "embed: tokens",
            "norm: embed",
            "think: norm",
            "left: think",
            "right: think",
        ],
        &["left", "right"],
    );
    let unread = wired(&["one:", "two: one", "three: two", "four: three"], &[]);
    // Each of the ways begins before the last one ends.
    let overlapping = wired(
        &[
            "one:",
            "two: one",
            "three: two",
            "four: three two",
            "five: four three",
            "six: five two",
            "seven: six three",
        ],
        &["seven"],
    );
    // The model goes on behind the node its output is read from.
    let branch = wired(
        &[
            "one:",
            "two: one",
            "side: one",
            "three: two",
            "four: three",
            "five: four",
        ],
        &["side"],
    );
    let models = [
        ("a transformer", transformer(1)),
        ("a deep transformer", transformer(30)),
        ("experts", experts()),
        ("an attention in parts", questions()),
        ("a shared table", shared_table()),
        ("ways around ways", nested),
        ("two outputs of a node", parted),
        ("two ends", two_ends),
        ("no end", unread),
        ("ways that overlap", overlapping),
        ("an output in the middle", branch),
    ];
    for (name, graph) in models {
        let (doc, cache) = arranged(graph);
        assert_eq!(covered_wires(&doc, &cache), Vec::<String>::new(), "{name}");
        let nodes = doc.graph().nodes.iter();
        let nodes = nodes.map(|node| rect(&cache, node.id.as_str()));
        let all: Vec<CanvasRect> = nodes.chain([output(&cache)]).collect();
        for (index, a) in all.iter().enumerate() {
            for b in &all[index + 1..] {
                assert!(!a.intersects(b), "{name}: {a:?} covers {b:?}");
            }
        }
    }
}

/// Within a line the wire that goes around others runs straight, and they hang below it.
#[test]
fn a_wire_around_other_nodes_runs_straight_above_them() {
    let (_, cache) = arranged(experts());
    let around = wire(&cache, "mixed", "a");
    assert_eq!(around.lane, None);
    assert_eq!(around.from.y, around.to.y);
    for passed in ["norm_a", "attend"] {
        let below = rect(&cache, passed).min.y - around.from.y;
        assert!((12.0..40.0).contains(&below), "{passed} is {below} below");
    }
}

/// The wires into the next line run back together above it, and come down to nodes that stand
/// at its top.
#[test]
fn the_wires_into_a_line_come_down_to_its_top() {
    let (_, cache) = arranged(transformer(1));
    let above = rect(&cache, "place").max.y;
    let first = wire(&cache, "norm_a1", "a").lane.expect("it runs back");
    let around = wire(&cache, "mixed_1", "a").lane.expect("it runs back");
    assert_eq!(first.height, around.height, "one lane for both");
    for node in ["norm_a1", "mixed_1"] {
        let top = rect(&cache, node).min.y;
        assert!(above < first.height && first.height < top, "{node}");
    }
    assert_eq!(wire(&cache, "attend_1", "a").lane, None);
}

/// A second wire would have to be carried along: two outputs of a node, or two nodes.
#[test]
fn a_line_ends_only_where_one_output_is_read_on() {
    let (_, cache) = arranged(questions());
    let asked = rect(&cache, "attend");
    for part in ["ask", "key", "value"] {
        let at = rect(&cache, part);
        assert_eq!(at.max.x + 80.0, asked.min.x, "{part}");
    }
    let split = [
        "one:",
        "two: one",
        "split: two",
        "left: split.left",
        "right: split.right",
        "join: left right",
        "last: join",
    ];
    let (_, cache) = arranged(wired(&split, &["last"]));
    let from = rect(&cache, "split");
    for part in ["left", "right"] {
        assert_eq!(rect(&cache, part).min.x, from.max.x + 80.0, "{part}");
    }
}

#[test]
fn the_order_of_the_list_does_not_change_the_lines() {
    for graph in [transformer(2), experts(), questions(), shared_table()] {
        let place = |graph: &Graph| {
            let spacing = LayoutSpacing::default();
            auto_layout(graph, &catalog(), &metrics(), &spacing)
        };
        let places = place(&graph);
        let mut reversed = graph;
        reversed.nodes.reverse();
        assert_eq!(place(&reversed), places);
    }
}

/// The columns of all lines stand below each other: a wide node moves what is behind it in the
/// other lines as well.
#[test]
fn every_line_has_the_same_columns() {
    let graph = transformer(1);
    let mut sizes = MeasuredSizes::default();
    sizes.widths.insert(NodeId::new("attend_1"), 260.0);
    let spacing = LayoutSpacing::default();
    let places = auto_layout_sized(&graph, &catalog(), &metrics(), &spacing, &sizes);
    for node in ["place", "mixed_1", "done_1"] {
        assert_eq!(
            places[&NodeId::new(node)].x,
            COLUMN + 260.0 + 80.0,
            "{node}"
        );
    }
}
