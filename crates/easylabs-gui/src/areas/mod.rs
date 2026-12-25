//! The six areas of the window, each a module behind the trait [`AreaView`].
//!
//! The window frame (header or rail, docking, status bar, palette, keys, dialogs) knows
//! no area from the inside. It asks the view of the area shown to draw each of its panes
//! ([`AreaView::pane_ui`]), lets every view look at its background tasks once per frame
//! ([`AreaView::update`]), hands it the actions it cannot do itself
//! ([`AreaView::run_action`]) and sends "Undo" to it when it is in front
//! ([`AreaView::history`]). A view talks back through [`AreaContext`] and
//! [`ShellRequest`]s. So an area can change as a whole while the frame stays as it is.
//!
//! The frame shows the empty state "needs a project" for every area that needs one while
//! none is open ([`AppState::content_of`]); a view is only asked to draw when it has
//! something to show.

mod block_names;
mod compare;
mod data;
mod design;
pub(crate) mod folders;
pub(crate) mod library;
mod loss_axis;
mod part;
mod size;
mod start;
mod train;

pub use compare::{
    AnalysisSettings, Bounds as CompareBounds, CompareArea, CoreRunGraphs, Figure, KnownRunGraphs,
    Level, NoRunGraphs, Reading, RunGraphs, SmoothKind, ViewSettings,
};
pub use data::{CoreDatasets, DataArea, DataAreaError, DataViewLimits, DatasetSource, NoDatasets};
pub(crate) use data::{names_line, size_text};
pub(crate) use design::shown_graph_name;
pub use design::{
    CoreGraphStore, DesignArea, DesignEvent, DesignFacts, DesignSignals, GraphStore, LoadedGraph,
    MemoryGraphStore, NoGraphStore, SaveOver, SavedGraph, StoreCall, StoredGraph,
};
pub(crate) use library::may_open_address;
pub use library::{Detector, LibraryArea, LibraryError, SystemDetector};
pub(crate) use start::visible_line;
pub use start::{CoreTemplates, NoTemplates, StartArea, TemplateSource};
pub(crate) use train::in_free_profile;
pub use train::{
    CURVE_CAPACITY, ConsentSubject, FreeConsent, GatewaySource, RunEntry, RunPhase, RunRecord,
    Timing, TrainAbilities, TrainArea, TrainSource,
};

