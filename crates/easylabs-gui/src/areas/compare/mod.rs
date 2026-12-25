//! The area Compare: choose two or more runs and see them side by side.
//!
//! - **The table of runs** (pane `RunTable`): search, filter, sort, and choose runs by
//!   pointer or keyboard.
//! - **The curves** (pane `RunCurves`): the loss curves of the chosen runs on top of each
//!   other, told apart by colour, line pattern and mark, with a linear or logarithmic axis
//!   and smoothing that is always marked as such, and the same in words for screen readers.
//! - **The differences** (pane `RunDiff`): how far the runs can be compared at all, the
//!   verdict of the statistics, the key figures of each run, and what the runs were made
//!   from side by side (recipe, graph, data, block sources, environment). The evaluation of
//!   runs on data takes the place of the differences while it is open ([`measure`]). The runs
//!   that are missing for a verdict start from here ([`lacking`]).
//!
//! Every call of the core and every computation runs as a background task that can be
//! cancelled; a frame only draws what arrived. The graph a run was computed from comes from
//! the copy beside the run, through [`RunGraphs`]; the area says plainly when a run has none.

mod analysis;
mod curve;
mod curves_view;
mod data;
mod diffs;
mod evaluate;
#[cfg(test)]
mod fixtures;
mod lacking;
mod measure;
mod numbers;
mod parts;
mod removal;
mod report_view;
mod seed_groups;
mod source;
mod style;
mod table_view;
mod text;

pub use analysis::{AnalysisSettings, Level, Reading};
pub use data::Bounds;
pub use source::{CoreRunGraphs, KnownRunGraphs, NoRunGraphs, RunGraphs};
pub(crate) use table_view::created_text;

use super::{AreaContext, AreaView, ShellRequest, training_jobs};
use crate::UiTexts;
use crate::dialogs::FreeProfileReply;
use crate::names::ListedRuns;
use crate::saving::RunQuestion;
use analysis::{Prepared, prepare, same_footing, same_run};
use data::{Loaded, LoadedRun, load};
use easylabs_compare::Smoothing;
use easylabs_egui_kit::{ViewState, page, state_view, theme};
use easylabs_workbench::{
    ActionFacts, ActionId, Area, CoreFailure, DockLayout, JobId, Msg, PaneKind, ProjectInfo,
    RunFilter, RunId, RunRow, RunState, RunSummary, RunTable, RunVariant, SplitDir, TaskHandle,
    TaskId, TaskPoll, WbError,
};
use egui::Ui;
use lacking::Start;
use parts::CompareParts;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

/// Shows why `failure` of the core kept the runs from being shown, under the title
/// `title_key`; returns whether to try again.
fn failure_again(ui: &mut Ui, texts: &UiTexts, failure: &CoreFailure, title_key: &str) -> bool {
    let mut card = report_view::failure_card(failure, title_key, texts);
    card.actions = vec![texts.text("compare.load.again")];
    state_view(ui, ViewState::Error(&card)).card_action == Some(0)
}

/// Shows that work on the chosen runs has stopped: why, under the title `title_key`, if it
/// failed, or that it was cancelled. Returns whether to try again.
fn stopped_again(
    ui: &mut Ui,
    texts: &UiTexts,
    stopped: Option<&CoreFailure>,
    title_key: &str,
) -> bool {
    if let Some(failure) = stopped {
        return failure_again(ui, texts, failure, title_key);
    }
    state_view(
        ui,
        ViewState::Empty {
            title: &texts.text("compare.load.stopped"),
            hint: &texts.text("compare.load.stopped_hint"),
            action: Some(&texts.text("compare.load.again")),
        },
    )
    .action
}

/// The key figures the table of figures can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Figure {
    /// The state of the run.
    State,
    /// The variant of the run.
    Variant,
    /// The seed.
    Seed,
    /// The steps done.
    StepsDone,
    /// The steps the recipe plans.
    StepsPlanned,
    /// The first loss.
    FirstLoss,
    /// The last loss.
    LastLoss,
    /// The lowest loss.
    BestLoss,
    /// The step of the lowest loss.
    BestStep,
    /// The number of losses that are not finite.
    NotFinite,
}

impl Figure {
    /// Every figure, in the order of the columns.
    pub const ALL: [Figure; 10] = [
        Self::Variant,
        Self::State,
        Self::Seed,
        Self::StepsDone,
        Self::StepsPlanned,
        Self::FirstLoss,
        Self::LastLoss,
        Self::BestLoss,
        Self::BestStep,
        Self::NotFinite,
    ];

    /// The figures shown until the person chooses others.
    pub fn standard() -> BTreeSet<Figure> {
        [
            Self::Variant,
            Self::State,
            Self::Seed,
            Self::StepsDone,
            Self::LastLoss,
            Self::BestLoss,
            Self::NotFinite,
        ]
        .into_iter()
        .collect()
    }

    /// The key of its name in the texts.
    pub fn key(self) -> &'static str {
        match self {
            Self::State => "compare.figure.state",
            Self::Variant => "compare.figure.variant",
            Self::Seed => "compare.figure.seed",
            Self::StepsDone => "compare.figure.steps_done",
            Self::StepsPlanned => "compare.figure.steps_planned",
            Self::FirstLoss => "compare.figure.first_loss",
            Self::LastLoss => "compare.figure.last_loss",
            Self::BestLoss => "compare.figure.best_loss",
            Self::BestStep => "compare.figure.best_step",
            Self::NotFinite => "compare.figure.not_finite",
        }
    }
}

/// How the curves are smoothed for drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmoothKind {
    /// Not at all.
    None,
    /// The mean of the last points.
    Moving,
    /// The adjusted exponential mean.
    Exponential,
}

