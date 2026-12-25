//! The page that takes a project of the earlier application over into a new one.
//!
//! The person chooses the old folder and sees what becomes of every file and what is lost;
//! then they choose where the new one goes, and start. In a folder that holds other things,
//! the project gets one of its own. A take-over that is cancelled or fails leaves its
//! half-made folder where it is; the page says so and goes on there when asked. At the end it
//! shows what was lost, which texts of the new files name this computer, and what to do next:
//! the new project opens for reading only, and is approved the way every project from
//! elsewhere is.
//!
//! Every look at a folder and the take-over itself run in the background, as do the lists
//! this page draws.

mod closing;
mod failure;
mod lines;
mod overview;
mod report;
mod words;

use super::text::visible_line;
use crate::areas::data::whole;
use crate::areas::folders::{folder_name, in_a_project, own_folder};
use crate::{AreaContext, ShellRequest, UiTexts};
use closing::Closing;
use easylabs_egui_kit::{
    Sign, ViewState, message_card, page, primary_button, state_view, status_line, theme,
};
use easylabs_workbench::{
    ActionId, Area, Core, CoreFailure, Msg, NewFolder, NoProject, OldProject, OldProjectStage,
    Progress, ProjectInfo, TaskHandle, TaskId, TaskPoll, WbError,
};
use egui::{Button, Response, Ui};
use failure::{Doing, card};
use overview::Overview;
use report::{Next, Report};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use words::Words;

/// The title of the page.
pub(super) fn title(texts: &UiTexts) -> String {
    Words::new(texts).map_or_else(|_| String::new(), |words| words.t("page.title"))
}

/// What looking at an old folder brought.
struct Looked {
    folder: PathBuf,
    found: Result<Found, CoreFailure>,
}

/// An old project and what becomes of it.
struct Found {
    old: Arc<OldProject>,
    overview: Overview,
}

/// Where the new project goes.
struct Target {
    /// The folder the person chose.
    chosen: PathBuf,
    /// The folder of the project: the one chosen, or a new one in it.
    folder: PathBuf,
    /// Whether the project can go there; not known before it was checked for the old project
    /// chosen.
    state: Option<Result<NewFolder, CoreFailure>>,
}

impl Target {
    /// `chosen`, before anything was checked.
    fn unchecked(chosen: PathBuf) -> Self {
        Self {
            folder: chosen.clone(),
            chosen,
            state: None,
        }
    }

    /// Where `old` goes if a person chooses `chosen`: into that folder if it can. If other
    /// things lie there, the old project among them, it gets a new folder beside them. Looks
    /// at the disk and makes nothing.
    fn of(core: &dyn Core, old: &OldProject, chosen: PathBuf) -> Self {
        let state = core.check_new_folder(old, &chosen);
        let holds_more =
            |failure: &CoreFailure| matches!(failure.code.as_str(), NOT_EMPTY | NOT_APART);
        // A project inside a project is rarely meant.
        if state.as_ref().is_err_and(holds_more) && !in_a_project(&chosen) {
            let name = folder_name(&name_of(&old.folder), "project");
            let folder = own_folder(chosen.clone(), &name);
            if folder != chosen {
                let inside = core.check_new_folder(old, &folder);
                // In the old folder a new one lies in it as well: the one chosen is refused.
                if !inside.as_ref().is_err_and(holds_more) {
                    return Self {
                        chosen,
                        folder,
                        state: Some(inside),
                    };
                }
            }
        }
        Self {
            folder: chosen.clone(),
            chosen,
            state: Some(state),
        }
    }

    /// Whether the project gets a new folder in the one chosen.
    fn is_own(&self) -> bool {
        self.folder != self.chosen
    }
}

/// How a take-over ended.
enum Ended {
    Taken {
        project: Box<ProjectInfo>,
        report: Box<Report>,
    },
    Stopped(Stopped),
}

/// A take-over that did not come to its end, or whose project does not open after it.
struct Stopped {
    failure: CoreFailure,
    /// What it left in the new folder.
    left: Result<NewFolder, CoreFailure>,
}

/// What takes the keyboard focus the next time it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// The button that chooses the old folder.
    Old,
    /// The button that chooses the new folder.
    New,
    /// The button that starts the take-over or goes on with it.
    Start,
    /// The first button below the report.
    Next,
}

