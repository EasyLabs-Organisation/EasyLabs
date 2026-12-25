//! The area Design: the model as a graph of blocks, seen and changed.
//!
//! Five panes: the block search on the left, the graph with its toolbar in the middle,
//! and the inspector, the source and (for experts) the outline on the right. The area
//! holds one open graph at a time ([`session::Session`]): the document, its history, its
//! geometry and the last check.
//!
//! Nothing waits in a frame. Reading, saving, checking and arranging run as background
//! tasks ([`work::Work`]) on a copy, and their result is taken only while the document is
//! the same document at the same revision. Reading and writing graphs goes through the
//! narrow trait [`GraphStore`]: the program runs with [`CoreGraphStore`], and without a
//! computing core [`NoGraphStore`] says so in the area.

mod block_hints;
mod blocks_pane;
mod canvas_menu;
mod core_store;
mod files;
mod forms;
mod gaps;
mod graph_pane;
mod insert;
mod inspector;
mod keys;
mod look;
mod session;
mod settings_map;
mod signals;
mod source_pane;
mod space_pane;
mod store;
mod widgets;
mod work;

pub use core_store::CoreGraphStore;
pub(crate) use files::shown_graph_name;
pub(crate) use forms::{block_summary, block_title, form_message, param_summary, shared_titles};
pub(crate) use look::{Tone, chip, chip_width};
pub use signals::{DesignEvent, DesignFacts, DesignSignals};
pub use store::{
    GraphStore, LoadedGraph, MemoryGraphStore, NoGraphStore, SaveOver, SavedGraph, StoreCall,
    StoredGraph,
};
pub(crate) use widgets::{ParamRow, param_row};

use super::{AreaContext, AreaView, GraphTarget, SaveRequest, SaveState, ShellRequest, UndoTarget};
use crate::UiTexts;
use crate::saving::{Disk, DocSaves, Status, Taken, WriteEnd, WriteId};
use blocks_pane::BlockSearch;
use canvas_menu::CanvasMenu;
use easylabs_graph_model::{
    Arg as GraphArg, CanvasPoint, EditLabel, EditorCommand, EditorContext, EditorOutcome,
    EditorState, FlowDirection, Focus, Msg as GraphMsg, ProblemRef, RecordedEdit, SavedView,
    ScreenRect,
};
use easylabs_graph_view::{CanvasTexts, LayoutJob};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, Graph, NodeId};
use easylabs_workbench::{
    ActionFacts, ActionId, Area, Arrangement, CoreFailure, DesignView, Diagnosis,
    DiagnosisScheduler, GraphCheck, PaneKind, ProjectInfo, TaskId,
};
use egui::Ui;
use files::Ask;
use gaps::Gap;
use inspector::Inspector;
use keys::{CanvasKeys, canvas_command};
use session::{CheckResult, KnownBlocks, Session};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use work::{Ended, SaveEnded, Work};

/// The graph a project opens first when it has several: the usual main graph.
const MAIN_GRAPH: &str = "graphs/main.json";

/// The key of the text that carries the text of a problem into the canvas.
const PROBLEM_TEXT: &str = "design.problem";

/// What the area shows.
enum Open {
    /// No project is open, or none was looked at yet.
    Nothing,
    /// The project has no graph file.
    NoGraph,
    /// A graph is being read.
    Loading {
        /// Its path in the project.
        path: String,
    },
    /// Reading the graph failed.
    Failed {
        /// Its path in the project.
        path: String,
        /// Why.
        failure: CoreFailure,
    },
    /// A graph is open.
    Ready(Box<Session>),
}

/// A failure of an action of the area, shown as a card until it is dismissed or the action
/// is tried again.
struct ActionFailure {
    /// The key of the title of the card.
    title: &'static str,
    /// What went wrong.
    failure: CoreFailure,
}

/// The view of the area Design.
pub struct DesignArea {
    store: Arc<dyn GraphStore>,
    signals: DesignSignals,
    open: Open,
    /// The folder of the project the area looked at last.
    project: Option<PathBuf>,
    work: Work,
    scheduler: DiagnosisScheduler,
    keys: CanvasKeys,
    canvas_texts: Option<CanvasTexts>,
    search: BlockSearch,
    inspector: Inspector,
    find: graph_pane::Find,
    /// The menu that is open on the canvas.
    menu: Option<CanvasMenu>,
    /// How many such menus were opened.
    menus_opened: u64,
    /// Whether a key or the search asked for that menu: the canvas opens it once it has drawn
    /// the graph and knows where the node stands.
    menu_asked: bool,
    /// What the search asked for before the open graph was ever drawn. It is done once the graph
    /// is, because only then the view has its place.
    command_asked: Option<EditorCommand>,
    /// The layer another area wants in the graph. It goes in once the graph is drawn, for the same
    /// reason.
    block_wanted: Option<BlockId>,
    /// The canvas in the window in the last frame, as the model sees it.
    viewport: ScreenRect,
    /// Where the person moved the view of each graph that was closed since the start, by the
    /// folder of its project and its path. Moving the view is no change that has to be saved.
    views: BTreeMap<(PathBuf, String), SavedView>,
    /// A failure of saving, checking, arranging or making a variant.
    failure: Option<ActionFailure>,
    /// A question about the graph files that waits for an answer.
    ask: Option<Ask>,
    /// The graph the area shows as soon as no earlier write of its file is under way; the one
    /// before it is closed.
    next: Option<GraphTarget>,
    /// Why the file with the places of the nodes of the open graph cannot be used, until
    /// the user has seen it or the file is replaced.
    layout_unusable: Option<CoreFailure>,
    /// A variant that was made and could take the place of the block of a node.
    offer: Option<(NodeId, BlockId)>,
    /// The context of the window, kept from the last frame the graph was drawn in, for
    /// actions that come between frames.
    ui_ctx: Option<egui::Context>,
    /// Which view of the graph the pane shows, and the camera of the view in space.
    space: space_pane::SpaceState,
    /// The state of the graph the user asked to check, until its check ends: only such a
    /// check counts for the lessons, never one the area starts by itself.
    asked_for: Option<easylabs_graph_model::DocStamp>,
    /// The state of the graph the user wants to see a problem of, until its check ends and says
    /// where they are.
    show_after: Option<easylabs_graph_model::DocStamp>,
    /// The state of the graph on screen while no check has answered it, and since when, by the
    /// clock of the window.
    unanswered: Option<(easylabs_graph_model::DocStamp, u64)>,
}

