//! What the area Train holds between frames, and everything it does that is not drawing:
//! the background tasks, the job of the running run, the questions it asks first.

use super::chart::phase_of;
use super::keys::Keys;
use super::known::{Answer, Known, Offered};
use super::live::{End, LiveRun, Timing};
use super::params::SlotForm;
use super::parts::{KeptEvents, TrainParts};
use super::recipe_file::{DEFAULT_RECIPE, NotSaved, RecipeFile, RecipeWrite};
use super::seeds::SeedsPlan;
use super::source::{ConsentSubject, FreeConsent, GatewaySource, RunEntry, RunPhase, TrainSource};
use super::spot::WantedSpot;
use super::watch::{Found, RunsWatch, put_into};
use super::{sync_badge, text};
use crate::names::ListedRuns;
use crate::saving::{RunQuestion, Status};
use crate::{AreaContext, RunBadge, ShellRequest, UiTexts, UndoTarget};
use easylabs_api::DeviceInfo;
use easylabs_egui_kit::fit;
use easylabs_ir::{BlockId, DeviceChoice, Event, Recipe, SafetyProfile};
use easylabs_workbench::{
    ActionFacts, ActionId, Area, BlockInfo, BlockSlot, CoreFailure, JobEnd, JobFeed, JobId,
    JobMessage, JobTicket, LearningRate, LeftThere, MachineNews, MachineReport, MachineUse, Msg,
    PaneKind, ProjectInfo, RecipeForm, RunId, RunPlace, TaskHandle, TaskId, TaskPoll,
    learning_rate, project_key, starting_recipe, with_learning_rate,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// What the area refuses itself, each with a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum TrainError {
    /// The graph on screen was not written, and the save has no reason of its own.
    #[error("the graph file \"{graph}\" does not hold the graph on screen, so no run was started")]
    GraphNotSaved {
        /// The graph file.
        graph: String,
    },
}

impl TrainError {
    fn code(&self) -> &'static str {
        match self {
            Self::GraphNotSaved { .. } => "EL-GUI-170",
        }
    }
}

impl From<TrainError> for CoreFailure {
    fn from(error: TrainError) -> Self {
        CoreFailure::other(error.code(), error.to_string())
    }
}

/// The code of a job that ended while its run goes on on another machine.
const GOES_ON: &str = "EL-CORE-181";

/// The code of a start that was refused because something else would have been sent, or
/// elsewhere, than the window showed.
const NOT_AS_SHOWN: &str = "EL-CORE-188";

/// The code of a run that was not connected to because its machine has another connection now
/// than when the run was sent there.
const OTHER_CONNECTION: &str = "EL-CORE-185";

/// A reading that goes on in the background. Let go of before its end it is stopped: nobody
/// waits for it any more, and it takes no thread from what is read next.
pub(super) struct Underway<T>(pub(super) TaskHandle<T>);

impl<T> std::ops::Deref for Underway<T> {
    type Target = TaskHandle<T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T> Drop for Underway<T> {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Something read in the background.
pub(super) enum Load<T> {
    /// Not asked for yet.
    NotAsked,
    /// Being read.
    Loading(Underway<T>),
    /// Read.
    Ready(T),
    /// Reading failed.
    Failed(CoreFailure),
    /// The user stopped the reading; it is asked for again only on request.
    Stopped,
}

impl<T> Load<T> {
    /// It is being read by `task`.
    fn reading(task: TaskHandle<T>) -> Self {
        Self::Loading(Underway(task))
    }

    /// Takes the result if it arrived; says whether something changed.
    fn poll(&mut self) -> bool {
        let Self::Loading(task) = self else {
            return false;
        };
        let next = match task.poll() {
            TaskPoll::Running(_) => return false,
            TaskPoll::Done(Ok(value)) => Self::Ready(value),
            TaskPoll::Done(Err(failure)) if failure.is_cancelled() => Self::Stopped,
            TaskPoll::Done(Err(failure)) => Self::Failed(failure),
            TaskPoll::Cancelled | TaskPoll::Collected => Self::Stopped,
        };
        *self = next;
        true
    }

    /// The value, once read.
    pub(super) fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }

    /// Whether it is being read.
    pub(super) fn is_loading(&self) -> bool {
        matches!(self, Self::Loading(_))
    }

    /// Lets go of the reading if `id` is its task; the result is not waited for.
    fn cancel(&mut self, id: TaskId) -> bool {
        match self {
            Self::Loading(task) if task.id() == id => {
                task.cancel();
                *self = Self::Stopped;
                true
            }
            _ => false,
        }
    }
}

/// Where the recipe of the form came from.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Origin {
    /// The recipe file of the project at this path.
    File(String),
    /// Values made up by the window, because no recipe file could be read; with the
    /// reason if reading failed.
    Defaults(Option<CoreFailure>),
}

/// The recipe being set up, with what its fields show.
pub(super) struct Setup {
    pub(super) form: RecipeForm,
    pub(super) origin: Origin,
    /// The file the recipe is saved to.
    pub(super) file: RecipeFile,
    pub(super) lr_text: String,
    pub(super) lr_shown: Option<f64>,
    pub(super) lr_refused: bool,
    /// Whether the text of the learning rate was typed and is not in the recipe yet.
    pub(super) lr_typed: bool,
    /// The settings of the blocks as their rows show them, for the blocks drawn so far.
    pub(super) params: BTreeMap<BlockSlot, SlotForm>,
    /// The recipe the person wished to start ([`Wish`]). What the window completes by itself
    /// is completed here too.
    pub(super) wished: Option<Recipe>,
}

impl Setup {
    fn new(recipe: &Recipe, origin: Origin, file: RecipeFile) -> Self {
        Self {
            form: RecipeForm::from(recipe),
            origin,
            file,
            lr_text: String::new(),
            lr_shown: None,
            lr_refused: false,
            lr_typed: false,
            params: BTreeMap::new(),
            wished: None,
        }
    }

    /// The setup of values the window makes up for `project`, because the recipe file `path`
    /// could not be read or there is none; with the reason if reading failed.
    fn made_up(
        project: &ProjectInfo,
        path: Option<&str>,
        failure: Option<CoreFailure>,
        blocks: &[BlockInfo],
    ) -> Self {
        let path = path.unwrap_or(DEFAULT_RECIPE).to_owned();
        let recipe = starting_recipe(&project.graphs, &project.limits, blocks);
        let file = RecipeFile::unread(path, &recipe);
        Self::new(&recipe, Origin::Defaults(failure), file)
    }

    /// Whether its values are the window's own, in place of a recipe file that could not be read.
    /// Somebody who asks for a run from another area has not seen them: nothing starts then.
    fn stands_in_for_a_file(&self) -> bool {
        matches!(self.origin, Origin::Defaults(Some(_)))
    }

    /// Puts `recipe` in the place of the one in the form, as one step for undo. What was refused
    /// in a field or a row was about the recipe before.
    fn take(&mut self, recipe: Recipe) {
        self.forget_typed_lr();
        self.params.clear();
        self.form.replace(recipe);
    }

    /// Lets the field of the learning rate show the recipe again: what was typed there and
    /// is not in the recipe goes.
    fn forget_typed_lr(&mut self) {
        self.lr_refused = false;
        if std::mem::take(&mut self.lr_typed) {
            self.lr_text.clear();
            self.lr_shown = None;
        }
    }
}

impl UndoTarget for Setup {
    fn can_undo(&self) -> bool {
        self.form.can_undo()
    }

    fn can_redo(&self) -> bool {
        self.form.can_redo()
    }

    fn undo(&mut self) -> bool {
        self.forget_typed_lr();
        // As in every field, what was refused goes with the step taken back.
        self.params.clear();
        self.form.undo()
    }

    fn redo(&mut self) -> bool {
        self.forget_typed_lr();
        self.params.clear();
        self.form.redo()
    }
}

/// What the save of the graph under way is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveFor {
    /// The start of a run on this computer, which follows it.
    Start,
    /// A run on another machine. It is started by a click of its own, once it is on screen
    /// what goes there.
    Elsewhere,
    /// A start the person took back.
    Nothing,
}

/// A start that was asked for before there was a recipe to start.
#[derive(Debug, Clone, PartialEq)]
enum Asked {
    /// Of the recipe, once the blocks are read too ([`TrainState::train_now`]).
    Recipe,
    /// Of this recipe in its place, once with each of the seeds ([`TrainState::train_recipe`]).
    Again {
        recipe: Box<Recipe>,
        seeds: Vec<u64>,
    },
    /// Of the graph in this file, the one on screen in the area Design
    /// ([`TrainState::train_graph`]).
    Graph(String),
}

/// The wish to start a run once the graph is saved and the recipe is checked. The recipe it is
/// about is [`Setup::wished`].
struct Wish {
    /// What else the start goes by.
    plan: StartPlan,
    /// Whether a file of the project was replaced since.
    outdated: bool,
}

/// What a start goes by besides the recipe.
#[derive(Debug, Clone, PartialEq)]
struct StartPlan {
    machine: Option<String>,
    seeds: SeedsPlan,
}

/// What a run being started is.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum StartWhat {
    /// A new run of so many steps.
    New {
        /// Its steps.
        total: u64,
    },
    /// An existing run going on.
    Resume(RunId),
    /// A run that is or was on another machine, connected to again.
    Reconnect(RunId),
}

/// A run being started in the background.
pub(super) struct Starting {
    pub(super) task: TaskHandle<JobTicket>,
    pub(super) what: StartWhat,
    /// The other machine that computes it; none for this computer.
    pub(super) machine: Option<String>,
}

/// Why a job is asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopKind {
    /// Stop now, to go on later from the last checkpoint.
    Pause,
    /// Stop because the window closes. A run on another machine is let go of instead.
    Close,
    /// Let go of a run on another machine: it goes on there.
    LetGo,
}

/// The other machine that computes the run of a job, and what it said last.
pub(super) struct Away {
    pub(super) machine: String,
    pub(super) news: Option<MachineNews>,
    pub(super) uses: Option<MachineUse>,
}

impl Away {
    fn new(machine: String) -> Self {
        Self {
            machine,
            news: None,
            uses: None,
        }
    }

    /// Whether the machine computes and is connected, as far as it said: only then silence of
    /// the run means anything.
    pub(super) fn is_computing(&self) -> bool {
        self.news == Some(MachineNews::Computing)
    }

    /// Takes a report in. Returns the key of what to say about it: only that the connection
    /// broke, and that it is there again.
    fn take(&mut self, report: MachineReport) -> Option<&'static str> {
        let news = match report {
            MachineReport::News(news) => news,
            MachineReport::Use(uses) => {
                self.uses = Some(uses);
                return None;
            }
        };
        let was_lost = matches!(self.news, Some(MachineNews::Reconnecting { .. }));
        let is_lost = matches!(news, MachineNews::Reconnecting { .. });
        let is_back = news == MachineNews::Computing;
        self.news = Some(news);
        match (was_lost, is_lost) {
            (false, true) => Some("train_place.said.lost"),
            (true, false) if is_back => Some("train_place.said.back"),
            _ => None,
        }
    }
}

/// The job of the run that goes on now.
pub(super) struct ActiveJob {
    pub(super) job: JobId,
    pub(super) run: RunId,
    pub(super) feed: JobFeed,
    pub(super) live: LiveRun,
    waker_set: bool,
    pub(super) stop: Option<StopKind>,
    stop_task: Option<TaskHandle<()>>,
    /// The other machine that computes the run; none for this computer.
    pub(super) away: Option<Away>,
}