/// How the area shows what it has; none of it changes what is computed for the verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewSettings {
    /// A logarithmic axis for the loss.
    pub log_scale: bool,
    /// How the curves are smoothed.
    pub smooth: SmoothKind,
    /// The width of the smoothing, in measured points.
    pub smooth_width: usize,
    /// Hide the settings that are the same in every run.
    pub hide_equal: bool,
    /// The key figures shown.
    pub figures: BTreeSet<Figure>,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            log_scale: false,
            smooth: SmoothKind::None,
            smooth_width: 10,
            hide_equal: true,
            figures: Figure::standard(),
        }
    }
}

impl ViewSettings {
    /// The smoothing for `easylabs-compare`.
    pub fn smoothing(&self) -> Smoothing {
        let width = self.smooth_width.max(1);
        match self.smooth {
            SmoothKind::None => Smoothing::None,
            SmoothKind::Moving => Smoothing::MovingAverage { window: width },
            SmoothKind::Exponential => Smoothing::Exponential { span: width },
        }
    }
}

/// The list of runs of the open project.
enum List {
    /// Not asked for yet.
    NotAsked,
    /// The core is asked.
    Loading(TaskHandle<Vec<RunSummary>>),
    /// The table holds it.
    Ready,
    /// The core could not list the runs.
    Failed(CoreFailure),
    /// Reading them was cancelled. They are read again when the person asks for it, or comes
    /// back to the area.
    Stopped,
}

/// What the area prepares in the background, and with what.
#[derive(Debug, Clone, PartialEq)]
struct PrepareKey {
    runs: Vec<RunId>,
    settings: AnalysisSettings,
}

/// How the table of runs and the panes below it share the height of the area.
#[derive(Debug, Clone, Copy)]
struct Heights {
    /// Where the content of the table began in this frame.
    table_top: f32,
    /// The share of the table while runs are compared.
    table: f32,
}

impl Heights {
    /// The table never takes more: what the comparison says stands below it.
    const MOST: f32 = 0.5;
    /// The table never takes less.
    const LEAST: f32 = 0.2;
    /// A change of the share smaller than this is not worth moving the panes.
    const SAME: f32 = 0.002;

    /// Gives the table the share that shows its runs whole, `wanted` high with everything above
    /// them. `below` is the ui of a pane below the table, which ends where the area does.
    fn follow(&mut self, wanted: f32, below: &Ui) {
        let metrics = *theme(below).metrics();
        let above = metrics.header_height + metrics.pane_padding;
        let room = below.clip_rect().bottom() - self.table_top + above;
        // A small gap follows the last run, so that its row is not cut by a rounding.
        let table = above + wanted + metrics.gap_xs + metrics.pane_padding;
        let share = if room > 0.0 {
            (table / room).clamp(Self::LEAST, Self::MOST)
        } else {
            Self::MOST
        };
        if (share - self.table).abs() > Self::SAME {
            self.table = share;
            below.ctx().request_repaint();
        }
    }
}

/// How many runs are chosen at most without being asked.
const FIRST_CHOICE: usize = 6;

/// The runs chosen before anybody chooses: the newest finished run with a loss, and up to
/// five before it that train the same graph, the oldest first, so that variant A is the
/// earlier one. At most `most`.
fn newest_runs(rows: &[RunRow], most: usize) -> Vec<RunId> {
    let mut finished: Vec<&RunRow> = rows
        .iter()
        .filter(|row| row.state == RunState::Finished && row.last_loss.is_some_and(f64::is_finite))
        .collect();
    finished.sort_by(|a, b| (&a.created_utc, &a.run).cmp(&(&b.created_utc, &b.run)));
    let Some(newest) = finished.last() else {
        return Vec::new();
    };
    let mut chosen: Vec<RunId> = finished
        .iter()
        .rev()
        .filter(|row| row.graph == newest.graph)
        .take(most.min(FIRST_CHOICE))
        .map(|row| row.run.clone())
        .collect();
    chosen.reverse();
    chosen
}

/// Shows in the command line what opens this area on the project.
fn show_command(ctx: &mut AreaContext<'_>) {
    if let Some(project) = ctx.state.project.as_ref() {
        let folder = project.info.folder.display().to_string();
        ctx.request(ShellRequest::ShowCommand {
            action: ActionId::GoTo(Area::Compare),
            args: vec![("project".to_owned(), folder)],
        });
    }
}

/// What was loaded of `run`, if it could be read.
fn read_of<'a>(cache: &'a BTreeMap<RunId, Arc<Loaded>>, run: &RunId) -> Option<&'a LoadedRun> {
    cache.get(run)?.result.as_ref().ok()
}

/// The view of the area Compare.
pub struct CompareArea {
    graphs: Arc<dyn RunGraphs>,
    bounds: Option<Bounds>,
    /// The project the table belongs to.
    project: Option<PathBuf>,
    /// Whether the area was shown in the last frame.
    shown_before: bool,
    list: List,
    /// The list being read again while the one before stays on screen, and whether the person
    /// asked for it.
    again: Option<(TaskHandle<Vec<RunSummary>>, bool)>,
    /// How many lists of runs have arrived: whoever waits for a new one sees by it that it came.
    lists: u64,
    /// The jobs that trained a run in the last frame. Once they change, a run began or ended, and
    /// the list on screen is old.
    jobs: Vec<JobId>,
    /// What is shown was made from runs that have changed since; its new result replaces it.
    outdated: bool,
    table: RunTable,
    /// What the runs of the table are called. Every pane takes the names from here.
    names: ListedRuns,
    /// Counts what the table has held: lists of runs, and what their variants are called.
    table_list: u64,
    /// The rows of the table, ready to draw.
    table_look: table_view::Look,
    filter: RunFilter,
    /// The chosen runs, in the order they were chosen.
    chosen: Vec<RunId>,
    /// Whether the person, or another area, has chosen runs; until then the newest ones are
    /// chosen for them.
    own_choice: bool,
    /// Whether the area never chooses by itself, also after another project was opened.
    waits_for_choice: bool,
    /// Whether the first choice made for the person still has to be said.
    tell_choice: bool,
    /// The one run to evaluate, if somebody came here to evaluate it; the other chosen runs
    /// are only compared until the choice changes or the evaluation is left.
    evaluate_only: Option<RunId>,
    /// The runs loaded so far, by run.
    cache: BTreeMap<RunId, Arc<Loaded>>,
    loading: Option<TaskHandle<Vec<Loaded>>>,
    /// Loading was cancelled or failed; it starts again only when asked or when the choice
    /// changes.
    load_stopped: Option<Option<CoreFailure>>,
    preparing: Option<(PrepareKey, TaskHandle<Prepared>)>,
    prepared: Option<(PrepareKey, Arc<Prepared>)>,
    prepare_stopped: Option<(PrepareKey, Option<CoreFailure>)>,
    settings: AnalysisSettings,
    view: ViewSettings,
    heights: Heights,
    /// Whether the pane of the differences shows an evaluation instead.
    desk: measure::Desk,
    /// What the area does in files of its own; see [`parts`].
    parts: CompareParts,
}