impl std::fmt::Debug for DesignArea {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DesignArea")
            .field("store_available", &self.store.available())
            .field("graph", &self.path())
            .finish_non_exhaustive()
    }
}

impl Default for DesignArea {
    fn default() -> Self {
        Self::new()
    }
}

impl DesignArea {
    /// The area without a store of graphs: it says that graphs come with the computing core.
    pub fn new() -> Self {
        Self::with_store(Arc::new(NoGraphStore))
    }

    /// The area reading and writing graphs through `store`.
    pub fn with_store(store: Arc<dyn GraphStore>) -> Self {
        Self {
            store,
            signals: DesignSignals::default(),
            open: Open::Nothing,
            project: None,
            work: Work::default(),
            scheduler: DiagnosisScheduler::default(),
            keys: CanvasKeys::default(),
            canvas_texts: None,
            search: BlockSearch::default(),
            inspector: Inspector::default(),
            find: graph_pane::Find::default(),
            menu: None,
            menus_opened: 0,
            menu_asked: false,
            command_asked: None,
            block_wanted: None,
            viewport: ScreenRect::from_min_size(
                easylabs_graph_model::ScreenPoint::new(0.0, 0.0),
                easylabs_graph_model::ScreenVec::new(800.0, 600.0),
            ),
            views: BTreeMap::new(),
            failure: None,
            ask: None,
            next: None,
            layout_unusable: None,
            offer: None,
            asked_for: None,
            show_after: None,
            unanswered: None,
            ui_ctx: None,
            space: space_pane::SpaceState::default(),
        }
    }

    /// The same area writing what happens into `signals`, which others can read.
    #[must_use]
    pub fn with_signals(mut self, signals: DesignSignals) -> Self {
        self.signals = signals;
        self
    }

    /// The signals of the area: events and the graph for the lessons.
    pub fn signals(&self) -> DesignSignals {
        self.signals.clone()
    }

    /// Whether a background task of the area runs.
    pub fn is_busy(&self) -> bool {
        self.work.is_busy()
    }

    /// The path of the open graph, if one is open.
    pub fn path(&self) -> Option<&str> {
        match &self.open {
            Open::Ready(session) => Some(&session.path),
            Open::Loading { path } | Open::Failed { path, .. } => Some(path),
            Open::Nothing | Open::NoGraph => None,
        }
    }

    /// The open graph, if one is open.
    pub fn graph(&self) -> Option<&Graph> {
        match &self.open {
            Open::Ready(session) => Some(session.doc.graph()),
            _ => None,
        }
    }

    fn session(&self) -> Option<&Session> {
        match &self.open {
            Open::Ready(session) => Some(session),
            _ => None,
        }
    }

    fn session_mut(&mut self) -> Option<&mut Session> {
        match &mut self.open {
            Open::Ready(session) => Some(session),
            _ => None,
        }
    }

    /// The texts of the canvas in `language`, made once per language.
    fn canvas_texts(&mut self, language: Language) -> Option<&CanvasTexts> {
        if self
            .canvas_texts
            .as_ref()
            .is_none_or(|texts| texts.language() != language)
        {
            self.canvas_texts = CanvasTexts::builtin(language)
                .and_then(|texts| texts.with_source(&format!("\"{PROBLEM_TEXT}\" = \"{{text}}\"")))
                .ok();
            if let Some(session) = self.session_mut()
                && let Some(check) = &mut session.check
            {
                localize(check, language);
            }
        }
        self.canvas_texts.as_ref()
    }

    /// Closes the open graph.
    fn close(&mut self) {
        let had_graph = matches!(self.open, Open::Ready(_));
        self.work.drop_graph_tasks();
        if let Open::Ready(session) = std::mem::replace(&mut self.open, Open::Nothing) {
            if let Some(view) = session.moved_view(self.viewport) {
                let graph = (session.project.folder, session.path);
                self.views.insert(graph, view);
            }
            session.saves.closed();
        }
        self.inspector = Inspector::default();
        self.find = graph_pane::Find::default();
        self.menu = None;
        self.command_asked = None;
        self.block_wanted = None;
        self.failure = None;
        self.ask = None;
        self.next = None;
        self.layout_unusable = None;
        self.offer = None;
        self.scheduler = DiagnosisScheduler::default();
        self.signals.set_graph(None);
        if had_graph {
            self.signals.push(DesignEvent::GraphClosed);
        }
    }

    /// Looks at the project: opens its graph when a project is opened, closes the graph when
    /// the project closes or changes.
    fn follow_project(&mut self, ctx: &mut AreaContext<'_>) {
        let folder = ctx
            .state
            .project
            .as_ref()
            .map(|project| project.info.folder.clone());
        if folder != self.project {
            self.close();
            self.project.clone_from(&folder);
        }
        let Some(project) = ctx.state.project.as_ref() else {
            return;
        };
        if matches!(self.open, Open::Nothing) && self.store.available() {
            let info = project.info.clone();
            match first_graph(&info) {
                // A save of the file still under way ends first; its end wakes the window.
                Some(path) if self.work.saving_file(&info.folder, &path) => {}
                Some(path) => self.load(&info, &path, ctx),
                None => self.open = Open::NoGraph,
            }
        }
    }

    /// Starts reading `path` of `project`.
    fn load(&mut self, project: &ProjectInfo, path: &str, ctx: &AreaContext<'_>) {
        self.work.load(ctx.tasks, &self.store, project, path);
        self.open = Open::Loading {
            path: path.to_owned(),
        };
    }

