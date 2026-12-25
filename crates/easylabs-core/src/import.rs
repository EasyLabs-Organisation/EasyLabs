//! Taking a graph of the earlier application into a project.

use crate::{
    CoreError,
    graph_files::graph_name,
    project::write_new,
    project_write::{check_json_size, json_bytes},
    text::{clean_text, shown},
};
use easylabs_ir::{
    LeftOver, Limits, check_file_identifier, import_legacy, order, parse, read_bounded,
};
use serde_json::Value;
use std::path::Path;

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// The new graph file inside the project, written with `/`: `graphs/<name>.json`.
    pub graph: String,
    /// The number of nodes of the graph.
    pub nodes: usize,
    /// The settings of the file a graph has no place for, each as `name = value`; they
    /// belong into a recipe.
    pub dropped: Vec<String>,
    /// The temporary file of the new graph file, if it could not be removed, named by its
    /// path inside the project. The graph is complete all the same;
    /// [`easylabs_ir::remove_left_over`] removes it later. Usually `None`.
    pub left_over: Option<LeftOver>,
}

/// Reads the file `file` of the earlier application and writes it as the new graph
/// `graphs/<name>.json` of the project folder `project`, if it keeps `limits`.
pub(crate) fn import_graph(
    project: &Path,
    limits: &Limits,
    file: &Path,
    name: &str,
) -> Result<ImportReport, CoreError> {
    check_file_identifier(name, limits.graph.max_identifier_bytes).map_err(|fault| {
        CoreError::Invalid {
            what: format!("the graph name \"{}\"", clean_text(name, false, 120)),
            reason: fault.to_string(),
        }
    })?;
    let bytes = read_bounded(file, json_bytes(limits))?;
    let value = parse(&bytes)?;
    let mut graph = import_legacy(&value)?;
    graph.name = name.to_owned();
    order(&graph, &limits.graph)?;
    let relative = format!("graphs/{name}.json");
    graph_name(&relative, limits)?;
    // The graph is written only if it can be read again.
    let bytes = graph.to_json()?;
    check_json_size(&bytes, &relative, limits)?;
    let (_, left_over) = write_new(project, &relative, &bytes, limits)?;
    Ok(ImportReport {
        graph: relative,
        nodes: graph.nodes.len(),
        dropped: dropped_settings(&value),
        left_over,
    })
}

/// The settings of an imported file that the graph does not carry over, each cleaned and
/// shortened as the core passes it on.
fn dropped_settings(value: &Value) -> Vec<String> {
    let mut dropped = Vec::new();
    for key in ["batch", "mode"] {
        if let Some(found) = value.get(key) {
            dropped.push(shown(&format!("{key} = {found}")));
        }
    }
    if let Some(Value::Object(training)) = value.get("training") {
        for (key, found) in training {
            dropped.push(shown(&format!("training.{key} = {found}")));
        }
    }
    dropped
}