impl std::fmt::Debug for CompareArea {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CompareArea")
            .field("chosen", &self.chosen)
            .field("view", &self.view)
            .finish_non_exhaustive()
    }
}

impl Default for CompareArea {
    fn default() -> Self {
        Self::new()
    }
}

impl CompareArea {
    /// The area without a source of run graphs; the program gives it the graphs of the core
    /// ([`CoreRunGraphs`]).
    pub fn new() -> Self {
        Self::with_graphs(Arc::new(NoRunGraphs))
    }

    /// The area with the graphs of runs from `graphs`.
    pub fn with_graphs(graphs: Arc<dyn RunGraphs>) -> Self {
        Self {
            graphs,
            bounds: None,
            project: None,
            shown_before: false,
            list: List::NotAsked,
            again: None,
            lists: 0,
            jobs: Vec::new(),
            outdated: false,
            table: RunTable::from_summaries(&[]),
            names: ListedRuns::default(),
            table_list: 0,
            table_look: table_view::Look::default(),
            filter: RunFilter::default(),
            chosen: Vec::new(),
            own_choice: false,
            waits_for_choice: false,
            tell_choice: false,
            evaluate_only: None,
            cache: BTreeMap::new(),
            loading: None,
            load_stopped: None,
            preparing: None,
            prepared: None,
            prepare_stopped: None,
            settings: AnalysisSettings::default(),
            view: ViewSettings::default(),
            heights: Heights {
                table_top: 0.0,
                table: Heights::MOST,
            },
            desk: measure::Desk::default(),
            parts: CompareParts::default(),
        }
    }

    /// The same area with other bounds than those of the project.
    #[must_use]
    pub fn with_bounds(mut self, bounds: Bounds) -> Self {
        self.bounds = Some(bounds);
        self
    }

    /// The same area that chooses no run by itself, as if the person had chosen before; for
    /// tests that tick the runs themselves.
    #[must_use]
    pub fn with_empty_choice(mut self) -> Self {
        self.own_choice = true;
        self.waits_for_choice = true;
        self
    }

    /// Whether a background task of the area runs.
    pub fn is_busy(&self) -> bool {
        matches!(self.list, List::Loading(_))
            || self.again.is_some()
            || self.loading.is_some()
            || self.preparing.is_some()
            || self.parts.all().iter().any(|part| part.is_busy())
    }

    /// The chosen runs, in the order they were chosen.
    pub fn chosen(&self) -> &[RunId] {
        &self.chosen
    }

    /// The settings of the analysis.
    pub fn settings(&self) -> &AnalysisSettings {
        &self.settings
    }

    /// The settings of the view.
    pub fn view_settings(&self) -> &ViewSettings {
        &self.view
    }

    fn bounds_for(&self, project: &ProjectInfo) -> Bounds {
        self.bounds.unwrap_or_else(|| Bounds::standard(project))
    }

    /// The most runs that can be chosen at once.
    fn most_chosen(&self, ctx: &AreaContext<'_>) -> usize {
        ctx.state
            .project
            .as_ref()
            .map_or(16, |project| self.bounds_for(&project.info).max_selected)
    }

    /// Forgets everything of the project before.
    fn reset(&mut self) {
        self.cancel_all();
        for part in self.parts.all_mut() {
            part.forget();
        }
        self.list = List::NotAsked;
        self.table = RunTable::from_summaries(&[]);
        self.table_list += 1;
        self.chosen.clear();
        self.own_choice = self.waits_for_choice;
        self.tell_choice = false;
        self.evaluate_only = None;
        self.cache.clear();
        self.load_stopped = None;
        self.prepared = None;
        self.prepare_stopped = None;
        self.outdated = false;
        self.desk = measure::Desk::default();
    }

    fn cancel_all(&mut self) {
        if let List::Loading(task) = &self.list {
            task.cancel();
        }
        if let Some((task, _)) = self.again.take() {
            task.cancel();
        }
        if let Some(task) = self.loading.take() {
            task.cancel();
        }
        if let Some((_, task)) = self.preparing.take() {
            task.cancel();
        }
    }

