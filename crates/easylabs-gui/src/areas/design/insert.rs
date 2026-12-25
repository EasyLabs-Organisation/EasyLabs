//! What EasyLabs does by itself when a block goes into the graph: it wires the block to what the
//! person works on and gives it values that work at once, all in one step of the history. The
//! open end of a graph and the usable values are asked for in other places as well.

use super::blocks_pane::insertable;
use super::session::Session;
use easylabs_api::ParamKind;
use easylabs_graph_model::{
    CanvasPoint, Edit, EditError, EditLabel, EditorState, Focus, GraphDoc, RecordedEdit,
    ScreenRect, WireEnd, WireId,
};
use easylabs_ir::{BlockId, Graph, GraphLimits, Node, NodeId, ParamValue, PortRef};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// The width of a model that states none yet.
const USUAL_WIDTH: i64 = 32;
/// The number of tokens of a model that states none yet: one per byte.
const USUAL_VOCAB: i64 = 256;
/// The longest input of a model that states none yet.
const USUAL_CONTEXT: i64 = 16;
/// The number of experts of a new mixture.
const USUAL_EXPERTS: i64 = 4;
/// The block that weighs one expert of a mixture.
const EXPERT_WEIGHT: &str = "std.moe_scale";
/// The blocks a model ends with: the first of them becomes the output of the model.
const HEADS: [&str; 2] = ["std.head", "std.tied_head"];

/// One block of the small model.
struct Part {
    /// The id of its node.
    id: &'static str,
    /// The block.
    block: &'static str,
    /// The numbers it states.
    values: &'static [(&'static str, i64)],
}

/// The small model that fills an empty graph with one click: each block reads the one before,
/// and the last one is the output.
const SMALL_MODEL: [Part; 6] = [
    Part {
        id: "ids",
        block: "std.input_ids",
        values: &[("vocab", USUAL_VOCAB), ("context", USUAL_CONTEXT)],
    },
    Part {
        id: "emb",
        block: "std.embedding",
        values: &[("vocab", USUAL_VOCAB), ("width", USUAL_WIDTH)],
    },
    Part {
        id: "hidden",
        block: "std.linear",
        values: &[("width", 2 * USUAL_WIDTH)],
    },
    Part {
        id: "act",
        block: "std.gelu",
        values: &[],
    },
    Part {
        id: "narrow",
        block: "std.linear",
        values: &[("width", USUAL_WIDTH)],
    },
    Part {
        id: "scores",
        block: "std.head",
        values: &[("vocab", USUAL_VOCAB)],
    },
];
/// How far apart the blocks of the small model stand.
const SMALL_MODEL_STEP: f32 = 240.0;

/// A new block, planned.
pub struct Insertion {
    /// The node with its values and its wires, as one step of the history.
    pub edit: Edit,
    /// The new node.
    pub node: NodeId,
    /// The node it reads, if it was wired.
    pub source: Option<NodeId>,
}

/// How a new block is wired.
struct Link {
    /// The input of the new block.
    input: String,
    /// The output it reads.
    from: PortRef,
    /// The end that read this output so far and reads the new block from now on.
    reader: Option<WireEnd>,
}

