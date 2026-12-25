//! Graphs from every graph format of the earlier application, with a report.

use crate::{ImportReport, LegacyError, LegacyLimits, classic, fields::schema_of};
use easylabs_ir::{Graph, import_legacy};
use serde_json::Value;

/// A graph made from an old file, and the report of what was done.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphImport {
    /// The graph, of the current schema version. Its structure is not checked yet: call
    /// [`easylabs_ir::order`] with the limits of the project.
    pub graph: Graph,
    /// What was lost, assumed and carried elsewhere.
    pub report: ImportReport,
}

const RECIPE_IMPORT: &str = "the recipe import (recipes_from_graph); lost if no recipe is made";

/// Turns a graph file of the earlier application into a [`Graph`].
///
/// The three formats with a `schema` (`ai-studio-project-v1`, `easy-labs-tensor-graph-v1`,
/// `studio-architecture-a01`) go to [`easylabs_ir::import_legacy`], whose rules apply
/// unchanged; the report says what that importer leaves out. A file without `schema` that
/// has the fields `name`, `nodes` and `edges` is a classic graph and goes to
/// [`import_classic`](crate::import_classic).
pub fn import_graph(value: &Value, limits: &LegacyLimits) -> Result<GraphImport, LegacyError> {
    let Some(format) = schema_of(value) else {
        return classic::import_classic(value, limits);
    };
    let graph = import_legacy(value)?;
    let mut report = ImportReport::new(format);
    let field = |key: &str| value.get(key).cloned().unwrap_or(Value::Null);
    match format {
        "ai-studio-project-v1" => report.lose(
            "mode",
            &field("mode"),
            "a graph has no mode; the file holds no training to make a recipe of",
        ),
        "easy-labs-tensor-graph-v1" => {
            report.elsewhere("batch", &field("batch"), RECIPE_IMPORT);
            report.assume(
                "(name)",
                &Value::from(graph.name.as_str()),
                "the file has no name; the graph importer gives it this one",
            );
        }
        _ => report.elsewhere("training", &field("training"), RECIPE_IMPORT),
    }
    Ok(GraphImport { graph, report })
}