    /// Asks the core for the runs again. A list on screen stays there, with what was made of
    /// it, until the new one is read; `asked` where the person asked for it.
    fn refresh(&mut self, ctx: &AreaContext<'_>, mut asked: bool) {
        let Some(project) = ctx.state.project.as_ref() else {
            return;
        };
        if let List::Loading(task) = &self.list {
            task.cancel();
        }
        if let Some((task, earlier)) = self.again.take() {
            task.cancel();
            asked |= earlier;
        }
        let core = Arc::clone(&ctx.services.core);
        let info = project.info.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("compare.task.list"), true, move |task| {
                core.runs_for(&info, task)
            });
        if matches!(self.list, List::Ready) {
            self.again = Some((task, asked));
        } else {
            self.list = List::Loading(task);
        }
    }

    /// Forgets what was loaded of the runs and what was made from it, also what is still
    /// being made from it: a run may have gone on since it was loaded.
    fn forget_loaded(&mut self) {
        if let Some(task) = self.loading.take() {
            task.cancel();
        }
        if let Some((_, task)) = self.preparing.take() {
            task.cancel();
        }
        self.cache.clear();
        self.load_stopped = None;
        self.prepare_stopped = None;
        self.prepared = None;
        self.outdated = false;
    }

    /// Looks at the list task.
    fn poll_list(&mut self, ctx: &mut AreaContext<'_>) {
        self.poll_again(ctx);
        let List::Loading(task) = &self.list else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => {}
            TaskPoll::Done(Ok(summaries)) => {
                self.list_arrived(&summaries);
                self.forget_loaded();
                self.list = List::Ready;
                self.choose_newest(ctx);
                show_command(ctx);
            }
            TaskPoll::Done(Err(failure)) => self.list = List::Failed(failure),
            TaskPoll::Cancelled | TaskPoll::Collected => self.list = List::Stopped,
        }
    }

    /// Looks at the list being read again. Of what was loaded, only the runs that changed since
    /// are forgotten, or every chosen one if the person asked for it; what is shown stays until
    /// its new result is there.
    fn poll_again(&mut self, ctx: &mut AreaContext<'_>) {
        let Some((task, asked)) = &self.again else {
            return;
        };
        let asked = *asked;
        let answer = match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(Err(failure)) if failure.is_cancelled() => None,
            TaskPoll::Done(answer) => Some(answer),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        self.again = None;
        let summaries = match answer {
            // Stopped: the list on screen stays.
            None => return,
            Some(Err(failure)) => {
                self.list = List::Failed(failure);
                return;
            }
            Some(Ok(summaries)) => summaries,
        };
        let before = self.table.rows().to_vec();
        self.list_arrived(&summaries);
        let now = self.table.rows();
        let unchanged = |run: &RunId| {
            let old = before.iter().find(|row| row.run == *run);
            old.is_some() && old == now.iter().find(|row| row.run == *run)
        };
        let touched = self.chosen.iter().any(|run| asked || !unchanged(run));
        let chosen = &self.chosen;
        self.cache
            .retain(|run, _| unchanged(run) && !(asked && chosen.contains(run)));
        if touched {
            if let Some(task) = self.loading.take() {
                task.cancel();
            }
            if let Some((_, task)) = self.preparing.take() {
                task.cancel();
            }
            self.load_stopped = None;
            self.prepare_stopped = None;
            self.outdated = self.prepared.is_some();
        }
        self.choose_newest(ctx);
        show_command(ctx);
    }

    /// Puts `summaries` into the table and takes out of the choice what is no longer there.
    fn list_arrived(&mut self, summaries: &[RunSummary]) {
        self.lists += 1;
        self.table.replace(summaries);
        self.table_list += 1;
        let present: BTreeSet<&RunId> = summaries.iter().map(|run| &run.run).collect();
        self.chosen.retain(|run| present.contains(run));
        self.evaluate_only.take_if(|run| !present.contains(&*run));
    }

    /// Keeps the runs of `loaded`. A run can be chosen again without reading it again, but
    /// what is loaded of a long one is large: once there are more than the `most` that can be
    /// chosen at once, only the chosen ones stay.
    fn keep_loaded(&mut self, loaded: Vec<Loaded>, most: usize) {
        for item in loaded {
            self.cache.insert(item.id.clone(), Arc::new(item));
        }
        if self.cache.len() > most {
            self.cache.retain(|run, _| self.chosen.contains(run));
        }
    }

    /// Chooses the newest runs, as long as nobody has chosen any.
    fn choose_newest(&mut self, ctx: &AreaContext<'_>) {
        if self.own_choice {
            return;
        }
        let none = self.chosen.is_empty();
        self.chosen = newest_runs(self.table.rows(), self.most_chosen(ctx));
        self.tell_choice |= none && !self.chosen.is_empty();
        self.keep_fair_choice();
    }

    /// Of a choice nobody made, keeps the runs whose losses stand on the same footing as those of
    /// the newest one, once all of them are loaded, so that a first look shows runs that can be
    /// compared. Whoever started a recipe twice has the same run twice: only the later one stays,
    /// since both together keep the statistics from a verdict. Nothing changes if the newest one
    /// could not be read.
    fn keep_fair_choice(&mut self) {
        let cache = &self.cache;
        if self.own_choice || !self.chosen.iter().all(|run| cache.contains_key(run)) {
            return;
        }
        let Some(newest) = self.chosen.last().and_then(|run| read_of(cache, run)) else {
            return;
        };
        let mut fair: Vec<&LoadedRun> = Vec::new();
        for run in self.chosen.iter().rev() {
            if let Some(run) = read_of(cache, run)
                && same_footing(run, newest)
                && !fair.iter().any(|later| same_run(run, later))
            {
                fair.push(run);
            }
        }
        self.chosen = fair.iter().rev().map(|run| run.id.clone()).collect();
    }

    /// Says which runs were chosen without being asked, once that choice is settled.
    fn tell_first_choice(&mut self, ctx: &mut AreaContext<'_>) {
        let settled = self.chosen.iter().all(|run| self.cache.contains_key(run));
        if !self.tell_choice || !settled {
            return;
        }
        self.tell_choice = false;
        if !self.own_choice && !self.chosen.is_empty() {
            let count = self.chosen.len().to_string();
            let text = ctx
                .texts
                .format("compare.table.first_choice", &[("count", &count)]);
            ctx.request(ShellRequest::Announce(text));
        }
    }

    /// Looks at the loading task, and starts one for chosen runs not loaded yet.
    fn poll_loading(&mut self, ctx: &AreaContext<'_>) {
        if let Some(task) = &self.loading {
            match task.poll() {
                TaskPoll::Running(_) => return,
                TaskPoll::Done(Ok(loaded)) => {
                    self.keep_loaded(loaded, self.most_chosen(ctx));
                    self.keep_fair_choice();
                }
                TaskPoll::Done(Err(failure)) if failure.is_cancelled() => {
                    self.load_stopped = Some(None);
                }
                TaskPoll::Done(Err(failure)) => self.load_stopped = Some(Some(failure)),
                TaskPoll::Cancelled | TaskPoll::Collected => self.load_stopped = Some(None),
            }
            self.loading = None;
        }
        if self.load_stopped.is_some() || !matches!(self.list, List::Ready) {
            return;
        }
        let missing: Vec<RunId> = self
            .chosen
            .iter()
            .filter(|run| !self.cache.contains_key(*run))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let Some(project) = ctx.state.project.as_ref() else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let graphs = Arc::clone(&self.graphs);
        let info = project.info.clone();
        let bounds = self.bounds_for(&info);
        let label = Msg::new("compare.task.load").with(
            "count",
            easylabs_workbench::Arg::Count(missing.len() as u64),
        );
        self.loading = Some(ctx.tasks.spawn(label, true, move |task| {
            load(
                core.as_ref(),
                graphs.as_ref(),
                &info,
                &missing,
                &bounds,
                task,
            )
        }));
    }

    /// Looks at the preparing task, and starts one when the chosen runs are loaded and
    /// the result does not fit them or the settings any more.
    fn poll_preparing(&mut self, ctx: &AreaContext<'_>) {
        if let Some((key, task)) = &self.preparing {
            match task.poll() {
                TaskPoll::Running(_) => {}
                TaskPoll::Done(Ok(prepared)) => {
                    self.prepared = Some((key.clone(), Arc::new(prepared)));
                    self.outdated = false;
                    self.preparing = None;
                }
                TaskPoll::Done(Err(failure)) => {
                    let failure = (!failure.is_cancelled()).then_some(failure);
                    self.prepare_stopped = Some((key.clone(), failure));
                    self.preparing = None;
                }
                TaskPoll::Cancelled | TaskPoll::Collected => {
                    self.prepare_stopped = Some((key.clone(), None));
                    self.preparing = None;
                }
            }
        }
        if self.chosen.is_empty() {
            if let Some((_, task)) = self.preparing.take() {
                task.cancel();
            }
            self.prepared = None;
            self.outdated = false;
            return;
        }
        let key = PrepareKey {
            runs: self.chosen.clone(),
            settings: self.wanted_settings(),
        };
        let done = !self.outdated
            && self
                .prepared
                .as_ref()
                .is_some_and(|(known, _)| *known == key);
        let underway = self
            .preparing
            .as_ref()
            .is_some_and(|(known, _)| *known == key);
        let stopped = self
            .prepare_stopped
            .as_ref()
            .is_some_and(|(known, _)| *known == key);
        if done || underway || stopped {
            return;
        }
        let items: Option<Vec<Arc<Loaded>>> = self
            .chosen
            .iter()
            .map(|run| self.cache.get(run).cloned())
            .collect();
        let Some(items) = items else {
            return;
        };
        let Some(project) = ctx.state.project.as_ref() else {
            return;
        };
        if let Some((_, task)) = self.preparing.take() {
            task.cancel();
        }
        let bounds = self.bounds_for(&project.info);
        let order = key.runs.clone();
        let settings = key.settings.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("compare.task.prepare"), true, move |task| {
                let runs: Vec<(RunId, Option<&data::LoadedRun>)> = items
                    .iter()
                    .map(|item| (item.id.clone(), item.result.as_ref().ok()))
                    .collect();
                let cancelled = || task.is_cancelled();
                prepare(&order, &runs, &settings, &bounds, &cancelled)
                    .ok_or_else(|| CoreFailure::from(WbError::Cancelled))
            });
        self.preparing = Some((key, task));
    }

    /// What decides the work of the next update: the choice, the settings, and whether
    /// loading or preparing stopped.
    fn work_key(&self) -> (Vec<RunId>, AnalysisSettings, bool, bool) {
        (
            self.chosen.clone(),
            self.wanted_settings(),
            self.load_stopped.is_some(),
            self.prepare_stopped.is_some(),
        )
    }

    /// The settings of the analysis with the smoothing of the view.
    fn wanted_settings(&self) -> AnalysisSettings {
        AnalysisSettings {
            smoothing: self.view.smoothing(),
            ..self.settings.clone()
        }
    }

    /// Chooses `run` or takes it out of the choice. Refuses a choice beyond the bound and
    /// says so.
    fn toggle(&mut self, run: &RunId, ctx: &mut AreaContext<'_>) {
        if let Some(at) = self.chosen.iter().position(|known| known == run) {
            self.chosen.remove(at);
        } else {
            let limit = self.most_chosen(ctx);
            if self.chosen.len() >= limit {
                let text = ctx
                    .texts
                    .format("compare.table.limit", &[("count", &limit.to_string())]);
                ctx.request(ShellRequest::Announce(text));
                return;
            }
            self.chosen.push(run.clone());
        }
        self.own_choice = true;
        self.evaluate_only = None;
        self.load_stopped = None;
        self.prepare_stopped = None;
    }

    /// Chooses the runs `more` beside the chosen ones, as many as can be compared at once.
    fn choose_too(&mut self, more: impl IntoIterator<Item = RunId>, ctx: &AreaContext<'_>) {
        let most = self.most_chosen(ctx);
        for run in more {
            if self.chosen.len() < most && !self.chosen.contains(&run) {
                self.chosen.push(run);
            }
        }
        self.own_choice = true;
        self.evaluate_only = None;
        self.load_stopped = None;
        self.prepare_stopped = None;
    }

    /// What a pane below the table says while no run is chosen: the one of the curves asks for
    /// a choice, the other stays quiet. In a project without runs both stay quiet, since the
    /// table says what to do.
    fn nothing_chosen_ui(&self, ui: &mut Ui, pane: PaneKind, texts: &UiTexts) {
        let runs = !self.table.rows().is_empty();
        match pane {
            PaneKind::RunCurves if runs => {
                let title = texts.text("compare.select.title");
                let hint = texts.text("compare.select.hint");
                state_view(
                    ui,
                    ViewState::Empty {
                        title: &title,
                        hint: &hint,
                        action: None,
                    },
                );
            }
            PaneKind::RunCurves => page::hint(ui, &texts.text("compare.curves.empty")),
            _ => page::hint(ui, &texts.text("compare.result.empty")),
        }
    }

    /// The state of the things `pane`, one of those below the table, shows, when there is
    /// nothing to show yet.
    fn waiting_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) -> bool {
        let texts = ctx.texts;
        if self.chosen.is_empty() {
            self.nothing_chosen_ui(ui, pane, texts);
            return true;
        }
        if let Some(stopped) = &self.load_stopped {
            let missing = self.chosen.iter().any(|run| !self.cache.contains_key(run));
            if missing {
                if stopped_again(ui, texts, stopped.as_ref(), "compare.load.failed") {
                    self.load_stopped = None;
                }
                return true;
            }
        }
        // Also while the result for other settings is there: it would say for ever that it is being
        // computed again.
        if let Some(stopped) = self.preparing_stopped() {
            if stopped_again(ui, texts, stopped, "compare.prepare.failed") {
                self.prepare_stopped = None;
            }
            return true;
        }
        let current = self
            .prepared
            .as_ref()
            .is_some_and(|(key, _)| key.runs == self.chosen);
        if current {
            return false;
        }
        let label = texts.text("compare.loading");
        let response = state_view(
            ui,
            ViewState::Loading {
                label: &label,
                progress: None,
                cancel: true,
            },
        );
        if response.cancel {
            if let Some(task) = self.loading.take() {
                task.cancel();
                self.load_stopped = Some(None);
            }
            if let Some((key, task)) = self.preparing.take() {
                task.cancel();
                self.prepare_stopped = Some((key, None));
            }
        }
        true
    }

    /// Whether preparing what is wanted now has stopped, and the failure if it did not just
    /// get cancelled: nothing is under way then, and nothing starts by itself.
    fn preparing_stopped(&self) -> Option<Option<&CoreFailure>> {
        self.prepare_stopped
            .as_ref()
            .filter(|(key, _)| key.runs == self.chosen && key.settings == self.wanted_settings())
            .map(|(_, failure)| failure.as_ref())
    }

    /// What the panes below the table draw from, if it fits the chosen runs.
    fn current(&self) -> Option<Arc<Prepared>> {
        self.prepared
            .as_ref()
            .filter(|(key, _)| key.runs == self.chosen)
            .map(|(_, prepared)| Arc::clone(prepared))
    }

    /// Whether the shown result is older than the settings now asked for.
    fn is_stale(&self) -> bool {
        self.prepared
            .as_ref()
            .is_some_and(|(key, _)| key.settings != self.wanted_settings())
    }
}

