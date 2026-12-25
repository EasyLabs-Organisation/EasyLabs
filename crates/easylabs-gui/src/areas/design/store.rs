//! Where the area Design reads and writes its graphs and makes variants of blocks.
//!
//! The area talks to its store through the narrow trait [`GraphStore`]. The program runs with
//! [`CoreGraphStore`](super::CoreGraphStore), which hands everything to the computing core;
//! without a core, [`NoGraphStore`] says honestly that it cannot. The tests of the area
//! itself run with [`MemoryGraphStore`], which keeps graphs in memory and can hold a call
//! until the test lets it go.

use crate::GuiError;
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{BlockId, Graph};
use easylabs_workbench::{CoreFailure, ProjectInfo, TaskContext, VariantInfo, WbError};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

/// A graph as it is stored: the graph of the core and, beside it, the places of its nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredGraph {
    /// The graph.
    pub graph: Graph,
    /// The layout file beside it (`graphs/<name>.layout.json`), if there is one.
    pub layout: Option<GraphLayout>,
}

/// A graph that was read.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedGraph {
    /// The graph, with the places of its nodes as far as they could be read.
    pub stored: StoredGraph,
    /// Why the layout file beside it cannot be used, if there is one that cannot. It is
    /// replaced at the next save, and kept under another name then.
    pub layout_failure: Option<CoreFailure>,
}

impl From<StoredGraph> for LoadedGraph {
    fn from(stored: StoredGraph) -> Self {
        Self {
            stored,
            layout_failure: None,
        }
    }
}

/// What a save that wrote the graph has to say.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedGraph {
    /// Why the places of the nodes were not saved, if they were not. The graph was.
    pub layout_failure: Option<CoreFailure>,
    /// Where a layout file that could not be used is kept now, relative to the project.
    pub set_aside: Option<String>,
}

/// Which graph file a save may replace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOver {
    /// Only the one this window last read or wrote, or none. Another content is the work of
    /// someone else and stays; the failure then says so
    /// ([`CoreFailure::is_graph_changed`]).
    Own,
    /// Whatever is there: the user said so.
    Anything,
}

/// Reads and writes the graphs of a project and makes variants of blocks.
///
/// Every method that does work is called from a background task, never while a frame is
/// drawn. Paths are relative to the project folder and written with `/`, as the core
/// writes them (`graphs/main.json`). Methods that take a [`TaskContext`] stop early when
/// it is cancelled and leave nothing half written.
pub trait GraphStore: Send + Sync {
    /// Whether this store can read and write graphs at all. The area says so instead of
    /// offering what cannot work.
    fn available(&self) -> bool;

    /// Reads the graph file `path` and its layout file. A layout file that cannot be used
    /// does not keep the graph from being read ([`LoadedGraph::layout_failure`]).
    fn load(
        &self,
        project: &ProjectInfo,
        path: &str,
        task: &TaskContext,
    ) -> Result<LoadedGraph, CoreFailure>;

    /// Writes `graph` to `path`, replacing what `over` allows, and then `layout` beside it.
    /// If only the graph could be written, the save says so
    /// ([`SavedGraph::layout_failure`]).
    fn save(
        &self,
        project: &ProjectInfo,
        path: &str,
        graph: &Graph,
        layout: &GraphLayout,
        over: SaveOver,
        task: &TaskContext,
    ) -> Result<SavedGraph, CoreFailure>;

    /// The graph saved to `path` of the project in `folder` next is a new one, whatever
    /// this window knew of a file there. Never waits long: it is called while a frame is
    /// made.
    fn begin_new(&self, folder: &Path, path: &str) {
        let _ = (folder, path);
    }

    /// Copies the source of `block` into the project as a new block that can be changed.
    fn create_variant(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantInfo, CoreFailure>;

    /// Removes a variant made with [`create_variant`](Self::create_variant).
    fn discard_variant(&self, project: &ProjectInfo, block: &BlockId) -> Result<(), CoreFailure>;
}

/// The failure of a store that cannot do anything yet (`EL-GUI-012`).
fn not_available() -> CoreFailure {
    let error = GuiError::NoGraphStore;
    CoreFailure::other(error.code(), error.to_string())
}

/// No store: until the computing core reads and writes graphs, every call says so with
/// `EL-GUI-012`, and the area shows that instead of an empty graph.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoGraphStore;

impl GraphStore for NoGraphStore {
    fn available(&self) -> bool {
        false
    }

    fn load(
        &self,
        _project: &ProjectInfo,
        _path: &str,
        _task: &TaskContext,
    ) -> Result<LoadedGraph, CoreFailure> {
        Err(not_available())
    }

    fn save(
        &self,
        _project: &ProjectInfo,
        _path: &str,
        _graph: &Graph,
        _layout: &GraphLayout,
        _over: SaveOver,
        _task: &TaskContext,
    ) -> Result<SavedGraph, CoreFailure> {
        Err(not_available())
    }