    /// Opens a new, empty graph that will be saved at `path`.
    fn start_empty_graph(&mut self, path: String, ctx: &mut AreaContext<'_>) {
        let Some(project) = ctx.state.project.as_ref().map(|p| p.info.clone()) else {
            return;
        };
        // The main graph is called as its project, every other one as its file.
        let name = if path == MAIN_GRAPH {
            safe_graph_name(&project.file.name)
        } else {
            safe_graph_name(files::name_of(&path))
        };
        let graph = Graph {
            schema_version: easylabs_ir::SCHEMA_VERSION,
            name,
            nodes: Vec::new(),
            outputs: Vec::new(),
        };
        let mut layout = easylabs_graph_model::GraphLayout::empty();
        layout.flow = settings_map::start_flow(&ctx.settings.canvas);
        self.store.begin_new(&project.folder, &path);
        self.opened(project, path, graph, Some(layout), ctx, true);
    }

    /// Takes a read graph into a session.
    fn opened(
        &mut self,
        project: ProjectInfo,
        path: String,
        graph: Graph,
        layout: Option<easylabs_graph_model::GraphLayout>,
        ctx: &mut AreaContext<'_>,
        new: bool,
    ) {
        let sizing = settings_map::sizing_of(None);
        let left_at = self.views.get(&(project.folder.clone(), path.clone()));
        let left_at = left_at.copied().filter(|_| !new);
        match Session::open(
            project,
            path.clone(),
            graph,
            layout,
            &ctx.settings.canvas,
            &sizing,
            KnownBlocks {
                all: ctx.blocks,
                language: ctx.texts.language(),
            },
        ) {
            Ok(mut session) => {
                if new {
                    // A graph that is not on disk yet is unsaved until a write of it worked.
                    session.history.clear();
                    session.saves = DocSaves::unwritten();
                }
                if left_at.is_some() {
                    session.doc.set_saved_view(left_at);
                }
                let now = ctx.services.clock.now_ms();
                self.scheduler = DiagnosisScheduler::default();
                self.scheduler.on_edit(session.doc.revision(), now);
                self.signals.set_graph(Some(session.snapshot()));
                self.signals
                    .push(DesignEvent::GraphOpened { path: path.clone() });
                let name = look::safe(&session.doc.graph().name);
                let text = ctx
                    .texts
                    .format("design.announce.opened", &[("name", &name)]);
                ctx.request(ShellRequest::Announce(text));
                self.open = Open::Ready(Box::new(session));
            }
            Err(error) => {
                let failure = CoreFailure::other(error.code(), error.to_string());
                self.open = Open::Failed { path, failure };
            }
        }
    }

    /// Looks at the ended background tasks.
    fn poll(&mut self, ctx: &mut AreaContext<'_>) {
        if let Some((folder, path, result)) = self.work.poll_load() {
            let same_project = ctx
                .state
                .project
                .as_ref()
                .is_some_and(|project| project.info.folder == folder);
            let waiting = matches!(&self.open, Open::Loading { path: wanted } if *wanted == path);
            if same_project && waiting {
                match result {
                    Ok(loaded) => {
                        let project = ctx
                            .state
                            .project
                            .as_ref()
                            .map(|session| session.info.clone());
                        if let Some(project) = project {
                            let StoredGraph { graph, layout } = loaded.stored;
                            self.opened(project, path, graph, layout, ctx, false);
                            self.layout_unusable = loaded.layout_failure;
                        }
                    }
                    Err(failure) => self.open = Open::Failed { path, failure },
                }
            }
        }
        // Every save that ended; the document sorts out what is on disk.
        for ended in self.work.poll_saves() {
            self.save_ended(ended, ctx);
        }
        match self.work.poll_check() {
            Some(Ended::Done(stamp, check)) => self.checked(stamp, check, ctx),
            Some(Ended::Failed(stamp, failure))
                if self.session().is_some_and(|s| s.doc.stamp() == stamp) =>
            {
                self.failure = Some(ActionFailure {
                    title: "design.failure.check",
                    failure,
                });
            }
            Some(Ended::Failed(..)) | None => {}
        }
        match self.work.poll_arrange() {
            Some(Ended::Done(stamp, prepared)) => self.arranged(stamp, prepared, ctx),
            Some(Ended::Failed(_, failure)) => {
                self.failure = Some(ActionFailure {
                    title: "design.failure.arrange",
                    failure,
                });
            }
            None => {}
        }
        if let Some((node, block, result)) = self.work.poll_variant() {
            match result {
                Ok(variant) => {
                    // It is offered to the node it was made for, whichever is chosen by now.
                    let runs_it = self
                        .session()
                        .and_then(|session| session.doc.node(&node))
                        .is_some_and(|found| found.block == block);
                    if runs_it {
                        self.offer = Some((node, variant.block.clone()));
                    }
                    let text = ctx.texts.format(
                        "design.announce.variant_made",
                        &[("block", &look::safe(variant.block.as_str()))],
                    );
                    ctx.request(ShellRequest::Announce(text));
                    ctx.request(ShellRequest::ReadBlocksAgain);
                }
                Err(failure) => {
                    self.failure = Some(ActionFailure {
                        title: "design.failure.variant",
                        failure,
                    });
                }
            }
        }
        if let Some((node, block, result)) = self.work.poll_discard() {
            match result {
                Ok(()) => {
                    let text = ctx.texts.format(
                        "design.announce.variant_discarded",
                        &[("block", &look::safe(block.as_str()))],
                    );
                    ctx.request(ShellRequest::Announce(text));
                    ctx.request(ShellRequest::ReadBlocksAgain);
                }
                Err(failure) => {
                    // The variant is still there and can still be used.
                    self.offer.get_or_insert((node, block));
                    self.failure = Some(ActionFailure {
                        title: "design.failure.variant_discard",
                        failure,
                    });
                }
            }
        }
        if let Some(Err(failure)) = self.work.poll_editor() {
            self.failure = Some(ActionFailure {
                title: "design.failure.editor",
                failure,
            });
        }
    }