use crate::dialogs::{
    FreeProfileAsk, FreeProfileAskId, FreeProfileGroup, FreeProfileQuestion, FreeProfileReply,
};
use crate::saving::RunQuestion;
use crate::{NamedRun, Services, UiTexts};
use easylabs_egui_kit::{ViewState, state_view};
use easylabs_ir::{BlockId, Recipe};
use easylabs_learn::Place;
use easylabs_workbench::{
    ActionFacts, ActionId, AppState, Area, BlockInfo, Core, CoreFailure, DockLayout,
    EffectiveSettings, JobId, JobKind, NoProject, PaneKind, ProjectInfo, RunId, ShortcutSettings,
    TaskId, TaskRunner, ViewMemory,
};
use egui::Ui;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What an area asks of the window frame.
#[derive(Debug, Clone, PartialEq)]
pub enum ShellRequest {
    /// Run an action as if it was chosen in the palette.
    Run(ActionId),
    /// Save the graph shown in the area Design, because a run of it is to start. How it went
    /// reaches the area Train through [`AreaView::graph_saved`].
    SaveGraphToStart,
    /// Show the area Train with this dataset in its recipe ([`AreaView::train_with`]).
    TrainWith {
        /// The description of the dataset, relative to the project folder.
        data: String,
    },
    /// Put this dataset into the recipe of the area Train and leave the area shown on screen
    /// ([`AreaView::learn_from`]): for a text that was asked for there
    /// ([`ShellRequest::AddTextToTrain`]). It takes its time until it is a dataset, and the
    /// person may have gone on to something else.
    LearnFrom {
        /// The description of the dataset, relative to the project folder.
        data: String,
    },
    /// Show the area Train and start a run of its recipe as soon as the recipe and the blocks
    /// of the project are read ([`AreaView::train_now`]): for a project that was just made.
    TrainNow,
    /// Show the area Train and start a run, as soon as the recipe is read, if it trains the graph
    /// in this file ([`AreaView::train_graph`]): for the main button of the area Design.
    TrainGraph {
        /// The graph file on screen, relative to the project folder.
        graph: String,
    },
    /// Show the area Train and start `recipe` once with each of `seeds`, one after another, as
    /// soon as the project is read ([`AreaView::train_recipe`]): for the runs that are missing
    /// beside earlier ones. The seed in `recipe` does not count. (Boxed: a recipe is much larger
    /// than the other requests.)
    TrainRecipe {
        /// The recipe of the earlier runs.
        recipe: Box<Recipe>,
        /// The seeds that are missing.
        seeds: Vec<u64>,
    },
    /// Show the area Train with this loss, optimizer or schedule of the learning rate in its
    /// recipe, in sight ([`AreaView::use_in_training`]): for a block the person wrote.
    UseInTraining {
        /// The block.
        block: BlockId,
    },
    /// Show the area Design with this layer in the open graph, chosen and in sight
    /// ([`AreaView::put_into_graph`]): for a block of the area Library.
    PutIntoGraph {
        /// The layer.
        block: BlockId,
    },
    /// Show the area Library with the state and the source of this block
    /// ([`AreaView::show_block`]): for a problem that names it.
    ShowBlock {
        /// The block.
        block: BlockId,
    },
    /// Take a text file into the project as a dataset and put it into the recipe of the area
    /// Train ([`AreaView::add_text_to_train`]). The area Data does it in the background: the
    /// area shown stays on screen. Without a file the person chooses one first.
    AddTextToTrain {
        /// The file, if it is known already.
        file: Option<PathBuf>,
    },
    /// Show the area Data and take this file into the project as a dataset
    /// ([`AreaView::add_data`]).
    AddData {
        /// The file.
        file: PathBuf,
    },
    /// Bring this pane to the front of its area where a tab hides it: in a narrow or low window all
    /// panes of an area are tabs, and some share a place in every window. An area that is not on
    /// screen shows it once it is. Otherwise nothing happens.
    ShowPane(PaneKind),
    /// Say something to screen readers and show it in the status bar. It goes by itself after
    /// the time it takes to read it, with the next action and with another area, so a failure
    /// that still holds needs a place of its own as well.
    Announce(String),
    /// The same, but the line stays in the status bar until the user dismisses it: for what the
    /// next message would replace before anybody read it, and for what still holds and is said
    /// nowhere else.
    Notice(String),
    /// Show the command line of `action` in the status bar, with these arguments.
    ShowCommand {
        /// The action that was done.
        action: ActionId,
        /// The values the window fills in, by argument name.
        args: Vec<(String, String)>,
    },
    /// Show no command line in the status bar: what the area was asked for has none, or it is
    /// not known yet which one.
    HideCommand,
    /// Show this run in the header, or none.
    SetRunBadge(Option<RunBadge>),
    /// A project was made or opened by the area: open it in the window. (Boxed: a project
    /// is much larger than the other requests.)
    ProjectOpened(Box<ProjectInfo>),
    /// Open the project in this folder, the way "Open project…" does once a folder is
    /// chosen. A failure shows in the status bar.
    OpenProjectAt(PathBuf),
    /// Show another graph of the open project in place of the open one: asked for by the area
    /// Design, which shows it ([`AreaView::show_graph`]) once the open one may be left.
    ShowGraph(GraphTarget),
    /// Take this folder out of the recent projects.
    ForgetProject(PathBuf),
    /// Close the window now, as if the user closed it again: an area that held the close
    /// back ([`AreaView::holds_close`]) is done. Unsaved changes are still asked about.
    CloseWindow,
    /// Draw one frame after `delay`, also when nothing else wakes the window: for work that
    /// waits for a moment, such as a read tried again after a back-off.
    WakeAfter(std::time::Duration),
    /// Ask whether a run or a group of runs may use the free profile; made by
    /// [`AreaContext::ask_free_profile`] and [`AreaContext::ask_free_profile_for_group`].
    /// (Boxed: the question holds several names.)
    AskFreeProfile(Box<FreeProfileAsk>),
    /// Keep what the views remember (which view of a graph is shown, how the view in space
    /// is turned) with the settings, never in the project.
    RememberViews(ViewMemory),
    /// Keep with the settings, never in the project, which recipe file the area Train shows
    /// in the project in `folder`.
    RememberRecipe {
        /// The folder of the project.
        folder: PathBuf,
        /// The recipe file, relative to it.
        file: String,
    },
    /// Read the blocks of the open project again: the area added one or took one away.
    ReadBlocksAgain,
    /// Take over the sources of blocks that an editor changed, and read the blocks again.
    TakeEditedBlocks,
    /// Show the entry with this id in the glossary.
    ShowTerm(String),
    /// Show the evaluation of this run on data, ready to start.
    EvaluateRun(RunId),
    /// Delete these runs with everything that belongs to them. The window asks first, says what
    /// follows from it, and tells every area which ones are gone ([`AreaView::runs_removed`]).
    RemoveRuns(Vec<NamedRun>),
    /// Delete the checkpoints of this finished run that nothing needs any more. The window asks
    /// first and says how much space that frees, and tells every area that what it shows of the
    /// runs may be old ([`AreaView::runs_removed`]).
    FreeSpace {
        /// The run.
        run: NamedRun,
        /// The step of the run that the recipe on screen begins with, if it begins with one. That
        /// checkpoint stays also while the recipe is not saved.
        needed: Option<u64>,
    },
}