/// Plans a node of `block` at `at`, or beside the node it reads. It reads the output the
/// person works on: that of the wire in focus, else that of the node chosen, else that of the
/// only open end. A block that goes into a wire, or behind a node with one reader, is read by
/// that reader from then on. No other node moves.
pub fn plan(
    session: &Session,
    block: &BlockId,
    at: Option<CanvasPoint>,
    viewport: ScreenRect,
    limits: &GraphLimits,
) -> Result<Insertion, EditError> {
    let doc = &session.doc;
    let link = link_of(session, block);
    let beside = link
        .as_ref()
        .and_then(|link| session.point_after(block, &link.from.node));
    let at = match at {
        Some(at) => session.uncovered(block, at),
        None => beside.unwrap_or_else(|| session.insert_point(block, viewport)),
    };
    let Edit::AddNode {
        mut node,
        at,
        index,
    } = doc.plan_add_node(block, at, limits)?
    else {
        let detail = "the new node was not planned".to_owned();
        return Err(EditError::Stale { detail });
    };
    let id = node.id.clone();
    let mut sources = Vec::new();
    if let Some(link) = &link {
        node.inputs.insert(link.input.clone(), link.from.clone());
        sources.push(&link.from.node);
    }
    let params = session.blocks.get(block).map(|info| &info.spec.params);
    for param in params.into_iter().flatten() {
        if param.kind == ParamKind::Int
            && param.default.is_none()
            && let Some(value) = usable_value(doc, &sources, &node.params, &param.name)
        {
            node.params
                .insert(param.name.clone(), ParamValue::Int(value));
        }
    }
    let gives = session.catalog.get(block).and_then(|ports| {
        let port = ports.outputs.first()?.clone();
        let node = id.clone();
        Some(PortRef { node, port })
    });
    let add = Edit::AddNode { node, at, index };
    let mut edits = vec![add];
    if let Some(link) = &link
        && let Some(reader) = &link.reader
        && let Some(gives) = &gives
    {
        edits.push(Edit::Connect {
            to: reader.clone(),
            from: gives.clone(),
            replaced: Some(link.from.clone()),
        });
    }
    let ends_model = HEADS.contains(&block.as_str()) && doc.graph().outputs.is_empty();
    if ends_model
        && limits.max_outputs > 0
        && let Some(from) = gives
    {
        edits.push(Edit::AddGraphOutput { position: 0, from });
    }
    let edit = if edits.len() == 1 {
        edits.remove(0)
    } else {
        Edit::Group(edits)
    };
    Ok(Insertion {
        edit,
        node: id,
        source: link.map(|link| link.from.node),
    })
}

/// The small model as one step of the history. `None` where it cannot go in: into a graph that
/// has blocks already, into a project that lacks one of its blocks or does not allow as many.
pub fn small_model(session: &Session, limits: &GraphLimits) -> Option<RecordedEdit> {
    let count = SMALL_MODEL.len();
    let room = limits.max_nodes >= count && limits.max_outputs > 0;
    if !room || !session.doc.graph().nodes.is_empty() {
        return None;
    }
    let mut edits = Vec::new();
    let mut before: Option<PortRef> = None;
    let mut at = CanvasPoint::new(0.0, 0.0);
    for (index, part) in SMALL_MODEL.iter().enumerate() {
        let block = BlockId::new(part.block);
        if !session.blocks.get(&block).is_some_and(insertable) {
            return None;
        }
        let ports = session.catalog.get(&block)?;
        let mut inputs = BTreeMap::new();
        if let Some(from) = before {
            let input = ports.inputs.iter().find(|input| !input.from_batch)?;
            inputs.insert(input.name.clone(), from);
        }
        let id = NodeId::new(part.id);
        before = Some(PortRef {
            node: id.clone(),
            port: ports.outputs.first()?.clone(),
        });
        let params = part
            .values
            .iter()
            .map(|(name, value)| ((*name).to_owned(), ParamValue::Int(*value)))
            .collect();
        let node = Node {
            id,
            block,
            inputs,
            params,
        };
        edits.push(Edit::AddNode {
            node,
            at: Some(at),
            index,
        });
        at.x += SMALL_MODEL_STEP;
    }
    edits.push(Edit::AddGraphOutput {
        position: 0,
        from: before?,
    });
    Some(RecordedEdit {
        edit: Edit::Group(edits),
        label: EditLabel::Paste { count },
        merge: None,
    })
}

/// How a new `block` is wired; not at all without an input to wire or an output to read.
fn link_of(session: &Session, block: &BlockId) -> Option<Link> {
    let ports = session.catalog.get(block)?;
    let input = ports.inputs.iter().find(|input| !input.from_batch)?;
    let (from, reader) = source_of(session)?;
    Some(Link {
        input: input.name.clone(),
        from,
        reader,
    })
}