    /// A save ended. Only a write under way of the open document counts for it (the
    /// document knows its writes by their numbers); the end of any other write changes
    /// nothing here.
    fn save_ended(&mut self, ended: SaveEnded, ctx: &mut AreaContext<'_>) {
        let Some(session) = self.session_mut() else {
            return;
        };
        if session.doc.id() != ended.stamp.doc {
            return;
        }
        let Taken::Ours { end, .. } = session.saves.ended(ended.write, ended.end) else {
            return;
        };
        // The history follows what the disk holds, for whoever asks it.
        if let Disk::Holds(point) = session.saves.disk() {
            session.history.mark_saved_at(point);
        }
        let path = session.path.clone();
        let saved = ended.saved.unwrap_or_default();
        if end == WriteEnd::Wrote || saved.layout_failure.is_some() {
            // The graph is on disk, whatever became of the places of its nodes.
            Self::note_file(&path, ctx);
            self.signals.push(DesignEvent::GraphSaved { path });
        }
        if let Some(failure) = saved.layout_failure {
            ctx.request(ShellRequest::Announce(
                ctx.texts.text("design.announce.places_not_saved"),
            ));
            self.failure = Some(ActionFailure {
                title: "design.failure.places",
                failure,
            });
            return;
        }
        match end {
            WriteEnd::Wrote => {
                self.failure = self.failure.take().filter(|shown| {
                    !matches!(shown.title, "design.failure.save" | "design.failure.places")
                });
                self.layout_unusable = None;
                let text = match &saved.set_aside {
                    Some(file) => ctx
                        .texts
                        .format("design.announce.saved_kept", &[("file", &look::safe(file))]),
                    None => ctx.texts.text("design.announce.saved"),
                };
                ctx.request(ShellRequest::Announce(text));
            }
            WriteEnd::Failed => {
                ctx.request(ShellRequest::Announce(
                    ctx.texts.text("design.announce.save_failed"),
                ));
                if let Some(failure) = ended.failure {
                    self.failure = Some(ActionFailure {
                        title: "design.failure.save",
                        failure,
                    });
                }
            }
            WriteEnd::Lost => match ended.failure {
                // Someone else changed the file: the user says what becomes of it.
                Some(failure) => {
                    ctx.request(ShellRequest::Announce(
                        ctx.texts.text("design.announce.changed_outside"),
                    ));
                    self.ask = Some(Ask::Changed(failure));
                }
                // Nothing else says so, and it holds until the graph is saved again.
                None => ctx.request(ShellRequest::Notice(
                    ctx.texts.text("design.announce.save_lost"),
                )),
            },
        }
    }

    /// A check of `stamp` ended with `check`.
    fn checked(
        &mut self,
        stamp: easylabs_graph_model::DocStamp,
        mut check: GraphCheck,
        ctx: &mut AreaContext<'_>,
    ) {
        let language = ctx.texts.language();
        let asked = self.asked_for == Some(stamp);
        let Some(session) = self.session_mut() else {
            return;
        };
        // A check of another document, or of an earlier state, is not taken.
        if session.doc.stamp() != stamp {
            return;
        }
        let order: Vec<NodeId> = session
            .doc
            .graph()
            .nodes
            .iter()
            .map(|n| n.id.clone())
            .collect();
        let (mut annotations, mut problems) = Diagnosis::from_check_in(&check, stamp, &order);
        // A check that found nothing is right about that: without an output the model cannot be
        // trained yet, but nothing is wrong with it.
        if !problems.is_empty() {
            check.problems.extend(gaps::unnamed(&problems, session));
            (annotations, problems) = Diagnosis::from_check_in(&check, stamp, &order);
        }
        let count = problems.len();
        let gives_out = session.has_output();
        let gaps = problems
            .iter()
            .map(|problem| Gap::of(problem, session))
            .collect();
        let mut result = CheckResult {
            annotations,
            problems,
            gaps,
            node_parameters: check.node_parameters,
            parameter_count: check.parameter_count,
        };
        localize(&mut result, language);
        session.check = Some(result);
        // An earlier check that broke off is made up for.
        self.failure = self
            .failure
            .take()
            .filter(|shown| shown.title != "design.failure.check");
        self.signals.set_check(Some(count == 0));
        if asked {
            self.asked_for = None;
            self.signals.asked_check_ended(count == 0);
        }
        self.signals.push(DesignEvent::CheckFinished {
            passed: count == 0,
            problems: count,
        });
        let text = if count == 0 && gives_out {
            ctx.texts.text("design.announce.check_clean")
        } else if count == 0 {
            ctx.texts.text("design.announce.check_no_output")
        } else {
            ctx.texts.format(
                "design.announce.check_problems",
                &[("count", &count.to_string())],
            )
        };
        ctx.request(ShellRequest::Announce(text));
        if self.show_after == Some(stamp) {
            self.show_after = None;
            if count > 0
                && let Some(ui_ctx) = self.ui_ctx.clone()
            {
                self.next_problem(&ui_ctx, ctx);
            }
        }
    }

    /// An arrangement for `stamp` ended.
    fn arranged(
        &mut self,
        stamp: easylabs_graph_model::DocStamp,
        prepared: easylabs_graph_view::PreparedLayout,
        ctx: &mut AreaContext<'_>,
    ) {
        let Some(session) = self.session_mut() else {
            return;
        };
        if session.doc.stamp() != stamp {
            return;
        }
        let Some(installed) = prepared.install(&mut session.doc, &mut session.cache) else {
            return;
        };
        session.history.record(installed.step);
        session.after_change();
        session.place_anew();
        let replaced = installed.replaced;
        // The replaced document is freed away from the frame.
        let _ = ctx.tasks.spawn(
            easylabs_workbench::Msg::new("task.design_free"),
            false,
            move |_| {
                drop(replaced);
                Ok(())
            },
        );
        let revision = session.doc.revision();
        self.scheduler
            .on_edit(revision, ctx.services.clock.now_ms());
        ctx.request(ShellRequest::Announce(
            ctx.texts.text("design.announce.arranged"),
        ));
    }