/// What the person asked for while the page was drawn.
enum Wish {
    Back,
    ChooseOld,
    LookAt(PathBuf),
    ChooseNew,
    Start,
    Report(Next),
}

/// The page and its background work.
#[derive(Default)]
pub(super) struct OldProjects {
    /// What "Open project…" met, if that led here.
    met: Option<NoProject>,
    looking: Option<TaskHandle<Looked>>,
    found: Option<Found>,
    /// The folder last looked at, if it is no old project or could not be read.
    refused: Option<(PathBuf, CoreFailure)>,
    checking: Option<TaskHandle<Target>>,
    target: Option<Target>,
    taking: Option<TaskHandle<Ended>>,
    stopped: Option<Stopped>,
    report: Option<Box<Report>>,
    /// Whether the running task asks for a folder first.
    asking: bool,
    /// How far the running task is; none while it asks for the folder.
    progress: Option<Progress>,
    focus: Option<Focus>,
    /// The question before the window closes while a take-over runs.
    closing: Closing,
}

impl OldProjects {
    /// Whether a background task of the page runs.
    pub(super) fn is_busy(&self) -> bool {
        self.looking.is_some() || self.checking.is_some() || self.taking.is_some()
    }

    /// The page is opened: the keyboard goes to the next step.
    pub(super) fn open(&mut self) {
        self.focus = Some(self.next_step());
    }

    /// "Open project…" met `folder`, which is no project but may be an old one or a new one
    /// that is not finished. What the page showed before is over, unless work still runs.
    pub(super) fn offer(&mut self, folder: PathBuf, what: NoProject, ctx: &AreaContext<'_>) {
        if self.is_busy() {
            return;
        }
        *self = Self {
            met: Some(what),
            focus: Some(Focus::Old),
            ..Self::default()
        };
        if what == NoProject::Unfinished {
            self.target = Some(Target::unchecked(folder));
        } else {
            self.look(Some(folder), ctx);
        }
    }

    /// Cancels the task `id` if it is one of the page; `true` if it was.
    pub(super) fn cancel(&self, id: TaskId) -> bool {
        fn cancel<T>(task: Option<&TaskHandle<T>>, id: TaskId) -> bool {
            task.is_some_and(|task| task.id() == id && task.cancel())
        }
        cancel(self.looking.as_ref(), id)
            || cancel(self.checking.as_ref(), id)
            || cancel(self.taking.as_ref(), id)
    }

    /// The step the person takes next.
    fn next_step(&self) -> Focus {
        let checked = self
            .target
            .as_ref()
            .and_then(|target| target.state.as_ref());
        match checked {
            _ if self.report.is_some() => Focus::Next,
            _ if self.found.is_none() => Focus::Old,
            Some(Ok(_)) => Focus::Start,
            Some(Err(_)) | None => Focus::New,
        }
    }

    /// Looks at the old project in `folder`, or at the one the person chooses in a dialog.
    fn look(&mut self, folder: Option<PathBuf>, ctx: &AreaContext<'_>) {
        let Ok(words) = Words::new(ctx.texts) else {
            return;
        };
        // What is being checked is checked for the old project shown until now.
        if let Some(task) = self.checking.take() {
            task.cancel();
        }
        let title = words.t("old.dialog");
        self.asking = folder.is_none();
        self.progress = None;
        let core = Arc::clone(&ctx.services.core);
        let files = Arc::clone(&ctx.services.files);
        let task = ctx
            .tasks
            .spawn(Msg::new("task.look_at_old_project"), true, move |task| {
                let cancelled = || -> CoreFailure { WbError::Cancelled.into() };
                let folder = folder
                    .or_else(|| files.pick_folder_until(&title, &|| task.is_cancelled()))
                    .ok_or_else(cancelled)?;
                task.report(0, None, Some(OldProjectStage::Looking.note()));
                let found = core.look_at_old_project(&folder, task);
                if task.is_cancelled() {
                    return Err(cancelled());
                }
                let found = found.map(|old| Found {
                    overview: Overview::of(&old),
                    old: Arc::new(old),
                });
                Ok(Looked { folder, found })
            });
        self.looking = Some(task);
    }

