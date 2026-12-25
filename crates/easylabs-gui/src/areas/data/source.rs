//! Where the area Data gets its datasets from: the trait [`DatasetSource`].
//!
//! Until the computing core can list, import and preview datasets, the window uses
//! [`NoDatasets`], and the area says honestly that these steps are not available yet.
//! [`CoreDatasets`] passes every call on to a gateway [`Core`] that can do them.

use easylabs_workbench::{
    Core, CoreFailure, CoreMethod, DatasetAdded, DatasetInfo, DatasetPreview, DatasetUse, HoldOut,
    ProjectInfo, TaskContext, UnusableDatasets, WbError,
};
use std::path::Path;
use std::sync::Arc;

/// Lists, imports and previews the datasets of a project for the area Data.
///
/// Every method except [`available`](Self::available) may take long and is only called
/// from a background task, never while a frame is drawn. Each looks at `task` often, stops
/// early when it is cancelled (answering with [`WbError::Cancelled`]) and leaves nothing
/// half made. A source writes only inside the project folder, and never replaces a file
/// that is there.
pub trait DatasetSource: Send + Sync {
    /// Whether this source can work with datasets at all. When it cannot, the area shows
    /// why instead of an empty list, and offers no import.
    fn available(&self) -> bool;

    /// The datasets of `project`, each with the state of its splits.
    fn datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<DatasetInfo>, CoreFailure>;

    /// The datasets of text that are there and cannot be used: damaged ones and what stopped
    /// steps left. A source without a way of its own has none.
    fn unusable_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<UnusableDatasets, CoreFailure> {
        let _ = (project, task);
        Ok(UnusableDatasets::default())
    }

    /// Removes what the stopped step called `dataset` left, and gives how many files that were.
    /// A source without a way of its own answers [`WbError::NotAvailable`].
    fn remove_unfinished(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        let _ = (project, dataset, task);
        Err(not_available("remove_unfinished"))
    }

    /// What uses the dataset called `dataset`: what the person has to know before it is removed.
    /// A source without a way of its own answers [`WbError::NotAvailable`].
    fn dataset_use(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<DatasetUse, CoreFailure> {
        let _ = (project, dataset, task);
        Err(not_available("dataset_use"))
    }

    /// Removes the dataset called `dataset` with its files, and gives how many files that were.
    /// The file it was added from stays. It is refused while a run computes with the dataset,
    /// and if one of its files was changed. A source without a way of its own answers
    /// [`WbError::NotAvailable`].
    fn remove_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        let _ = (project, dataset, task);
        Err(not_available("remove_dataset"))
    }

    /// Takes `file` into `project` as a new dataset, with a part of it held back for checking
    /// if `hold_out` says so, and gives its description and what became of that part.
    /// Reports progress through `task`.
    fn import_dataset(
        &self,
        project: &ProjectInfo,
        file: &Path,
        hold_out: Option<HoldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure>;

    /// Makes the new dataset `name` of `dataset` in `project`, with a part of it held back for
    /// checking; `dataset` stays as it is. A source without a way of its own answers
    /// [`WbError::NotAvailable`].
    fn hold_out_part(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        name: &str,
        hold_out: HoldOut,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        let _ = (project, dataset, name, hold_out, task);
        Err(not_available("hold_out_part"))
    }

    /// At most the first `items` entries of `split` of `dataset`.
    fn preview_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        split: &str,
        items: usize,
        task: &TaskContext,
    ) -> Result<DatasetPreview, CoreFailure>;
}

/// No datasets: the computing core cannot list, import or preview them yet.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoDatasets;

/// The answer of a source that cannot do the step `method`, as [`NoDatasets`] gives it to
/// every call.
fn not_available(method: &'static str) -> CoreFailure {
    WbError::NotAvailable { method }.into()
}

impl DatasetSource for NoDatasets {
    fn available(&self) -> bool {
        false
    }

    fn datasets(
        &self,
        _project: &ProjectInfo,
        _task: &TaskContext,
    ) -> Result<Vec<DatasetInfo>, CoreFailure> {
        Err(not_available("datasets"))
    }

    fn import_dataset(
        &self,
        _project: &ProjectInfo,
        _file: &Path,
        _hold_out: Option<HoldOut>,
        _task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        Err(not_available("import_dataset"))
    }

    fn preview_dataset(
        &self,
        _project: &ProjectInfo,
        _dataset: &str,
        _split: &str,
        _items: usize,
        _task: &TaskContext,
    ) -> Result<DatasetPreview, CoreFailure> {
        Err(not_available("preview_dataset"))
    }
}

/// The datasets of a core, through its gateway [`Core`].
#[derive(Clone)]
pub struct CoreDatasets {
    core: Arc<dyn Core>,
}

impl CoreDatasets {
    /// The datasets of `core`.
    pub fn new(core: Arc<dyn Core>) -> Self {
        Self { core }
    }
}

impl std::fmt::Debug for CoreDatasets {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CoreDatasets")
            .finish_non_exhaustive()
    }
}

/// Stops with [`WbError::Cancelled`] if `task` was cancelled.
fn go_on(task: &TaskContext) -> Result<(), CoreFailure> {
    if task.is_cancelled() {
        Err(WbError::Cancelled.into())
    } else {
        Ok(())
    }
}

impl DatasetSource for CoreDatasets {
    fn available(&self) -> bool {
        true
    }

    fn datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<DatasetInfo>, CoreFailure> {
        go_on(task)?;
        let found = self.core.datasets(project, task)?;
        go_on(task)?;
        Ok(found)
    }

    /// A core without the call has none to tell.
    fn unusable_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<UnusableDatasets, CoreFailure> {
        go_on(task)?;
        let missing = not_available(CoreMethod::UnusableDatasets.name());
        match self.core.unusable_datasets(project, task) {
            Err(failure) if failure.code == missing.code => Ok(UnusableDatasets::default()),
            found => found,
        }
    }

    fn remove_unfinished(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.core.remove_media_leftovers(project, dataset, task)
    }

    fn dataset_use(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<DatasetUse, CoreFailure> {
        go_on(task)?;
        self.core.dataset_use(project, dataset, task)
    }

    fn remove_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.core.remove_dataset(project, dataset, task)
    }

    fn import_dataset(
        &self,
        project: &ProjectInfo,
        file: &Path,
        hold_out: Option<HoldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        go_on(task)?;
        self.core.import_dataset(project, file, hold_out, task)
    }

    fn hold_out_part(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        name: &str,
        hold_out: HoldOut,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        go_on(task)?;
        self.core
            .hold_out_part(project, dataset, name, hold_out, task)
    }

    fn preview_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        split: &str,
        items: usize,
        task: &TaskContext,
    ) -> Result<DatasetPreview, CoreFailure> {
        go_on(task)?;
        let preview = self.core.preview_dataset(project, dataset, split, items)?;
        go_on(task)?;
        Ok(preview)
    }
}
