//! The background work of the window frame itself: reading the commands of the command
//! line, opening a project, approving it, reading its blocks and saving the settings. Each
//! runs in the [`TaskRunner`]; a frame only polls.

use crate::Services;
use easylabs_api::CommandSpec;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{
    AppSettings, BlockInfo, Core, CoreFailure, Msg, NoProject, ProjectInfo, SaveReport,
    TaskContext, TaskHandle, TaskId, TaskPoll, TaskRunner, WbError,
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

/// What the background work of the frame brought.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkEvent {
    /// A project was opened by the task with this id.
    ProjectOpened(ProjectInfo, TaskId),
    /// Opening a project failed.
    OpenFailed(CoreFailure),
    /// The folder to be opened is no project, but one of the earlier application or the new
    /// folder of a take-over that stopped.
    NoProject(PathBuf, NoProject),
    /// The project was approved; this is how it is open now.
    Approved(ProjectInfo),
    /// The project could not be approved; it stays open for reading only.
    ApproveFailed(CoreFailure),
    /// The blocks of the open project were read.
    BlocksLoaded(ReadBlocks),
    /// The blocks of the open project could not be read (also when the task was refused).
    BlocksFailed(CoreFailure),
    /// The user stopped the reading of the blocks of the open project.
    BlocksStopped,
    /// The settings could not be saved.
    SaveFailed(CoreFailure),
    /// The settings were saved: the changes made since `snapshot` was taken were merged
    /// into what the file held, which gave `saved`. `report` names the settings another
    /// window had changed as well, where this save won, and temporary files that stay.
    SettingsSaved {
        /// The settings the save started from.
        snapshot: Box<AppSettings>,
        /// The settings as they were saved.
        saved: Box<AppSettings>,
        /// What else the save has to say.
        report: SaveReport,
    },
}

/// The blocks of a project as they were read.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadBlocks {
    /// The blocks.
    pub blocks: Vec<BlockInfo>,
    /// The mark of the files they were read from, taken before they were read; none from a
    /// core that gives none.
    pub mark: Option<String>,
    /// Why sources an editor changed could not be taken over, if that was asked for and
    /// failed. Their blocks are then listed as refused.
    pub not_taken: Option<CoreFailure>,
}

/// What a save of the settings brings back: the settings as saved and what it has to say.
type Saved = (AppSettings, SaveReport);

/// What opening a folder brought, unless it failed.
#[derive(Debug)]
enum Opened {
    Project(Box<ProjectInfo>),
    /// Another folder that EasyLabs can do something with.
    Other(PathBuf, NoProject),
}

/// The code for a folder without a project file.
const NO_PROJECT: &str = "EL-CORE-002";
/// The code for a folder an old project is being taken over into.
const BUSY: &str = "EL-LEGACY-015";

/// Opens the project in `folder`. A folder that is none is looked at, so that the window can
/// offer to take it over.
fn open_folder(
    core: &dyn Core,
    folder: PathBuf,
    task: &TaskContext,
) -> Result<Opened, CoreFailure> {
    let opened = match core.open_project(&folder) {
        Ok(info) => Opened::Project(Box::new(info)),
        Err(failure) if failure.code == NO_PROJECT => match core.why_no_project(&folder) {
            Ok(what @ (NoProject::OldProject | NoProject::Unfinished)) => {
                Opened::Other(folder, what)
            }
            Ok(NoProject::Running) => return Err(CoreFailure::other(BUSY, failure.message)),
            Ok(NoProject::Unknown) | Err(_) => return Err(failure),
        },
        Err(failure) => return Err(failure),
    };
    // What was opened after a cancel is not shown.
    if task.is_cancelled() {
        return Err(WbError::Cancelled.into());
    }
    Ok(opened)
}