/// The output a new block reads, and the end that gives it up to the new block.
fn source_of(session: &Session) -> Option<(PortRef, Option<WireEnd>)> {
    let Session {
        doc,
        catalog,
        state,
        ..
    } = session;
    let graph = doc.graph();
    if let Focus::Wire(WireId(end)) = &state.focus
        && let Some(from) = doc.source_of(end)
    {
        return Some((from.clone(), Some(end.clone())));
    }
    if state.selection.len() > 1 {
        return None;
    }
    if let Some(node) = chosen(state).and_then(|node| doc.node(node)) {
        let readers = doc.readers_of(&node.id);
        let ports = catalog.ports_of(node, graph);
        let is_read = |port: &String| readers.iter().any(|(_, from)| from.port == *port);
        let open = ports.outputs.iter().find(|port| !is_read(port));
        let port = open.or(ports.outputs.first())?.clone();
        let mut ends = readers
            .iter()
            .filter(|(_, from)| from.port == port)
            .map(|(end, _)| end.clone());
        // With several readers the new block only branches off: nobody could say which of them
        // is meant.
        let only = ends.next().filter(|_| ends.next().is_none());
        let node = node.id.clone();
        return Some((PortRef { node, port }, only));
    }
    let read: BTreeSet<&NodeId> = read_outputs(graph)
        .into_iter()
        .map(|port| &port.node)
        .collect();
    let mut open = graph
        .nodes
        .iter()
        .filter(|node| !read.contains(&node.id))
        .filter_map(|node| {
            let port = catalog.ports_of(node, graph).outputs.first()?.clone();
            let node = node.id.clone();
            Some(PortRef { node, port })
        });
    let only = open.next()?;
    open.next().is_none().then_some((only, None))
}

/// The node a person works on: the only one selected, or with none selected the one in focus.
fn chosen(state: &EditorState) -> Option<&NodeId> {
    match state.selection.len() {
        0 => state.focus.node(),
        1 => state.selection.iter().next(),
        _ => None,
    }
}

/// Every output that an input or a model output reads.
pub fn read_outputs(graph: &Graph) -> BTreeSet<&PortRef> {
    let inputs = graph.nodes.iter().flat_map(|node| node.inputs.values());
    inputs.chain(&graph.outputs).collect()
}

/// An output nothing reads yet, for the model to give out: one of the node chosen, else one of
/// the last node in the list that has such an output.
pub fn open_end(session: &Session) -> Option<PortRef> {
    let graph = session.doc.graph();
    let read = read_outputs(graph);
    let open = |node: &Node| {
        let ports = session.catalog.ports_of(node, graph);
        let mut outputs = ports.outputs.iter().map(|port| PortRef {
            node: node.id.clone(),
            port: port.clone(),
        });
        outputs.find(|output| !read.contains(output))
    };
    let chosen = chosen(&session.state).and_then(|node| session.doc.node(node));
    chosen
        .and_then(open)
        .or_else(|| graph.nodes.iter().rev().find_map(open))
}

/// A whole number that works for the parameter `name` of a block which reads the nodes `sources`
/// and states `given`; `None` for a name EasyLabs has no value for.
pub fn usable_value(
    doc: &GraphDoc,
    sources: &[&NodeId],
    given: &BTreeMap<String, ParamValue>,
    name: &str,
) -> Option<i64> {
    let width = || arriving_width(doc, sources).unwrap_or(USUAL_WIDTH);
    let as_others = |usual: i64| {
        let mut stated = doc.graph().nodes.iter();
        stated
            .find_map(|node| positive(&node.params, name))
            .unwrap_or(usual)
    };
    // The most heads the width can be divided among.
    let heads = || {
        let width = width();
        let fits = [4, 2].into_iter().find(|heads| width % heads == 0);
        fits.unwrap_or(1)
    };
    Some(match name {
        "width" => width(),
        "vocab" => as_others(USUAL_VOCAB),
        "context" => as_others(USUAL_CONTEXT),
        "heads" => heads(),
        // Shared heads have to divide the heads.
        "kv_heads" => match positive(given, "heads").unwrap_or_else(heads) {
            heads if heads % 2 == 0 => 2,
            _ => 1,
        },
        "hidden" => width().saturating_mul(2),
        "ratio" => 4,
        "experts" => USUAL_EXPERTS,
        "top_k" => positive(given, "experts").unwrap_or(USUAL_EXPERTS).min(2),
        "expert" => {
            let weights = doc.graph().nodes.iter();
            let taken: BTreeSet<i64> = weights
                .filter(|node| node.block.as_str() == EXPERT_WEIGHT)
                .filter_map(|node| positive(&node.params, name))
                .collect();
            (1..).find(|number| !taken.contains(number))?
        }
        _ => return None,
    })
}