    /// Starts a check now if one is due.
    fn check_when_due(&mut self, ctx: &mut AreaContext<'_>, now_asked: bool) {
        let now = ctx.services.clock.now_ms();
        if self.session().is_none() {
            return;
        }
        if let Some(left) = self.scheduler.wait_ms(now).filter(|left| *left > 0) {
            // Nothing else wakes the window when the quiet moment after an edit is over.
            ctx.request(ShellRequest::WakeAfter(Duration::from_millis(left)));
        }
        let due = now_asked || self.scheduler.due(now).is_some();
        let Some(session) = self.session() else {
            return;
        };
        let stamp = session.doc.stamp();
        let running_for_now = self
            .work
            .checking
            .as_ref()
            .is_some_and(|checking| checking.stamp == stamp);
        if !due || running_for_now || session.current_check().is_some() && !now_asked {
            return;
        }
        let graph = session.doc.graph().clone();
        let project = session.project.clone();
        self.work
            .check(ctx.tasks, &ctx.services.core, &project, graph, stamp);
    }

    /// Checks the graph because the user asked for it: only such a check counts for the
    /// lessons. `false` without an open graph.
    fn check_now(&mut self, ctx: &mut AreaContext<'_>) -> bool {
        let Some(session) = self.session() else {
            return false;
        };
        // The check that ends for this state is the user's, also one already running for it.
        self.asked_for = Some(session.doc.stamp());
        self.check_when_due(ctx, true);
        true
    }

    /// Gives the search for blocks the keyboard; the next block goes to `at` if given.
    fn search_blocks(&mut self, at: Option<CanvasPoint>, ctx: &mut AreaContext<'_>) {
        self.search.open_for(at);
        ctx.request(ShellRequest::ShowPane(PaneKind::BlockSearch));
    }

    /// Commits `entry` and does what follows a change.
    fn commit(&mut self, entry: RecordedEdit, ctx: &mut AreaContext<'_>) -> bool {
        let label = entry.label.clone();
        let now = ctx.services.clock.now_ms();
        let Some(session) = self.session_mut() else {
            return false;
        };
        if let Err(error) = session.commit(entry) {
            let presented = easylabs_workbench::present_edit_error(&error);
            let shown = look::render(&presented, ctx.texts.language());
            ctx.request(ShellRequest::Announce(shown.what));
            return false;
        }
        let revision = session.doc.revision();
        self.scheduler.on_edit(revision, now);
        if let EditLabel::AddNode { block } = label {
            self.signals.push(DesignEvent::BlockInserted { block });
        }
        true
    }

    /// Does what an outcome of the editor asks: commit its edit, say its words, follow its
    /// request.
    fn take_outcome(
        &mut self,
        outcome: EditorOutcome,
        ui_ctx: &egui::Context,
        ctx: &mut AreaContext<'_>,
    ) {
        if let Some(entry) = outcome.edit {
            self.commit(entry, ctx);
        }
        if let Some(texts) = self.canvas_texts(ctx.texts.language()).cloned() {
            for message in &outcome.announce {
                ctx.request(ShellRequest::Announce(texts.render(message)));
            }
        }
        if let Some(request) = outcome.request {
            self.follow_request(request, ui_ctx, ctx);
        }
    }