/// The background tasks of the frame.
#[derive(Debug)]
pub struct Work {
    commands_task: Option<TaskHandle<Vec<CommandSpec>>>,
    commands: Vec<CommandSpec>,
    open: Option<TaskHandle<Opened>>,
    /// Whether the task in `open` still waits for the person to choose the folder.
    choosing: std::sync::Arc<AtomicBool>,
    approve: Option<TaskHandle<ProjectInfo>>,
    blocks: Option<TaskHandle<ReadBlocks>>,
    save: Option<(TaskHandle<Saved>, AppSettings)>,
    saved: AppSettings,
    failed: Option<AppSettings>,
}

impl Work {
    /// Starts reading the commands of the command line. `saved` are the settings as they
    /// are on disk (or the defaults the window starts with); only a change is saved.
    pub fn start(tasks: &TaskRunner, services: &Services, saved: AppSettings) -> Self {
        let core = std::sync::Arc::clone(&services.core);
        let commands_task = tasks.spawn(Msg::new("task.load_commands"), false, move |_| {
            Ok(core.commands())
        });
        Self {
            commands_task: Some(commands_task),
            commands: Vec::new(),
            open: None,
            choosing: std::sync::Arc::default(),
            approve: None,
            blocks: None,
            save: None,
            saved,
            failed: None,
        }
    }

    /// The commands of the command line, once read.
    pub fn commands(&self) -> &[CommandSpec] {
        &self.commands
    }

    /// Asks for a project folder (titled `title`) and opens it. A project being opened
    /// already is cancelled first, unless its folder is still being chosen: that question
    /// then stays the only one. A dialog of the system cannot be withdrawn, so after a double
    /// click a second one would stand beside it, and the folder chosen in the first would
    /// count for nothing.
    pub fn open_project(&mut self, tasks: &TaskRunner, services: &Services, title: String) {
        let asked = self.open.as_ref().is_some_and(|task| !task.is_cancelling());
        if asked && self.choosing.load(Ordering::SeqCst) {
            return;
        }
        if let Some(running) = self.open.take() {
            running.cancel();
        }
        let files = std::sync::Arc::clone(&services.files);
        let core = std::sync::Arc::clone(&services.core);
        let choosing = std::sync::Arc::new(AtomicBool::new(true));
        self.choosing = std::sync::Arc::clone(&choosing);
        self.open = Some(
            tasks.spawn(Msg::new("task.open_project"), true, move |task| {
                let cancelled = || -> CoreFailure { WbError::Cancelled.into() };
                let chosen = files.pick_folder_until(&title, &|| task.is_cancelled());
                choosing.store(false, Ordering::SeqCst);
                let folder = chosen.ok_or_else(cancelled)?;
                if task.is_cancelled() {
                    return Err(cancelled());
                }
                open_folder(core.as_ref(), folder, task)
            }),
        );
    }

    /// Opens the project in `folder`, chosen already (from the recent projects). A project
    /// being opened already is cancelled first.
    pub fn open_project_at(
        &mut self,
        tasks: &TaskRunner,
        services: &Services,
        folder: std::path::PathBuf,
    ) {
        if let Some(running) = self.open.take() {
            running.cancel();
        }
        let core = std::sync::Arc::clone(&services.core);
        // Nobody is asked for this folder, whatever dialog of a cancelled task is still open.
        self.choosing = std::sync::Arc::default();
        self.open = Some(
            tasks.spawn(Msg::new("task.open_project"), true, move |task| {
                open_folder(core.as_ref(), folder, task)
            }),
        );
    }

    /// Approves the project in `folder` up to the profile `up_to`, as the user agreed. It
    /// cannot be cancelled: the decision is written down in one step.
    pub fn approve_project(
        &mut self,
        tasks: &TaskRunner,
        services: &Services,
        folder: std::path::PathBuf,
        up_to: SafetyProfile,
    ) {
        let core = std::sync::Arc::clone(&services.core);
        self.approve = Some(
            tasks.spawn(Msg::new("task.approve_project"), false, move |_| {
                core.trust_project(&folder, up_to)
            }),
        );
    }

