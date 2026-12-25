//! Following the agents of the open project: how many of their proposals wait, for the
//! button in the status bar, and what the window "Agents" does to the files of the project.
//!
//! Whether agents may read the project at all is asked once when it opens. Only while they
//! may, the number of waiting proposals is asked for again every few seconds, which counts
//! files and reads none. A core that cannot say leaves everything as it was.
//!
//! Whether a change was broken off half way is asked when the project opens, when the person
//! comes back to the window and after a decision, whether agents may read the project or not:
//! a file may hold part of that change.

use super::App;
use crate::windows::Written;
use easylabs_egui_kit::a11y;
use easylabs_workbench::{Area, Msg, TaskHandle, TaskPoll};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// How long after one look at the proposals the next one comes.
const EVERY: Duration = Duration::from_secs(5);

/// What one look brought.
#[derive(Debug, Default, Clone, Copy)]
struct Found {
    /// How many proposals wait; none while the project is not open to agents.
    waiting: Option<usize>,
    /// How many changes were broken off; none if this look did not ask for them.
    broken_off: Option<usize>,
}

/// What the window frame knows of the proposals of agents.
#[derive(Debug, Default)]
pub(super) struct AgentsWatch {
    /// How many wait; none while the project is not open to agents.
    waiting: Option<usize>,
    /// How many changes were broken off half way.
    broken_off: usize,
    asking: Option<(PathBuf, TaskHandle<Found>)>,
    /// When it was last asked for, by the clock of the window; none if not yet.
    asked_ms: Option<u64>,
    /// Whether the window had the focus at the last frame.
    focused: bool,
    /// Whether the open graph had changes that were not saved at the last frame.
    unsaved: bool,
}

impl AgentsWatch {
    /// How many proposals wait, if there are any and the project is open to agents.
    pub(super) fn waiting(&self) -> Option<usize> {
        self.waiting.filter(|count| *count > 0)
    }

    /// How many changes were broken off half way, if any were.
    pub(super) fn broken_off(&self) -> Option<usize> {
        Some(self.broken_off).filter(|count| *count > 0)
    }

    /// Asks again as soon as possible: what agents may do changed.
    pub(super) fn ask_again(&mut self) {
        self.asked_ms = None;
    }

    /// Forgets the project, when it closes or another one opens.
    pub(super) fn forget(&mut self) {
        *self = Self {
            focused: self.focused,
            ..Self::default()
        };
    }

    /// The answer that arrived, with the folder it is for.
    fn arrived(&mut self) -> Option<(PathBuf, Found)> {
        let (_, task) = self.asking.as_ref()?;
        let found = match task.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(result) => result.unwrap_or_default(),
            TaskPoll::Cancelled | TaskPoll::Collected => Found::default(),
        };
        let (folder, _) = self.asking.take()?;
        Some((folder, found))
    }
}

impl App {
    /// Looks once per frame at how many proposals wait and at the window "Agents", in this
    /// order: what the first look finds is read in the same frame.
    pub(super) fn watch_agents(&mut self) {
        self.watch_proposals();
        let written = self.ui.agents.poll(
            self.state.project.as_ref(),
            &self.texts,
            &self.tasks,
            &self.services,
        );
        // Said before the areas hear of the files. A screen reader gets the last word of a
        // frame, and that is what follows for them, such as a run that does not start.
        if let Some(text) = self.ui.agents.take_said() {
            self.announce(text);
        }
        if let Some(written) = written {
            self.agents_decided(written);
        }
    }

    fn watch_proposals(&mut self) {
        let focused = self.ctx.input(|input| input.focused);
        let watch = &mut self.ui.agents_watch;
        let came_back = focused && !watch.focused;
        watch.focused = focused;
        let arrived = watch.arrived();
        let allowed = self
            .state
            .project
            .as_ref()
            .filter(|open| open.info.profile.profile().is_some());
        let Some(open) = allowed else {
            watch.waiting = None;
            watch.broken_off = 0;
            return;
        };
        let saved = watch.unsaved && !open.unsaved;
        watch.unsaved = open.unsaved;
        let mut changed = saved || came_back;
        if let Some((folder, found)) = arrived
            && folder == open.info.folder
        {
            let broken_off = found.broken_off.unwrap_or(watch.broken_off);
            changed |= found.waiting != watch.waiting || broken_off != watch.broken_off;
            if broken_off > watch.broken_off {
                let count = u64::try_from(broken_off).unwrap_or(u64::MAX);
                let text = self.texts.shell().plural("agents_broken_off", count, &[]);
                a11y::announce(&self.ctx, text);
            }
            watch.waiting = found.waiting;
            watch.broken_off = broken_off;
        }
        let now = self.services.clock.now_ms();
        let every = u64::try_from(EVERY.as_millis()).unwrap_or(u64::MAX);
        let due = watch.asked_ms.is_none_or(|asked| {
            came_back || (watch.waiting.is_some() && now.saturating_sub(asked) >= every)
        });
        if watch.asking.is_none() && due {
            // Not every few seconds: this look may wait for a change that is being made.
            let whole = came_back || watch.asked_ms.is_none();
            watch.asked_ms = Some(now);
            let core = Arc::clone(&self.services.core);
            let info = open.info.clone();
            let folder = info.folder.clone();
            // A look that fails, such as while another program holds a file, changes nothing of
            // what is known. Taking it for "closed to agents" would end the looking.
            let known = watch.waiting;
            let task = self
                .tasks
                .spawn(Msg::new("task.watch_agents"), false, move |_| {
                    // One that the core cannot say does not hide the other.
                    Ok(Found {
                        waiting: core.waiting_agent_proposals(&info).unwrap_or(known),
                        broken_off: whole
                            .then(|| core.broken_off_agent_changes(&info).unwrap_or_default()),
                    })
                });
            watch.asking = Some((folder, task));
        }
        if watch.waiting.is_some() {
            self.ctx.request_repaint_after(EVERY);
        }
        // A new proposal, or a graph saved here that a proposal is for.
        if changed {
            self.ui.agents.look_again();
        }
    }

    /// Shows the window "Agents", unless a question waits for the user. The settings, which lead
    /// to it, close: two windows over each other would hide the work and each other.
    pub(super) fn open_agents(&mut self) {
        if self.question_open() || self.state.project.is_none() {
            return;
        }
        self.close_settings();
        self.ui.about.step_back();
        self.ui.agents.open();
        self.ui.front = None;
        self.ctx.request_repaint();
    }

    /// Something decided in the window "Agents" is done. The files it wrote are shown as they
    /// are now: every list of files has them, and the area that holds one reads it again.
    fn agents_decided(&mut self, written: Written) {
        self.ui.agents_watch.ask_again();
        self.ctx.request_repaint();
        let Some(open) = self.state.project.as_mut() else {
            return;
        };
        if let Some(project) = written.project
            && project.folder == open.info.folder
        {
            open.info.graphs = project.graphs;
            open.info.recipes = project.recipes;
        }
        let mut notes = Vec::new();
        for file in &written.files {
            for area in Area::ALL {
                let note = self.with_area(area, |view, ctx| view.file_replaced(file, ctx));
                notes.extend(note.flatten());
            }
        }
        for note in notes {
            let text = self.texts.text(note);
            self.notice(text);
        }
    }
}