impl AreaView for CompareArea {
    fn area(&self) -> Area {
        Area::Compare
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        let folder = ctx
            .state
            .project
            .as_ref()
            .map(|project| project.info.folder.clone());
        if folder != self.project {
            self.reset();
            self.project = folder;
        }
        self.poll_list(ctx);
        let runs = self.table.rows().iter().map(|row| row.run.as_str());
        self.names.follow(runs, ctx.texts);
        let shown = ctx.state.area == Area::Compare;
        let entered = shown && !self.shown_before;
        self.shown_before = shown;
        let jobs = training_jobs(ctx.services.core.as_ref());
        let jobs_before = std::mem::replace(&mut self.jobs, jobs);
        // Whoever waits here for a run sees it once it is there.
        let is_old = matches!(self.list, List::Ready) && self.jobs != jobs_before;
        let unread = matches!(self.list, List::NotAsked);
        if self.project.is_some() && shown && (entered || unread || is_old) {
            self.refresh(ctx, false);
        }
        self.poll_loading(ctx);
        self.tell_first_choice(ctx);
        self.poll_preparing(ctx);
        self.with_parts(|parts, area| {
            for part in parts.all_mut() {
                part.update(area, ctx);
            }
        });
    }

    fn pane_status(&self, pane: PaneKind, texts: &UiTexts) -> String {
        match pane {
            PaneKind::RunTable => {
                if !matches!(self.list, List::Ready) {
                    return String::new();
                }
                if self.again.as_ref().is_some_and(|(_, asked)| *asked) {
                    return texts.text("compare.table.updating");
                }
                texts.format(
                    "compare.table.status",
                    &[
                        ("chosen", &self.chosen.len().to_string()),
                        ("total", &self.table.rows().len().to_string()),
                    ],
                )
            }
            PaneKind::RunCurves => curves_view::status(&self.view, texts),
            // Otherwise the card at the top of the pane says what there is to say.
            PaneKind::RunDiff if self.desk.is_open() => texts.text("evaluate.title"),
            _ => String::new(),
        }
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        let before = self.work_key();
        match pane {
            PaneKind::RunTable => {
                self.heights.table_top = ui.max_rect().top();
                self.table_ui(ui, ctx);
            }
            PaneKind::RunCurves => {
                self.heights.follow(self.table_look.wanted(), ui);
                if !self.waiting_ui(ui, pane, ctx)
                    && let Some(prepared) = self.current()
                {
                    let stale = self.is_stale();
                    curves_view::ui(ui, ctx, &self.names, &prepared, &mut self.view, stale);
                }
            }
            PaneKind::RunDiff => {
                let drawn = self.with_parts(|parts, area| {
                    parts
                        .all_mut()
                        .into_iter()
                        .any(|part| part.report_ui(ui, area, ctx))
                });
                if !drawn
                    && !self.waiting_ui(ui, pane, ctx)
                    && let Some(prepared) = self.current()
                {
                    let loaded: Vec<Option<Arc<Loaded>>> = prepared
                        .order
                        .iter()
                        .map(|run| self.cache.get(run).cloned())
                        .collect();
                    let stale = self.is_stale();
                    let focus = self.desk.takes_entry_focus(measure::Way::Result);
                    let start = prepared.lacking.first().map_or(Start::Free, |first| {
                        self.parts.lacking.start_now(first, self)
                    });
                    let act = report_view::ui(
                        ui,
                        ctx,
                        &prepared,
                        &loaded,
                        &mut self.settings,
                        &mut self.view,
                        report_view::Shown {
                            names: &self.names,
                            stale,
                            focus,
                            start,
                        },
                    );
                    match act {
                        Some(report_view::Act::Check) => {
                            self.evaluate_only = None;
                            self.desk.open_now();
                            ui.ctx().request_repaint();
                        }
                        Some(report_view::Act::GetLacking) => {
                            // These runs are the ones to compare, also when newer ones come.
                            self.own_choice = true;
                            if let Some(first) = prepared.lacking.first() {
                                self.with_parts(|parts, area| parts.lacking.get(first, area, ctx));
                            }
                            ui.ctx().request_repaint();
                        }
                        None => {}
                    }
                }
            }
            _ => super::not_built_yet(ui, pane, ctx),
        }
        if self.work_key() != before {
            // What was chosen starts in the update of the next frame. egui draws one after
            // most input, but not after a key that a control consumed.
            ui.ctx().request_repaint();
        }
    }