/// A graph of the open project that is to be shown in place of the open one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphTarget {
    /// The graph file at this path.
    Open(String),
    /// A new, empty graph at this path, where no file is.
    New(String),
}

/// One save the window asks of the areas before it closes the window or the project; no
/// two share a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SaveRequest(u64);

impl SaveRequest {
    /// A number never handed out before in this program.
    pub(crate) fn fresh() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

/// How one save asked for with [`AreaView::save_for_leaving`] went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveState {
    /// It still runs.
    Running,
    /// It wrote what the area held when it was asked, and nothing changed since.
    Saved,
    /// It failed, was not started, or the area changed while it ran.
    Failed,
}

/// The run the header shows: what runs and how far it is.
#[derive(Debug, Clone, PartialEq)]
pub struct RunBadge {
    /// One line, already in the language of the window: "run-4 · 1,240/2,000".
    pub text: String,
    /// Only how far it is, such as "1,240/2,000": what stays where the line has no room.
    pub short: String,
    /// How far, from 0 to 1, if known.
    pub progress: Option<f32>,
    /// The name of the run as its files have it, where `text` calls it otherwise: it shows when
    /// the badge is pointed at.
    pub technical: Option<String>,
}

/// The run of the open project an area follows, and what closing the project does to it
/// ([`AreaView::run_in_project`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInProject {
    /// What becomes of the run, in the language of the window.
    pub fate: String,
    /// Whether the run computes on another machine, where it goes on.
    pub away: bool,
}

/// What an area gets from the window frame while it works.
pub struct AreaContext<'a> {
    /// Everything outside the window: the core, dialogs, the clock, …
    pub services: &'a Services,
    /// Where every call of the core and every file operation runs.
    pub tasks: &'a TaskRunner,
    /// The texts in the language of the window.
    pub texts: &'a UiTexts,
    /// The state of the window: area, project, dialogs.
    pub state: &'a mut AppState,
    /// The settings that apply (with the overrides of the open project).
    pub settings: &'a EffectiveSettings,
    /// The blocks of the open project, as far as they are read.
    pub blocks: &'a [BlockInfo],
    /// The project folders opened last, the newest first, as the settings keep them.
    pub recent_projects: &'a [String],
    /// The folder new projects go to.
    pub projects_folder: &'a Path,
    /// The key bindings as the settings keep them.
    pub shortcuts: &'a ShortcutSettings,
    /// What the views remember, as the settings keep it.
    pub views: &'a ViewMemory,
    /// The recipe file shown last in a project, by project folder, as the settings keep it.
    pub recipes: &'a BTreeMap<String, String>,
    /// The places of the window this build has built, for the lessons.
    pub built: BuiltPlaces,
    /// The graph file that does not hold the graph as the area Design shows it
    /// ([`AreaView::unsaved_graph`]), if there is one: a run of it would compute another
    /// model than the one on screen.
    pub unsaved_graph: Option<String>,
    /// Whether a newer version takes the place of this one as soon as the window closes. It goes on
    /// with a run of this one only if it computes the same.
    pub update_follows: bool,
    /// How high the rows of the running tasks at the bottom of the window are. They are there for
    /// a moment only, and what is drawn should not move with them.
    pub rows_of_tasks: f32,
    /// Whether what is drawn names the way to freer limits.
    limits_met: Cell<bool>,
    requests: &'a mut Vec<ShellRequest>,
}

impl<'a> AreaContext<'a> {
    /// A context that collects the requests of the area in `requests`, without recent
    /// projects ([`AreaContext::with_recent_projects`] adds them).
    pub fn new(
        services: &'a Services,
        tasks: &'a TaskRunner,
        texts: &'a UiTexts,
        state: &'a mut AppState,
        settings: &'a EffectiveSettings,
        blocks: &'a [BlockInfo],
        requests: &'a mut Vec<ShellRequest>,
    ) -> Self {
        Self {
            services,
            tasks,
            texts,
            state,
            settings,
            blocks,
            recent_projects: &[],
            projects_folder: &services.projects,
            shortcuts: default_shortcuts(),
            views: default_views(),
            recipes: &NO_RECIPES,
            built: BuiltPlaces::standard(),
            unsaved_graph: None,
            update_follows: false,
            rows_of_tasks: 0.0,
            limits_met: Cell::new(false),
            requests,
        }
    }

