//! The lessons, the glossary and the progress of the person, as the area Start holds them.
//!
//! Reading and writing happen in background tasks; a frame only polls. A progress file that
//! cannot be read is never written over: the area shows it and offers to put it aside.

use super::files::LearnFiles;
use super::retry::{Failure, Retry};
pub use super::store::default_limits;
use super::store::{self, OwnLessons, Ready, SaveFaults};
use crate::{AreaContext, ShellRequest};
use easylabs_learn::{
    AppState, Catalog, ConditionStatus, Grade, LearnError, LearnLimits, Opened, Progress,
};
use easylabs_workbench::{CoreFailure, Msg, TaskHandle, TaskId, TaskPoll, WbError};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Which files wait to be written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Dirty {
    progress: bool,
    by_hand: bool,
    folder: bool,
}

impl Dirty {
    fn any(self) -> bool {
        self.progress || self.by_hand || self.folder
    }

    /// What waits here or in `other`.
    fn or(self, other: Self) -> Self {
        Self {
            progress: self.progress || other.progress,
            by_hand: self.by_hand || other.by_hand,
            folder: self.folder || other.folder,
        }
    }
}

/// The state of the lessons in the area.
pub enum State {
    /// Nothing read yet.
    NotAsked,
    /// Being read.
    Loading(TaskHandle<Result<Ready, LearnError>>),
    /// The built-in lessons themselves do not load: a fault of the program.
    Failed(LearnError),
    /// Read.
    Ready(Box<Ready>),
}

/// The lessons, the glossary and the progress, with their background work.
pub struct Learning {
    files: LearnFiles,
    limits: LearnLimits,
    /// What is read.
    pub state: State,
    dirty: Dirty,
    /// What the save that runs writes, or what the last one could not write: then the next one
    /// writes it, too.
    unwritten: Dirty,
    save: Option<TaskHandle<SaveFaults>>,
    /// What the last save could not do.
    pub save_faults: SaveFaults,
    own: Option<TaskHandle<(Catalog, OwnLessons)>>,
    pick: Option<TaskHandle<PathBuf>>,
    aside: Option<TaskHandle<Vec<String>>>,
    /// The new names of files put aside, to tell the person.
    pub put_aside: Vec<String>,
    /// When a read that did not work is tried again.
    retry: Retry,
}

impl Learning {
    /// The lessons whose files lie in `files`, read with `limits`.
    pub fn new(files: LearnFiles, limits: LearnLimits) -> Self {
        Self {
            files,
            limits,
            state: State::NotAsked,
            dirty: Dirty::default(),
            unwritten: Dirty::default(),
            save: None,
            save_faults: Vec::new(),
            own: None,
            pick: None,
            aside: None,
            put_aside: Vec::new(),
            retry: Retry::default(),
        }
    }

    /// What is read, once it is.
    pub fn ready(&self) -> Option<&Ready> {
        match &self.state {
            State::Ready(ready) => Some(ready),
            _ => None,
        }
    }

    /// Whether a background task of the lessons runs.
    pub fn is_busy(&self) -> bool {
        matches!(self.state, State::Loading(_))
            || self.save.is_some()
            || self.own.is_some()
            || self.pick.is_some()
            || self.aside.is_some()
    }

    /// Whether the progress is being written: the window does not close until it ended.
    pub fn is_saving(&self) -> bool {
        self.save.is_some()
    }

    /// Whether own lessons are being read or a folder for them is being chosen.
    pub fn reading_own(&self) -> bool {
        self.own.is_some() || self.pick.is_some()
    }

    /// Starts reading if nothing was read, and looks at every task once. A read that did not
    /// work is tried again by the rule of [`Retry`]: after a back-off, or after a refusal as
    /// soon as the runner has room; while it waits, one frame is asked for when the back-off
    /// ends.
    pub fn update(&mut self, ctx: &mut AreaContext<'_>) {
        let now = ctx.services.clock.now_ms();
        if matches!(self.state, State::NotAsked) && self.retry.may_try(now, ctx.tasks.has_room()) {
            let files = self.files.clone();
            let limits = self.limits;
            let task = ctx
                .tasks
                .spawn(Msg::new("task.load_learning"), false, move |_| {
                    Ok(store::load(&files, &limits))
                });
            self.state = State::Loading(task);
        }
        if let State::Loading(task) = &self.state {
            let failure = match task.poll() {
                TaskPoll::Running(_) => None,
                TaskPoll::Done(Ok(Ok(ready))) => {
                    self.state = State::Ready(Box::new(ready));
                    self.retry.worked();
                    None
                }
                TaskPoll::Done(Ok(Err(error))) => {
                    self.state = State::Failed(error);
                    self.retry.worked();
                    None
                }
                TaskPoll::Done(Err(failure)) if failure.code == WbError::TooManyTasks.code() => {
                    Some(Failure::Refused)
                }
                TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => {
                    Some(Failure::Failed)
                }
            };
            if let Some(why) = failure {
                self.state = State::NotAsked;
                self.retry.failed(why, now);
            }
        }
        if matches!(self.state, State::NotAsked)
            && let Some(wait) = self.retry.wait_ms(now)
        {
            ctx.request(ShellRequest::WakeAfter(Duration::from_millis(wait.max(1))));
        }
        self.poll_own();
        self.poll_pick(ctx);
        self.poll_aside();
        self.poll_save(ctx);
    }