    /// Until there is something to compare, the table of runs takes half of the room: runs
    /// are ticked there. After that it takes what its runs need, so that none of them is cut in
    /// half. An evaluation needs its pane instead.
    fn simple_layout(&self) -> Option<DockLayout> {
        if self.table.rows().is_empty() || self.desk.is_open() {
            return None;
        }
        let table = if self.chosen.len() < 2 {
            0.5
        } else {
            self.heights.table
        };
        Some(DockLayout::Split {
            dir: SplitDir::Vertical,
            children: vec![
                (DockLayout::Pane(PaneKind::RunTable), table),
                (
                    DockLayout::Split {
                        dir: SplitDir::Horizontal,
                        children: vec![
                            (DockLayout::Pane(PaneKind::RunCurves), 1.0),
                            (DockLayout::Pane(PaneKind::RunDiff), 1.0),
                        ],
                    },
                    1.0 - table,
                ),
            ],
        })
    }

    fn project_changed(&mut self, ctx: &mut AreaContext<'_>) {
        self.reset();
        self.project = ctx
            .state
            .project
            .as_ref()
            .map(|project| project.info.folder.clone());
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        if let List::Loading(handle) = &self.list
            && handle.id() == task
        {
            return handle.cancel();
        }
        if let Some((handle, _)) = &self.again
            && handle.id() == task
        {
            return handle.cancel();
        }
        if let Some(handle) = &self.loading
            && handle.id() == task
        {
            return handle.cancel();
        }
        if let Some((_, handle)) = &self.preparing
            && handle.id() == task
        {
            return handle.cancel();
        }
        self.parts
            .all_mut()
            .into_iter()
            .any(|part| part.cancel_task(task))
    }