    /// The same context with the recent project folders `recent`, the newest first.
    #[must_use]
    pub fn with_recent_projects(mut self, recent: &'a [String]) -> Self {
        self.recent_projects = recent;
        self
    }

    /// The same context with new projects going to `folder`.
    #[must_use]
    pub fn with_projects_folder(mut self, folder: &'a Path) -> Self {
        self.projects_folder = folder;
        self
    }

    /// The same context with what the views remember, `views`, as the settings keep it.
    #[must_use]
    pub fn with_views(mut self, views: &'a ViewMemory) -> Self {
        self.views = views;
        self
    }

    /// The same context with the recipe files shown last, `recipes`, as the settings keep them.
    #[must_use]
    pub fn with_recipes(mut self, recipes: &'a BTreeMap<String, String>) -> Self {
        self.recipes = recipes;
        self
    }

    /// The same context with the places `built` that the window has built.
    #[must_use]
    pub fn with_built(mut self, built: BuiltPlaces) -> Self {
        self.built = built;
        self
    }

    /// The same context with `graph` as the graph file that lacks changes on screen.
    #[must_use]
    pub fn with_unsaved_graph(mut self, graph: Option<String>) -> Self {
        self.unsaved_graph = graph;
        self
    }

    /// The same context, where a newer version takes the place of this one as soon as the window
    /// closes if `follows` says so.
    #[must_use]
    pub fn with_update_following(mut self, follows: bool) -> Self {
        self.update_follows = follows;
        self
    }

    /// The same context, where the rows of the running tasks take `height` at the bottom of the
    /// window.
    #[must_use]
    pub fn with_rows_of_tasks(mut self, height: f32) -> Self {
        self.rows_of_tasks = height;
        self
    }

    /// The same context with the key bindings `shortcuts` of the settings.
    #[must_use]
    pub fn with_shortcuts(mut self, shortcuts: &'a ShortcutSettings) -> Self {
        self.shortcuts = shortcuts;
        self
    }

    /// Says that a limit of the project stops the person here and that a freer profile would let
    /// them go on. The window then shows the limits, with the button that changes them, at its
    /// bottom as well, until the person leaves this area.
    pub(crate) fn meet_limits(&self) {
        self.limits_met.set(true);
    }

    /// Whether something drawn with this context called [`meet_limits`](Self::meet_limits).
    pub(crate) fn has_met_limits(&self) -> bool {
        self.limits_met.get()
    }

    /// Asks the window frame for something; it is done after the frame.
    pub fn request(&mut self, request: ShellRequest) {
        self.requests.push(request);
    }

    /// Asks the user whether the run of `question` may use the free profile. The question
    /// waits in line and is shown on its own; the answer reaches
    /// [`AreaView::free_profile_answer`] of `question.area` once, with the number returned
    /// here.
    pub fn ask_free_profile(&mut self, question: FreeProfileQuestion) -> FreeProfileAskId {
        self.ask_about_free_profile(question, None)
    }

    /// As [`ask_free_profile`](Self::ask_free_profile), once for all the runs of `group`. The
    /// area that asked keeps the answer for this group only, and drops it as soon as the group
    /// stops.
    pub fn ask_free_profile_for_group(
        &mut self,
        question: FreeProfileQuestion,
        group: FreeProfileGroup,
    ) -> FreeProfileAskId {
        self.ask_about_free_profile(question, Some(group))
    }

    fn ask_about_free_profile(
        &mut self,
        question: FreeProfileQuestion,
        group: Option<FreeProfileGroup>,
    ) -> FreeProfileAskId {
        let id = FreeProfileAskId::fresh();
        self.request(ShellRequest::AskFreeProfile(Box::new(FreeProfileAsk {
            id,
            question,
            group,
        })));
        id
    }
}

/// No recipe file remembered, for a context made without settings.
static NO_RECIPES: BTreeMap<String, String> = BTreeMap::new();

/// The standard key bindings, for a context made without settings.
fn default_shortcuts() -> &'static ShortcutSettings {
    static DEFAULT: std::sync::OnceLock<ShortcutSettings> = std::sync::OnceLock::new();
    DEFAULT.get_or_init(ShortcutSettings::default)
}