    /// Whether a project is being approved, or the result waits to be taken.
    pub fn is_approving(&self) -> bool {
        self.approve.is_some()
    }

    /// Reads the blocks of `project`; blocks being read for another project are dropped.
    pub fn load_blocks(&mut self, tasks: &TaskRunner, services: &Services, project: ProjectInfo) {
        self.read_blocks(tasks, services, project, false);
    }

    /// [`load_blocks`](Self::load_blocks) after the sources an editor changed were taken
    /// over; in a project open for reading only none is.
    pub fn load_edited_blocks(
        &mut self,
        tasks: &TaskRunner,
        services: &Services,
        project: ProjectInfo,
    ) {
        let allowed = project.profile.profile().is_some();
        self.read_blocks(tasks, services, project, allowed);
    }

    fn read_blocks(
        &mut self,
        tasks: &TaskRunner,
        services: &Services,
        project: ProjectInfo,
        take_edited: bool,
    ) {
        if let Some(running) = self.blocks.take() {
            running.cancel();
        }
        let core = std::sync::Arc::clone(&services.core);
        self.blocks = Some(
            tasks.spawn(Msg::new("task.load_blocks"), true, move |task| {
                let not_taken = take_edited
                    .then(|| core.accept_edited_blocks(&project, task).err())
                    .flatten();
                // Taken first: a change while the blocks are read is then seen afterwards.
                let mark = core.blocks_mark(&project).ok();
                let blocks = core.blocks(&project, task)?;
                if task.is_cancelled() {
                    return Err(WbError::Cancelled.into());
                }
                Ok(ReadBlocks {
                    blocks,
                    mark,
                    not_taken,
                })
            }),
        );
    }

    /// Drops the blocks being read, when the project closes.
    pub fn forget_blocks(&mut self) {
        if let Some(running) = self.blocks.take() {
            running.cancel();
        }
    }

    /// Cancels the task `id` if it is one of the frame's; `true` if it was.
    pub fn cancel(&self, id: TaskId) -> bool {
        let handles = [
            self.open.as_ref().map(|task| (task.id(), task.cancel_fn())),
            self.blocks
                .as_ref()
                .map(|task| (task.id(), task.cancel_fn())),
        ];
        for (task, cancel) in handles.into_iter().flatten() {
            if task == id {
                return cancel();
            }
        }
        false
    }

    /// The task that opens a project, while it runs or its result waits to be taken.
    pub fn opening(&self) -> Option<TaskId> {
        self.open.as_ref().map(TaskHandle::id)
    }

    /// Whether the blocks of the project are being read.
    pub fn reads_blocks(&self) -> bool {
        self.blocks.is_some()
    }

    /// Whether the frame waits for any of its tasks.
    pub fn is_busy(&self) -> bool {
        self.commands_task.is_some()
            || self.open.is_some()
            || self.approve.is_some()
            || self.blocks.is_some()
            || self.save.is_some()
    }

    /// Whether `settings` differ from what is saved.
    pub fn unsaved_settings(&self, settings: &AppSettings) -> bool {
        *settings != self.saved
    }

    /// Looks at every task once, without waiting. Returns what arrived.
    pub fn poll(&mut self) -> Vec<WorkEvent> {
        let mut events = Vec::new();
        if let Some(done) = take_done(&mut self.commands_task) {
            // Without the list the status bar says that the command is not offered.
            self.commands = done.unwrap_or_default();
        }
        if let Some(task) = self.opening()
            && let Some(done) = take_done(&mut self.open)
        {
            match done {
                Ok(Opened::Project(info)) => {
                    events.push(WorkEvent::ProjectOpened(*info, task));
                }
                Ok(Opened::Other(folder, what)) => {
                    events.push(WorkEvent::NoProject(folder, what));
                }
                Err(failure) if failure.is_cancelled() => {}
                Err(failure) => events.push(WorkEvent::OpenFailed(failure)),
            }
        }
        match take_done(&mut self.approve) {
            Some(Ok(info)) => events.push(WorkEvent::Approved(info)),
            Some(Err(failure)) => events.push(WorkEvent::ApproveFailed(failure)),
            None => {}
        }
        match take_done(&mut self.blocks) {
            Some(Ok(read)) => events.push(WorkEvent::BlocksLoaded(read)),
            // Not for a project that was closed or opened again: its task was let go of.
            Some(Err(failure)) if failure.is_cancelled() => events.push(WorkEvent::BlocksStopped),
            Some(Err(failure)) => events.push(WorkEvent::BlocksFailed(failure)),
            None => {}
        }
        if let Some(event) = self.poll_save() {
            events.push(event);
        }
        events
    }