/// The whole number above zero that `params` states for `name`.
fn positive(params: &BTreeMap<String, ParamValue>, name: &str) -> Option<i64> {
    let number = params.get(name)?.as_int()?;
    (number > 0).then_some(number)
}

/// The width of what `sources` give out: that of the nearest node up the stream that states one.
fn arriving_width(doc: &GraphDoc, sources: &[&NodeId]) -> Option<i64> {
    let mut queue: VecDeque<&NodeId> = sources.iter().copied().collect();
    let mut seen: BTreeSet<&NodeId> = queue.iter().copied().collect();
    while let Some(id) = queue.pop_front() {
        let Some(node) = doc.node(id) else {
            continue;
        };
        if let Some(width) = positive(&node.params, "width") {
            return Some(width);
        }
        for from in node.inputs.values() {
            if seen.insert(&from.node) {
                queue.push_back(&from.node);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::usable_value;
    use easylabs_graph_model::{GraphDoc, GraphLayout};
    use easylabs_ir::{Graph, NodeId, ParamValue};
    use std::collections::BTreeMap;

    /// A small transformer that begins with bytes and has the first weight of a mixture.
    fn begun() -> GraphDoc {
        let text = r#"{"schema_version": 1, "name": "g", "nodes": [
            {"id": "ids", "block": "std.input_ids", "params": {"vocab": 259, "context": 64}},
            {"id": "emb", "block": "std.embedding",
              "inputs": {"x": {"node": "ids", "port": "out"}},
              "params": {"vocab": 259, "width": 6}},
            {"id": "norm", "block": "std.layernorm",
              "inputs": {"x": {"node": "emb", "port": "out"}}},
            {"id": "weight", "block": "std.moe_scale", "params": {"expert": 1}}
        ], "outputs": []}"#;
        let graph = Graph::from_json(text.as_bytes()).unwrap();
        GraphDoc::new(graph, GraphLayout::empty()).unwrap().0
    }

    fn value(sources: &[&str], given: &[(&str, i64)], name: &str) -> Option<i64> {
        let doc = begun();
        let sources: Vec<NodeId> = sources.iter().map(|id| NodeId::new(*id)).collect();
        let sources: Vec<&NodeId> = sources.iter().collect();
        let given: BTreeMap<String, ParamValue> = given
            .iter()
            .map(|(name, number)| ((*name).to_owned(), ParamValue::Int(*number)))
            .collect();
        usable_value(&doc, &sources, &given, name)
    }

    #[test]
    fn values_follow_what_the_model_states_already() {
        // The norm states no width; the embedding before it does.
        assert_eq!(value(&["norm"], &[], "width"), Some(6));
        assert_eq!(value(&["norm"], &[], "hidden"), Some(12));
        assert_eq!(value(&["norm"], &[], "vocab"), Some(259));
        assert_eq!(value(&["norm"], &[], "context"), Some(64));
        assert_eq!(value(&["norm"], &[], "expert"), Some(2));
        // Without anything before it, a block gets the usual width.
        assert_eq!(value(&[], &[], "width"), Some(32));
        assert_eq!(value(&["ids"], &[], "width"), Some(32));
    }

    #[test]
    fn heads_and_experts_fit_together() {
        // Six numbers can be divided among two heads, thirty-two among four.
        assert_eq!(value(&["norm"], &[], "heads"), Some(2));
        assert_eq!(value(&[], &[], "heads"), Some(4));
        assert_eq!(value(&[], &[], "kv_heads"), Some(2));
        assert_eq!(value(&[], &[("heads", 3)], "kv_heads"), Some(1));
        assert_eq!(value(&[], &[("heads", 1)], "kv_heads"), Some(1));
        assert_eq!(value(&[], &[], "top_k"), Some(2));
        assert_eq!(value(&[], &[("experts", 1)], "top_k"), Some(1));
        assert_eq!(value(&[], &[], "ratio"), Some(4));
        assert_eq!(value(&[], &[], "experts"), Some(4));
    }

    #[test]
    fn a_name_nobody_knows_stays_empty() {
        assert_eq!(value(&["norm"], &[], "dim"), None);
        assert_eq!(value(&["norm"], &[], "epsilon"), None);
    }
}