    /// Checks where the old project can go if the person chose `folder`, or the one they
    /// choose in a dialog.
    fn check(&mut self, folder: Option<PathBuf>, ctx: &AreaContext<'_>) {
        let (Some(found), Ok(words)) = (&self.found, Words::new(ctx.texts)) else {
            return;
        };
        let title = words.t("new.dialog");
        let old = Arc::clone(&found.old);
        let core = Arc::clone(&ctx.services.core);
        let files = Arc::clone(&ctx.services.files);
        self.asking = folder.is_none();
        self.progress = None;
        let task = ctx
            .tasks
            .spawn(Msg::new("task.check_new_folder"), true, move |task| {
                let cancelled = || -> CoreFailure { WbError::Cancelled.into() };
                let folder = folder
                    .or_else(|| files.pick_folder_until(&title, &|| task.is_cancelled()))
                    .ok_or_else(cancelled)?;
                task.report(0, None, Some(Msg::new("task.check_new_folder")));
                Ok(Target::of(&*core, &old, folder))
            });
        self.checking = Some(task);
    }

    /// Takes the project over into the folder chosen, or goes on there.
    fn take(&mut self, ctx: &AreaContext<'_>) {
        let (Some(found), Some(target)) = (&self.found, &self.target) else {
            return;
        };
        self.stopped = None;
        self.progress = None;
        let old = Arc::clone(&found.old);
        let new = target.folder.clone();
        let core = Arc::clone(&ctx.services.core);
        let task = ctx
            .tasks
            .spawn(Msg::new("task.take_over_project"), true, move |task| {
                let taken = core.take_over_project(&old, &new, &name_of(&new), task);
                // A cancel is no failure of this task: the page says what it left behind.
                Ok(match taken {
                    Ok(taken) => Ended::Taken {
                        report: Box::new(Report::of(&taken)),
                        project: Box::new(taken.project),
                    },
                    Err(failure) => Ended::Stopped(Stopped {
                        failure,
                        left: core.check_new_folder(&old, &new),
                    }),
                })
            });
        self.taking = Some(task);
    }

    /// Looks at the background work. `true` once a project was taken over: its report is to
    /// be seen then.
    pub(super) fn update(&mut self, ctx: &mut AreaContext<'_>) -> bool {
        let Ok(words) = Words::new(ctx.texts) else {
            return false;
        };
        if let Some(ended) = finished(&mut self.looking, &mut self.progress) {
            self.looked(ended, &words, ctx);
        }
        if let Some(ended) = finished(&mut self.checking, &mut self.progress) {
            // Without a folder the page stays as it is.
            self.focus = Some(Focus::New);
            if let Some(Ok(target)) = ended {
                self.target = Some(target);
                self.stopped = None;
                self.focus = Some(self.next_step());
            }
        }
        let taken = finished(&mut self.taking, &mut self.progress);
        taken.is_some_and(|ended| self.took_over(ended, &words, ctx))
    }

    /// A look at an old folder ended.
    fn looked(
        &mut self,
        ended: Option<Result<Looked, CoreFailure>>,
        words: &Words<'_>,
        ctx: &mut AreaContext<'_>,
    ) {
        // Without a folder the page stays as it is.
        let Some(Ok(looked)) = ended else {
            self.focus = Some(Focus::Old);
            return;
        };
        self.stopped = None;
        self.refused = None;
        self.found = None;
        match looked.found {
            Ok(found) => {
                let count = whole(found.overview.files, ctx.texts);
                self.found = Some(found);
                let text = words.f("old.found", &[("count", &count)]);
                ctx.request(ShellRequest::Announce(text));
                // The folder chosen before was checked for another old project, or not yet.
                if let Some(target) = &mut self.target {
                    target.state = None;
                    let chosen = target.chosen.clone();
                    self.check(Some(chosen), ctx);
                }
            }
            Err(failure) => {
                ctx.request(ShellRequest::Announce(words.t("old.failed")));
                if failure.code == HALF_MADE {
                    // Its explanation says to choose it as the new folder.
                    self.target = Some(Target::unchecked(looked.folder.clone()));
                }
                self.refused = Some((looked.folder, failure));
            }
        }
        self.focus = Some(self.next_step());
    }