    /// Looks at the save of the settings once, without waiting.
    fn poll_save(&mut self) -> Option<WorkEvent> {
        let (task, snapshot) = self.save.as_ref()?;
        let event = match task.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(Ok((saved, report))) => {
                self.saved = saved.clone();
                Some(WorkEvent::SettingsSaved {
                    snapshot: Box::new(snapshot.clone()),
                    saved: Box::new(saved),
                    report,
                })
            }
            TaskPoll::Done(Err(failure)) => {
                self.failed = Some(snapshot.clone());
                Some(WorkEvent::SaveFailed(failure))
            }
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        self.save = None;
        event
    }

    /// Waits up to `wait` for a save of the settings that still runs, so that a later save
    /// starts from what it wrote. Returns what it brought, if it ended; if it did not,
    /// [`Work::is_saving`] says so. Only for closing the program.
    pub fn finish_saving(&mut self, wait: std::time::Duration) -> Option<WorkEvent> {
        let started = std::time::Instant::now();
        while self.save.is_some() {
            if let Some(event) = self.poll_save() {
                return Some(event);
            }
            if started.elapsed() >= wait {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        None
    }

    /// Whether a save of the settings still runs, or its result waits to be taken.
    pub fn is_saving(&self) -> bool {
        self.save.is_some()
    }

    /// The settings as they were last saved or read.
    pub fn saved(&self) -> &AppSettings {
        &self.saved
    }

    /// Starts saving `settings` if they differ from what is saved and no save runs. The
    /// window calls it at the end of every frame, so that a change starts its save in the
    /// frame that made it, even when no further frame follows.
    pub fn save_changes(
        &mut self,
        tasks: &TaskRunner,
        services: &Services,
        settings: &AppSettings,
    ) {
        let changed = *settings != self.saved && self.failed.as_ref() != Some(settings);
        if self.save.is_none() && changed {
            let snapshot = settings.clone();
            let home = services.home.clone();
            let to_save = snapshot.clone();
            let base = self.saved.clone();
            let task = tasks.spawn_save(Msg::new("task.save_settings"), move |_| {
                to_save
                    .save_changes(&base, &home)
                    .map_err(CoreFailure::from)
            });
            self.save = Some((task, snapshot));
        }
    }
}

/// The result of the task in `slot` if it ended; the slot is emptied then.
fn take_done<T>(slot: &mut Option<TaskHandle<T>>) -> Option<Result<T, CoreFailure>> {
    let task = slot.as_ref()?;
    match task.poll() {
        TaskPoll::Running(_) => None,
        TaskPoll::Done(result) => {
            *slot = None;
            Some(result)
        }
        TaskPoll::Cancelled | TaskPoll::Collected => {
            *slot = None;
            Some(Err(WbError::Cancelled.into()))
        }
    }
}

/// Cancelling a task through a closure, so that handles of different results fit in one
/// list.
trait CancelFn {
    fn cancel_fn(&self) -> Box<dyn Fn() -> bool + '_>;
}

impl<T> CancelFn for TaskHandle<T> {
    fn cancel_fn(&self) -> Box<dyn Fn() -> bool + '_> {
        Box::new(move || self.cancel())
    }
}