    fn create_variant(
        &self,
        _project: &ProjectInfo,
        _block: &BlockId,
    ) -> Result<VariantInfo, CoreFailure> {
        Err(not_available())
    }

    fn discard_variant(&self, _project: &ProjectInfo, _block: &BlockId) -> Result<(), CoreFailure> {
        Err(not_available())
    }
}

/// Which call of a store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StoreCall {
    /// [`GraphStore::load`].
    Load,
    /// [`GraphStore::save`].
    Save,
    /// [`GraphStore::create_variant`].
    CreateVariant,
    /// [`GraphStore::discard_variant`].
    DiscardVariant,
}

/// A barrier a test raises before a call and lowers when the call may go on, or opens for
/// one call at a time, each with the outcome the test chose for it.
#[derive(Debug, Default)]
struct Barrier {
    gate: Mutex<Gate>,
    changed: Condvar,
}

/// The state of a [`Barrier`].
#[derive(Debug, Default)]
struct Gate {
    raised: bool,
    /// Calls let through one at a time while the barrier is raised, oldest first, each with
    /// its failure (`None`: it works).
    passes: std::collections::VecDeque<Option<CoreFailure>>,
    /// Calls waiting at the barrier now.
    waiting: usize,
}

/// What a call that passed a [`Barrier`] is to do.
enum Passed {
    /// Go on as usual.
    On,
    /// Fail with this.
    Fail(CoreFailure),
    /// The task was cancelled while it waited.
    Cancelled,
}

impl Barrier {
    /// Waits while the barrier is raised and no pass is left.
    fn pass(&self, task: &TaskContext) -> Passed {
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        gate.waiting += 1;
        let passed = loop {
            if task.is_cancelled() {
                break Passed::Cancelled;
            }
            if !gate.raised {
                break Passed::On;
            }
            if let Some(outcome) = gate.passes.pop_front() {
                break outcome.map_or(Passed::On, Passed::Fail);
            }
            // Looks at the cancel flag now and then; the test lowers the barrier at once.
            gate = self
                .changed
                .wait_timeout(gate, Duration::from_millis(5))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        };
        gate.waiting -= 1;
        drop(gate);
        self.changed.notify_all();
        passed
    }

    fn set(&self, raised: bool) {
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        gate.raised = raised;
        if !raised {
            gate.passes.clear();
        }
        drop(gate);
        self.changed.notify_all();
    }

    fn let_one_go(&self, failure: Option<CoreFailure>) {
        self.gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .passes
            .push_back(failure);
        self.changed.notify_all();
    }

    fn waiting(&self) -> usize {
        self.gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiting
    }
}

#[derive(Debug, Default)]
struct Memory {
    graphs: BTreeMap<(PathBuf, String), StoredGraph>,
    variants: BTreeMap<(PathBuf, BlockId), VariantInfo>,
    calls: BTreeMap<StoreCall, usize>,
    failures: BTreeMap<StoreCall, CoreFailure>,
    ended: BTreeMap<StoreCall, usize>,
}

/// A store that keeps graphs in memory, for tests: it can hold a call until the test lets
/// it go, fail a kind of call, and count the calls. It replaces whatever is there; what a
/// change from outside does is the matter of the store of the core.
#[derive(Debug, Clone)]
pub struct MemoryGraphStore {
    memory: Arc<Mutex<Memory>>,
    barriers: Arc<BTreeMap<StoreCall, Barrier>>,
}

impl Default for MemoryGraphStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryGraphStore {
    /// An empty store.
    pub fn new() -> Self {
        let barriers = [
            StoreCall::Load,
            StoreCall::Save,
            StoreCall::CreateVariant,
            StoreCall::DiscardVariant,
        ]
        .into_iter()
        .map(|call| (call, Barrier::default()))
        .collect();
        Self {
            memory: Arc::default(),
            barriers: Arc::new(barriers),
        }
    }

    fn memory(&self) -> std::sync::MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The same store with `graph` at `path` of the project in `folder`.
    #[must_use]
    pub fn with_graph(
        self,
        folder: &Path,
        path: &str,
        graph: Graph,
        layout: Option<GraphLayout>,
    ) -> Self {
        self.memory().graphs.insert(
            (folder.to_owned(), path.to_owned()),
            StoredGraph { graph, layout },
        );
        self
    }

    /// What is stored at `path` of the project in `folder`.
    pub fn stored(&self, folder: &Path, path: &str) -> Option<StoredGraph> {
        self.memory()
            .graphs
            .get(&(folder.to_owned(), path.to_owned()))
            .cloned()
    }

    /// How often `call` was made.
    pub fn calls(&self, call: StoreCall) -> usize {
        self.memory().calls.get(&call).copied().unwrap_or(0)
    }

    /// Lets every `call` fail with `failure` from now on, or work again with `None`.
    pub fn set_failure(&self, call: StoreCall, failure: Option<CoreFailure>) {
        let mut memory = self.memory();
        match failure {
            Some(failure) => memory.failures.insert(call, failure),
            None => memory.failures.remove(&call),
        };
    }

