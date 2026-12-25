//! Following the blocks of the open project on disk: once an editor saved the source of one,
//! the window takes the change over, reads the blocks again and has them checked.
//!
//! The window asks for the mark of their files, which is cheap, when it gets the focus back
//! and every few seconds while an area shows them. In between it asks for no frame.

use super::App;
use super::work::ReadBlocks;
use easylabs_workbench::{Msg, TaskHandle, TaskPoll};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// How long after one look at the files the next one comes while an area shows the blocks.
const EVERY: Duration = Duration::from_secs(2);

/// What the window knows of the files of the blocks.
#[derive(Debug, Default)]
pub(super) struct BlocksWatch {
    /// The mark of the files the blocks in the window were read from; none while no blocks
    /// are read, and with a core that gives no mark.
    read_at: Option<String>,
    /// The mark being asked for, with the project folder it is asked for.
    asking: Option<(PathBuf, TaskHandle<String>)>,
    /// When it was last asked for, by the clock of the window.
    asked_ms: u64,
    /// Whether the window had the focus at the last frame.
    focused: bool,
}

impl BlocksWatch {
    /// Forgets the project, when it closes or another one opens.
    pub(super) fn forget(&mut self) {
        if let Some((_, task)) = self.asking.take() {
            task.cancel();
        }
        self.read_at = None;
    }

    /// The mark that arrived, with the folder it is for. A mark that could not be read is
    /// asked for again at the next look.
    fn arrived(&mut self) -> Option<(PathBuf, String)> {
        let (_, task) = self.asking.as_ref()?;
        let mark = match task.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(result) => result.ok(),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        let (folder, _) = self.asking.take()?;
        Some((folder, mark?))
    }
}

impl App {
    /// Looks once per frame whether the files of the blocks changed.
    pub(super) fn watch_blocks(&mut self) {
        let focused = self.ctx.input(|input| input.focused);
        let watch = &mut self.ui.blocks_watch;
        let came_back = focused && !watch.focused;
        watch.focused = focused;
        let arrived = watch.arrived();
        let Some(project) = self.state.project.as_ref() else {
            return;
        };
        let reading = self.work.reads_blocks();
        let Some(read_at) = watch.read_at.as_ref().filter(|_| !reading) else {
            // The end of a read under way wakes the window.
            return;
        };
        if let Some((folder, mark)) = arrived
            && folder == project.info.folder
            && mark != *read_at
        {
            self.read_edited_blocks();
            return;
        }
        let shown = self
            .areas
            .get(self.state.area)
            .is_some_and(|view| view.shows_own_blocks());
        let now = self.services.clock.now_ms();
        let every = u64::try_from(EVERY.as_millis()).unwrap_or(u64::MAX);
        let due = now.saturating_sub(watch.asked_ms) >= every;
        if watch.asking.is_none() && (came_back || shown && due) {
            watch.asked_ms = now;
            let core = Arc::clone(&self.services.core);
            let info = project.info.clone();
            let folder = info.folder.clone();
            let task = self
                .tasks
                .spawn(Msg::new("task.watch_blocks"), false, move |_| {
                    core.blocks_mark(&info)
                });
            watch.asking = Some((folder, task));
        }
        if shown {
            self.ctx.request_repaint_after(EVERY);
        }
    }

    /// Takes the sources an editor changed over and reads the blocks again.
    pub(super) fn read_edited_blocks(&mut self) {
        if let Some(info) = self.state.project.as_ref().map(|open| open.info.clone()) {
            self.work
                .load_edited_blocks(&self.tasks, &self.services, info);
        }
    }

    /// The blocks of the open project were read.
    pub(super) fn blocks_read(&mut self, read: ReadBlocks) {
        self.blocks = read.blocks;
        self.ui.blocks_watch.read_at = read.mark;
        self.ui.blocks_watch.asked_ms = self.services.clock.now_ms();
        if let Some(failure) = read.not_taken {
            self.failure_notice("notice.blocks_not_taken", &failure, &[]);
        }
    }
}