fn default_views() -> &'static ViewMemory {
    static DEFAULT: std::sync::OnceLock<ViewMemory> = std::sync::OnceLock::new();
    DEFAULT.get_or_init(ViewMemory::default)
}

/// Undo and redo of the document an area or window has in front.
pub trait UndoTarget {
    /// Whether there is a step to take back.
    fn can_undo(&self) -> bool;
    /// Whether there is a step to repeat.
    fn can_redo(&self) -> bool;
    /// Takes back one step; `false` if there was none.
    fn undo(&mut self) -> bool;
    /// Repeats one step; `false` if there was none.
    fn redo(&mut self) -> bool;
}

/// One area of the window.
pub trait AreaView {
    /// Which area this is.
    fn area(&self) -> Area;

    /// Whether this view is the area itself, not a placeholder that says the area is not
    /// built yet. The lessons measure themselves against it ([`BuiltPlaces`]): a step in an
    /// area that is not built is shown as a preview and cannot be done there. A placeholder
    /// says `false`.
    fn built(&self) -> bool {
        true
    }

    /// Called once per frame for every area, shown or not, before anything is drawn: the
    /// place to poll background tasks. Must return at once.
    fn update(&mut self, _ctx: &mut AreaContext<'_>) {}

    /// A short status of `pane` for its header, already translated; may be empty.
    fn pane_status(&self, _pane: PaneKind, _texts: &UiTexts) -> String {
        String::new()
    }

    /// Draws the body of `pane` (one of the panes of [`DockLayout::default_for`] of the
    /// area). The header of the pane is drawn by the frame.
    ///
    /// [`DockLayout::default_for`]: easylabs_workbench::DockLayout::default_for
    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>);

    /// Gives the keyboard to the first control of the page, the next time that is drawn. The
    /// window asks for it where the keyboard would be nowhere, as after the first start. Only
    /// asked of the area shown.
    fn take_keyboard(&mut self) {}

    /// Does `action` if it belongs to this area; `false` if the area does not do it (yet).
    fn run_action(&mut self, _action: ActionId, _ctx: &mut AreaContext<'_>) -> bool {
        false
    }