    /// A take-over ended; `true` if the project was taken over.
    fn took_over(
        &mut self,
        ended: Option<Result<Ended, CoreFailure>>,
        words: &Words<'_>,
        ctx: &mut AreaContext<'_>,
    ) -> bool {
        let stopped = match ended {
            Some(Ok(Ended::Taken { project, report })) => {
                self.taken(project, report, words, ctx);
                return true;
            }
            Some(Ok(Ended::Stopped(stopped))) => stopped,
            // It never began: the new folder is as it was.
            Some(Err(failure)) => self.not_begun(failure),
            None => self.not_begun(WbError::Cancelled.into()),
        };
        ctx.request(ShellRequest::Announce(words.t(stopped.title())));
        if let Some(target) = &mut self.target {
            target.state = Some(stopped.left.clone());
        }
        self.stopped = Some(stopped);
        self.focus = Some(self.next_step());
        false
    }

    /// A take-over that ended before it began: too many tasks wait, or it was cancelled while
    /// it waited itself.
    fn not_begun(&self, failure: CoreFailure) -> Stopped {
        let known = self.target.as_ref().and_then(|new| new.state.clone());
        Stopped {
            failure,
            left: known.unwrap_or(Ok(NewFolder::Free)),
        }
    }

    /// The project was taken over: the window opens it, and the page shows the report.
    fn taken(
        &mut self,
        project: Box<ProjectInfo>,
        report: Box<Report>,
        words: &Words<'_>,
        ctx: &mut AreaContext<'_>,
    ) {
        if let Some(found) = &self.found {
            let shown = |path: &Path| path.display().to_string();
            ctx.request(ShellRequest::ShowCommand {
                action: ActionId::TakeOverProject,
                args: vec![
                    ("from".to_owned(), shown(&found.old.folder)),
                    ("to".to_owned(), shown(&report.folder)),
                    ("yes".to_owned(), "true".to_owned()),
                ],
            });
        }
        let text = words.f("done.announced", &[("name", &report.name)]);
        ctx.request(ShellRequest::ProjectOpened(project));
        ctx.request(ShellRequest::Announce(text));
        *self = Self {
            report: Some(report),
            focus: Some(Focus::Next),
            ..Self::default()
        };
    }