    /// Gives `act` the editing session of the open graph and what it has to know of the
    /// graph; nothing happens without an open graph.
    fn with_editor<R>(
        &mut self,
        ctx: &AreaContext<'_>,
        act: impl FnOnce(&mut EditorState, &EditorContext<'_>) -> R,
    ) -> Option<R> {
        let project = ctx.state.project.as_ref()?;
        let limits = project.info.limits.graph;
        let viewport = self.viewport;
        let Session {
            doc,
            catalog,
            cache,
            config,
            state,
            check,
            ..
        } = self.session_mut()?;
        let annotations = check
            .as_ref()
            .filter(|found| found.annotations.is_current(doc))
            .map(|found| &found.annotations);
        let context = EditorContext {
            doc,
            catalog,
            cache,
            config,
            limits: &limits,
            annotations,
            viewport,
        };
        Some(act(state, &context))
    }

    /// Runs a command of the editor that did not come through the canvas.
    fn run_command(
        &mut self,
        command: EditorCommand,
        ui_ctx: &egui::Context,
        ctx: &mut AreaContext<'_>,
    ) {
        let outcome = self.with_editor(ctx, |state, context| {
            easylabs_graph_view::handle_command(state, context, context.doc.flow(), command)
        });
        if let Some(outcome) = outcome {
            self.take_outcome(outcome, ui_ctx, ctx);
        }
    }

    /// Follows a request of the canvas or of a command.
    fn follow_request(
        &mut self,
        request: easylabs_graph_model::CanvasRequest,
        ui_ctx: &egui::Context,
        ctx: &mut AreaContext<'_>,
    ) {
        use easylabs_graph_model::CanvasRequest as R;
        match request {
            R::OpenInspector(node) => {
                if let Some(session) = self.session_mut() {
                    session.inspected = Some(node);
                }
                self.inspector.focus_first = true;
                ctx.request(ShellRequest::ShowPane(PaneKind::Inspector));
            }
            R::AddNodeAt(at) => self.search_blocks(Some(at), ctx),
            R::Rename(node) => {
                if let Some(session) = self.session_mut() {
                    session.inspected = Some(node);
                }
                self.inspector.rename = true;
                ctx.request(ShellRequest::ShowPane(PaneKind::Inspector));
            }
            R::ShowProblem(problem) => self.show_problem(&problem, ctx),
            R::CopyText(text) => ui_ctx.copy_text(text),
            R::ContextMenu { at, target } => self.open_canvas_menu(target, at, ui_ctx),
        }
    }

    /// Shows `problem` in the inspector and says what it is.
    fn show_problem(&mut self, problem: &ProblemRef, ctx: &mut AreaContext<'_>) {
        let Some(session) = self.session_mut() else {
            return;
        };
        let found = session.check.as_ref();
        let found = found.and_then(|check| check.problems.get(problem.index));
        match found.and_then(|found| found.place.node()).cloned() {
            Some(node) => session.inspected = Some(node),
            // It stands in the list of the whole graph.
            None => session.show_overview(),
        }
        if let Some(texts) = &self.canvas_texts {
            ctx.request(ShellRequest::Announce(texts.render(&problem.what)));
        }
    }

    /// Inserts a node of `block` at `at` (or where new nodes go), wired to what the person works
    /// on and with values that work, as one step ([`insert`]).
    fn insert_block(
        &mut self,
        block: &BlockId,
        at: Option<CanvasPoint>,
        ctx: &mut AreaContext<'_>,
    ) -> bool {
        let Some(limits) = ctx
            .state
            .project
            .as_ref()
            .map(|project| project.info.limits.graph)
        else {
            return false;
        };
        let viewport = self.viewport;
        let Some(session) = self.session() else {
            return false;
        };
        let insert::Insertion { edit, node, source } =
            match insert::plan(session, block, at, viewport, &limits) {
                Ok(planned) => planned,
                Err(error) => {
                    self.search.refused = Some(error);
                    return false;
                }
            };
        let title = session.blocks.get(block).map_or_else(
            || look::safe(block.as_str()),
            |info| forms::block_title(info, ctx.texts.language()),
        );
        let text = match source.map(|source| session.title_of(&source)) {
            Some(source) => ctx.texts.format(
                "design.announce.inserted_connected",
                &[("block", &title), ("source", &source)],
            ),
            None => ctx
                .texts
                .format("design.announce.inserted", &[("block", &title)]),
        };
        let entry = RecordedEdit {
            edit,
            label: EditLabel::AddNode {
                block: block.clone(),
            },
            merge: None,
        };
        if !self.commit(entry, ctx) {
            return false;
        }
        self.search.refused = None;
        // Chosen as by a click on it, and so in sight wherever it was put.
        let chosen = Focus::Node(node.clone());
        self.with_editor(ctx, |state, context| state.choose(context, chosen));
        if let Some(session) = self.session_mut() {
            session.inspected = Some(node);
        }
        ctx.request(ShellRequest::Announce(text));
        true
    }

    /// Begins a graph for the layer that is wanted where the project has none. Where the graph
    /// cannot be read the area says why, and the wish is over.
    fn make_room_for_wanted(&mut self, ctx: &mut AreaContext<'_>) {
        if self.block_wanted.is_none() {
            return;
        }
        match self.open {
            Open::NoGraph => self.start_empty_graph(MAIN_GRAPH.to_owned(), ctx),
            Open::Failed { .. } => self.block_wanted = None,
            Open::Nothing | Open::Loading { .. } | Open::Ready(_) => {}
        }
    }

    /// Saves the open graph in the background.
    fn save(&mut self, ctx: &mut AreaContext<'_>) -> bool {
        self.start_write(SaveOver::Own, ctx).is_some()
    }

    /// Saves the open graph over a file someone else changed, because the user said so.
    fn replace_file(&mut self, ctx: &mut AreaContext<'_>) {
        self.start_write(SaveOver::Anything, ctx);
    }

    /// Starts a write of the open graph as it is shown, replacing what `over` allows, and
    /// gives its number.
    fn start_write(&mut self, over: SaveOver, ctx: &mut AreaContext<'_>) -> Option<WriteId> {
        if !self.store.available() {
            return None;
        }
        let viewport = self.viewport;
        let session = self.session_mut()?;
        // The view goes along, so that the graph opens where the person left it.
        let view = session.view_to_save(viewport);
        session.doc.set_saved_view(view);
        let graph = session.doc.graph().clone();
        let layout = session.doc.layout().clone();
        let stamp = session.doc.stamp();
        // What is written is this state; a step merged after it is a new state.
        session.history.seal();
        let write = WriteId::fresh();
        session.saves.started(write, session.history.point());
        let project = session.project.clone();
        let path = session.path.clone();
        self.work.save(
            ctx.tasks,
            &self.store,
            &project,
            &path,
            graph,
            layout,
            over,
            stamp,
            write,
        );
        Some(write)
    }

    /// Arranges the nodes, or switches the flow direction when `flow` is given, in the
    /// background. The direction the graph has already changes nothing.
    fn arrange(&mut self, flow: Option<FlowDirection>, ctx: &AreaContext<'_>) {
        let Some(session) = self.session() else {
            return;
        };
        if flow == Some(session.doc.flow()) {
            return;
        }
        let job = match flow {
            Some(flow) => LayoutJob::switch_flow(
                &session.doc,
                &session.catalog,
                &session.config,
                &session.cache,
                flow,
            ),
            None => LayoutJob::arrange(
                &session.doc,
                &session.catalog,
                &session.config,
                &session.cache,
                session.doc.flow(),
            ),
        };
        let stamp = session.doc.stamp();
        self.work.arrange(ctx.tasks, job, stamp);
    }

    /// Makes a variant of the block of the inspected node.
    fn make_variant(&mut self, ctx: &AreaContext<'_>) {
        let Some(session) = self.session() else {
            return;
        };
        let Some((node, block)) = session
            .inspected
            .as_ref()
            .and_then(|node| session.doc.node(node))
            .map(|node| (node.id.clone(), node.block.clone()))
        else {
            return;
        };
        let project = session.project.clone();
        self.failure = None;
        self.work
            .make_variant(ctx.tasks, &self.store, &project, node, block);
    }

    /// Takes the variant `block`, offered for `node`, out of the project again, in the
    /// background.
    fn discard_variant(&mut self, node: NodeId, block: BlockId, ctx: &AreaContext<'_>) {
        let Some(project) = self.session().map(|session| session.project.clone()) else {
            return;
        };
        self.failure = None;
        self.offer = None;
        self.work
            .discard_variant(ctx.tasks, &self.store, &project, node, block);
    }

    /// Keeps the state of the window in step with the open graph.
    fn tell_window(&mut self, ctx: &mut AreaContext<'_>) {
        let (graph, unsaved) = match &self.open {
            Open::Ready(session) => (Some(session.path.clone()), session.is_unsaved()),
            _ => (None, false),
        };
        if let Some(project) = ctx.state.project.as_mut() {
            project.graph = graph;
            project.unsaved = unsaved;
        }
    }

    /// Keeps the lessons' view of the graph up to date; not during a drag, which changes
    /// the graph in every frame.
    fn tell_lessons(&mut self) {
        let Some(session) = self.session_mut() else {
            return;
        };
        if session.state.gesture != easylabs_graph_model::Gesture::Idle {
            return;
        }
        let graph = session.snapshot();
        self.signals.set_graph(Some(graph));
    }
}

/// Puts the texts of the problems of `check` into its annotations in `language`, so that
/// the canvas draws them as the inspector does. What a node lacks is said there in a few words,
/// which fit into the node.
fn localize(check: &mut CheckResult, language: Language) {
    let texts: Vec<GraphMsg> = check
        .problems
        .iter()
        .zip(&check.gaps)
        .map(|(problem, gap)| {
            let short = gap.as_ref().and_then(Gap::in_short);
            short.unwrap_or_else(|| {
                let text = look::render(&problem.presentation, language).what;
                GraphMsg::new(PROBLEM_TEXT).with("text", GraphArg::Text(text))
            })
        })
        .collect();
    let rewrite = |reference: &mut ProblemRef| {
        if let Some(text) = texts.get(reference.index) {
            reference.what = text.clone();
        }
    };
    let annotations = &mut check.annotations;
    annotations
        .node_problems
        .values_mut()
        .flatten()
        .for_each(rewrite);
    annotations
        .port_problems
        .values_mut()
        .flatten()
        .for_each(rewrite);
    annotations.graph_problems.iter_mut().for_each(rewrite);
}

/// The graph a project opens first: the main graph if it has one, else the first.
fn first_graph(project: &ProjectInfo) -> Option<String> {
    if project.graphs.iter().any(|path| path == MAIN_GRAPH) {
        return Some(MAIN_GRAPH.to_owned());
    }
    project.graphs.first().cloned()
}

/// A name for a new graph from the name of its project: letters, digits and `_` only.
fn safe_graph_name(project: &str) -> String {
    let name: String = project
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_matches('_');
    if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        "model".to_owned()
    } else {
        name.chars().take(48).collect()
    }
}

