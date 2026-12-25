//! The classic graphs of the browser studios 0.1 and 0.2: inputs, text, arithmetic, merge
//! and outputs, with models, adapters and reasoning steps as placeholders.

use crate::{
    GraphImport, ImportReport, LegacyError, LegacyLimits,
    fields::{Object, found},
    names::identifier,
};
use easylabs_ir::{
    BlockId, Graph, Node, NodeId, ParamValue, PortRef, SCHEMA_VERSION, check_identifier,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The name this crate gives the format; the files carry no `schema`.
pub const CLASSIC_FORMAT: &str = "classic-graph-v0.1-v0.2";

/// The node kinds the classic studios know.
const KINDS: [&str; 8] = [
    "input", "text", "math", "merge", "output", "adapter", "reason", "model",
];

/// The port every node gives its value out on.
const OUTPUT_PORT: &str = "out";

/// Turns a classic graph into a [`Graph`] of the current schema version.
///
/// Each node becomes a node of the block `legacy.classic_<kind>`; its label and every
/// setting that is text, a number or a switch become parameters. An edge from `a` to `b`
/// becomes an input of `b` named `in_1`, `in_2` and so on, in the order of the edges, which
/// is the order the old program handed the values over in. The graph gives out the port
/// `out` of every output node, in the order of the nodes.
///
/// A name that is not an identifier is changed into one, and the report lists the change.
/// The report lists as lost: the code text of a node (the old studios stored it and never
/// ran it), settings that are lists, objects or empty, and every field the studios never
/// wrote. The file is refused, as the old studios refused it, if it has no name, a node
/// without id or of an unknown kind, two nodes with one id, or an edge to a node it does
/// not have, to itself or twice. Cycles are left to [`easylabs_ir::order`].
pub fn import_classic(value: &Value, limits: &LegacyLimits) -> Result<GraphImport, LegacyError> {
    let mut report = ImportReport::new(CLASSIC_FORMAT);
    let mut file = Object::new(CLASSIC_FORMAT, value, "")?;
    if value.get("schema").is_some() {
        return Err(file.malformed("schema", "a classic graph has no schema field"));
    }
    let name = file.text("name")?;
    if name.trim().is_empty() {
        return Err(file.malformed("name", "the graph has no name"));
    }
    let raw_nodes = file.list("nodes")?;
    let raw_edges = file.list("edges")?;
    file.finish(&mut report, "the classic studios never wrote this field");

    let mut ids = Ids::default();
    let mut nodes = Vec::with_capacity(raw_nodes.len());
    let mut outputs = Vec::new();
    for (position, raw) in raw_nodes.iter().enumerate() {
        let place = format!("nodes[{position}]");
        let mut node = Object::new(CLASSIC_FORMAT, raw, &place)?;
        let old_id = node.text("id")?;
        if old_id.trim().is_empty() {
            return Err(node.malformed("id", "the node has no id"));
        }
        let id = ids.add(old_id, &node.field("id"), limits, &mut report)?;
        let kind = node.text("kind")?;
        if !KINDS.contains(&kind) {
            return Err(node.malformed(
                "kind",
                found("a node kind of the classic studios", &Value::from(kind)),
            ));
        }
        let mut params = BTreeMap::new();
        if let Some(label) = node.get("label") {
            let label = label
                .as_str()
                .ok_or_else(|| node.malformed("label", found("a text", label)))?;
            put_text(
                &mut params,
                "label",
                label,
                &node.field("label"),
                limits,
                &mut report,
            );
        }
        if let Some(config) = node.get("config") {
            settings(
                config,
                &node.field("config"),
                &mut params,
                limits,
                &mut report,
            )?;
        }
        if let Some(code) = node.get("code") {
            let text = code
                .as_str()
                .ok_or_else(|| node.malformed("code", found("a text", code)))?;
            if !text.is_empty() {
                report.lose(
                    node.field("code"),
                    code,
                    "the studios stored code with a block and never ran it; a graph has no place for code",
                );
            }
        }
        node.finish(&mut report, "the classic studios never wrote this field");
        if kind == "output" {
            outputs.push(PortRef {
                node: id.clone(),
                port: OUTPUT_PORT.to_owned(),
            });
        }
        nodes.push(Node {
            id,
            block: BlockId::new(format!("legacy.classic_{kind}")),
            inputs: BTreeMap::new(),
            params,
        });
    }
    wire(raw_edges, &ids, &mut nodes, &mut report)?;
    let blocks: BTreeSet<&str> = nodes.iter().map(|node| node.block.as_str()).collect();
    report.assume(
        "(blocks)",
        &Value::from(blocks.into_iter().collect::<Vec<_>>().join(", ")),
        "EasyLabs cannot run the blocks of the classic studios yet; the graph keeps them for when it can",
    );
    Ok(GraphImport {
        graph: Graph {
            schema_version: SCHEMA_VERSION,
            name: name.to_owned(),
            nodes,
            outputs,
        },
        report,
    })
}

/// Puts the text `text` as the parameter `name`, or reports it as lost if it is too long.
fn put_text(
    params: &mut BTreeMap<String, ParamValue>,
    name: &str,
    text: &str,
    field: &str,
    limits: &LegacyLimits,
    report: &mut ImportReport,
) {
    if text.len() > limits.max_text_bytes {
        report.lose(
            field,
            &Value::from(text),
            "the text is longer than a parameter may be",
        );
    } else {
        params.insert(name.to_owned(), ParamValue::Text(text.to_owned()));
    }
}

/// The settings of a node as parameters.
fn settings(
    config: &Value,
    place: &str,
    params: &mut BTreeMap<String, ParamValue>,
    limits: &LegacyLimits,
    report: &mut ImportReport,
) -> Result<(), LegacyError> {
    let entries = config
        .as_object()
        .ok_or_else(|| LegacyError::malformed(CLASSIC_FORMAT, place, found("an object", config)))?;
    for (position, (key, value)) in entries.iter().enumerate() {
        let field = crate::path::key(place, key, position);
        if check_identifier(key, limits.max_identifier_bytes).is_err() || params.contains_key(key) {
            report.lose(
                field,
                value,
                "the name of the setting cannot be the name of a parameter",
            );
            continue;
        }
        let param = match value {
            Value::String(text) => {
                put_text(params, key, text, &field, limits, report);
                continue;
            }
            Value::Bool(switch) => Some(ParamValue::Bool(*switch)),
            Value::Number(number) => number.as_i64().map(ParamValue::Int).or_else(|| {
                number
                    .is_f64()
                    .then(|| number.as_f64().map(ParamValue::Float))
                    .flatten()
            }),
            Value::Null | Value::Array(_) | Value::Object(_) => None,
        };
        match param {
            Some(param) => {
                params.insert(key.clone(), param);
            }
            None => report.lose(
                field,
                value,
                "a parameter holds a number, a switch or a text; this value is none of them",
            ),
        }
    }
    Ok(())
}

/// The inputs the edges give to the nodes.
fn wire(
    edges: &[Value],
    ids: &Ids,
    nodes: &mut [Node],
    report: &mut ImportReport,
) -> Result<(), LegacyError> {
    let mut seen = BTreeSet::new();
    let mut counts: BTreeMap<NodeId, usize> = BTreeMap::new();
    let mut wiring: BTreeMap<NodeId, BTreeMap<String, PortRef>> = BTreeMap::new();
    for (position, raw) in edges.iter().enumerate() {
        let mut edge = Object::new(CLASSIC_FORMAT, raw, &format!("edges[{position}]"))?;
        let from = ids.find(&mut edge, "from")?;
        let to = ids.find(&mut edge, "to")?;
        edge.finish(report, "the classic studios never wrote this field");
        if from == to {
            return Err(LegacyError::malformed(
                CLASSIC_FORMAT,
                &format!("edges[{position}]"),
                "the connection joins a block to itself",
            ));
        }
        if !seen.insert((from.clone(), to.clone())) {
            return Err(LegacyError::malformed(
                CLASSIC_FORMAT,
                &format!("edges[{position}]"),
                "the edge is there twice",
            ));
        }
        let count = counts.entry(to.clone()).or_default();
        *count += 1;
        wiring.entry(to).or_default().insert(
            format!("in_{count}"),
            PortRef {
                node: from,
                port: OUTPUT_PORT.to_owned(),
            },
        );
    }
    for node in nodes.iter_mut() {
        node.inputs = wiring.remove(&node.id).unwrap_or_default();
    }
    if !edges.is_empty() {
        report.assume(
            "(inputs)",
            &Value::from("in_1, in_2, …"),
            "an old edge has no input name; inputs are numbered in the order of the edges, as the old program passed them",
        );
    }
    Ok(())
}

/// The ids of the nodes: the old name and the identifier it became.
#[derive(Default)]
struct Ids {
    by_old: BTreeMap<String, NodeId>,
    taken: BTreeSet<String>,
    /// The next number to try for each base that was taken, so that numbering many ids
    /// with one base does not try every number again.
    next: BTreeMap<String, u64>,
    /// How many numbers were tried, for the test that numbering stays linear.
    #[cfg(test)]
    tries: u64,
}

impl Ids {
    fn add(
        &mut self,
        old: &str,
        field: &str,
        limits: &LegacyLimits,
        report: &mut ImportReport,
    ) -> Result<NodeId, LegacyError> {
        if self.by_old.contains_key(old) {
            return Err(LegacyError::malformed(
                CLASSIC_FORMAT,
                field,
                "two nodes have this id",
            ));
        }
        let mut id = identifier(old, limits.max_identifier_bytes);
        if self.taken.contains(&id) {
            let base = id.clone();
            let number = self.next.entry(base.clone()).or_insert(2);
            while self.taken.contains(&id) {
                #[cfg(test)]
                {
                    self.tries += 1;
                }
                id = format!("{base}_{number}");
                *number = number.saturating_add(1);
            }
        }
        if check_identifier(&id, limits.max_identifier_bytes).is_err() {
            return Err(LegacyError::malformed(
                CLASSIC_FORMAT,
                field,
                "the id cannot be made into an identifier within the bound for names",
            ));
        }
        if id != old {
            report.assume(
                field,
                &Value::from(id.as_str()),
                "the old id is not an identifier; this is the id it became",
            );
        }
        self.taken.insert(id.clone());
        let id = NodeId::new(id);
        self.by_old.insert(old.to_owned(), id.clone());
        Ok(id)
    }

    fn find(&self, edge: &mut Object<'_>, key: &str) -> Result<NodeId, LegacyError> {
        let old = edge.text(key)?;
        self.by_old
            .get(old)
            .cloned()
            .ok_or_else(|| edge.malformed(key, "the edge names a node the graph does not have"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::{Hardware, SafetyProfile};

    #[test]
    fn many_ids_of_one_base_are_numbered_trying_each_number_once() {
        let limits = LegacyLimits::from_limits(
            &SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 }),
        );
        let marks = ['!', '?', '#', '$', '%', '&', '*', '+'];
        let mut ids = Ids::default();
        let mut report = ImportReport::new(CLASSIC_FORMAT);
        let mut count: u64 = 0;
        for a in marks {
            for b in marks {
                for c in marks {
                    let old = format!("n{a}{b}{c}");
                    ids.add(&old, "nodes[0].id", &limits, &mut report)
                        .expect("an id");
                    count += 1;
                }
            }
        }
        assert_eq!(ids.taken.len() as u64, count);
        // The first id takes the base; each later one tries its number once.
        assert_eq!(ids.tries, count - 1);
    }
}
