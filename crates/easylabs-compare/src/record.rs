//! The run as the Compare area knows it: manifest, recipe, graph and what the log says.

use crate::{
    CompareError, CompareLimits, CurveOptions, CurvePoint, LossCurve, RunHistory, RunSummary,
    diff::check_graph,
};
use easylabs_ir::{EventLog, Graph, JsonFile, Limits, Recipe, RunManifest};

/// One run, checked: its manifest, its recipe, its graph and its history.
///
/// Everything a record holds was checked when it was made, so a record cannot hold a recipe
/// that is not the one its manifest pins, nor a log of another run.
#[derive(Debug, Clone, PartialEq)]
pub struct RunRecord {
    manifest: RunManifest,
    recipe: Recipe,
    graph: Graph,
    history: RunHistory,
}

impl RunRecord {
    /// Makes a record of a run, finished or still going.
    ///
    /// All of it is untrusted and checked: the values of the manifest against `allowed`,
    /// the limits that apply on this machine (never against the limits the manifest
    /// records); the recipe against the limits the manifest records, which the check of the
    /// manifest has held to `allowed`; that the recipe and the graph are the ones the
    /// manifest pins by their fingerprints; the size of the graph and that no node id is
    /// used twice; and the log (see [`RunHistory::from_log`]). The log may not state a step
    /// beyond the steps of the recipe.
    ///
    /// `allowed` comes from the caller, who has it from
    /// [`EffectiveProfile::run_limits`](easylabs_ir::EffectiveProfile::run_limits) or
    /// [`EffectiveProfile::reading_limits`](easylabs_ir::EffectiveProfile::reading_limits)
    /// for the project the run belongs to.
    pub fn new(
        manifest: RunManifest,
        recipe: Recipe,
        graph: Graph,
        log: &EventLog,
        allowed: &Limits,
        limits: &CompareLimits,
    ) -> Result<Self, CompareError> {
        manifest
            .check(allowed)
            .map_err(|source| CompareError::InvalidFile {
                what: "run manifest",
                source,
            })?;
        recipe
            .check(&manifest.limits)
            .map_err(|source| CompareError::InvalidFile {
                what: "recipe",
                source,
            })?;
        let recipe_pin = recipe
            .fingerprint()
            .map_err(|source| CompareError::InvalidFile {
                what: "recipe",
                source,
            })?;
        if recipe_pin != manifest.recipe_sha256 {
            return Err(CompareError::PinMismatch { what: "recipe" });
        }
        check_graph(&graph, limits)?;
        let graph_pin = graph.fingerprint().map_err(CompareError::Graph)?;
        if graph_pin != manifest.graph_sha256 {
            return Err(CompareError::PinMismatch { what: "graph" });
        }
        let history = RunHistory::from_log(log, &manifest, Some(recipe.steps), limits)?;
        Ok(Self {
            manifest,
            recipe,
            graph,
            history,
        })
    }

    /// The manifest of the run.
    pub fn manifest(&self) -> &RunManifest {
        &self.manifest
    }

    /// The recipe of the run.
    pub fn recipe(&self) -> &Recipe {
        &self.recipe
    }

    /// The graph of the run.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The history the log tells.
    pub fn history(&self) -> &RunHistory {
        &self.history
    }

    /// The name of the run.
    pub fn run_id(&self) -> &str {
        &self.manifest.run_id
    }

    /// The summary of the run.
    pub fn summary(&self) -> &RunSummary {
        &self.history.summary
    }

    /// The loss curve of the run.
    pub fn curve(&self) -> &LossCurve {
        self.history.curve()
    }

    /// The loss curve for display; see [`RunHistory::curve_points`].
    pub fn curve_points(&self, options: &CurveOptions) -> Result<Vec<CurvePoint>, CompareError> {
        self.history.curve_points(options)
    }
}