/// How the job of a run ended.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum JobOutcome {
    /// It did all it was asked.
    Finished,
    /// It failed.
    Failed(CoreFailure),
    /// The run goes on on another machine: it was let go of, or the connection broke for good.
    GoesOn(CoreFailure),
    /// The job was to connect to the run on another machine, and nothing of the run came. That is
    /// no failure of the run.
    NotConnected(CoreFailure),
    /// The run was over already; what was left of it on another machine is removed there.
    Cleared,
    /// It stopped on request.
    Stopped(StopKind),
    /// Its messages ended without a final word: the worker crashed or the connection to
    /// it broke.
    Lost,
}

/// A run read from its log in the background: what the area shows of it, and the events its
/// parts get.
pub(super) struct ReadRun {
    live: LiveRun,
    events: KeptEvents,
}

/// A run shown that is not running here.
pub(super) enum ShownView {
    Loading(Underway<ReadRun>),
    Ready(Box<LiveRun>),
    Failed(CoreFailure),
}

/// The run the chart shows when it is not the running one.
pub(super) struct Shown {
    pub(super) run: RunId,
    pub(super) view: ShownView,
}

/// The newest run comes on screen by itself when the person comes to the area for the first
/// time in a project: whoever goes on later sees at once where they were.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Newest {
    /// The person was not in the area yet, or the runs are not read.
    Due,
    /// Its log is read. Nobody asked for it, so if that fails, no run is chosen.
    Reading,
    /// It was shown, or the person chose a run themselves.
    Done,
}

/// The run that comes on screen next: the one the person chose while another one is there, or the
/// same one once more after another program went on with it. What is there stays until the log of
/// this one is read, so that the name, the curve and all that stands with them are of one run.
struct Next {
    run: RunId,
    task: Underway<ReadRun>,
}

/// One click that may help with a failure.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Fix {
    /// Switch the recipe to the processor.
    UseCpu {
        /// Whether the next run starts with it, unless one is still computed.
        again: bool,
    },
    /// Lower the learning rate to a tenth.
    LowerLearningRate {
        /// Whether the next run starts with it, unless one is still computed.
        again: bool,
    },
    /// Continue the run from its last checkpoint.
    Resume(RunId),
    /// Connect again to the run on another machine.
    Reconnect(RunId),
    /// Read the list of runs again.
    ReloadRuns,
    /// Show the graph in the area Design.
    ShowGraph,
}

/// A failure the area shows on a card, above the run.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Problem {
    /// The key of the title.
    pub(super) title: &'static str,
    /// What failed.
    pub(super) failure: CoreFailure,
    /// What may help.
    pub(super) fixes: Vec<Fix>,
}

/// The question before the window closes while a run goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Closing {
    /// Nobody wants to close.
    #[default]
    Open,
    /// The question is on screen.
    Asking,
    /// The run is being stopped; the window closes when it ended.
    Stopping,
    /// The user wants to close without waiting.
    Released,
}

/// Everything the area holds.
pub(super) struct TrainState {
    /// The run that is asked about: whether its machine is still the one it was sent to.
    pub(super) same_machine: Option<OtherConnection>,
    /// The run that is asked about: whether to give it up on its machine.
    pub(super) give_up: Option<RunId>,
    giving_up: Option<GivingUp>,
    /// The run that was given up last.
    pub(super) given_up: Option<GivenUp>,
    pub(super) source: Option<Arc<dyn TrainSource>>,
    pub(super) timing: Timing,
    pub(super) capacity: usize,
    /// Whether the library has a model that can be loaded: else nobody is offered to start
    /// from one.
    pub(super) library_has_models: bool,
    window: Option<egui::Context>,
    project: Option<PathBuf>,
    recipe_load: Load<Recipe>,
    pub(super) setup: Option<Setup>,
    /// The saves of recipes under way, oldest first; also of a project that was left.
    pub(super) recipe_writes: Vec<RecipeWrite>,
    /// Why the recipe on screen was not saved, if the last save of it failed.
    pub(super) not_saved: Option<NotSaved>,
    pub(super) devices: Load<Vec<DeviceInfo>>,
    /// Whether the person asked for the next look for devices.
    devices_asked: bool,
    pub(super) runs: Load<Vec<RunEntry>>,
    /// The runs as the list said them before, while it is read again.
    runs_before: Option<Vec<RunEntry>>,
    /// What other programs do to the runs.
    pub(super) watch: RunsWatch,
    /// The runs of the list, and the one that is computed, with their names.
    pub(super) names: ListedRuns,
    pub(super) shown: Option<Shown>,
    next: Option<Next>,
    newest: Newest,
    pub(super) job: Option<ActiveJob>,
    pub(super) starting: Option<Starting>,
    /// Whether the run that starts next comes to the front where the panes are tabs: the person
    /// asked for it. The runs of a group after its first one start by themselves.
    show_run: bool,
    /// Starts of a project that was left before the core answered: their run is stopped, or
    /// let go of on another machine, as soon as it has started, and closing the window waits
    /// for that.
    left_starting: Vec<Starting>,
    /// The jobs the user chose to stop so that the window closes.
    pub(super) stopped_for_close: Vec<JobId>,
    pub(super) problem: Option<Problem>,
    pub(super) ended: Option<(RunId, JobOutcome)>,
    pub(super) confirm: Option<ConsentSubject>,
    /// What the graph of the area Design is being saved for, while it is.
    saving_graph: Option<SaveFor>,
    /// The start that waits for the save of the graph and the check after it.
    wish: Option<Wish>,
    /// The start that waits until there is a recipe for it.
    asked: Option<Asked>,
    /// The block another area wants in the recipe, until there is one
    /// ([`TrainState::use_in_training`]).
    pub(super) wanted_block: Option<BlockId>,
    /// What the pane of the recipe brings into view when it is drawn next.
    pub(super) show: WantedSpot,
    pub(super) closing: Closing,
    pub(super) badge: Option<RunBadge>,
    pub(super) log_axis: bool,
    /// The keys of the actions of the area.
    pub(super) keys: Keys,
    /// What several parts need to know of the recipe and of the run on screen.
    pub(super) known: Known,
    /// What the area does in files of its own; see [`super::parts`].
    pub(super) parts: TrainParts,
}

/// A run whose machine has another connection now than when the run was sent there.
pub(super) struct OtherConnection {
    pub(super) run: RunId,
    /// Why nothing was connected to.
    failure: CoreFailure,
}

/// A run that is being given up on its machine; the task answers with its folder there.
struct GivingUp {
    run: RunId,
    machine: String,
    task: TaskHandle<String>,
}

/// A run that was given up on its machine.
pub(super) struct GivenUp {
    pub(super) run: RunId,
    pub(super) machine: String,
    /// The name of its folder in the working folder there.
    pub(super) folder: String,
}

/// Ends the work of this window on `job` because the project or the window is left: a run on
/// another machine (`away`) is let go of and goes on there, any other is stopped.
fn leave(source: &dyn TrainSource, job: JobId, away: bool) -> Result<(), CoreFailure> {
    if away && source.leave_job(job)? {
        return Ok(());
    }
    source.cancel_job(job)
}

/// The project of the window, if one is open.
pub(super) fn project_of(ctx: &AreaContext<'_>) -> Option<ProjectInfo> {
    ctx.state
        .project
        .as_ref()
        .map(|session| session.info.clone())
}

impl TrainState {
    pub(super) fn new(
        source: Option<Arc<dyn TrainSource>>,
        timing: Timing,
        capacity: usize,
    ) -> Self {
        Self {
            same_machine: None,
            give_up: None,
            giving_up: None,
            given_up: None,
            source,
            timing,
            capacity,
            library_has_models: crate::areas::library::ships_models(),
            window: None,
            project: None,
            recipe_load: Load::NotAsked,
            setup: None,
            recipe_writes: Vec::new(),
            not_saved: None,
            devices: Load::NotAsked,
            devices_asked: false,
            runs: Load::NotAsked,
            runs_before: None,
            watch: RunsWatch::default(),
            names: ListedRuns::default(),
            shown: None,
            next: None,
            newest: Newest::Due,
            job: None,
            starting: None,
            show_run: false,
            left_starting: Vec::new(),
            stopped_for_close: Vec::new(),
            problem: None,
            ended: None,
            confirm: None,
            saving_graph: None,
            wish: None,
            asked: None,
            wanted_block: None,
            show: WantedSpot::default(),
            closing: Closing::Open,
            badge: None,
            log_axis: false,
            keys: Keys::default(),
            known: Known::default(),
            parts: TrainParts::default(),
        }
    }

    /// The source; made from the gateway of the window on first use.
    pub(super) fn source(&mut self, ctx: &AreaContext<'_>) -> Arc<dyn TrainSource> {
        Arc::clone(
            self.source.get_or_insert_with(|| {
                Arc::new(GatewaySource::new(Arc::clone(&ctx.services.core)))
            }),
        )
    }

    pub(super) fn is_busy(&self) -> bool {
        self.recipe_load.is_loading()
            || !self.recipe_writes.is_empty()
            || self.devices.is_loading()
            || self.runs.is_loading()
            || self.starting.is_some()
            || self.giving_up.is_some()
            || !self.left_starting.is_empty()
            || self.job.is_some()
            || self.next.is_some()
            || self.known.is_busy()
            || self.parts.all().iter().any(|part| part.is_busy())
            || matches!(
                self.shown,
                Some(Shown {
                    view: ShownView::Loading(_),
                    ..
                })
            )
    }

    /// Keeps the window to wake when a message of a job arrives.
    pub(super) fn remember_window(&mut self, window: &egui::Context) {
        if self.window.is_none() {
            self.window = Some(window.clone());
        }
        self.set_waker();
    }

    fn set_waker(&mut self) {
        let (Some(window), Some(job)) = (&self.window, &mut self.job) else {
            return;
        };
        if !job.waker_set {
            let wake = window.clone();
            job.feed.set_waker(Arc::new(move || wake.request_repaint()));
            job.waker_set = true;
            // Messages that came before the waker woke nobody.
            window.request_repaint();
        }
    }

    /// Asks for one frame when a stall or silence of the running job becomes due, so that
    /// it shows without an event and without drawing in between.
    pub(super) fn schedule_check(&self, window: &egui::Context, ctx: &AreaContext<'_>) {
        if let Some(job) = &self.job {
            let now = ctx.services.clock.now_ms();
            if let Some(wait) = job.live.next_check_ms(now, &self.timing) {
                window.request_repaint_after(Duration::from_millis(wait));
            }
        }
    }

