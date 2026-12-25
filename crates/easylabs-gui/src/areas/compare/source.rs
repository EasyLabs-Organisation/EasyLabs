//! Where the area Compare gets the graph a run was computed from.
//!
//! The core keeps a copy of that graph beside each run. The area asks for it through the
//! narrow trait [`RunGraphs`]; the program answers with [`CoreRunGraphs`]. A run without the
//! copy (an old one, or one whose folder was cleaned up) gives none; the area then tries the
//! graph file of the project and uses it only if its fingerprint is the one the run pins,
//! and otherwise says plainly that the graph of the run is not there.

use easylabs_ir::Graph;
use easylabs_workbench::{Core, CoreFailure, ProjectInfo, RunId};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Where the area gets the graph a run was computed from.
///
/// Called only from a background task, never while a frame is drawn.
pub trait RunGraphs: Send + Sync {
    /// The graph run `run` of `project` was computed from, as the core keeps it beside the
    /// run. `Ok(None)` if there is no such copy; a failure if it could not be read.
    fn run_graph(&self, project: &ProjectInfo, run: &RunId) -> Result<Option<Graph>, CoreFailure>;
}

/// The copies the core keeps beside the runs: what the program has.
#[derive(Clone)]
pub struct CoreRunGraphs {
    core: Arc<dyn Core>,
}

impl std::fmt::Debug for CoreRunGraphs {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CoreRunGraphs")
            .finish_non_exhaustive()
    }
}

impl CoreRunGraphs {
    /// The graphs `core` keeps beside its runs.
    pub fn new(core: Arc<dyn Core>) -> Self {
        Self { core }
    }
}

impl RunGraphs for CoreRunGraphs {
    fn run_graph(&self, project: &ProjectInfo, run: &RunId) -> Result<Option<Graph>, CoreFailure> {
        self.core.run_graph(project, run)
    }
}

/// No source of the graphs of runs: what the area has without a core.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRunGraphs;

impl RunGraphs for NoRunGraphs {
    fn run_graph(
        &self,
        _project: &ProjectInfo,
        _run: &RunId,
    ) -> Result<Option<Graph>, CoreFailure> {
        Ok(None)
    }
}

/// Graphs of runs held in memory, by run: for tests, and for a caller that has them from
/// elsewhere.
#[derive(Debug, Default)]
pub struct KnownRunGraphs {
    graphs: Mutex<BTreeMap<RunId, Graph>>,
}

impl KnownRunGraphs {
    /// No graph yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps `graph` as the graph of `run`.
    pub fn insert(&self, run: RunId, graph: Graph) {
        self.graphs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(run, graph);
    }
}

impl RunGraphs for KnownRunGraphs {
    fn run_graph(&self, _project: &ProjectInfo, run: &RunId) -> Result<Option<Graph>, CoreFailure> {
        Ok(self
            .graphs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(run)
            .cloned())
    }
}