impl UndoTarget for DesignArea {
    fn can_undo(&self) -> bool {
        self.session().is_some_and(|s| s.history.can_undo())
    }

    fn can_redo(&self) -> bool {
        self.session().is_some_and(|s| s.history.can_redo())
    }

    fn undo(&mut self) -> bool {
        let done = self.session_mut().is_some_and(Session::undo);
        if done {
            self.after_history_step();
        }
        done
    }

    fn redo(&mut self) -> bool {
        let done = self.session_mut().is_some_and(Session::redo);
        if done {
            self.after_history_step();
        }
        done
    }
}

impl DesignArea {
    /// After undo or redo: the graph changed, so a check is due again.
    fn after_history_step(&mut self) {
        let Some(session) = self.session() else {
            return;
        };
        let revision = session.doc.revision();
        // The clock is not at hand here; the next update looks at the scheduler with the
        // clock, and an edit at time 0 is due at once.
        self.scheduler.on_edit(revision, 0);
    }
}

impl AreaView for DesignArea {
    fn area(&self) -> Area {
        Area::Design
    }

    /// Built only where graphs can be read and written: without the computing core the
    /// area says graphs cannot be opened yet, and the lessons treat it as a preview.
    fn built(&self) -> bool {
        self.store.available()
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        self.keys.follow(ctx.shortcuts);
        self.space.load(ctx.views);
        self.follow_project(ctx);
        self.poll(ctx);
        self.follow_next(ctx);
        self.make_room_for_wanted(ctx);
        if let Open::Ready(session) = &mut self.open {
            let blocks = KnownBlocks {
                all: ctx.blocks,
                language: ctx.texts.language(),
            };
            if session.follow_blocks(blocks) {
                // A check under way was begun with the blocks as they were.
                if let Some(old) = self.work.checking.take() {
                    old.task.cancel();
                }
                let now = ctx.services.clock.now_ms();
                self.scheduler.on_edit(session.doc.revision(), now);
            }
        }
        self.check_when_due(ctx, false);
        self.tell_window(ctx);
        self.tell_lessons();
    }

    fn pane_status(&self, pane: PaneKind, texts: &UiTexts) -> String {
        let Some(session) = self.session() else {
            return String::new();
        };
        match pane {
            PaneKind::Graph => {
                // Which graph is meant is clear: the list of the graphs shows it, and without
                // the list there is only one.
                let key = match session.status() {
                    Status::Unsaved => "design.status.unsaved",
                    Status::Saving => "design.status.saving",
                    Status::Saved => return String::new(),
                };
                texts.text(key)
            }
            PaneKind::BlockSearch => self.search.status(session),
            _ => String::new(),
        }
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        match pane {
            PaneKind::Graph => self.graph_ui(ui, ctx),
            PaneKind::BlockSearch => self.blocks_ui(ui, ctx),
            PaneKind::Inspector => self.inspector_ui(ui, ctx),
            PaneKind::Source => self.source_ui(ui, ctx),
            PaneKind::Outline => self.outline_ui(ui, ctx),
            _ => {}
        }
    }