    /// Draws the page; `true` if the person goes back to the overview.
    pub(super) fn ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) -> bool {
        let Ok(words) = Words::new(ctx.texts) else {
            return ui
                .button(ctx.texts.text("start.back_to_overview"))
                .clicked();
        };
        let back = ui.button(ctx.texts.text("start.back_to_overview"));
        let back = back.clicked().then_some(Wish::Back);
        match self.steps_ui(ui, &words, ctx).or(back) {
            None => {}
            Some(Wish::Back) => return true,
            Some(Wish::ChooseOld) => self.look(None, ctx),
            Some(Wish::LookAt(folder)) => self.look(Some(folder), ctx),
            Some(Wish::ChooseNew) => self.check(None, ctx),
            Some(Wish::Start) => self.take(ctx),
            Some(Wish::Report(Next::Look)) => {
                ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Design)));
            }
            Some(Wish::Report(Next::Open(folder))) => {
                ctx.request(ShellRequest::OpenProjectAt(folder));
            }
            Some(Wish::Report(Next::Again)) => {
                *self = Self::default();
                self.open();
            }
        }
        false
    }

    /// The report, the work that runs, or the steps before it.
    fn steps_ui(&mut self, ui: &mut Ui, words: &Words<'_>, ctx: &AreaContext<'_>) -> Option<Wish> {
        if let Some(report) = &mut self.report {
            let title = words.f("done.title", &[("name", &report.name)]);
            page::page_header(ui, &title, "");
            let focus = self.focus.take_if(|focus| *focus == Focus::Next).is_some();
            return report.ui(ui, words, ctx, focus).map(Wish::Report);
        }
        page::page_header(ui, &words.t("page.title"), &words.t("page.intro"));
        if let Some(task) = &self.taking {
            let title = words.t("work.label");
            page::section(ui, "old_project.work", &title, None, |ui| {
                loading(ui, &title, self.progress.as_ref(), words, task);
            });
            return None;
        }
        let met = match self.met {
            Some(NoProject::OldProject) => Some("page.recognized"),
            Some(NoProject::Unfinished) => Some("page.unfinished"),
            // Neither leads here: opening such a folder fails.
            Some(NoProject::Running | NoProject::Unknown) | None => None,
        };
        if let Some(key) = met {
            status_line(ui, Sign::Hint, &words.t(key));
            ui.add_space(theme(ui).metrics().gap_s);
        }
        let mut wish = self.old_ui(ui, words);
        if self.looking.is_none()
            && let Some(found) = &mut self.found
        {
            found.overview.ui(ui, words);
            wish = self.new_ui(ui, words).or(wish);
        }
        wish
    }

    /// The first step: the old folder.
    fn old_ui(&mut self, ui: &mut Ui, words: &Words<'_>) -> Option<Wish> {
        let mut wish = None;
        let title = words.t("old.title");
        let hint = words.t("old.hint");
        page::section(ui, "old_project.old", &title, Some(&hint), |ui| {
            if let Some(task) = &self.looking {
                let label = if self.asking {
                    "old.dialog"
                } else {
                    "old.looking"
                };
                loading(ui, &words.t(label), self.progress.as_ref(), words, task);
                return;
            }
            let folder = match (&self.found, &self.refused) {
                (Some(found), _) => Some(&found.old.folder),
                (None, Some((folder, _))) => Some(folder),
                (None, None) => None,
            };
            if let Some(folder) = folder {
                page::fact(ui, &words.t("old.folder"), &shown(folder), true);
            }
            if let Some((folder, failure)) = &self.refused {
                let again = vec![words.t("old.again")];
                let content = card(words.t("old.failed"), failure, Doing::Look, words, again);
                if message_card(ui, &content) == Some(0) {
                    wish = Some(Wish::LookAt(folder.clone()));
                }
            }
            ui.add_space(theme(ui).metrics().gap_s);
            let choose = if folder.is_some() {
                ui.button(words.t("old.choose_other"))
            } else {
                primary_button(ui, &words.t("old.choose"))
            };
            focus_on(&mut self.focus, Focus::Old, &choose);
            if choose.clicked() {
                wish = Some(Wish::ChooseOld);
            }
        });
        wish
    }

    /// The last step: the new folder, and the start.
    fn new_ui(&mut self, ui: &mut Ui, words: &Words<'_>) -> Option<Wish> {
        let mut wish = None;
        let title = words.t("new.title");
        let hint = words.t("new.hint");
        page::section(ui, "old_project.new", &title, Some(&hint), |ui| {
            if let Some(task) = &self.checking {
                let label = if self.asking {
                    "new.dialog"
                } else {
                    "new.checking"
                };
                loading(ui, &words.t(label), self.progress.as_ref(), words, task);
                return;
            }
            if let Some(target) = &self.target {
                page::fact(ui, &words.t("new.folder"), &shown(&target.folder), true);
            }
            let ready = match self.target.as_ref().map(|target| &target.state) {
                Some(Some(Ok(state))) => Some(*state),
                Some(Some(Err(_)) | None) | None => None,
            };
            if let Some(stopped) = &self.stopped {
                stopped.ui(ui, words);
            } else if let Some(Some(Err(failure))) = self.target.as_ref().map(|new| &new.state) {
                let content = card(words.t("new.refused"), failure, Doing::Check, words, vec![]);
                message_card(ui, &content);
            } else {
                let own = self.target.as_ref().is_some_and(Target::is_own);
                let free = if own { "new.own" } else { "new.free" };
                match ready {
                    Some(NewFolder::Free) => status_line(ui, Sign::Done, &words.t(free)),
                    Some(NewFolder::Unfinished) => {
                        status_line(ui, Sign::Attention, &words.t("new.half"))
                    }
                    None => status_line(ui, Sign::Hint, &words.t("new.first")),
                };
            }
            ui.add_space(theme(ui).metrics().gap_s);
            page::button_row(ui, |ui| {
                let label = match ready {
                    Some(NewFolder::Unfinished) => words.t("new.go_on"),
                    Some(NewFolder::Free) | None => words.t("new.start"),
                };
                let start = if ready.is_some() {
                    primary_button(ui, &label)
                } else {
                    ui.add_enabled(false, Button::new(label))
                };
                focus_on(&mut self.focus, Focus::Start, &start);
                if start.clicked() {
                    wish = Some(Wish::Start);
                }
                let choose = match &self.target {
                    Some(_) => ui.button(words.t("new.choose_other")),
                    None => ui.button(words.t("new.choose")),
                };
                focus_on(&mut self.focus, Focus::New, &choose);
                if choose.clicked() {
                    wish = Some(Wish::ChooseNew);
                }
            });
        });
        wish
    }
}