    fn run_action(&mut self, action: ActionId, ctx: &mut AreaContext<'_>) -> bool {
        if action == ActionId::RemoveRun {
            // Its command names the run, and stands there once it is deleted.
            ctx.request(ShellRequest::HideCommand);
            self.ask_to_remove(ctx);
            return true;
        }
        self.with_parts(|parts, area| {
            parts
                .all_mut()
                .into_iter()
                .any(|part| part.run_action(action, area, ctx))
        })
    }

    fn facts(&self, facts: &mut ActionFacts) {
        self.removal_facts(facts);
        for part in self.parts.all() {
            part.facts(self, facts);
        }
    }

    fn overlay_ui(&mut self, window: &egui::Context, ctx: &mut AreaContext<'_>) {
        self.with_parts(|parts, area| {
            for part in parts.all_mut() {
                part.overlay_ui(window, area, ctx);
            }
        });
    }

    fn question(&self) -> Option<RunQuestion> {
        self.parts.all().iter().find_map(|part| part.question())
    }

    fn free_profile_answer(&mut self, reply: FreeProfileReply, ctx: &mut AreaContext<'_>) {
        self.with_parts(|parts, area| {
            let mut left = Some(reply);
            for part in parts.all_mut() {
                left = left.and_then(|reply| part.free_profile_answer(reply, area, ctx));
            }
        });
    }

    fn evaluate(&mut self, run: &RunId, ctx: &mut AreaContext<'_>) {
        // What the person chose to compare stays; at the bound, the run is evaluated without
        // being compared, and that is said.
        if !self.chosen.contains(run) {
            self.toggle(run, ctx);
        }
        self.own_choice = true;
        self.evaluate_only = Some(run.clone());
        self.desk.open_now();
    }

    fn runs_removed(&mut self, gone: &[RunId], ctx: &mut AreaContext<'_>) {
        self.forget_runs(gone, ctx);
    }
}

impl CompareArea {
    /// Tells the table which variant each chosen run is of, in the words of the legend, while
    /// the runs that were prepared last are of several.
    fn name_variants(&mut self, ctx: &AreaContext<'_>) {
        let mut variants = BTreeMap::new();
        let prepared = self.prepared.as_ref().map(|(_, prepared)| prepared);
        if let Some(prepared) = prepared.filter(|prepared| prepared.groups.len() > 1) {
            let names = report_view::variant_names(prepared, &self.names, ctx);
            for (place, group) in prepared.groups.iter().enumerate() {
                let name = report_view::variant_title(&group.label, &names, ctx.texts);
                for run in group.runs.iter().filter(|run| self.chosen.contains(run)) {
                    let name = name.clone();
                    variants.insert(run.clone(), RunVariant { place, name });
                }
            }
        }
        if self.table.set_variants(variants) {
            self.table_list += 1;
        }
    }