    /// Forgets everything of the project before.
    fn reset(&mut self, ctx: &mut AreaContext<'_>) {
        if let Some(job) = self.job.take() {
            // The run saves its state and can go on when the project is open again; on another
            // machine it goes on meanwhile.
            let source = self.source(ctx);
            let id = job.job;
            let away = job.away.is_some();
            let _ = ctx
                .tasks
                .spawn(Msg::new("train.task.stop"), false, move |_| {
                    leave(source.as_ref(), id, away)
                });
            // No area shows it any more, and the project may have closed without a question: it
            // waits until it was read.
            ctx.request(ShellRequest::Notice(ctx.texts.text(if away {
                "train_place.said.left_on_close"
            } else {
                "train.announce.stopped_on_close"
            })));
        }
        self.project = None;
        self.read_recipe_again();
        self.not_saved = None;
        self.devices = Load::NotAsked;
        self.runs = Load::NotAsked;
        self.runs_before = None;
        self.watch.forget();
        self.shown = None;
        self.next = None;
        self.newest = Newest::Due;
        self.left_starting.extend(self.starting.take());
        self.show_run = false;
        self.problem = None;
        self.ended = None;
        self.confirm = None;
        self.same_machine = None;
        self.give_up = None;
        self.giving_up = None;
        self.given_up = None;
        self.saving_graph = None;
        self.wanted_block = None;
        self.show.forget();
        let asked = self.asked.take();
        if self.wish.take().is_some() || asked.is_some() {
            // The last word in the status bar was that the run starts.
            let line = ctx.texts.text("train.announce.wish_closed");
            ctx.request(ShellRequest::Announce(line));
        }
        self.closing = Closing::Open;
        self.known.forget();
        for part in self.parts.all_mut() {
            part.forget();
        }
        sync_badge(self, ctx);
    }

    pub(super) fn project_changed(&mut self, ctx: &mut AreaContext<'_>) {
        self.reset(ctx);
    }

