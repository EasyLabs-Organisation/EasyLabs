//! What differs between two runs, as data.

mod difference;
mod environment;
mod graph;
mod recipe;
mod values;

pub use difference::{DiffArea, Difference, DifferenceKind};
pub use environment::{EnvironmentDiff, SourceChange, SourceDiff, diff_manifests};
pub(crate) use graph::check_graph;
pub use graph::{
    BlockCountChange, ConnectionChange, GraphDiff, NodeChange, NodeSummary, OutputsChange,
    PortChange, diff_graphs,
};
pub use recipe::{BlockRole, BlockUseChange, DiffOptions, RecipeDiff, diff_recipes};
pub use values::{IdChange, ParamChange, SettingChange, ValueChange};

use crate::{CompareError, CompareLimits, RunRecord};
use serde::{Deserialize, Serialize};

/// Everything that differs between two runs: recipe, graph and environment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunDiff {
    /// The version of this format.
    pub schema_version: u32,
    /// The difference between the recipes.
    pub recipe: RecipeDiff,
    /// The difference between the graphs.
    pub graph: GraphDiff,
    /// The difference between the environments the manifests record.
    pub environment: EnvironmentDiff,
}

impl RunDiff {
    /// Whether nothing differs.
    pub fn is_empty(&self) -> bool {
        self.recipe.is_empty() && self.graph.is_empty() && self.environment.is_empty()
    }
}

/// Compares two runs by what they were made from: recipe, graph, and the environment their
/// manifests record. The losses of the runs are not part of it.
pub fn diff_runs(
    old: &RunRecord,
    new: &RunRecord,
    options: &DiffOptions,
    limits: &CompareLimits,
) -> Result<RunDiff, CompareError> {
    Ok(RunDiff {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        recipe: diff_recipes(old.recipe(), new.recipe(), options),
        graph: diff_graphs(old.graph(), new.graph(), limits)?,
        environment: diff_manifests(old.manifest(), new.manifest()),
    })
}
