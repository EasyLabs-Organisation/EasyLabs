//! The background tasks of the area: reading, saving, checking and arranging a graph, making a
//! variant of a block and opening its file in an editor.
//!
//! Each task is made from a copy of what it needs and carries the [`DocStamp`] of the
//! document it was made for. Its result is taken only if the document open now is the same
//! document at the same revision; otherwise it is dropped (a check, an arrangement) or
//! counts for an older state (a save).

use super::store::{GraphStore, LoadedGraph, SaveOver, SavedGraph};
use crate::saving::{WriteEnd, WriteId};
use crate::services::ExternalOpener;
use easylabs_graph_model::{DocStamp, GraphLayout};
use easylabs_graph_view::{LayoutJob, PreparedLayout};
use easylabs_ir::{BlockId, Graph, NodeId};
use easylabs_workbench::{
    Core, CoreFailure, GraphCheck, Msg, ProjectInfo, TaskHandle, TaskId, TaskPoll, TaskRunner,
    VariantInfo, WbError,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

/// A task with the document state it was made for.
pub struct Stamped<T> {
    /// The document and revision the task works on.
    pub stamp: DocStamp,
    /// The task.
    pub task: TaskHandle<T>,
}

/// What an ended task gave, with the stamp it was made for.
pub enum Ended<T> {
    /// It worked.
    Done(DocStamp, T),
    /// It failed; a cancelled task does not count as failed.
    Failed(DocStamp, CoreFailure),
}

/// Looks at `slot`: the result once the task ended, and the slot empty again.
fn poll_stamped<T>(slot: &mut Option<Stamped<T>>) -> Option<Ended<T>> {
    let running = slot.as_ref()?;
    match running.task.poll() {
        TaskPoll::Running(_) => None,
        TaskPoll::Done(result) => {
            let stamp = running.stamp;
            *slot = None;
            match result {
                Ok(value) => Some(Ended::Done(stamp, value)),
                Err(failure) if failure.is_cancelled() => None,
                Err(failure) => Some(Ended::Failed(stamp, failure)),
            }
        }
        TaskPoll::Cancelled | TaskPoll::Collected => {
            *slot = None;
            None
        }
    }
}

/// A save under way: its number, the document it writes, and the task. The revision it
/// writes is kept by the document ([`DocSaves`](crate::saving::DocSaves)).
pub struct Saving {
    /// The project folder and the path of the graph it writes.
    pub file: (PathBuf, String),
    /// Its number.
    pub write: WriteId,
    /// The document and revision it writes.
    pub stamp: DocStamp,
    /// The task.
    pub task: TaskHandle<SavedGraph>,
}

/// How a save ended.
pub struct SaveEnded {
    /// Its number.
    pub write: WriteId,
    /// The document and revision it wrote.
    pub stamp: DocStamp,
    /// Whether it wrote.
    pub end: WriteEnd,
    /// What a save that wrote the graph has to say. With a
    /// [`layout_failure`](SavedGraph::layout_failure) the disk holds the graph without the
    /// places of its nodes, so `end` is not [`WriteEnd::Wrote`].
    pub saved: Option<SavedGraph>,
    /// Why it failed, if it failed.
    pub failure: Option<CoreFailure>,
}

/// A graph being read.
pub struct Loading {
    /// The project folder it belongs to.
    pub folder: PathBuf,
    /// Its path in the project.
    pub path: String,
    /// The task.
    pub task: TaskHandle<LoadedGraph>,
}

/// A variant being discarded, and the node it was offered for.
#[derive(Debug)]
pub struct Discarding {
    /// The node.
    pub node: NodeId,
    /// The variant.
    pub block: BlockId,
    /// The task.
    pub task: TaskHandle<()>,
}

/// What a variant is being made from.
pub struct MakingVariant {
    /// The node it was asked for.
    pub node: NodeId,
    /// The block the variant copies.
    pub block: BlockId,
    /// The task.
    pub task: TaskHandle<VariantInfo>,
}

/// The background tasks of the area.
#[derive(Default)]
pub struct Work {
    /// Reading a graph.
    pub loading: Option<Loading>,
    /// The saves under way, oldest first. They run one after the other on the thread for
    /// saves, so they end in this order, and the last one that worked is what is on disk.
    pub saving: VecDeque<Saving>,
    /// Checking the graph.
    pub checking: Option<Stamped<GraphCheck>>,
    /// Arranging the nodes or switching the flow direction.
    pub arranging: Option<Stamped<PreparedLayout>>,
    /// Making a variant.
    pub variant: Option<MakingVariant>,
    /// Discarding a variant.
    pub discarding: Option<Discarding>,
    /// Opening the file of a block in an editor.
    pub editor: Option<TaskHandle<()>>,
}

impl Work {
    /// Whether any task runs.
    pub fn is_busy(&self) -> bool {
        self.loading.is_some()
            || !self.saving.is_empty()
            || self.checking.is_some()
            || self.arranging.is_some()
            || self.variant.is_some()
            || self.discarding.is_some()
            || self.editor.is_some()
    }

    /// Starts reading `path` of `project`; a read under way is cancelled.
    pub fn load(
        &mut self,
        tasks: &TaskRunner,
        store: &Arc<dyn GraphStore>,
        project: &ProjectInfo,
        path: &str,
    ) {
        if let Some(old) = self.loading.take() {
            old.task.cancel();
        }
        let store = Arc::clone(store);
        let project_now = project.clone();
        let wanted = path.to_owned();
        let task = tasks.spawn(Msg::new("task.design_load"), true, move |task| {
            store.load(&project_now, &wanted, task)
        });
        self.loading = Some(Loading {
            folder: project.folder.clone(),
            path: path.to_owned(),
            task,
        });
    }

    /// Starts saving `graph` with `layout`, the document at `stamp`, as the write `write`,
    /// replacing what `over` allows; a save under way goes on, and ends first.
    #[allow(clippy::too_many_arguments)]
    pub fn save(
        &mut self,
        tasks: &TaskRunner,
        store: &Arc<dyn GraphStore>,
        project: &ProjectInfo,
        path: &str,
        graph: Graph,
        layout: GraphLayout,
        over: SaveOver,
        stamp: DocStamp,
        write: WriteId,
    ) {
        let file = (project.folder.clone(), path.to_owned());
        let store = Arc::clone(store);
        let project = project.clone();
        let path = path.to_owned();
        let task = tasks.spawn_save(Msg::new("task.design_save"), move |task| {
            store.save(&project, &path, &graph, &layout, over, task)
        });
        self.saving.push_back(Saving {
            file,
            write,
            stamp,
            task,
        });
    }

    /// Starts checking `graph` at `stamp` with the core; an older check is cancelled.
    pub fn check(
        &mut self,
        tasks: &TaskRunner,
        core: &Arc<dyn Core>,
        project: &ProjectInfo,
        graph: Graph,
        stamp: DocStamp,
    ) {
        if let Some(old) = self.checking.take() {
            old.task.cancel();
        }
        let core = Arc::clone(core);
        let project = project.clone();
        let task = tasks.spawn(Msg::new("task.design_check"), true, move |task| {
            let check = core.check_graph(&project, &graph, None, task)?;
            if task.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            Ok(check)
        });
        self.checking = Some(Stamped { stamp, task });
    }

    /// Starts `job`, made for `stamp`; an arrangement under way is cancelled.
    pub fn arrange(&mut self, tasks: &TaskRunner, job: LayoutJob, stamp: DocStamp) {
        if let Some(old) = self.arranging.take() {
            old.task.cancel();
        }
        let task = tasks.spawn(Msg::new("task.design_arrange"), true, move |task| {
            let prepared = job
                .run()
                .map_err(|error| CoreFailure::other(error.code(), error.to_string()))?;
            if task.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            Ok(prepared)
        });
        self.arranging = Some(Stamped { stamp, task });
    }

    /// Starts making a variant of `block`, which `node` runs.
    pub fn make_variant(
        &mut self,
        tasks: &TaskRunner,
        store: &Arc<dyn GraphStore>,
        project: &ProjectInfo,
        node: NodeId,
        block: BlockId,
    ) {
        let store = Arc::clone(store);
        let project = project.clone();
        let wanted = block.clone();
        let task = tasks.spawn(Msg::new("task.design_variant"), false, move |_| {
            store.create_variant(&project, &wanted)
        });
        self.variant = Some(MakingVariant { node, block, task });
    }

    /// Starts discarding the variant `block`, which was offered for `node`.
    pub fn discard_variant(
        &mut self,
        tasks: &TaskRunner,
        store: &Arc<dyn GraphStore>,
        project: &ProjectInfo,
        node: NodeId,
        block: BlockId,
    ) {
        let store = Arc::clone(store);
        let project = project.clone();
        let wanted = block.clone();
        let task = tasks.spawn(Msg::new("task.design_discard"), false, move |_| {
            store.discard_variant(&project, &wanted)
        });
        self.discarding = Some(Discarding { node, block, task });
    }

    /// Opens `file` of the project in `folder` in an editor, with `opener`.
    pub fn open_in_editor(
        &mut self,
        tasks: &TaskRunner,
        opener: &Arc<dyn ExternalOpener>,
        folder: PathBuf,
        file: PathBuf,
    ) {
        let opener = Arc::clone(opener);
        let task = tasks.spawn(Msg::new("task.design_editor"), false, move |_| {
            opener
                .open_in_editor(&folder, &file)
                .map_err(|error| CoreFailure::other(error.code(), error.to_string()))
        });
        self.editor = Some(task);
    }

    /// The failure of opening an editor, once it ended.
    pub fn poll_editor(&mut self) -> Option<Result<(), CoreFailure>> {
        let result = match self.editor.as_ref()?.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(result) => Some(result),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        self.editor = None;
        result
    }

    /// The end of the read, if it ended: the path with the graph or the failure. A read the
    /// user cancelled fails as cancelled, so that the area can offer it again; one that was
    /// replaced or dropped is not looked at any more.
    pub fn poll_load(&mut self) -> Option<(PathBuf, String, Result<LoadedGraph, CoreFailure>)> {
        let loading = self.loading.as_ref()?;
        let result = match loading.task.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(result) => result,
            TaskPoll::Cancelled | TaskPoll::Collected => Err(WbError::Cancelled.into()),
        };
        let loading = self.loading.take()?;
        Some((loading.folder, loading.path, result))
    }

    /// Whether a save of `path` in the project in `folder` is under way: a read of it waits
    /// until the save has ended, so that it never reads what is about to be replaced.
    pub fn saving_file(&self, folder: &std::path::Path, path: &str) -> bool {
        self.saving
            .iter()
            .any(|saving| saving.file.0 == folder && saving.file.1 == path)
    }

    /// Every save that ended since the last call, in the order they were started; each
    /// leaves the list of saves under way. Every save is looked at, not only the oldest:
    /// how they ended is sorted out by the document, whatever the order.
    pub fn poll_saves(&mut self) -> Vec<SaveEnded> {
        let mut ended = Vec::new();
        self.saving.retain(|saving| {
            let (end, saved, failure) = match saving.task.poll() {
                TaskPoll::Running(_) => return true,
                // Half of it is on disk: neither what is shown nor what was there before.
                TaskPoll::Done(Ok(saved)) if saved.layout_failure.is_some() => {
                    (WriteEnd::Lost, Some(saved), None)
                }
                TaskPoll::Done(Ok(saved)) => (WriteEnd::Wrote, Some(saved), None),
                // The file holds the work of someone else, not what was read from it.
                TaskPoll::Done(Err(failure)) if failure.is_graph_changed() => {
                    (WriteEnd::Lost, None, Some(failure))
                }
                TaskPoll::Done(Err(failure)) => (WriteEnd::Failed, None, Some(failure)),
                // A save cannot be cancelled; one whose result is gone may or may not have
                // written.
                TaskPoll::Cancelled | TaskPoll::Collected => (WriteEnd::Lost, None, None),
            };
            ended.push(SaveEnded {
                write: saving.write,
                stamp: saving.stamp,
                end,
                saved,
                failure,
            });
            false
        });
        ended
    }

    /// The end of the check, if it ended.
    pub fn poll_check(&mut self) -> Option<Ended<GraphCheck>> {
        poll_stamped(&mut self.checking)
    }

    /// The end of the arrangement, if it ended.
    pub fn poll_arrange(&mut self) -> Option<Ended<PreparedLayout>> {
        poll_stamped(&mut self.arranging)
    }

    /// The end of making a variant, if it ended: the node it was asked for, the block it
    /// copies and the result.
    pub fn poll_variant(&mut self) -> Option<(NodeId, BlockId, Result<VariantInfo, CoreFailure>)> {
        let making = self.variant.as_ref()?;
        let result = match making.task.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(result) => result,
            TaskPoll::Cancelled | TaskPoll::Collected => {
                self.variant = None;
                return None;
            }
        };
        let making = self.variant.take()?;
        Some((making.node, making.block, result))
    }

    /// The end of discarding a variant, if it ended: the node, the variant and the result.
    pub fn poll_discard(&mut self) -> Option<(NodeId, BlockId, Result<(), CoreFailure>)> {
        let result = match self.discarding.as_ref()?.task.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(result) => Some(result),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        let ended = self.discarding.take()?;
        Some((ended.node, ended.block, result?))
    }

    /// Cancels the task `id` if it is one of these; `true` if it was.
    pub fn cancel(&self, id: TaskId) -> bool {
        let loading = self
            .loading
            .as_ref()
            .filter(|loading| loading.task.id() == id)
            .map(|loading| loading.task.cancel());
        let checking = self
            .checking
            .as_ref()
            .filter(|checking| checking.task.id() == id)
            .map(|checking| checking.task.cancel());
        let arranging = self
            .arranging
            .as_ref()
            .filter(|arranging| arranging.task.id() == id)
            .map(|arranging| arranging.task.cancel());
        loading.or(checking).or(arranging).unwrap_or(false)
    }

    /// Cancels every task that belongs to the open graph, for example when the project
    /// closes. A save goes on: what it writes was asked for.
    pub fn drop_graph_tasks(&mut self) {
        for task in [
            self.loading.take().map(|loading| loading.task.cancel()),
            self.checking.take().map(|checking| checking.task.cancel()),
            self.arranging
                .take()
                .map(|arranging| arranging.task.cancel()),
        ] {
            let _ = task;
        }
    }
}