    /// The file `file` was written elsewhere because the user decided so. The recipe is read
    /// again if the form shows it as it was read; what the user set stays, and that is said.
    pub(super) fn file_replaced(
        &mut self,
        file: &str,
        ctx: &AreaContext<'_>,
    ) -> Option<&'static str> {
        let named = self.setup.as_ref().map(|setup| &setup.form.recipe().graph);
        if named.is_some_and(|graph| graph == file) {
            self.with_parts(|parts, _| parts.data.graph_replaced());
        }
        // It may be the graph, a block or the recipe: what was found out with it is old.
        self.with_parts(|parts, _| parts.place.read_files_again());
        self.known.check_again();
        if let Some(wish) = &mut self.wish {
            wish.outdated = true;
        }
        let project = project_of(ctx)?;
        // The file of the form, which need not be the one a new form would start from.
        let shown = self.setup.as_ref().map(|setup| setup.file.path());
        if shown.or(recipe_file(&project, ctx.recipes)) != Some(file) {
            return None;
        }
        // Also what a save under way writes is the user's.
        if self
            .setup
            .as_ref()
            .is_some_and(|setup| setup.file_status() != Status::Saved)
        {
            return Some("agents.recipe_kept");
        }
        self.read_recipe_again();
        None
    }

    /// The runs `gone` were deleted, or none of those asked for could go: the list and the parts
    /// forget them, and what they say of the runs is read again. If the run on screen is gone, the
    /// newest one that is still there comes in its place, as when the person comes here first.
    pub(super) fn runs_removed(&mut self, gone: &[RunId], ctx: &mut AreaContext<'_>) {
        if let Load::Ready(runs) = &mut self.runs {
            runs.retain(|entry| !gone.contains(&entry.run));
        }
        if let Some(runs) = &mut self.runs_before {
            runs.retain(|entry| !gone.contains(&entry.run));
        }
        self.forget_runs(gone, ctx);
        self.read_runs(ctx);
        if gone.is_empty() {
            // What is shown of the one on screen may be old, such as its checkpoints.
            self.read_shown_again(ctx);
        }
        self.show_newest(ctx);
    }

    /// Forgets the runs `gone` everywhere but in the list, and lets the parts read again what they
    /// say of the runs.
    fn forget_runs(&mut self, gone: &[RunId], ctx: &mut AreaContext<'_>) {
        self.next.take_if(|next| gone.contains(&next.run));
        self.ended.take_if(|(run, _)| gone.contains(run));
        self.given_up
            .take_if(|given_up| gone.contains(&given_up.run));
        let shown = self.shown.take_if(|shown| gone.contains(&shown.run));
        if shown.is_some() {
            // It was about that run, or stood above it.
            self.problem = None;
            // The one the person chose after it comes by itself.
            if self.next.is_none() {
                self.newest = Newest::Due;
            }
        }
        // The recipe may begin with one of them.
        self.known.check_again();
        self.with_parts(|parts, state| {
            for part in parts.all_mut() {
                part.runs_removed(gone, state, ctx);
            }
        });
    }

    /// Takes over what another program did to the runs. The run on screen stays there until its
    /// log is read again. Where none is, the newest one comes, as when the person comes here
    /// first.
    pub(super) fn take_runs(&mut self, found: Found, ctx: &mut AreaContext<'_>) {
        let Load::Ready(listed) = &mut self.runs else {
            return;
        };
        let Found { changed, read, .. } = found;
        let taken = put_into(listed, &changed, read);
        if taken.is_news {
            self.forget_runs(&taken.gone, ctx);
        }
        if self.shown.is_none() {
            self.newest = Newest::Due;
        }
        self.show_newest(ctx);
        if let Some(shown) = &self.shown
            && changed.contains(&shown.run)
        {
            self.read_shown_again(ctx);
        }
    }

    /// Reads the log of the run on screen again, unless the person has chosen another one
    /// meanwhile.
    fn read_shown_again(&mut self, ctx: &AreaContext<'_>) {
        let Some(Shown {
            run,
            view: ShownView::Ready(_) | ShownView::Failed(_),
        }) = &self.shown
        else {
            return;
        };
        if self.next.is_some() {
            return;
        }
        let run = run.clone();
        let task = self.read_log(&run, ctx);
        self.next = task.map(|task| Next { run, task });
    }

    /// Reads the recipe of the project again; the one in the form goes.
    pub(super) fn read_recipe_again(&mut self) {
        self.setup = None;
        self.recipe_load = Load::NotAsked;
    }

    /// Whether the user stopped the reading of the recipe, so that there is none to show.
    pub(super) fn recipe_read_stopped(&self) -> bool {
        self.setup.is_none() && matches!(self.recipe_load, Load::Stopped)
    }

    /// Looks at every background task and the job; starts the reading the area needs.
    pub(super) fn update(&mut self, ctx: &mut AreaContext<'_>) {
        // Set again if the pane of the run is drawn.
        self.known.offers = Offered::Nothing;
        let folder = ctx.state.project.as_ref().map(|s| s.info.folder.clone());
        if folder != self.project {
            if self.project.is_some() {
                self.reset(ctx);
            }
            self.project.clone_from(&folder);
        }
        self.poll_left_starting(ctx);
        self.poll_recipe_writes(ctx);
        if folder.is_none() {
            self.follow_closing(ctx);
            return;
        }
        self.start_reading(ctx);
        if self.recipe_load.poll() {
            self.take_recipe(ctx);
        }
        self.devices.poll();
        if self.runs.poll() {
            self.runs_before = None;
        }
        let window = self.window.as_ref();
        let focused = window.is_some_and(|window| window.input(|input| input.focused));
        self.watch_runs(focused, ctx);
        self.show_newest(ctx);
        self.poll_shown();
        self.poll_starting(ctx);
        self.poll_giving_up(ctx);
        self.poll_job(ctx);
        self.follow_wanted_block(ctx);
        self.known.elsewhere = self.parts.place.machine().is_some();
        self.name_runs(ctx.texts);
        self.with_parts(|parts, state| {
            for part in parts.all_mut() {
                part.update(state, ctx);
            }
        });
        self.update_known(ctx);
        self.follow_asked(ctx);
        self.follow_wish(ctx);
        self.follow_closing(ctx);
        sync_badge(self, ctx);
    }

    fn start_reading(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let source = self.source(ctx);
        if matches!(self.devices, Load::NotAsked) {
            let source = Arc::clone(&source);
            // The first look takes a moment, and nobody asked for it: with a row in the status
            // bar it would move the start button just when the person goes for it.
            let label = if std::mem::take(&mut self.devices_asked) {
                "train.task.devices"
            } else {
                "train.task.devices_first"
            };
            self.devices = Load::reading(
                ctx.tasks
                    .spawn(Msg::new(label), true, move |task| source.devices(task)),
            );
        }
        if matches!(self.runs, Load::NotAsked) {
            self.read_runs(ctx);
        }
        if self.setup.is_none() && matches!(self.recipe_load, Load::NotAsked) {
            match recipe_file(&project, ctx.recipes) {
                Some(path) if source.abilities().read_recipes => {
                    if self.is_writing_recipe(&project.folder, path) {
                        // The end of the save wakes the window.
                        return;
                    }
                    let path = path.to_owned();
                    self.recipe_load = Load::reading(ctx.tasks.spawn(
                        Msg::new("train.task.recipe"),
                        true,
                        move |_| source.load_recipe(&project, &path),
                    ));
                }
                path => self.setup = Some(Setup::made_up(&project, path, None, ctx.blocks)),
            }
        }
    }

    /// Reads the list of runs (again).
    pub(super) fn read_runs(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let source = self.source(ctx);
        if let Load::Ready(runs) = &mut self.runs {
            self.runs_before = Some(std::mem::take(runs));
        }
        let marks = self.watch.list_is_read();
        self.runs = Load::reading(ctx.tasks.spawn(
            Msg::new("train.task.runs"),
            true,
            move |task| {
                // Taken first: what changes while the list is read is then seen at the next look.
                marks.keep(source.run_marks(&project).ok());
                source.runs(&project, task)
            },
        ));
    }

    /// The runs as the list says them; while it is read again, as it said them before. Every
    /// start and every end of a run asks for the list: without this, whatever shows the runs
    /// would be gone for a moment each time.
    pub(super) fn listed(&self) -> Option<&[RunEntry]> {
        match &self.runs {
            Load::Ready(runs) => Some(runs),
            Load::Loading(_) => self.runs_before.as_deref(),
            Load::NotAsked | Load::Failed(_) | Load::Stopped => None,
        }
    }

    /// Follows what the runs are called. The list shows the run that is computed before it is
    /// read with it.
    fn name_runs(&mut self, texts: &UiTexts) {
        let mut names = std::mem::take(&mut self.names);
        let listed = self.listed().unwrap_or_default();
        let computed = self.job.as_ref().map(|job| job.run.as_str());
        names.follow(
            listed
                .iter()
                .map(|entry| entry.run.as_str())
                .chain(computed),
            texts,
        );
        self.names = names;
    }

    /// Reads the devices again, because the person asked for it.
    pub(super) fn read_devices(&mut self) {
        self.devices = Load::NotAsked;
        self.devices_asked = true;
    }

    fn take_recipe(&mut self, ctx: &mut AreaContext<'_>) {
        let project = project_of(ctx);
        let path = project
            .as_ref()
            .and_then(|project| recipe_file(project, ctx.recipes))
            .unwrap_or_default()
            .to_owned();
        match std::mem::replace(&mut self.recipe_load, Load::Stopped) {
            Load::Ready(recipe) => {
                remember_recipe(&path, ctx);
                let file = RecipeFile::read(path.clone(), &recipe);
                self.setup = Some(Setup::new(&recipe, Origin::File(path), file));
            }
            Load::Failed(failure) => {
                if let Some(project) = project {
                    let setup = Setup::made_up(&project, Some(&path), Some(failure), ctx.blocks);
                    self.setup = Some(setup);
                }
            }
            other => self.recipe_load = other,
        }
    }

    /// Shows the newest run if the person comes to the area for the first time in this project,
    /// has chosen none, and none goes on.
    fn show_newest(&mut self, ctx: &mut AreaContext<'_>) {
        if self.newest != Newest::Due || ctx.state.area != Area::Train {
            return;
        }
        let Some(runs) = self.listed() else {
            return;
        };
        let rests = self.shown.is_none()
            && self.job.is_none()
            && self.starting.is_none()
            && runs.iter().all(|entry| entry.phase != RunPhase::Running);
        let newest = runs.last().filter(|_| rests);
        let newest = newest.map(|entry| entry.run.clone());
        self.newest = Newest::Done;
        if let Some(run) = newest {
            self.select(run, ctx);
            self.newest = Newest::Reading;
        }
    }

    /// Takes in what was read of the run on screen, and lets the run chosen after it take its
    /// place in one step.
    fn poll_shown(&mut self) {
        if let Some(next) = self.next.take() {
            match next.task.poll() {
                TaskPoll::Running(_) => self.next = Some(next),
                TaskPoll::Done(read) => {
                    self.ended = None;
                    self.show_read(next.run, read);
                }
                TaskPoll::Cancelled | TaskPoll::Collected => {}
            }
        }
        let Some(Shown {
            run,
            view: ShownView::Loading(task),
        }) = &self.shown
        else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => {}
            TaskPoll::Done(Err(_)) if self.newest == Newest::Reading => self.shown = None,
            TaskPoll::Done(read) => {
                let run = run.clone();
                self.show_read(run, read);
            }
            TaskPoll::Cancelled | TaskPoll::Collected => self.shown = None,
        }
    }

    /// Shows `run` as it was `read` from its log, and gives its events to the parts.
    fn show_read(&mut self, run: RunId, read: Result<ReadRun, CoreFailure>) {
        let view = match read {
            Ok(ReadRun { live, events }) => {
                for part in self.parts.all_mut() {
                    for event in events.iter() {
                        part.event(&run, event);
                    }
                }
                ShownView::Ready(Box::new(live))
            }
            Err(failure) => ShownView::Failed(failure),
        };
        self.shown = Some(Shown { run, view });
    }

    fn poll_starting(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(starting) = &self.starting else {
            return;
        };
        if self.is_reading_what_goes_on() {
            return;
        }
        let polled = starting.task.poll();
        let what = starting.what.clone();
        let machine = starting.machine.clone();
        match polled {
            TaskPoll::Running(_) => {}
            TaskPoll::Done(Ok(ticket)) => {
                self.starting = None;
                self.attach(ticket, &what, machine, ctx);
            }
            TaskPoll::Done(Err(failure)) => {
                self.starting = None;
                let what = match what {
                    StartWhat::Reconnect(run) if failure.code == OTHER_CONNECTION => {
                        self.same_machine = Some(OtherConnection { run, failure });
                        return;
                    }
                    what => what,
                };
                // The card with the reason stands in the pane of the run.
                self.show_what_starts(ctx);
                if failure.code == NOT_AS_SHOWN {
                    self.with_parts(|parts, _| {
                        parts.place.read_machines_again();
                        parts.place.read_files_again();
                    });
                }
                let mut fixes = Vec::new();
                // Only a new run is computed from the recipe on screen: another device in it
                // does not help a run that was to go on.
                if matches!(what, StartWhat::New { .. })
                    && self
                        .setup
                        .as_ref()
                        .is_some_and(|setup| setup.form.recipe().device == DeviceChoice::Gpu)
                {
                    fixes.push(Fix::UseCpu { again: true });
                }
                self.problem = Some(Problem {
                    title: match what {
                        StartWhat::New { .. } => "train.problem.start_failed",
                        StartWhat::Resume(_) => "train.problem.resume_failed",
                        StartWhat::Reconnect(_) => "train_place.connect_failed",
                    },
                    failure,
                    fixes,
                });
            }
            TaskPoll::Cancelled | TaskPoll::Collected => self.starting = None,
        }
    }

    /// Whether the run that is being continued or connected to is still read from its log. Its
    /// job is taken over after that, so that the view goes on from all that is here of the run.
    fn is_reading_what_goes_on(&self) -> bool {
        let Some(Shown {
            run,
            view: ShownView::Loading(_),
        }) = &self.shown
        else {
            return false;
        };
        match self.starting.as_ref().map(|starting| &starting.what) {
            Some(StartWhat::Resume(wanted) | StartWhat::Reconnect(wanted)) => wanted == run,
            Some(StartWhat::New { .. }) | None => false,
        }
    }

    /// Stops the runs whose start was under way when their project was left, or lets go of
    /// them.
    fn poll_left_starting(&mut self, ctx: &mut AreaContext<'_>) {
        for starting in std::mem::take(&mut self.left_starting) {
            match starting.task.poll() {
                TaskPoll::Running(_) => self.left_starting.push(starting),
                TaskPoll::Done(Ok(ticket)) => {
                    if self.closing != Closing::Open {
                        self.stopped_for_close.push(ticket.job);
                    }
                    let source = self.source(ctx);
                    let away = starting.machine.is_some();
                    let _ = ctx
                        .tasks
                        .spawn(Msg::new("train.task.stop"), false, move |_| {
                            leave(source.as_ref(), ticket.job, away)
                        });
                }
                TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => {}
            }
        }
    }

    /// The other machine that goes on computing once the window closes, if that is what waits:
    /// the run that goes on or is being started computes there.
    pub(super) fn goes_on_at(&self) -> Option<&str> {
        match (&self.job, &self.starting) {
            (Some(job), _) => job.away.as_ref().map(|away| away.machine.as_str()),
            (None, Some(starting)) => starting.machine.as_deref(),
            (None, None) => self
                .left_starting
                .iter()
                .find_map(|starting| starting.machine.as_deref()),
        }
    }

    /// Whether a run goes on or is being started: then closing the window asks first.
    fn goes_on(&self) -> bool {
        self.job.is_some() || self.starting.is_some() || !self.left_starting.is_empty()
    }

    /// Whether a run of the open project goes on or is being started, or a group of runs is between
    /// two of them. One of a project before, which only has to stop yet, is none.
    pub(super) fn is_in_project(&self) -> bool {
        self.job.is_some() || self.starting.is_some() || self.parts.seeds.goes_on()
    }

    /// While the window waits to close: a run that started meanwhile is stopped too, and
    /// once nothing goes on any more, the window closes as asked, also when the run ended
    /// while the question was open.
    fn follow_closing(&mut self, ctx: &mut AreaContext<'_>) {
        if !matches!(self.closing, Closing::Asking | Closing::Stopping) {
            return;
        }
        if self.closing == Closing::Stopping
            && self
                .job
                .as_ref()
                .is_some_and(|job| !self.stopped_for_close.contains(&job.job))
        {
            self.stop(StopKind::Close, ctx);
        }
        if !self.goes_on() {
            self.closing = Closing::Released;
            ctx.request(ShellRequest::CloseWindow);
        }
    }

    /// A run is started or continued: an earlier answer to close without waiting was not
    /// about it.
    fn forget_closing(&mut self) {
        if self.closing == Closing::Released {
            self.closing = Closing::Open;
        }
    }

    /// Brings the pane of the run to the front where the panes are tabs, as in a small window:
    /// once for a start the person asked for, who wants to see what comes of it.
    fn show_what_starts(&mut self, ctx: &mut AreaContext<'_>) {
        if std::mem::take(&mut self.show_run) && ctx.state.area == Area::Train {
            ctx.request(ShellRequest::ShowPane(PaneKind::LossChart));
        }
    }

    /// Takes over the job of a run that started.
    pub(super) fn attach(
        &mut self,
        ticket: JobTicket,
        what: &StartWhat,
        machine: Option<String>,
        ctx: &mut AreaContext<'_>,
    ) {
        let now = ctx.services.clock.now_ms();
        let mut live = match what {
            StartWhat::New { total } => LiveRun::new(Some(*total), self.capacity),
            StartWhat::Resume(run) | StartWhat::Reconnect(run) => match self.shown.take() {
                Some(Shown {
                    run: shown,
                    view: ShownView::Ready(live),
                }) if shown == *run => *live,
                _ => LiveRun::new(None, self.capacity),
            },
        };
        live.heard(now);
        live.taken_over(matches!(what, StartWhat::Reconnect(_)));
        if matches!(what, StartWhat::Resume(_)) {
            live.begins_again();
        }
        let run = ticket.run.clone();
        self.job = Some(ActiveJob {
            job: ticket.job,
            run: ticket.run,
            feed: ticket.feed,
            live,
            waker_set: false,
            stop: None,
            stop_task: None,
            away: machine.map(Away::new),
        });
        self.shown = None;
        self.next = None;
        self.ended = None;
        self.given_up = None;
        self.problem = None;
        self.set_waker();
        self.show_what_starts(ctx);
        let key = match what {
            StartWhat::New { .. } => "train.announce.started",
            StartWhat::Resume(_) => "train.announce.resumed",
            StartWhat::Reconnect(_) => "train_place.said.connecting",
        };
        self.name_runs(ctx.texts);
        let called = self.names.name_in_sentence(run.as_str(), ctx.texts);
        let line = ctx.texts.format(key, &[("run", &called)]);
        ctx.request(ShellRequest::Announce(line));
        if let Load::Ready(runs) = &self.runs
            && !runs.iter().any(|entry| entry.run == run)
        {
            self.read_runs(ctx);
        }
    }

    fn poll_job(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(job) = &mut self.job else {
            return;
        };
        let now = ctx.services.clock.now_ms();
        let mut outcome = None;
        let mut said = None;
        for message in job.feed.poll() {
            match message {
                JobMessage::Event(event) => {
                    job.live.apply(&event, Some(now));
                    for part in self.parts.all_mut() {
                        part.event(&job.run, &event);
                    }
                }
                JobMessage::Output(_) => {}
                JobMessage::Machine(report) => {
                    if let Some(away) = &mut job.away {
                        said = away.take(report).or(said);
                    }
                    // A machine that says something is not silent.
                    job.live.heard(now);
                }
                JobMessage::Ended(end) => {
                    outcome = Some(match end {
                        // Nothing of the run came: the job only removed what it had left there.
                        JobEnd::Finished if job.live.awaits_more() => JobOutcome::Cleared,
                        JobEnd::Finished => JobOutcome::Finished,
                        // The feed's own end for a job that stopped without one: the
                        // area says so instead of showing it as an ordinary failure.
                        JobEnd::Failed(_) if job.feed.ended_without_word() => JobOutcome::Lost,
                        JobEnd::Failed(failure) if failure.code == GOES_ON => {
                            JobOutcome::GoesOn(failure)
                        }
                        JobEnd::Failed(failure) if job.live.awaits_more() => {
                            JobOutcome::NotConnected(failure)
                        }
                        JobEnd::Failed(failure) => JobOutcome::Failed(failure),
                        JobEnd::Cancelled => {
                            JobOutcome::Stopped(job.stop.unwrap_or(StopKind::Pause))
                        }
                    });
                }
            }
        }
        if outcome.is_none() && job.feed.is_closed() {
            outcome = Some(JobOutcome::Lost);
        }
        if let Some(task) = &job.stop_task {
            match task.poll() {
                TaskPoll::Running(_) => {}
                TaskPoll::Done(Ok(())) | TaskPoll::Cancelled | TaskPoll::Collected => {
                    job.stop_task = None;
                }
                TaskPoll::Done(Err(failure)) => {
                    job.stop_task = None;
                    job.stop = None;
                    if outcome.is_none() {
                        self.problem = Some(Problem {
                            title: "train.problem.stop_failed",
                            failure,
                            fixes: Vec::new(),
                        });
                    }
                }
            }
        }
        if let Some(outcome) = outcome {
            self.finish_job(outcome, ctx);
        } else if let Some(key) = said {
            ctx.request(ShellRequest::Announce(ctx.texts.text(key)));
        }
    }

    /// The job ended: its run stays on screen with how it ended.
    fn finish_job(&mut self, outcome: JobOutcome, ctx: &mut AreaContext<'_>) {
        let Some(job) = self.job.take() else {
            return;
        };
        let texts = ctx.texts;
        let run = self.names.name_in_sentence(job.run.as_str(), texts);
        let step = text::count(texts, job.live.last_step());
        let line = match &outcome {
            JobOutcome::Finished => {
                texts.format("train.announce.finished", &[("run", &run), ("step", &step)])
            }
            JobOutcome::Failed(failure) => texts.format(
                "train.announce.failed",
                &[("run", &run), ("code", &text::visible_line(&failure.code))],
            ),
            JobOutcome::GoesOn(_) => texts.format("train_place.said.goes_on", &[("run", &run)]),
            JobOutcome::NotConnected(failure) => texts.format(
                "train_place.said.not_connected",
                &[("run", &run), ("code", &text::visible_line(&failure.code))],
            ),
            JobOutcome::Cleared => texts.format("train_place.said.cleared", &[("run", &run)]),
            // Let go of before anything ran there.
            JobOutcome::Stopped(StopKind::LetGo) => {
                texts.format("train_place.said.not_begun", &[("run", &run)])
            }
            JobOutcome::Stopped(_) => {
                texts.format("train.announce.paused", &[("run", &run), ("step", &step)])
            }
            JobOutcome::Lost => texts.format("train.announce.lost", &[("run", &run)]),
        };
        ctx.request(ShellRequest::Announce(line));
        self.ended = Some((job.run.clone(), outcome.clone()));
        self.shown = Some(Shown {
            run: job.run.clone(),
            view: ShownView::Ready(Box::new(job.live)),
        });
        self.read_runs(ctx);
        self.note_end();
        self.known.check_again();
        self.with_parts(|parts, state| {
            for part in parts.all_mut() {
                part.job_ended(&job.run, &outcome, state, ctx);
            }
        });
    }

    /// Notes how the run on screen ended in the list of before, which shows until the new one is
    /// read: the person may start the next run or look at another one meanwhile, and this one
    /// would be called running again.
    fn note_end(&mut self) {
        let Some(Shown {
            run,
            view: ShownView::Ready(live),
        }) = &self.shown
        else {
            return;
        };
        let phase = phase_of(self, run, live);
        let mut before = self.runs_before.iter_mut().flatten();
        if let Some(entry) = before.find(|entry| entry.run == *run) {
            entry.phase = phase;
            entry.last_step = Some(live.last_step());
            entry.last_loss = live.last_loss();
            entry.has_checkpoint = live.checkpoint().is_some();
            // Whether it can go on only the new list says.
            entry.resumable = false;
        }
    }

    /// Why no run may be asked for now, whatever its recipe, as the key of the reason.
    fn any_start_blocked(&self, ctx: &AreaContext<'_>) -> Option<&'static str> {
        let project = ctx.state.project.as_ref()?;
        if project.info.profile.profile().is_none() {
            return Some("train.blocked.read_only");
        }
        if self.computes() {
            return Some("train.blocked.running");
        }
        match self.saving_graph {
            Some(SaveFor::Start) if self.wish.is_some() => Some("train.blocked.saving_graph"),
            Some(_) => Some("train.blocked.saving_graph_only"),
            None => self.start_waits().then_some("train.blocked.start_waits"),
        }
    }

    /// Whether a new run may be asked for now, and if not, the key of the reason.
    pub(super) fn start_blocked(&self, ctx: &AreaContext<'_>) -> Option<&'static str> {
        let project = ctx.state.project.as_ref()?;
        if let Some(reason) = self.any_start_blocked(ctx) {
            return Some(reason);
        }
        // A run computes what is on screen. It does not start while nobody knows whether that is
        // to stay.
        if let Some(reason) = self.recipe_undecided() {
            return Some(reason);
        }
        let setup = self.setup.as_ref()?;
        // Without a recipe file nobody chose a dataset yet: that is said by name, not as a
        // field somewhere that needs a fix.
        if setup.form.recipe().data.trim().is_empty() {
            return Some("train_data.blocked_none");
        }
        // Nor is it a field that an adapter and preference pairs change a model there is.
        let recipe = setup.form.recipe();
        if recipe.start.is_none() && (recipe.adapter.is_some() || recipe.preference.is_some()) {
            return Some("start_weights.blocked_missing");
        }
        let rate = learning_rate(&setup.form.recipe().schedule, ctx.blocks);
        if setup.lr_refused
            || rate == LearningRate::Missing
            || !setup.form.is_ready(&project.info.limits)
        {
            return Some("train.blocked.fields");
        }
        if setup.loss_refused(ctx.blocks) {
            return Some("train_loss.blocked");
        }
        let refused = setup.refused_slot(ctx.blocks, ctx.texts.language());
        if refused.is_some() {
            return Some("train_params.blocked");
        }
        // What does not fit the graph file may fit the graph on screen, which is saved first;
        // the core checks both once more at the start. What the check of the recipe said is
        // left out by the parts ([`Self::standing_refusal`]).
        let of_the_file = ["train_data.blocked_misfit", "train_place.blocked.files"];
        let saves_first = self.saves_first(ctx);
        self.parts
            .all()
            .iter()
            .filter_map(|part| part.start_blocked(self, ctx))
            .find(|reason| !saves_first || !of_the_file.contains(reason))
    }

    /// Whether a run starts or computes.
    pub(super) fn computes(&self) -> bool {
        self.job.is_some() || self.starting.is_some()
    }

    /// Whether the run read last did all its steps and left a model to try out.
    pub(super) fn shows_result(&self) -> bool {
        match self.shown.as_ref().map(|shown| &shown.view) {
            Some(ShownView::Ready(live)) => {
                live.checkpoint().is_some() && matches!(live.end(), Some(End::Finished { .. }))
            }
            _ => false,
        }
    }

    /// Whether the graph file of the recipe lacks changes of the graph on screen: they are
    /// saved before a new run starts, which reads the file.
    pub(super) fn saves_first(&self, ctx: &AreaContext<'_>) -> bool {
        let graph = self.setup.as_ref().map(|setup| &setup.form.recipe().graph);
        match (&ctx.unsaved_graph, graph) {
            // On Windows two names that differ in case only are one file.
            (Some(unsaved), Some(graph)) => unsaved.eq_ignore_ascii_case(graph),
            _ => false,
        }
    }

    /// Starts a run of the recipe as soon as it and the blocks are read: for a project that was
    /// just made to be trained.
    pub(super) fn train_now(&mut self, ctx: &mut AreaContext<'_>) {
        self.ask_for_later(Asked::Recipe, ctx);
    }

    /// Starts a run of `recipe` with each of `seeds` as soon as the recipe of the project and the
    /// blocks are read: for runs that are missing beside earlier ones. The recipe takes the place
    /// of the one in the form, which is one step back. Nothing starts if the graph on screen has
    /// changes that would be saved first: the earlier runs learned without them.
    pub(super) fn train_recipe(
        &mut self,
        recipe: Recipe,
        seeds: Vec<u64>,
        ctx: &mut AreaContext<'_>,
    ) {
        let unsaved = ctx.unsaved_graph.as_deref();
        // On Windows two names that differ in case only are one file.
        let blocked = if unsaved.is_some_and(|graph| graph.eq_ignore_ascii_case(&recipe.graph)) {
            Some("train.announce.graph_differs")
        } else {
            self.any_start_blocked(ctx)
        };
        if let Some(reason) = blocked {
            ctx.request(ShellRequest::Announce(ctx.texts.text(reason)));
            return;
        }
        let recipe = Box::new(recipe);
        self.ask_for_later(Asked::Again { recipe, seeds }, ctx);
    }

    /// Puts `recipe` into the form for a run with each of `seeds`; one alone is the seed of the
    /// recipe.
    fn put_recipe(&mut self, mut recipe: Recipe, seeds: &[u64]) {
        if let Some(first) = seeds.first() {
            recipe.seed = *first;
        }
        if let Some(setup) = &mut self.setup {
            setup.take(recipe);
        }
        self.parts.seeds.repeat_once(seeds);
    }

    /// Remembers a start until there is a recipe for it.
    fn ask_for_later(&mut self, asked: Asked, ctx: &mut AreaContext<'_>) {
        self.asked = Some(asked);
        ctx.request(ShellRequest::WakeAfter(Duration::ZERO));
    }

    /// Follows a start asked for before there was a recipe. Once there is one, the start of a
    /// graph goes the way of a click, which saves the graph first. The start of the recipe becomes
    /// the wish of the person and goes the way of every start that waits; a recipe that came with
    /// it goes into the form before. It lapses, and that is said, if the person goes on to
    /// something else or the recipe is not read; a run that starts meanwhile speaks for itself.
    fn follow_asked(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        // One whose reading was stopped is read again only on request.
        let made_up = self.setup.as_ref().is_some_and(Setup::stands_in_for_a_file);
        let unread = made_up || self.recipe_read_stopped();
        let lapses = if ctx.state.area != Area::Train {
            Some("train.announce.wish_left")
        } else {
            unread.then_some("train.announce.wish_unchecked")
        };
        if let Some(why) = lapses {
            ctx.request(ShellRequest::Announce(ctx.texts.text(why)));
            return;
        }
        if self.computes() || self.wish.is_some() {
            return;
        }
        let needs_blocks = !matches!(asked, Asked::Graph(_)) && ctx.blocks.is_empty();
        if self.setup.is_none() || needs_blocks {
            self.asked = Some(asked);
            return;
        }
        match asked {
            Asked::Graph(graph) => self.train_graph(&graph, ctx),
            Asked::Recipe => self.wish_to_start(),
            Asked::Again { recipe, seeds } => {
                self.put_recipe(*recipe, &seeds);
                // The parts and the check look at it in the next frame, before anything starts.
                self.ask_for_later(Asked::Recipe, ctx);
            }
        }
    }

    /// What the form says now is what the person wishes to start.
    fn wish_to_start(&mut self) {
        let plan = self.start_plan();
        if let Some(setup) = &mut self.setup {
            setup.wished = Some(setup.form.recipe().clone());
            self.wish = Some(Wish {
                plan,
                outdated: false,
            });
        }
    }

    /// The blocks of the project were not read, and come only when somebody asks for them again.
    /// A start that waits for them lapses: one that came then would come out of nowhere.
    pub(super) fn blocks_not_read(&mut self, ctx: &mut AreaContext<'_>) {
        self.drop_wanted_block(ctx);
        let waits = self
            .asked
            .take_if(|asked| !matches!(asked, Asked::Graph(_)));
        if waits.is_some() {
            let line = ctx.texts.text("train.announce.wish_unchecked");
            ctx.request(ShellRequest::Announce(line));
        }
    }

    /// Starts a run if the recipe trains the graph in the file `graph`, the one on screen in the
    /// area Design. With a recipe of another graph the run would compute another model than the
    /// person looked at, and with values in place of a file that could not be read one that nobody
    /// asked for: then nothing starts, and that is said. As long as the recipe is read, the start
    /// waits.
    pub(super) fn train_graph(&mut self, graph: &str, ctx: &mut AreaContext<'_>) {
        let Some(setup) = &self.setup else {
            // What stands in the way of every start is said at once.
            match self.start_blocked(ctx) {
                Some(reason) => ctx.request(ShellRequest::Announce(ctx.texts.text(reason))),
                None => self.ask_for_later(Asked::Graph(graph.to_owned()), ctx),
            }
            return;
        };
        let request = if setup.stands_in_for_a_file() {
            ShellRequest::Announce(ctx.texts.text("train.announce.wish_unchecked"))
        } else if setup.form.recipe().graph.eq_ignore_ascii_case(graph) {
            // On Windows two names that differ in case only are one file.
            ShellRequest::Run(ActionId::StartRun)
        } else {
            ShellRequest::Announce(ctx.texts.text("train.announce.other_graph"))
        };
        ctx.request(request);
    }

    /// Once every pane is drawn: whether the pane of the run has the start itself may have changed
    /// since the pane of the recipe was drawn. Then the frame is drawn once more before anybody
    /// sees two buttons that stand out, or none.
    pub(super) fn follow_offer(&mut self, window: &egui::Context) {
        if self.known.offered != self.known.offers {
            self.known.offered = self.known.offers;
            fit::settle(window, "the start stands in another pane");
        }
    }

    /// Whether a start waits that the person can still take back.
    pub(super) fn start_waits(&self) -> bool {
        self.asked.is_some() || self.wish.is_some()
    }

    /// The person does not want the start that waits any more. A save under way goes on.
    pub(super) fn take_back_start(&mut self, ctx: &mut AreaContext<'_>) {
        if self.saving_graph.is_some() {
            self.saving_graph = Some(SaveFor::Nothing);
        }
        self.asked = None;
        self.drop_wish(ctx.texts.text("train.announce.wish_taken_back"), ctx);
    }

    /// The start that waits lapses; `line` says why.
    fn drop_wish(&mut self, line: String, ctx: &mut AreaContext<'_>) {
        let outdated = self.wish.take().is_some_and(|wish| wish.outdated);
        if let Some(setup) = &mut self.setup {
            setup.wished = None;
        }
        // Whoever replaced a file of the project says so, and so does a graph that is read
        // again because of it. Between them the line would be gone at once.
        ctx.request(if outdated {
            ShellRequest::Notice(line)
        } else {
            ShellRequest::Announce(line)
        });
    }

    /// What a start goes by now, besides the recipe.
    fn start_plan(&self) -> StartPlan {
        StartPlan {
            machine: self.parts.place.machine().map(str::to_owned),
            seeds: self.parts.seeds.plan(),
        }
    }

    /// Whether everything is still as it was when the person wished to start.
    fn is_as_wished(&self, wish: &Wish) -> bool {
        let same_recipe = self.setup.as_ref().is_some_and(|setup| {
            setup.wished.as_ref() == Some(setup.form.recipe())
                && !setup.lr_typed
                && !setup.has_refused_text()
        });
        same_recipe && !wish.outdated && wish.plan == self.start_plan()
    }

    /// Fulfils the wish to start as soon as the graph is saved and the recipe is checked. It
    /// lapses, and that is said, if the person goes on to something else or changes what they
    /// wished, and if the check finds something. Comes after [`Self::update_known`].
    fn follow_wish(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(wish) = &self.wish else {
            return;
        };
        if ctx.state.area != Area::Train {
            self.drop_wish(ctx.texts.text("train.announce.wish_left"), ctx);
            return;
        }
        if !self.is_as_wished(wish) {
            self.drop_wish(ctx.texts.text("train.announce.wish_changed"), ctx);
            return;
        }
        if self.saving_graph.is_some() {
            return;
        }
        let Some(recipe) = self.setup.as_ref().map(|setup| setup.form.recipe()) else {
            return;
        };
        // What an adapter changes and what a dataset has to fit is read from the graph.
        if self.parts.data.is_reading_graph(recipe) {
            return;
        }
        let unchecked = match self.known.answer(recipe) {
            Answer::Checking => return,
            Answer::Stopped | Answer::Refused(_) => true,
            Answer::Open | Answer::NotOffered | Answer::Fits(_) => false,
        };
        // It no longer stands in the way of the start itself.
        self.wish = None;
        let line = match self.start_blocked(ctx) {
            Some(reason) => {
                let reason = ctx.texts.text(reason);
                ctx.texts
                    .format("train.announce.wish_blocked", &[("reason", &reason)])
            }
            None if unchecked => ctx.texts.text("train.announce.wish_unchecked"),
            None => {
                if let Some(setup) = &mut self.setup {
                    setup.wished = None;
                }
                // As a click would: a question on screen comes first.
                ctx.request(ShellRequest::Run(ActionId::StartRun));
                return;
            }
        };
        self.drop_wish(line, ctx);
    }

    /// The save of the graph a run waits for ended: the wish to start goes on to the check of
    /// the recipe, or the reason why no run starts is shown.
    pub(super) fn graph_saved(
        &mut self,
        saved: Result<(), Option<CoreFailure>>,
        ctx: &mut AreaContext<'_>,
    ) {
        let Some(saved_for) = self.saving_graph.take() else {
            // The project was left meanwhile.
            return;
        };
        match saved {
            Ok(()) => {
                // What was read of the file before is no longer in it.
                self.with_parts(|parts, _| {
                    parts.data.graph_replaced();
                    // The graph now saved may need other blocks: nothing goes to another
                    // machine that was not shown, so such a start is asked for once more.
                    parts.place.read_files_again();
                });
                self.known.check_again();
                if saved_for == SaveFor::Elsewhere {
                    ctx.request(ShellRequest::Announce(
                        ctx.texts.text("train.announce.saved_for_elsewhere"),
                    ));
                }
                // What was read before is asked for anew right away, and the wish followed.
                self.update(ctx);
                ctx.request(ShellRequest::WakeAfter(Duration::ZERO));
            }
            // Nobody waits for a run any more; the area Design shows what became of the save.
            Err(_) if saved_for == SaveFor::Nothing => {}
            Err(failure) => {
                self.wish = None;
                // Without a reason of the save, the graph went on changing meanwhile.
                let (title, line) = if failure.is_some() {
                    (
                        "train.problem.graph_not_saved",
                        "train.announce.graph_not_saved",
                    )
                } else {
                    (
                        "train.problem.graph_changed",
                        "train.announce.graph_changed",
                    )
                };
                let failure = failure.unwrap_or_else(|| {
                    let graph = self.setup.as_ref().map(|setup| setup.form.recipe());
                    let graph = graph.map(|recipe| recipe.graph.clone());
                    let graph = graph.unwrap_or_default();
                    TrainError::GraphNotSaved { graph }.into()
                });
                self.problem = Some(Problem {
                    title,
                    failure,
                    fixes: vec![Fix::ShowGraph],
                });
                ctx.request(ShellRequest::Announce(ctx.texts.text(line)));
            }
        }
    }

    /// Starts a new run of the recipe, after the confirmation of the free profile if the
    /// project is in it. Every way to a new run comes here, and here the graph on screen is
    /// saved first, so that no run computes an older one. A run on this computer follows the
    /// save ([`Self::follow_wish`]); one on another machine is asked for once more.
    pub(super) fn ask_start(&mut self, ctx: &mut AreaContext<'_>) {
        if self.confirm.is_some() {
            return;
        }
        let language = ctx.texts.language();
        if let Some(setup) = &mut self.setup {
            setup.flush_lr(ctx.blocks, language);
            let seed = setup.form.recipe().seed;
            self.parts.seeds.flush_count(seed, ctx);
        }
        if let Some(reason) = self.start_blocked(ctx) {
            ctx.request(ShellRequest::Announce(ctx.texts.text(reason)));
            return;
        }
        if self.saves_first(ctx) {
            self.problem = None;
            let line = if self.parts.place.machine().is_some() {
                self.saving_graph = Some(SaveFor::Elsewhere);
                "train.blocked.saving_graph_only"
            } else {
                self.saving_graph = Some(SaveFor::Start);
                self.wish_to_start();
                "train.announce.saving_graph"
            };
            ctx.request(ShellRequest::Announce(ctx.texts.text(line)));
            ctx.request(ShellRequest::SaveGraphToStart);
            return;
        }
        let Some(recipe) = self.setup.as_ref().map(|setup| setup.form.recipe().clone()) else {
            return;
        };
        self.save_recipe_to_start(ctx);
        let taken = self.with_parts(|parts, state| {
            parts
                .all_mut()
                .into_iter()
                .any(|part| part.takes_start(&recipe, state, ctx))
        });
        if taken {
            self.show_run = true;
            self.show_start_command(ctx);
            return;
        }
        if in_free_profile(ctx) {
            self.confirm = Some(ConsentSubject::NewRun(Box::new(recipe)));
        } else {
            self.spawn_start(recipe, None, ctx);
        }
    }

    /// Shows the command line that computes what the start button computes: the recipe file of
    /// the form, on the machine chosen or once for each seed. Both at once, and seeds that make
    /// no group, are refused by the button too; then no command is shown.
    pub(super) fn show_start_command(&self, ctx: &mut AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let setup = self.setup.as_ref();
        let machine = self.parts.place.machine();
        let group = if self.parts.seeds.is_on() {
            let group = setup
                .filter(|_| machine.is_none())
                .and_then(|setup| self.parts.seeds.next_group(setup.form.recipe().seed, ctx));
            if group.is_none() {
                ctx.request(ShellRequest::HideCommand);
                return;
            }
            group
        } else {
            None
        };
        let seeds = group.as_ref().map(|group| group.seeds.as_str());
        let minutes = group.as_ref().and_then(|group| group.minutes.as_deref());
        let more = [
            ("recipe", setup.map(|setup| setup.file.path())),
            ("on", machine),
            ("seeds", seeds),
            ("time-limit", minutes),
        ];
        show_command(ActionId::StartRun, &project, &more, ctx);
    }

    fn spawn_start(
        &mut self,
        recipe: Recipe,
        free: Option<FreeConsent>,
        ctx: &mut AreaContext<'_>,
    ) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let source = self.source(ctx);
        let total = recipe.steps;
        let machine = self.parts.place.machine().map(str::to_owned);
        let agreed = self.parts.place.agreed();
        if machine.is_some() && agreed.is_none() {
            // What was shown does not count any more, since the start was asked for.
            let reason = ctx.texts.text("train_place.blocked.reading");
            ctx.request(ShellRequest::Announce(reason));
            return;
        }
        self.show_start_command(ctx);
        self.problem = None;
        self.forget_closing();
        self.show_run = true;
        self.starting = Some(Starting {
            task: ctx
                .tasks
                .spawn(Msg::new("train.task.start"), false, move |_| match agreed {
                    Some(agreed) => source.start_run_on(&project, &recipe, free.as_ref(), &agreed),
                    None => source.start_run(&project, &recipe, free.as_ref()),
                }),
            what: StartWhat::New { total },
            machine,
        });
    }

    /// The other machine `run` is or was on, as the list of runs says.
    pub(super) fn place_of(&self, run: &RunId) -> Option<&RunPlace> {
        self.runs
            .ready()
            .and_then(|runs| runs.iter().find(|entry| entry.run == *run))
            .and_then(|entry| entry.place.as_ref())
    }

    /// Whether `run` may still compute on another machine.
    pub(super) fn may_be_there(&self, run: &RunId) -> bool {
        self.place_of(run)
            .is_some_and(|place| place.left == LeftThere::Run)
    }

    /// Whether `run`, or files of it, may be on another machine. Then somebody connects to it
    /// there, or gives it up there, before it can go on.
    pub(super) fn is_elsewhere(&self, run: &RunId) -> bool {
        self.place_of(run).is_some_and(RunPlace::can_reconnect)
    }

    /// Why the window cannot connect to `run` on another machine now, if it cannot: the key of
    /// the reason.
    pub(super) fn reconnect_blocked(
        &self,
        run: &RunId,
        ctx: &AreaContext<'_>,
    ) -> Option<&'static str> {
        let project = ctx.state.project.as_ref()?;
        if project.info.profile.profile().is_none() {
            return Some("train.blocked.read_only");
        }
        if self.job.is_some() || self.starting.is_some() {
            return Some("train.blocked.running");
        }
        if let Some(reason) = self.runs_unread() {
            return Some(reason);
        }
        (!self.is_elsewhere(run)).then_some("train_place.blocked.nothing_there")
    }

    /// Connects to `run` on the machine it is on. Only after the user asked for it.
    pub(super) fn ask_reconnect(&mut self, run: RunId, ctx: &mut AreaContext<'_>) {
        if self.confirm.is_none() && self.same_machine.is_none() {
            self.connect(run, false, ctx);
        }
    }

    /// Acts on the answer to the question whether the machine of a run is still the one the run
    /// was sent to. After a "no" a card says what else helps.
    pub(super) fn answer_same_machine(&mut self, yes: bool, ctx: &mut AreaContext<'_>) {
        let Some(OtherConnection { run, failure }) = self.same_machine.take() else {
            return;
        };
        if yes {
            self.connect(run, true, ctx);
        } else {
            self.problem = Some(Problem {
                title: "train_place.connect_failed",
                failure,
                fixes: Vec::new(),
            });
        }
    }

    /// Connects to `run`. `same_machine` says that the user confirmed that its machine is the one
    /// it was sent to.
    fn connect(&mut self, run: RunId, same_machine: bool, ctx: &mut AreaContext<'_>) {
        if let Some(reason) = self.reconnect_blocked(&run, ctx) {
            ctx.request(ShellRequest::Announce(ctx.texts.text(reason)));
            return;
        }
        // Named also if nobody can read its name: only a run on this computer has no machine.
        let place = self.place_of(&run);
        let machine = place.map(|place| text::machine(place, ctx.texts));
        let Some(project) = project_of(ctx) else {
            return;
        };
        let source = self.source(ctx);
        self.problem = None;
        self.forget_closing();
        // Its view goes on from what is here of it, also if it was not on screen.
        self.select(run.clone(), ctx);
        let wanted = run.clone();
        self.starting = Some(Starting {
            task: ctx
                .tasks
                .spawn(Msg::new("train_place.task.connect"), false, move |_| {
                    source.reconnect_run(&project, &wanted, same_machine)
                }),
            what: StartWhat::Reconnect(run),
            machine,
        });
    }

    /// Asks whether to give `run` up on the machine it is on.
    pub(super) fn ask_give_up(&mut self, run: RunId, ctx: &mut AreaContext<'_>) {
        if self.confirm.is_some() || self.giving_up.is_some() {
            return;
        }
        match self.reconnect_blocked(&run, ctx) {
            Some(reason) => ctx.request(ShellRequest::Announce(ctx.texts.text(reason))),
            None => self.give_up = Some(run),
        }
    }

    /// Acts on the answer to [`TrainState::ask_give_up`].
    pub(super) fn answer_give_up(&mut self, yes: bool, ctx: &mut AreaContext<'_>) {
        let Some(run) = self.give_up.take().filter(|_| yes) else {
            return;
        };
        let place = self.place_of(&run);
        let machine = place.map(|place| text::machine(place, ctx.texts));
        let (Some(project), Some(machine)) = (project_of(ctx), machine) else {
            return;
        };
        let source = self.source(ctx);
        self.problem = None;
        let wanted = run.clone();
        self.giving_up = Some(GivingUp {
            run,
            machine,
            task: ctx
                .tasks
                .spawn(Msg::new("train_place.task.give_up"), false, move |_| {
                    source.give_up_run(&project, &wanted)
                }),
        });
    }

    fn poll_giving_up(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(giving_up) = &self.giving_up else {
            return;
        };
        let polled = giving_up.task.poll();
        if matches!(polled, TaskPoll::Running(_)) {
            return;
        }
        let Some(GivingUp { run, machine, .. }) = self.giving_up.take() else {
            return;
        };
        match polled {
            TaskPoll::Done(Ok(folder)) => {
                let called = self.names.name_in_sentence(run.as_str(), ctx.texts);
                let line = ctx
                    .texts
                    .format("train_place.said.given_up", &[("run", &called)]);
                ctx.request(ShellRequest::Announce(line));
                // The card of a run that goes on there is not true any more.
                self.ended = self.ended.take().filter(|(ended, _)| *ended != run);
                self.given_up = Some(GivenUp {
                    run,
                    machine,
                    folder,
                });
                self.read_runs(ctx);
            }
            TaskPoll::Done(Err(failure)) => {
                self.problem = Some(Problem {
                    title: "train_place.give_up_failed",
                    failure,
                    fixes: vec![Fix::ReloadRuns],
                });
            }
            TaskPoll::Running(_) | TaskPoll::Cancelled | TaskPoll::Collected => {}
        }
    }

    /// Why nothing is known of what a run can do, as the key of the reason, if the list of runs is
    /// not read. It is read again after every run, and that takes a while with many or large ones.
    pub(super) fn runs_unread(&self) -> Option<&'static str> {
        match self.runs {
            Load::NotAsked | Load::Loading(_) => Some("train.blocked.reading_runs"),
            Load::Stopped => Some("train.runs.stopped_hint"),
            Load::Ready(_) | Load::Failed(_) => None,
        }
    }

    /// Why `run` cannot go on now, if it cannot: the key of the reason.
    pub(super) fn resume_blocked(
        &self,
        run: &RunId,
        ctx: &AreaContext<'_>,
    ) -> Option<&'static str> {
        let project = ctx.state.project.as_ref()?;
        if project.info.profile.profile().is_none() {
            return Some("train.blocked.read_only");
        }
        if self.job.is_some() || self.starting.is_some() {
            return Some("train.blocked.running");
        }
        // What the list said before counts while it is read again: a run that could go on can
        // still do so.
        let resumable = self
            .listed()
            .and_then(|runs| runs.iter().find(|entry| entry.run == *run))
            .is_some_and(|entry| entry.resumable);
        if !resumable {
            if let Some(reason) = self.runs_unread() {
                return Some(reason);
            }
            return Some(match self.place_of(run).map(|place| place.left) {
                Some(LeftThere::Run) => "train_place.blocked.still_there",
                Some(LeftThere::Files) => "train_place.blocked.files_there",
                Some(LeftThere::Nothing) | None => "train.blocked.not_resumable",
            });
        }
        let can_confirm = self
            .source
            .as_ref()
            .is_some_and(|source| source.abilities().resume_with_consent);
        if in_free_profile(ctx) && !can_confirm {
            return Some("train.blocked.free_resume_not_available");
        }
        None
    }

    /// Continues `run`, after the confirmation of the free profile if the project is in it.
    pub(super) fn ask_resume(&mut self, run: RunId, ctx: &mut AreaContext<'_>) {
        if self.confirm.is_some() {
            return;
        }
        if let Some(reason) = self.resume_blocked(&run, ctx) {
            ctx.request(ShellRequest::Announce(ctx.texts.text(reason)));
            return;
        }
        if in_free_profile(ctx) {
            self.confirm = Some(ConsentSubject::Resume(run));
        } else {
            self.spawn_resume(run, None, ctx);
        }
    }

    /// The run the list marks, and that is exported or continued: the one on screen, or the one
    /// the person has just chosen, which comes on screen as soon as its log is read.
    pub(super) fn chosen_run(&self) -> Option<&RunId> {
        let next = self.next.as_ref().map(|next| &next.run);
        next.or_else(|| self.run_on_screen())
    }

    /// Continues the chosen run, or else the newest run that can go on. A chosen run that has
    /// to be connected to first is connected to.
    pub(super) fn ask_resume_default(&mut self, ctx: &mut AreaContext<'_>) {
        let chosen = self.chosen_run().filter(|_| self.job.is_none()).cloned();
        let there = chosen
            .as_ref()
            .and_then(|chosen| {
                let mut runs = self.runs.ready()?.iter();
                runs.find(|entry| entry.run == *chosen)
            })
            .filter(|entry| entry.phase.can_resume())
            .map(|entry| entry.run.clone())
            .filter(|run| self.is_elsewhere(run));
        if let Some(run) = there {
            self.ask_reconnect(run, ctx);
            return;
        }
        let chosen = chosen
            .filter(|run| self.resume_blocked(run, ctx).is_none())
            .or_else(|| {
                self.runs.ready().and_then(|runs| {
                    runs.iter()
                        .rev()
                        .find(|entry| entry.resumable)
                        .map(|entry| entry.run.clone())
                })
            });
        match chosen {
            Some(run) => self.ask_resume(run, ctx),
            None => {
                let reason = self.runs_unread().unwrap_or("train.blocked.not_resumable");
                ctx.request(ShellRequest::Announce(ctx.texts.text(reason)));
            }
        }
    }

    fn spawn_resume(&mut self, run: RunId, free: Option<FreeConsent>, ctx: &mut AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let source = self.source(ctx);
        let more = [("run", Some(run.as_str()))];
        show_command(ActionId::ResumeRun, &project, &more, ctx);
        self.problem = None;
        self.forget_closing();
        // Its view goes on from what it did before, also if it was not on screen.
        self.select(run.clone(), ctx);
        let wanted = run.clone();
        self.show_run = true;
        self.starting = Some(Starting {
            task: ctx
                .tasks
                .spawn(Msg::new("train.task.resume"), false, move |_| {
                    source.resume_run(&project, &wanted, free.as_ref())
                }),
            what: StartWhat::Resume(run),
            machine: None,
        });
    }

    /// The answer to the question about the free profile.
    pub(super) fn answer_confirm(&mut self, yes: bool, ctx: &mut AreaContext<'_>) {
        let Some(subject) = self.confirm.take() else {
            return;
        };
        if !yes {
            ctx.request(ShellRequest::Announce(
                ctx.texts.text("train.announce.not_confirmed"),
            ));
            return;
        }
        let Some(folder) = ctx.state.project.as_ref().map(|s| s.info.folder.clone()) else {
            return;
        };
        let consent = FreeConsent::given_in_window(&folder, subject.clone());
        match subject {
            ConsentSubject::NewRun(recipe) => self.spawn_start(*recipe, Some(consent), ctx),
            ConsentSubject::Resume(run) => self.spawn_resume(run, Some(consent), ctx),
        }
    }

    /// Asks the job of the running run to stop, or lets go of its run on another machine.
    pub(super) fn stop(&mut self, kind: StopKind, ctx: &mut AreaContext<'_>) {
        let source = self.source(ctx);
        if self.job.is_none() && kind == StopKind::Close {
            // The run is still being started; it is stopped once the core has started it.
            return;
        }
        let Some(job) = &mut self.job else {
            ctx.request(ShellRequest::Announce(
                ctx.texts.text("train.blocked.nothing_running"),
            ));
            return;
        };
        let id = job.job;
        if kind == StopKind::Close {
            self.stopped_for_close.push(id);
        }
        let lets_go = job.away.is_some() && matches!(kind, StopKind::Close | StopKind::LetGo);
        // Closing does not wait for another machine to stop its run: that goes on there.
        let waits_for_machine = lets_go && kind == StopKind::Close;
        if job.stop.is_some() && !waits_for_machine {
            return;
        }
        job.stop = Some(if lets_go { StopKind::LetGo } else { kind });
        job.stop_task = Some(
            ctx.tasks
                .spawn(Msg::new("train.task.stop"), false, move |_| {
                    if lets_go {
                        leave(source.as_ref(), id, true)
                    } else {
                        source.cancel_job(id)
                    }
                }),
        );
        ctx.request(ShellRequest::Announce(ctx.texts.text(if lets_go {
            "train_place.letting_go"
        } else {
            "train.announce.stopping"
        })));
    }

    /// Shows `run`, which the person chose in the list. While another run goes on or is being
    /// started, that one stays on screen, and this says so: the parts of the area follow the
    /// events of one run, and what they know of the one that goes on is read only once.
    pub(super) fn choose_run(&mut self, run: RunId, ctx: &mut AreaContext<'_>) {
        let other_goes_on = match (&self.job, &self.starting) {
            (Some(job), _) => job.run != run,
            (None, Some(_)) => self.shown.as_ref().is_none_or(|shown| shown.run != run),
            (None, None) => false,
        };
        if other_goes_on {
            ctx.request(ShellRequest::Announce(
                ctx.texts.text("train.announce.stays_on_screen"),
            ));
            return;
        }
        let another_is_read = self
            .shown
            .as_ref()
            .is_some_and(|shown| shown.run != run && matches!(shown.view, ShownView::Ready(_)));
        if !another_is_read {
            self.select(run, ctx);
        } else if self.next.as_ref().is_none_or(|next| next.run != run) {
            let task = self.read_log(&run, ctx);
            self.next = task.map(|task| Next { run, task });
        }
    }

    /// Shows `run` in the chart, at once, also while its log is still to be read.
    pub(super) fn select(&mut self, run: RunId, ctx: &mut AreaContext<'_>) {
        self.newest = Newest::Done;
        let next = self.next.take();
        if self.job.as_ref().is_some_and(|job| job.run == run) {
            self.shown = None;
            return;
        }
        if self.shown.as_ref().is_some_and(|shown| shown.run == run) {
            // Its log may be read again because another program went on with it.
            self.next = next.filter(|next| next.run == run);
            return;
        }
        let task = match next {
            Some(next) if next.run == run => Some(next.task),
            _ => self.read_log(&run, ctx),
        };
        if let Some(task) = task {
            self.ended = None;
            self.shown = Some(Shown {
                run,
                view: ShownView::Loading(task),
            });
        }
    }

    /// Reads the log of `run` in the background, if a project is open.
    fn read_log(&mut self, run: &RunId, ctx: &AreaContext<'_>) -> Option<Underway<ReadRun>> {
        let project = project_of(ctx)?;
        let source = self.source(ctx);
        let wanted = run.clone();
        let capacity = self.capacity;
        let task = ctx
            .tasks
            .spawn(Msg::new("train.task.run_log"), true, move |task| {
                // The events stream by; only the bounded view of the run and a bounded
                // number of events for the parts are kept.
                let mut live = LiveRun::new(None, capacity);
                let mut events = KeptEvents::default();
                let record = source.run_log(&project, &wanted, task, &mut |event| {
                    if matches!(event, Event::Started { .. }) {
                        live.begins_again();
                    }
                    live.apply(event, None);
                    events.take(event);
                })?;
                live.read_to_the_end(record.torn_tail, record.total_steps);
                Ok(ReadRun { live, events })
            });
        Some(Underway(task))
    }

    /// Whether `fix` goes on with the next run at once.
    pub(super) fn restarts(&self, fix: &Fix) -> bool {
        let again = matches!(
            fix,
            Fix::UseCpu { again: true } | Fix::LowerLearningRate { again: true }
        );
        again && !self.computes() && self.recipe_undecided().is_none()
    }

    /// Does what a button of a card offers.
    pub(super) fn apply_fix(&mut self, fix: &Fix, ctx: &mut AreaContext<'_>) {
        let restarts = self.restarts(fix);
        let mut changed = false;
        match fix {
            Fix::UseCpu { .. } => {
                if let Some(setup) = &mut self.setup {
                    setup.form.set_device(DeviceChoice::Cpu);
                    ctx.request(ShellRequest::Announce(ctx.texts.text("train.announce.cpu")));
                    changed = true;
                }
                self.problem = None;
            }
            Fix::LowerLearningRate { .. } => {
                if let Some(setup) = &mut self.setup {
                    let schedule = &setup.form.recipe().schedule;
                    if let Some(rate) = learning_rate(schedule, ctx.blocks).value() {
                        let lowered = with_learning_rate(schedule, rate / 10.0);
                        setup.form.set_block(BlockSlot::Schedule, lowered);
                        setup.lr_refused = false;
                        setup.lr_typed = false;
                        ctx.request(ShellRequest::Announce(
                            ctx.texts.text("train.announce.lr_lowered"),
                        ));
                        changed = true;
                    }
                }
                self.ended = None;
            }
            Fix::Resume(run) => self.ask_resume(run.clone(), ctx),
            Fix::Reconnect(run) => self.ask_reconnect(run.clone(), ctx),
            Fix::ReloadRuns => self.read_runs(ctx),
            Fix::ShowGraph => {
                self.problem = None;
                ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Design)));
            }
        }
        if changed && restarts {
            // As a click on the start button would: its questions and reasons count here too.
            ctx.request(ShellRequest::Run(ActionId::StartRun));
        }
    }

    pub(super) fn facts(&self, facts: &mut ActionFacts) {
        facts.running_runs = usize::from(self.job.is_some());
        facts.resumable_runs = self.runs.ready().map_or(0, |runs| {
            runs.iter()
                .filter(|entry| entry.resumable)
                .filter(|entry| self.job.as_ref().is_none_or(|job| job.run != entry.run))
                .count()
        });
        facts.removable_runs = Some(usize::from(self.keeps_chosen().is_none()));
        for part in self.parts.all() {
            part.facts(self, facts);
        }
    }

    pub(super) fn cancel_task(&mut self, id: TaskId) -> bool {
        if self.devices.cancel(id) || self.runs.cancel(id) || self.known.cancel_task(id) {
            return true;
        }
        if self
            .parts
            .all_mut()
            .into_iter()
            .any(|part| part.cancel_task(id))
        {
            return true;
        }
        if self.recipe_load.cancel(id) {
            self.recipe_load = Load::Stopped;
            return true;
        }
        if let Some(next) = self.next.take_if(|next| next.task.id() == id) {
            next.task.cancel();
            return true;
        }
        match &self.shown {
            Some(Shown {
                view: ShownView::Loading(task),
                ..
            }) if task.id() == id => {
                task.cancel();
                self.shown = None;
                true
            }
            _ => false,
        }
    }

    /// Whether a run goes on or is being started that the user has not agreed to stop for
    /// closing the window.
    pub(super) fn holds_close(&self) -> bool {
        self.closing != Closing::Released && self.goes_on()
    }

    /// The window wants to close while a run goes on or is being started: ask first.
    pub(super) fn ask_before_closing(&mut self) {
        if self.closing == Closing::Open {
            self.closing = Closing::Asking;
        }
    }

    /// The question of the area on screen, if one is.
    pub(super) fn question(&self) -> Option<RunQuestion> {
        if matches!(self.closing, Closing::Asking | Closing::Stopping) {
            Some(RunQuestion::BeforeClosing)
        } else {
            self.confirm.as_ref().map(|_| RunQuestion::FreeProfile)
        }
    }

    pub(super) fn pane_status(&self, pane: PaneKind, texts: &UiTexts) -> String {
        match pane {
            PaneKind::JobList => self
                .listed()
                .map(|runs| texts.general().plural("runs", runs.len() as u64, &[]))
                .unwrap_or_default(),
            // The name of the run is the heading right below.
            PaneKind::LossChart => String::new(),
            _ => self.recipe_status(texts),
        }
    }
}