    fn poll_own(&mut self) {
        let Some(task) = &self.own else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => {}
            TaskPoll::Done(result) => {
                self.own = None;
                if let (Ok((catalog, own)), State::Ready(ready)) = (result, &mut self.state) {
                    ready.catalog = catalog;
                    ready.own = own;
                }
            }
            TaskPoll::Cancelled | TaskPoll::Collected => self.own = None,
        }
    }

    fn poll_pick(&mut self, ctx: &AreaContext<'_>) {
        let Some(task) = &self.pick else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => {}
            TaskPoll::Done(Ok(folder)) => {
                self.pick = None;
                self.set_own_folder(Some(folder), ctx);
            }
            TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => {
                self.pick = None;
            }
        }
    }

    fn poll_aside(&mut self) {
        let Some(task) = &self.aside else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => {}
            TaskPoll::Done(Ok(names)) => {
                self.aside = None;
                self.put_aside = names;
                if let State::Ready(ready) = &mut self.state {
                    // What was done since the start of the window is kept and written now.
                    if ready.progress_fault.take().is_some() {
                        self.dirty.progress = true;
                    }
                    if ready.by_hand_fault.take().is_some() {
                        self.dirty.by_hand = true;
                    }
                }
            }
            TaskPoll::Done(Err(failure)) => {
                self.aside = None;
                self.save_faults = vec![(failure.code, failure.message)];
            }
            TaskPoll::Cancelled | TaskPoll::Collected => self.aside = None,
        }
    }

    pub(super) fn poll_save(&mut self, ctx: &AreaContext<'_>) {
        if let Some(task) = &self.save {
            match task.poll() {
                TaskPoll::Running(_) => return,
                TaskPoll::Done(Ok(faults)) => {
                    if faults.is_empty() {
                        self.unwritten = Dirty::default();
                    }
                    self.save_faults = faults;
                }
                TaskPoll::Done(Err(failure)) => {
                    self.save_faults = vec![(failure.code, failure.message)];
                }
                TaskPoll::Cancelled | TaskPoll::Collected => {}
            }
            self.save = None;
        }
        if !self.dirty.any() || self.aside.is_some() {
            return;
        }
        let State::Ready(ready) = &self.state else {
            return;
        };
        let dirty = std::mem::take(&mut self.dirty).or(self.unwritten);
        self.unwritten = dirty;
        let progress =
            (dirty.progress && ready.progress_fault.is_none()).then(|| ready.progress.clone());
        let by_hand =
            (dirty.by_hand && ready.by_hand_fault.is_none()).then(|| ready.by_hand.clone());
        let folder = dirty.folder.then(|| ready.own_folder.clone());
        let files = self.files.clone();
        let limits = self.limits;
        self.save = Some(
            ctx.tasks
                .spawn_save(Msg::new("task.save_learning"), move |_| {
                    Ok(store::save(&files, &limits, progress, by_hand, folder))
                }),
        );
    }

    /// Records the explanation or list of words `step` of `lesson` as read.
    pub fn confirm(&mut self, lesson: &str, step: &str) -> Result<(), LearnError> {
        let ready = self.ready_mut(lesson)?;
        ready.progress.confirm(&ready.catalog, lesson, step)?;
        self.dirty.progress = true;
        Ok(())
    }

    /// Checks the task `step` of `lesson` against the window, counting only what was done
    /// since the step was opened (`opened`); records it if it holds.
    pub fn check_task_since(
        &mut self,
        lesson: &str,
        step: &str,
        app: &dyn AppState,
        opened: &Opened,
    ) -> Result<ConditionStatus, LearnError> {
        let ready = self.ready_mut(lesson)?;
        let was_done = ready.progress.is_step_done(lesson, step);
        let status = ready
            .progress
            .check_task_since(&ready.catalog, lesson, step, app, opened)?;
        if !was_done && ready.progress.is_step_done(lesson, step) {
            self.dirty.progress = true;
        }
        Ok(status)
    }

    /// Checks the task `step` of `lesson` against `app` as it is, whenever it was done;
    /// records it if it holds.
    pub fn check_task(
        &mut self,
        lesson: &str,
        step: &str,
        app: &dyn AppState,
    ) -> Result<ConditionStatus, LearnError> {
        let ready = self.ready_mut(lesson)?;
        let status = ready
            .progress
            .check_task(&ready.catalog, lesson, step, app)?;
        if status == ConditionStatus::Met {
            self.dirty.progress = true;
        }
        Ok(status)
    }

    /// Ticks the task `step` of `lesson` off by hand, and notes that it was by hand.
    pub fn tick_off_by_hand(&mut self, lesson: &str, step: &str) -> Result<(), LearnError> {
        let ready = self.ready_mut(lesson)?;
        ready
            .progress
            .confirm_by_hand(&ready.catalog, lesson, step)?;
        ready.by_hand.insert((lesson.to_owned(), step.to_owned()));
        self.dirty.progress = true;
        self.dirty.by_hand = true;
        Ok(())
    }

    /// Grades the answers `chosen` to the question `step` of `lesson`.
    pub fn answer(
        &mut self,
        lesson: &str,
        step: &str,
        chosen: &[usize],
    ) -> Result<Grade, LearnError> {
        let ready = self.ready_mut(lesson)?;
        let was_done = ready.progress.is_step_done(lesson, step);
        let grade = ready
            .progress
            .answer(&ready.catalog, lesson, step, chosen)?;
        if !was_done && grade.passed {
            self.dirty.progress = true;
        }
        Ok(grade)
    }

    /// Forgets everything done in `lesson`, so that it starts over.
    pub fn start_over(&mut self, lesson: &str) {
        if let State::Ready(ready) = &mut self.state {
            ready.progress.forget(lesson);
            ready.by_hand.retain(|(known, _)| known != lesson);
            self.dirty.progress = true;
            self.dirty.by_hand = true;
        }
    }

    /// Lets the person choose the folder of own lessons, then reads it.
    pub fn choose_own_folder(&mut self, ctx: &AreaContext<'_>) {
        let files = Arc::clone(&ctx.services.files);
        let title = ctx.texts.text("own_lessons.choose_title");
        self.pick = Some(ctx.tasks.spawn(
            Msg::new("task.choose_lessons_folder"),
            true,
            // A cancel withdraws the question, so that it does not wait on.
            move |task| {
                files
                    .pick_folder_until(&title, &|| task.is_cancelled())
                    .ok_or_else(|| CoreFailure::from(WbError::Cancelled))
            },
        ));
    }

    /// Uses `folder` for own lessons (or none) and reads them again.
    pub fn set_own_folder(&mut self, folder: Option<PathBuf>, ctx: &AreaContext<'_>) {
        if let State::Ready(ready) = &mut self.state {
            ready.own_folder = folder;
            ready.own_folder_fault = None;
            self.dirty.folder = true;
        }
        self.read_own_again(ctx);
    }

    /// Reads the own lessons again from their folder.
    pub fn read_own_again(&mut self, ctx: &AreaContext<'_>) {
        let Some(ready) = self.ready() else {
            return;
        };
        let folder = ready.own_folder.clone();
        let limits = self.limits;
        if let Some(running) = self.own.take() {
            running.cancel();
        }
        self.own = Some(
            ctx.tasks
                .spawn(Msg::new("task.load_own_lessons"), false, move |_| {
                    let mut catalog = Catalog::builtin()
                        .map_err(|error| CoreFailure::other(error.code(), error.to_string()))?;
                    let own = store::read_own(&mut catalog, folder.as_ref(), &limits);
                    Ok((catalog, own))
                }),
        );
    }

    /// Puts the damaged files of the progress aside, so that progress can start afresh.
    pub fn put_damaged_aside(&mut self, ctx: &AreaContext<'_>) {
        let Some(ready) = self.ready() else {
            return;
        };
        let mut paths = Vec::new();
        if ready.progress_fault.is_some() {
            paths.push(self.files.progress());
        }
        if ready.by_hand_fault.is_some() {
            paths.push(self.files.by_hand());
        }
        self.aside = Some(
            ctx.tasks
                .spawn(Msg::new("task.set_aside"), false, move |_| {
                    let mut names = Vec::new();
                    for path in paths {
                        let moved = Progress::set_aside(&path)
                            .map_err(|error| CoreFailure::other(error.code(), error.to_string()))?;
                        names.push(moved.display().to_string());
                    }
                    Ok(names)
                }),
        );
    }

    /// Cancels the task `id` if it is one of the lessons; `true` if it was.
    pub fn cancel(&self, id: TaskId) -> bool {
        match &self.pick {
            Some(task) if task.id() == id => task.cancel(),
            _ => false,
        }
    }

    /// What is read; before that, no lesson is known, so `lesson` is not either.
    fn ready_mut(&mut self, lesson: &str) -> Result<&mut Ready, LearnError> {
        match &mut self.state {
            State::Ready(ready) => Ok(ready),
            _ => Err(LearnError::UnknownLesson {
                lesson: lesson.to_owned(),
            }),
        }
    }
}