    /// Puts the layer `block` into the open graph where the focus is, as soon as the graph is
    /// read and has its place on screen; a project without a graph gets one. Only asked of the
    /// area Design.
    fn put_into_graph(&mut self, _block: &BlockId, _ctx: &mut AreaContext<'_>) {}

    /// Shows `block` with its state and its source. Only asked of the area Library.
    fn show_block(&mut self, _block: &BlockId, _ctx: &mut AreaContext<'_>) {}

    /// Shows `graph` in place of the open one, which is saved or whose changes the user gave
    /// up. Only asked of the area Design.
    fn show_graph(&mut self, _graph: GraphTarget, _ctx: &mut AreaContext<'_>) {}

    /// Puts the dataset described by the file `data` of the project into the recipe that is
    /// set up, for the next run; `false` if the area cannot (yet). Only asked of the area
    /// Train.
    fn train_with(&mut self, _data: &str, _ctx: &mut AreaContext<'_>) -> bool {
        false
    }

    /// As [`train_with`](Self::train_with), for a dataset that arrives while the person does
    /// something else: the keyboard stays where it is. Only asked of the area Train.
    fn learn_from(&mut self, _data: &str, _ctx: &mut AreaContext<'_>) {}

    /// Starts a run of the recipe as soon as it and the blocks of the project are read, with
    /// every question a start asks. Only asked of the area Train.
    fn train_now(&mut self, _ctx: &mut AreaContext<'_>) {}

    /// Starts a run as soon as the recipe is read, if it trains the graph in the file `graph` of
    /// the project; otherwise the area says that its recipe trains another one. Only asked of the
    /// area Train.
    fn train_graph(&mut self, _graph: &str, _ctx: &mut AreaContext<'_>) {}

    /// Starts `recipe` once with each of `seeds` as soon as the recipe and the blocks of the
    /// project are read, with every question a start asks. Only asked of the area Train.
    fn train_recipe(&mut self, _recipe: Recipe, _seeds: Vec<u64>, _ctx: &mut AreaContext<'_>) {}

    /// Puts the loss, the optimizer or the schedule `block` into the recipe that is set up and
    /// shows it there, or says why no run can use it. Only asked of the area Train.
    fn use_in_training(&mut self, _block: &BlockId, _ctx: &mut AreaContext<'_>) {}

    /// Takes the text in `file`, or in a file the person chooses first, into the project as a
    /// dataset and has the area Train put it into its recipe. Only asked of the area Data, which
    /// need not be on screen.
    fn add_text_to_train(&mut self, _file: Option<PathBuf>, _ctx: &mut AreaContext<'_>) {}

    /// Takes `file` into the project as a dataset, the way a chosen file is taken in. Only asked
    /// of the area Data.
    fn add_data(&mut self, _file: PathBuf, _ctx: &mut AreaContext<'_>) {}

    /// "Open project…" met `folder`, which is no project but an old one or a take-over that
    /// stopped, as `what` says: the area offers to take the old project over. Only asked of
    /// the area Start.
    fn take_over(&mut self, _folder: PathBuf, _what: NoProject, _ctx: &mut AreaContext<'_>) {}

    /// Adds what the area knows to the facts that decide which actions can run.
    fn facts(&self, _facts: &mut ActionFacts) {}

    /// The document of the area for "Undo" and "Redo", if it has one.
    fn history(&mut self) -> Option<&mut dyn UndoTarget> {
        None
    }

    /// Whether the area holds changes that are not saved.
    fn has_unsaved(&self) -> bool {
        false
    }

    /// A number that changes with every change of what the area holds: an edit, an undo, a
    /// result of background work that changes a document, another document. The window
    /// binds the user's answer "drop the changes" to it, together with
    /// [`has_unsaved`](Self::has_unsaved): once either changes, the answer no longer holds
    /// and the window asks again. An area that keeps the default is only followed through
    /// [`has_unsaved`](Self::has_unsaved), so a further change on top of changes it already
    /// held goes unseen.
    fn unsaved_mark(&self) -> u64 {
        0
    }

    /// Saves everything unsaved the area holds, because the window waits to close the
    /// window or the project; `request` names this one save. Returns how it went so far.
    /// An area that saves in the background returns [`SaveState::Running`] and tells the
    /// end through [`save_state`](Self::save_state). Only the result of this save counts:
    /// the window goes on only when every area it asked says [`SaveState::Saved`] for
    /// `request`.
    ///
    /// The default runs [`ActionId::SaveGraph`] and looks once, right after it, whether
    /// something is still unsaved.
    fn save_for_leaving(&mut self, _request: SaveRequest, ctx: &mut AreaContext<'_>) -> SaveState {
        self.run_action(ActionId::SaveGraph, ctx);
        if self.has_unsaved() {
            SaveState::Failed
        } else {
            SaveState::Saved
        }
    }

    /// How the save `request` asked with [`save_for_leaving`](Self::save_for_leaving)
    /// went. The default says [`SaveState::Failed`]: an area that answers
    /// [`SaveState::Running`] must tell the end here.
    fn save_state(&self, _request: SaveRequest) -> SaveState {
        SaveState::Failed
    }

    /// The graph file whose content is not the graph as this area shows it: changes are not
    /// saved, or their save has not ended yet. Only asked of the area Design.
    fn unsaved_graph(&self) -> Option<&str> {
        None
    }

    /// Why what the area shows could not be saved, if a save failed and that still stands.
    /// Only asked of the area Design.
    fn save_failure(&self) -> Option<CoreFailure> {
        None
    }

    /// The save asked for with [`ShellRequest::SaveGraphToStart`] ended: the graph file holds
    /// the graph on screen, or it does not, with the reason if the save has one. Only told to
    /// the area Train.
    fn graph_saved(&mut self, _saved: Result<(), Option<CoreFailure>>, _ctx: &mut AreaContext<'_>) {
    }

    /// Whether the area is saving in the background. The window waits for a save it asked
    /// for through [`save_state`](Self::save_state), not through this.
    fn is_saving(&self) -> bool {
        false
    }

    /// The open project changed (opened, closed or replaced).
    fn project_changed(&mut self, _ctx: &mut AreaContext<'_>) {}

    /// The user approved the open project, which could only be read until now: another
    /// profile and other bounds hold for it. It stays open, with everything the area shows.
    fn project_approved(&mut self, _ctx: &mut AreaContext<'_>) {}

    /// The blocks of the open project were not read, because that failed or the user stopped it.
    /// They come only when somebody asks for them again. Told to the areas Train and Library.
    fn blocks_not_read(&mut self, _ctx: &mut AreaContext<'_>) {}

    /// The graph or recipe file `file` of the open project, relative to its folder, was
    /// written by something else than this area, because the user decided so. An area that
    /// shows it reads it again, unless the user changed what it shows; it then keeps that and
    /// returns the key of the text that says so.
    fn file_replaced(&mut self, _file: &str, _ctx: &mut AreaContext<'_>) -> Option<&'static str> {
        None
    }

    /// Whether the area shows the blocks of the open project right now, so that the window
    /// looks every few seconds whether an editor changed one.
    fn shows_own_blocks(&self) -> bool {
        false
    }

    /// Cancels the background task `task` if this area started it; `true` if it did.
    fn cancel_task(&mut self, _task: TaskId) -> bool {
        false
    }

    /// Draws what the area shows over the window, such as its own questions, whether its
    /// panes are shown or not. Called once per frame for every area, after the panes.
    fn overlay_ui(&mut self, _window: &egui::Context, _ctx: &mut AreaContext<'_>) {}

    /// Whether closing the window now would stop work of the area that goes on or is being
    /// started (a run, a load of the library), and that the user has not agreed to stop. The
    /// window then stays open, whatever else is on screen, and asks through
    /// [`ask_before_closing`].
    ///
    /// [`ask_before_closing`]: Self::ask_before_closing
    fn holds_close(&self) -> bool {
        false
    }

    /// The user wants to close the window, [`holds_close`](Self::holds_close) keeps it open,
    /// and no other question is on screen: the area asks its own question (in
    /// [`overlay_ui`](Self::overlay_ui)) and sends [`ShellRequest::CloseWindow`] once the
    /// window may close.
    fn ask_before_closing(&mut self, _ctx: &mut AreaContext<'_>) {}

    /// The question the area shows itself (in [`overlay_ui`](Self::overlay_ui)), if one is
    /// open. While it is, it counts as a question of the window: no other one opens, and no
    /// shortcut, project or folder passes it.
    fn question(&self) -> Option<RunQuestion> {
        None
    }

    /// The run of the open project that this area follows or is starting, if there is one: it
    /// does not stay with the area when the project closes. The window then asks first.
    fn run_in_project(&self, _texts: &UiTexts) -> Option<RunInProject> {
        None
    }

    /// The user closes the window: a question of the area goes away if it is only about
    /// something new, so that nothing is lost and it does not hold the window.
    fn drop_question(&mut self) {}

    /// The jobs the area asked about before closing and that the user
    /// chose to stop so that the window closes. The window does not ask about them again,
    /// also when the user chose not to wait for their end; any other job it asks about.
    fn jobs_stopped_for_close(&self) -> Vec<JobId> {
        Vec::new()
    }

    /// The user answered a question about the free profile that this area asked with
    /// [`AreaContext::ask_free_profile`]: `reply` carries the number of that question and
    /// the answer for the one run it is about. Only the area that asked hears it, once. A
    /// question that goes away unanswered (the project closes) is answered "no".
    fn free_profile_answer(&mut self, _reply: FreeProfileReply, _ctx: &mut AreaContext<'_>) {}

    /// The project the user chose could not be opened. Returns whether the area explains
    /// `failure` itself; if not, the status bar does. Only asked of the area Start, while it
    /// is in front.
    fn open_failed(&mut self, _failure: &CoreFailure, _ctx: &mut AreaContext<'_>) -> bool {
        false
    }

    /// How the panes of the area share the room right now in the simple arrangement, if not
    /// as [`DockLayout::default_for`] says. It holds the same panes in the same order; one that
    /// has nothing to show may be left out. The expert arrangement belongs to the user and never
    /// follows this.
    fn simple_layout(&self) -> Option<DockLayout> {
        None
    }

    /// Whether the area holds a recipe that a save would write: one with changes, or one that
    /// is in no file yet. Only asked of the area Train.
    fn recipe_to_save(&self) -> bool {
        false
    }

    /// Shows the entry `term` of the glossary; only asked of the area Start, which is brought
    /// to the front first.
    fn show_term(&mut self, _term: &str, _ctx: &mut AreaContext<'_>) {}

    /// Adds `run` to the chosen runs and shows what evaluates it alone on data; only asked of
    /// the area Compare, which is brought to the front first.
    fn evaluate(&mut self, _run: &RunId, _ctx: &mut AreaContext<'_>) {}

    /// The runs `gone` of the open project were deleted: the area forgets them, wherever it
    /// names one, and reads its runs again. None are named if none of those asked for could go, or
    /// if only checkpoints of a run went: what the area shows of the runs may be old then.
    fn runs_removed(&mut self, _gone: &[RunId], _ctx: &mut AreaContext<'_>) {}
}

/// The places of the window a step of a lesson can take place in, and which of them this
/// build has built. It is made from the views the window really has ([`AreaView::built`],
/// [`WindowView::built`](crate::WindowView::built)), never written down a second time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltPlaces {
    /// For every area of [`Area::ALL`], in that order.
    areas: [bool; 6],
    try_out: bool,
}

impl BuiltPlaces {
    /// The places `areas` and the window "Try it" `try_out` have built.
    pub fn of(areas: &Areas, try_out: &dyn crate::WindowView) -> Self {
        let mut built = [false; 6];
        for (slot, area) in built.iter_mut().zip(Area::ALL) {
            *slot = areas.get(area).is_some_and(|view| view.built());
        }
        Self {
            areas: built,
            try_out: try_out.built(),
        }
    }

    /// The places the standard window has built: [`Areas::standard`] and its window "Try
    /// it".
    pub fn standard() -> Self {
        static STANDARD: std::sync::OnceLock<BuiltPlaces> = std::sync::OnceLock::new();
        let try_out = crate::windows::TryOutWindow::default;
        *STANDARD.get_or_init(|| Self::of(&Areas::standard(), &try_out()))
    }

    /// Whether `place` is built. Paper needs nothing of the window.
    pub fn has(&self, place: Place) -> bool {
        let area = match place {
            Place::Start => Area::Start,
            Place::Design => Area::Design,
            Place::Data => Area::Data,
            Place::Train => Area::Train,
            Place::Compare => Area::Compare,
            Place::Library => Area::Library,
            Place::TryOut => return self.try_out,
            Place::Paper => return true,
        };
        Area::ALL
            .iter()
            .position(|known| *known == area)
            .and_then(|index| self.areas.get(index).copied())
            .unwrap_or(false)
    }
}

/// The views of the six areas.
pub struct Areas {
    views: Vec<Box<dyn AreaView>>,
}

impl Areas {
    /// The areas as they are built now.
    pub fn standard() -> Self {
        Self {
            views: vec![
                Box::new(StartArea::new()),
                Box::new(DesignArea::new()),
                Box::new(DataArea::new()),
                Box::new(TrainArea::new()),
                Box::new(CompareArea::new()),
                Box::new(LibraryArea::default()),
            ],
        }
    }

    /// The same with `view` in place of the view of its area.
    #[must_use]
    pub fn with(mut self, view: Box<dyn AreaView>) -> Self {
        let area = view.area();
        self.views.retain(|known| known.area() != area);
        self.views.push(view);
        self
    }

    /// The view of `area`.
    pub fn get_mut(&mut self, area: Area) -> Option<&mut (dyn AreaView + 'static)> {
        self.views
            .iter_mut()
            .find(|view| view.area() == area)
            .map(|view| view.as_mut())
    }

    /// The view of `area`, to read.
    pub fn get(&self, area: Area) -> Option<&(dyn AreaView + 'static)> {
        self.views
            .iter()
            .find(|view| view.area() == area)
            .map(|view| view.as_ref())
    }

    /// Every view.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Box<dyn AreaView>> {
        self.views.iter_mut()
    }

    /// Every view, to read.
    pub fn iter(&self) -> impl Iterator<Item = &Box<dyn AreaView>> {
        self.views.iter()
    }
}

impl std::fmt::Debug for Areas {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let areas: Vec<Area> = self.views.iter().map(|view| view.area()).collect();
        formatter
            .debug_struct("Areas")
            .field("views", &areas)
            .finish()
    }
}

/// The jobs of `core` that train a run now, oldest first. An answer of "Try it" is none. Never
/// waits, so a frame may ask.
pub(crate) fn training_jobs(core: &dyn Core) -> Vec<JobId> {
    core.active_jobs()
        .into_iter()
        .filter(|active| active.kind == JobKind::Run)
        .map(|active| active.job)
        .collect()
}

/// The title of `pane` in the language of `texts`.
pub fn pane_title(pane: PaneKind, texts: &UiTexts) -> String {
    texts.text(&format!("pane.{}", pane.name()))
}

/// The honest empty state of a pane whose area is not built yet: it says so, and what the
/// area will be for.
pub fn not_built_yet(ui: &mut Ui, pane: PaneKind, ctx: &AreaContext<'_>) {
    let texts = ctx.texts;
    let title = texts.format(
        "placeholder.title",
        &[("pane", pane_title(pane, texts).as_str())],
    );
    let hint = format!(
        "{} {}",
        texts.text(&format!("area_hint.{}", pane.area().name())),
        texts.text("placeholder.hint")
    );
    state_view(
        ui,
        ViewState::Empty {
            title: &title,
            hint: &hint,
            action: None,
        },
    );
}