/// Whether the profile in effect for the open project is the free one.
pub(crate) fn in_free_profile(ctx: &AreaContext<'_>) -> bool {
    ctx.state
        .project
        .as_ref()
        .is_some_and(|project| project.info.profile.profile() == Some(SafetyProfile::Free))
}

/// The recipe file the form of `project` starts from, if the project has one: the one it
/// showed last (`remembered`, by project folder) while the project has it, otherwise the
/// usual one, otherwise the first.
fn recipe_file<'a>(
    project: &'a ProjectInfo,
    remembered: &BTreeMap<String, String>,
) -> Option<&'a str> {
    let last = remembered.get(&project_key(&project.folder));
    project
        .recipes
        .iter()
        .find(|path| Some(*path) == last)
        .or_else(|| project.recipes.iter().find(|path| *path == DEFAULT_RECIPE))
        .or(project.recipes.first())
        .map(String::as_str)
}

/// Keeps in mind that the form of the open project shows the recipe file `path`, so that it
/// comes back to it when the project is opened again.
pub(super) fn remember_recipe(path: &str, ctx: &mut AreaContext<'_>) {
    let Some(folder) = ctx.state.project.as_ref().map(|s| s.info.folder.clone()) else {
        return;
    };
    if ctx.recipes.get(&project_key(&folder)).map(String::as_str) != Some(path) {
        let file = path.to_owned();
        ctx.request(ShellRequest::RememberRecipe { folder, file });
    }
}