impl Stopped {
    /// The key of its title.
    fn title(&self) -> &'static str {
        if self.failure.is_cancelled() {
            "stopped.cancelled"
        } else if self.failure.code == NOT_OPENED {
            "stopped.not_opened"
        } else {
            "stopped.failed"
        }
    }

    /// Why it stopped, and what is left in the new folder.
    fn ui(&self, ui: &mut Ui, words: &Words<'_>) {
        let title = words.t(self.title());
        if self.failure.is_cancelled() {
            status_line(ui, Sign::Attention, &title);
        } else {
            let content = card(title, &self.failure, Doing::Take, words, vec![]);
            message_card(ui, &content);
        }
        let left = match self.left {
            // The card says that the whole project is there.
            _ if self.failure.code == NOT_OPENED => None,
            Ok(NewFolder::Unfinished) => Some("stopped.half"),
            Ok(NewFolder::Free) => Some("stopped.nothing"),
            Err(_) => None,
        };
        if let Some(left) = left {
            page::hint(ui, &words.t(left));
        }
    }
}

/// The code for a folder that holds something already.
const NOT_EMPTY: &str = "EL-CORE-003";
/// The code for a folder in the old one or around it.
const NOT_APART: &str = "EL-LEGACY-010";
/// The code for a folder that is the new one of a take-over that stopped, not the old one.
const HALF_MADE: &str = "EL-CORE-174";
/// The code for a project that was taken over to the end and does not open.
const NOT_OPENED: &str = "EL-CORE-175";

/// The name the new project gets: that of its folder, as for a project from a template.
fn name_of(folder: &Path) -> String {
    folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn shown(folder: &Path) -> String {
    visible_line(&folder.display().to_string())
}

/// Gives `response` the keyboard focus, and brings it into view, if `asked` names it.
fn focus_on(asked: &mut Option<Focus>, this: Focus, response: &Response) {
    if asked.take_if(|focus| *focus == this).is_some() {
        response.request_focus();
        response.scroll_to_me(None);
    }
}

/// How `task` ended, once it has: with its result, or without one if it was cancelled. Until
/// then its progress goes to `progress`.
fn finished<T>(
    task: &mut Option<TaskHandle<T>>,
    progress: &mut Option<Progress>,
) -> Option<Option<Result<T, CoreFailure>>> {
    let ended = match task.as_ref()?.poll() {
        TaskPoll::Running(now) => {
            *progress = now;
            return None;
        }
        TaskPoll::Done(result) => Some(result),
        TaskPoll::Cancelled | TaskPoll::Collected => None,
    };
    *task = None;
    *progress = None;
    Some(ended)
}

/// The step of the work that runs and how far it is; `label` until it has said so.
fn going_on(label: &str, progress: Option<&Progress>, words: &Words<'_>) -> String {
    let stage = progress
        .and_then(|progress| progress.note.as_ref())
        .map(|note| words.window.msg(note));
    match (stage, progress.and_then(|progress| progress.total)) {
        (Some(stage), Some(total)) => {
            let done = progress.map_or(0, |progress| progress.done);
            let done = whole(done, words.window);
            let total = whole(total, words.window);
            words.f(
                "work.files",
                &[("stage", &stage), ("done", &done), ("total", &total)],
            )
        }
        (Some(stage), None) => stage,
        (None, _) => label.to_owned(),
    }
}

/// Work that runs: what it does, how far it is, and the button that cancels it.
fn loading<T>(
    ui: &mut Ui,
    label: &str,
    progress: Option<&Progress>,
    words: &Words<'_>,
    task: &TaskHandle<T>,
) {
    let label = going_on(label, progress, words);
    let shown = state_view(
        ui,
        ViewState::Loading {
            label: &label,
            progress: progress.and_then(Progress::fraction),
            cancel: true,
        },
    );
    if shown.cancel {
        task.cancel();
    }
}