    /// Holds every `call` that comes from now on until [`release`](Self::release); a
    /// cancelled task stops waiting.
    pub fn hold(&self, call: StoreCall) {
        if let Some(barrier) = self.barriers.get(&call) {
            barrier.set(true);
        }
    }

    /// Lets the held `call`s go on.
    pub fn release(&self, call: StoreCall) {
        if let Some(barrier) = self.barriers.get(&call) {
            barrier.set(false);
        }
    }

    /// Lets one held `call` go on, the one that waits longest (or the next to come), while
    /// the others stay held: it fails with `failure`, or works with `None`. A test ends
    /// held saves one by one this way, each at the moment it chooses.
    pub fn let_one_go(&self, call: StoreCall, failure: Option<CoreFailure>) {
        if let Some(barrier) = self.barriers.get(&call) {
            barrier.let_one_go(failure);
        }
    }

    /// How many `call`s wait at their barrier now.
    pub fn held(&self, call: StoreCall) -> usize {
        self.barriers.get(&call).map_or(0, Barrier::waiting)
    }

    /// How many `call`s have ended, whether they worked or not.
    pub fn ended(&self, call: StoreCall) -> usize {
        self.memory().ended.get(&call).copied().unwrap_or(0)
    }

    /// Puts `stored` at `path` of the project in `folder`, as another program that writes
    /// the file would.
    pub fn put(&self, folder: &Path, path: &str, stored: StoredGraph) {
        self.memory()
            .graphs
            .insert((folder.to_owned(), path.to_owned()), stored);
    }

    /// Counts `call`, waits at its barrier, and gives its failure if one is set.
    fn enter(&self, call: StoreCall, task: &TaskContext) -> Result<(), CoreFailure> {
        *self.memory().calls.entry(call).or_insert(0) += 1;
        let passed = match self.barriers.get(&call) {
            Some(barrier) => barrier.pass(task),
            None => Passed::On,
        };
        match passed {
            Passed::On => {}
            Passed::Fail(failure) => return Err(failure),
            Passed::Cancelled => return Err(WbError::Cancelled.into()),
        }
        match self.memory().failures.get(&call) {
            Some(failure) => Err(failure.clone()),
            None => Ok(()),
        }
    }

    /// Counts the end of `call` and hands `result` on.
    fn end<T>(&self, call: StoreCall, result: Result<T, CoreFailure>) -> Result<T, CoreFailure> {
        *self.memory().ended.entry(call).or_insert(0) += 1;
        result
    }
}

impl GraphStore for MemoryGraphStore {
    fn available(&self) -> bool {
        true
    }

    fn load(
        &self,
        project: &ProjectInfo,
        path: &str,
        task: &TaskContext,
    ) -> Result<LoadedGraph, CoreFailure> {
        if let Err(failure) = self.enter(StoreCall::Load, task) {
            return self.end(StoreCall::Load, Err(failure));
        }
        let found = self.stored(&project.folder, path).map(LoadedGraph::from);
        let found = found.ok_or_else(|| {
            WbError::NotFound {
                what: "graph",
                name: path.to_owned(),
            }
            .into()
        });
        self.end(StoreCall::Load, found)
    }

    fn save(
        &self,
        project: &ProjectInfo,
        path: &str,
        graph: &Graph,
        layout: &GraphLayout,
        _over: SaveOver,
        task: &TaskContext,
    ) -> Result<SavedGraph, CoreFailure> {
        if let Err(failure) = self.enter(StoreCall::Save, task) {
            return self.end(StoreCall::Save, Err(failure));
        }
        self.memory().graphs.insert(
            (project.folder.clone(), path.to_owned()),
            StoredGraph {
                graph: graph.clone(),
                layout: Some(layout.clone()),
            },
        );
        self.end(StoreCall::Save, Ok(SavedGraph::default()))
    }

    fn create_variant(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantInfo, CoreFailure> {
        self.enter(StoreCall::CreateVariant, &TaskContext::detached())?;
        let mut memory = self.memory();
        let mut number = 1;
        let id = loop {
            let candidate = BlockId::new(format!("{block}_variant_{number}"));
            if !memory
                .variants
                .contains_key(&(project.folder.clone(), candidate.clone()))
            {
                break candidate;
            }
            number += 1;
        };
        let info = VariantInfo {
            block: id.clone(),
            origin: block.clone(),
            file: PathBuf::from(format!("blocks/{id}.formula")),
        };
        memory
            .variants
            .insert((project.folder.clone(), id), info.clone());
        Ok(info)
    }

    fn discard_variant(&self, project: &ProjectInfo, block: &BlockId) -> Result<(), CoreFailure> {
        self.enter(StoreCall::DiscardVariant, &TaskContext::detached())?;
        self.memory()
            .variants
            .remove(&(project.folder.clone(), block.clone()))
            .map(|_| ())
            .ok_or_else(|| {
                WbError::NotFound {
                    what: "block",
                    name: block.to_string(),
                }
                .into()
            })
    }
}