/// Shows the command line of `action` for `project` in the status bar, with the arguments of
/// `more` that have a value.
pub(super) fn show_command(
    action: ActionId,
    project: &ProjectInfo,
    more: &[(&str, Option<&str>)],
    ctx: &mut AreaContext<'_>,
) {
    let mut args = vec![("project".to_owned(), project.folder.display().to_string())];
    args.extend(
        more.iter()
            .filter_map(|(name, value)| Some(((*name).to_owned(), (*value)?.to_owned()))),
    );
    ctx.request(ShellRequest::ShowCommand { action, args });
}

#[cfg(test)]
mod tests {
    use super::super::without_a_project;
    use super::*;

    /// How a run ended here, and that it was given up on its machine, is only said of a run that
    /// is there.
    #[test]
    fn what_was_noted_of_a_run_goes_with_it() {
        let gone = [RunId::new("gone")];
        without_a_project(|state, ctx| {
            for (run, stays) in [("gone", false), ("other", true)] {
                state.ended = Some((RunId::new(run), JobOutcome::Lost));
                state.given_up = Some(GivenUp {
                    run: RunId::new(run),
                    machine: "Attic".to_owned(),
                    folder: "easylabs-run-1-part1-6f".to_owned(),
                });
                state.runs_removed(&gone, ctx);
                assert_eq!(state.ended.is_some(), stays, "{run}");
                assert_eq!(state.given_up.is_some(), stays, "{run}");
            }
        });
    }
}
