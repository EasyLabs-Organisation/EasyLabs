//! The graphs of a project, read and written by the computing core.

use super::store::{GraphStore, LoadedGraph, SaveOver, SavedGraph, StoredGraph};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{BlockId, Graph};
use easylabs_workbench::{
    Core, CoreFailure, GraphBase, LayoutFile, ProjectInfo, TaskContext, VariantInfo, WbError,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The store of the program: everything goes to the core ([`Core::load_graph_with_layout`],
/// [`Core::save_graph_with_layout`]).
///
/// It remembers what each graph file held when this window last read or wrote it, and lets
/// the core replace the file only while it still holds that. The saves of the area run one
/// after the other, so each one builds on the one before it, also when several wait.
pub struct CoreGraphStore {
    core: Arc<dyn Core>,
    /// The fingerprint of each graph file, by project folder and path.
    known: Mutex<BTreeMap<(PathBuf, String), String>>,
}

impl std::fmt::Debug for CoreGraphStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CoreGraphStore")
            .finish_non_exhaustive()
    }
}

impl CoreGraphStore {
    /// The graphs `core` keeps.
    pub fn new(core: Arc<dyn Core>) -> Self {
        Self {
            core,
            known: Mutex::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, BTreeMap<(PathBuf, String), String>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl GraphStore for CoreGraphStore {
    fn available(&self) -> bool {
        true
    }

    fn load(
        &self,
        project: &ProjectInfo,
        path: &str,
        task: &TaskContext,
    ) -> Result<LoadedGraph, CoreFailure> {
        let read = self.core.load_graph_with_layout(project, path)?;
        // A graph nobody takes is not the one the window shows: what it knew stays.
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        self.known()
            .insert((project.folder.clone(), path.to_owned()), read.fingerprint);
        let (layout, layout_failure) = match read.layout {
            LayoutFile::Missing => (None, None),
            LayoutFile::Read(layout) => (Some(layout), None),
            LayoutFile::Unusable(failure) => (None, Some(failure)),
        };
        Ok(LoadedGraph {
            stored: StoredGraph {
                graph: read.graph,
                layout,
            },
            layout_failure,
        })
    }

    fn save(
        &self,
        project: &ProjectInfo,
        path: &str,
        graph: &Graph,
        layout: &GraphLayout,
        over: SaveOver,
        _task: &TaskContext,
    ) -> Result<SavedGraph, CoreFailure> {
        let file = (project.folder.clone(), path.to_owned());
        let base = match over {
            SaveOver::Anything => GraphBase::Any,
            SaveOver::Own => self
                .known()
                .get(&file)
                .cloned()
                .map_or(GraphBase::New, GraphBase::Read),
        };
        let saved = self
            .core
            .save_graph_with_layout(project, path, graph, layout, &base)?;
        self.known().insert(file, saved.fingerprint);
        Ok(SavedGraph {
            layout_failure: saved.layout_failure,
            set_aside: saved.set_aside,
        })
    }

    fn begin_new(&self, folder: &Path, path: &str) {
        self.known().remove(&(folder.to_owned(), path.to_owned()));
    }

    fn create_variant(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantInfo, CoreFailure> {
        self.core.create_variant(project, block)
    }

    fn discard_variant(&self, project: &ProjectInfo, block: &BlockId) -> Result<(), CoreFailure> {
        self.core.discard_variant(project, block)
    }
}