    fn run_action(&mut self, action: ActionId, ctx: &mut AreaContext<'_>) -> bool {
        match action {
            ActionId::SaveGraph => self.save(ctx),
            ActionId::CheckGraph => self.check_now(ctx),
            ActionId::CreateVariant => {
                self.make_variant(ctx);
                true
            }
            ActionId::OpenInExternalEditor => self.open_source(ctx),
            ActionId::AddNode => {
                self.search_blocks(None, ctx);
                true
            }
            ActionId::OpenCanvasMenu => {
                // The menu stands on the canvas, so the canvas is shown.
                if let Some(ui_ctx) = self.ui_ctx.clone() {
                    self.switch_view(DesignView::Flat, &ui_ctx, ctx);
                }
                self.menu_asked = self.session().is_some();
                self.menu_asked
            }
            ActionId::Arrange => {
                self.arrange(None, ctx);
                true
            }
            ActionId::FlowAcross => {
                self.arrange(Some(FlowDirection::LeftToRight), ctx);
                true
            }
            ActionId::FlowDown => {
                self.arrange(Some(FlowDirection::TopToBottom), ctx);
                true
            }
            ActionId::GroupSelection => {
                self.group_selection(ctx);
                true
            }
            other => {
                let Some(command) = canvas_command(other) else {
                    return false;
                };
                let in_space = self.space.view == DesignView::Space;
                let placed = self.session().is_some_and(Session::is_placed);
                match self.ui_ctx.clone().filter(|_| in_space || placed) {
                    Some(ui_ctx) => self.run_command(command, &ui_ctx, ctx),
                    None => self.command_asked = Some(command),
                }
                true
            }
        }
    }

    fn put_into_graph(&mut self, block: &BlockId, ctx: &mut AreaContext<'_>) {
        self.block_wanted = Some(block.clone());
        ctx.request(ShellRequest::ShowPane(PaneKind::Graph));
        ctx.request(ShellRequest::WakeAfter(Duration::ZERO));
    }

    fn facts(&self, facts: &mut ActionFacts) {
        let Some(session) = self.session() else {
            return;
        };
        facts.nodes = session.doc.graph().nodes.len();
        facts.selected_nodes = session.state.selection.len();
        facts.flows_across = session.doc.flow() == FlowDirection::LeftToRight;
        facts.flows_down = session.doc.flow() == FlowDirection::TopToBottom;
        facts.in_space = self.space.view == DesignView::Space;
        facts.arranging = self.work.arranging.is_some();
        facts.focused_node = session.state.focus.node().is_some();
        facts.focused_item = session.state.focus != easylabs_graph_model::Focus::None;
        facts.problems = session
            .current_check()
            .map_or(0, |check| check.problems.len());
        facts.block_chosen = session.inspected.is_some();
        facts.editable_source = self.has_own_source();
    }

    fn history(&mut self) -> Option<&mut dyn UndoTarget> {
        if self.session().is_some() {
            Some(self)
        } else {
            None
        }
    }

    fn show_graph(&mut self, graph: GraphTarget, ctx: &mut AreaContext<'_>) {
        self.show(graph, ctx);
    }

    /// The graph shown is read again if its file was replaced. With changes that are not
    /// saved it stays: saving it then asks which of the two is to stay, as for every file
    /// that was changed elsewhere.
    fn file_replaced(&mut self, file: &str, ctx: &mut AreaContext<'_>) -> Option<&'static str> {
        let read_again = match &self.open {
            Open::Ready(session) if session.path == file => {
                if session.status() != Status::Saved {
                    return Some("agents.graph_kept");
                }
                true
            }
            Open::Loading { path } | Open::Failed { path, .. } => path == file,
            Open::NoGraph => ctx
                .state
                .project
                .as_ref()
                .is_some_and(|project| project.info.graphs.iter().any(|path| path == file)),
            Open::Ready(_) | Open::Nothing => false,
        };
        if read_again {
            ctx.request(ShellRequest::ShowGraph(GraphTarget::Open(file.to_owned())));
        }
        None
    }

    fn has_unsaved(&self) -> bool {
        self.session().is_some_and(Session::is_unsaved)
    }

    fn unsaved_mark(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        // Document and revision: every change of the graph, and another graph, change it.
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.session()
            .map(|session| session.doc.stamp())
            .hash(&mut hasher);
        hasher.finish()
    }

    fn save_for_leaving(&mut self, request: SaveRequest, ctx: &mut AreaContext<'_>) -> SaveState {
        if self
            .session()
            .is_none_or(|session| session.status() == Status::Saved)
        {
            return SaveState::Saved;
        }
        // Always a write of its own, also while other writes are under way: only its own
        // end can tell that the document as shown was written.
        let Some(write) = self.start_write(SaveOver::Own, ctx) else {
            return SaveState::Failed;
        };
        let Some(session) = self.session_mut() else {
            return SaveState::Failed;
        };
        session.saves.for_leaving(request, write);
        session.saves.leave_state(request, session.history.point())
    }

    fn save_state(&self, request: SaveRequest) -> SaveState {
        self.session().map_or(SaveState::Failed, |session| {
            session.saves.leave_state(request, session.history.point())
        })
    }

    fn unsaved_graph(&self) -> Option<&str> {
        self.session()
            .filter(|session| session.status() != Status::Saved)
            .map(|session| session.path.as_str())
    }

    fn save_failure(&self) -> Option<CoreFailure> {
        if let Some(Ask::Changed(failure)) = &self.ask {
            return Some(failure.clone());
        }
        self.failure
            .as_ref()
            .filter(|shown| matches!(shown.title, "design.failure.save" | "design.failure.places"))
            .map(|shown| shown.failure.clone())
    }

    fn is_saving(&self) -> bool {
        !self.work.saving.is_empty()
    }

    fn project_changed(&mut self, ctx: &mut AreaContext<'_>) {
        self.follow_project(ctx);
    }

    /// The open graph stays; from now on the bounds of the profile in effect hold for it.
    fn project_approved(&mut self, ctx: &mut AreaContext<'_>) {
        if let Open::Ready(session) = &mut self.open
            && let Some(project) = ctx.state.project.as_ref()
        {
            session.project.clone_from(&project.info);
        }
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        self.work.cancel(task)
    }
}

/// Whether the expert arrangement is in force.
fn expert(ctx: &AreaContext<'_>) -> bool {
    ctx.settings.workspace.arrangement == Arrangement::Expert
}