    /// The pane with the table of runs, and its empty, loading and failed states.
    fn table_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        match &self.list {
            List::NotAsked => {}
            List::Loading(_) => {
                let label = texts.text("compare.table.loading");
                if state_view(
                    ui,
                    ViewState::Loading {
                        label: &label,
                        progress: None,
                        cancel: true,
                    },
                )
                .cancel
                    && let List::Loading(task) = &self.list
                {
                    task.cancel();
                }
            }
            List::Failed(failure) => {
                let card = report_view::failure_card(failure, "compare.table.failed", texts);
                let again = texts.text("compare.load.again");
                let mut card = card;
                card.actions = vec![again];
                if state_view(ui, ViewState::Error(&card)).card_action == Some(0) {
                    self.refresh(ctx, true);
                }
            }
            List::Stopped => {
                let title = texts.text("compare.load.stopped");
                let hint = texts.text("media.window.stopped_hint");
                let again = texts.text("compare.load.again");
                if state_view(
                    ui,
                    ViewState::Empty {
                        title: &title,
                        hint: &hint,
                        action: Some(&again),
                    },
                )
                .action
                {
                    self.refresh(ctx, true);
                }
            }
            List::Ready if self.table.rows().is_empty() => {
                let title = texts.text("compare.table.empty_title");
                let hint = texts.text("compare.table.empty_hint");
                let action = texts.text("compare.table.go_train");
                if state_view(
                    ui,
                    ViewState::Empty {
                        title: &title,
                        hint: &hint,
                        action: Some(&action),
                    },
                )
                .action
                {
                    ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Train)));
                }
            }
            List::Ready => {
                self.name_variants(ctx);
                let none = BTreeMap::new();
                let prepared = self.prepared.as_ref();
                let choice = table_view::Choice {
                    names: &self.names,
                    runs: &self.chosen,
                    looks: prepared.map_or(&none, |(_, prepared)| &prepared.looks),
                    focus_evaluate: self.desk.takes_entry_focus(measure::Way::Form),
                    removal_blocked: self.removal_blocked(ctx),
                };
                let act = table_view::ui(
                    ui,
                    ctx,
                    &mut self.table,
                    self.table_list,
                    &mut self.filter,
                    &choice,
                    &mut self.table_look,
                );
                match act {
                    Some(table_view::Act::Evaluate) => {
                        self.evaluate_only = None;
                        self.desk.open();
                        ui.ctx().request_repaint();
                    }
                    Some(table_view::Act::Copy) => {
                        let rows = table_view::copied(&self.table, &self.chosen, ctx.texts);
                        ui.ctx().copy_text(rows);
                        let text = ctx.texts.text("compare.table.copied");
                        ctx.request(ShellRequest::Announce(text));
                    }
                    Some(table_view::Act::Toggle(run)) => self.toggle(&run, ctx),
                    Some(table_view::Act::Clear) => {
                        self.chosen.clear();
                        self.own_choice = true;
                        self.evaluate_only = None;
                        let text = ctx.texts.text("compare.table.cleared");
                        ctx.request(ShellRequest::Announce(text));
                    }
                    Some(table_view::Act::Refresh) => self.refresh(ctx, true),
                    Some(table_view::Act::Remove) => self.ask_to_remove(ctx),
                    None => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The area with two runs chosen, and the key of what is to be prepared for them.
    fn with_two_chosen() -> (CompareArea, PrepareKey) {
        let mut area = CompareArea::new();
        area.chosen = vec![RunId::new("a"), RunId::new("b")];
        let key = PrepareKey {
            runs: area.chosen.clone(),
            settings: area.wanted_settings(),
        };
        (area, key)
    }

    #[test]
    fn a_cancelled_preparation_is_known_as_stopped_so_that_it_can_be_started_again() {
        let (mut area, key) = with_two_chosen();
        assert!(area.preparing_stopped().is_none());
        area.prepare_stopped = Some((key.clone(), None));
        assert!(matches!(area.preparing_stopped(), Some(None)));
        let failure = CoreFailure::from(WbError::TooManyTasks);
        area.prepare_stopped = Some((key, Some(failure)));
        assert!(matches!(area.preparing_stopped(), Some(Some(_))));
        // Another choice is prepared by itself: nothing has stopped for it.
        area.chosen.pop();
        assert!(area.preparing_stopped().is_none());
    }

    /// The runs and the settings stay the same when the runs are read again, so a comparison
    /// that is still being made from the old losses would be taken for that of the new ones.
    #[test]
    fn runs_read_again_do_not_get_the_comparison_of_what_was_read_before() {
        let (mut area, key) = with_two_chosen();
        let tasks = easylabs_workbench::TaskRunner::new(Arc::new(|| {}), 1).unwrap();
        let task = tasks.spawn(Msg::new("compare.task.prepare"), true, |_| {
            Err(CoreFailure::from(WbError::Cancelled))
        });
        area.preparing = Some((key, task));
        area.forget_loaded();
        assert!(area.preparing.is_none());
    }

    /// Whoever looks at hundreds of runs one after the other never has them all in memory.
    #[test]
    fn runs_no_longer_chosen_do_not_pile_up() {
        let (mut area, _) = with_two_chosen();
        let loaded = |name: &str| Loaded {
            id: RunId::new(name),
            result: Err(CoreFailure::from(WbError::Cancelled)),
        };
        area.keep_loaded(vec![loaded("a"), loaded("b")], 3);
        area.keep_loaded(vec![loaded("c")], 3);
        assert_eq!(area.cache.len(), 3, "a few are kept to be chosen again");
        for number in 0..100 {
            let name = format!("run-{number}");
            area.chosen[1] = RunId::new(name.as_str());
            area.keep_loaded(vec![loaded(&name)], 3);
            assert!(area.cache.len() <= 3, "{number}");
            assert!(area.chosen.iter().all(|run| area.cache.contains_key(run)));
        }
    }
}
