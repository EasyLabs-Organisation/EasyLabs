//! One graph open in the area: the document with its history, its geometry, the editing
//! session of the canvas, and the last check.

use super::forms::block_title;
use super::gaps::Gap;
use super::insert::open_end;
use super::inspector::PROBLEMS_AT_ONCE;
use super::look::safe;
use super::settings_map::{editor_config, view_settings};
use crate::UiTexts;
use crate::saving::{DocSaves, Status};
use easylabs_api::{BlockKind, InputSource};
use easylabs_graph_model::{
    Annotations, CanvasPoint, DocStamp, Edit, EditError, EditorConfig, EditorState, Focus,
    GeometryCache, Gesture, GraphDoc, GraphLayout, History, HistoryPoint, LayoutSpacing,
    PortCatalog, RecordedEdit, SavedView, ScreenRect, ScreenVec, ViewTransform, ZoomRange,
    layout_node,
};
use easylabs_graph_view::{BlockLook, CanvasDecor, ViewSettings};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, Graph, NodeId};
use easylabs_workbench::{BlockInfo, CanvasSettings, Place, Problem, ProjectInfo};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

/// The blocks a graph can be made of, and the language their titles are shown in.
#[derive(Debug, Clone, Copy)]
pub struct KnownBlocks<'a> {
    /// The blocks of the project, with those that are built in.
    pub all: &'a [BlockInfo],
    /// The language of the window.
    pub language: Language,
}

impl KnownBlocks<'_> {
    /// The ports of the blocks. The graph calls every block what the list of blocks and the
    /// inspector call it.
    fn catalog(self) -> PortCatalog {
        let mut catalog = PortCatalog::from_specs(self.all.iter().map(|block| &block.spec));
        for block in self.all {
            catalog.set_title(&block.spec.id, block_title(block, self.language));
        }
        catalog
    }
}

/// The answer of the last check, for the document it was made for.
#[derive(Debug, Clone)]
pub struct CheckResult {
    /// What the canvas draws: shapes and problems, by place.
    pub annotations: Annotations,
    /// The problems in the order they are best solved: those the check found, and with them what
    /// the graph lacks besides.
    pub problems: Vec<Problem>,
    /// What each of them lacks, in the same order, where one click can fill it in.
    pub gaps: Vec<Option<Gap>>,
    /// The trainable parameters of each node the check could work out.
    pub node_parameters: BTreeMap<NodeId, u64>,
    /// The trainable parameters of the model, if the check got that far.
    pub parameter_count: Option<u64>,
}

impl CheckResult {
    /// Whether the check says neither a shape nor a number of parameters of any node.
    pub fn says_no_details(&self) -> bool {
        self.annotations.port_types.is_empty() && self.node_parameters.is_empty()
    }
}

/// What fills the gaps of a graph, as far as somebody asked since the graph last changed.
#[derive(Default)]
struct Fillings {
    /// The graph it was looked for in.
    graph: DocStamp,
    found: BTreeMap<Gap, Option<(String, RecordedEdit)>>,
}

/// How far two corners may lie apart, in points, and still count as the same.
const SAME_PLACE: f32 = 0.5;

/// The place the view was given on the canvas.
#[derive(Debug, Clone, Copy)]
struct Placed {
    /// The canvas it was given for, as the model sees it.
    canvas: ScreenRect,
    /// How far that canvas reached at most without the rows of the running work.
    at_rest: ScreenRect,
    /// The view.
    view: ViewTransform,
    /// The saved view it comes from, if it comes from one.
    saved: Option<SavedView>,
}

impl Placed {
    /// Whether it was given for the canvas showing `viewport`, which reaches `at_rest` at most
    /// without the rows of the running work. Those come and go at the bottom of the window, and
    /// the graph would jump with each of them.
    fn is_for(&self, viewport: ScreenRect, at_rest: ScreenRect) -> bool {
        let meet = |given: (f32, f32), now: (f32, f32)| {
            given.0 < now.1 + SAME_PLACE && now.0 < given.1 + SAME_PLACE
        };
        let (low, high) = (self.canvas.max, self.at_rest.max);
        self.canvas.min.distance(viewport.min) < SAME_PLACE
            && meet((low.x, high.x), (viewport.max.x, at_rest.max.x))
            && meet((low.y, high.y), (viewport.max.y, at_rest.max.y))
    }

    /// Whether `view` still shows the same part of the graph.
    fn is_still(&self, view: &ViewTransform) -> bool {
        let given = self.view.rect_to_canvas(self.canvas);
        let shown = view.rect_to_canvas(self.canvas);
        given.min.distance(shown.min) < SAME_PLACE && given.max.distance(shown.max) < SAME_PLACE
    }
}

/// One open graph.
pub struct Session {
    /// The project the graph belongs to, as it was when the graph was opened or when the
    /// project was approved after that.
    pub project: ProjectInfo,
    /// The path of the graph in the project.
    pub path: String,
    /// The document as committed.
    pub doc: GraphDoc,
    /// Undo and redo.
    pub history: History,
    /// What is on disk of the document and which writes of it are under way; a revision is
    /// a point of `history`.
    pub saves: DocSaves<HistoryPoint>,
    /// The geometry of the document.
    pub cache: GeometryCache,
    /// Selection, focus, gesture and view of the canvas.
    pub state: EditorState,
    /// The settings of the editor the geometry was made with.
    pub config: EditorConfig,
    /// The ports of the blocks.
    pub catalog: PortCatalog,
    /// The blocks by id, for the inspector and the looks of the nodes.
    pub blocks: BTreeMap<BlockId, BlockInfo>,
    /// The blocks as they were read last, and the language of their titles in the catalog.
    known: (Vec<BlockInfo>, Language),
    /// What the canvas shows beyond the graph.
    pub decor: CanvasDecor,
    /// The last check, whatever document revision it was for.
    pub check: Option<CheckResult>,
    /// The node the inspector shows, if any.
    pub inspected: Option<NodeId>,
    /// The node that was the only one selected in the last frame: when that changes, the
    /// inspector follows.
    pub followed: Option<NodeId>,
    /// The place the view was given last; `None` until the canvas has its size.
    placed: Option<Placed>,
    /// The graph as the lessons see it, made again only after a change.
    snapshot: Option<(DocStamp, Arc<Graph>)>,
    /// What fills the gaps, looked for again only after a change.
    fillings: Cell<Fillings>,
}

impl Session {
    /// The session of `graph` with `layout` (or none), opened from `path` of `project`.
    /// Nodes without a place are given a free one ([`easylabs_graph_model::free_places`]).
    pub fn open(
        project: ProjectInfo,
        path: String,
        graph: Graph,
        layout: Option<GraphLayout>,
        canvas: &CanvasSettings,
        sizing: &easylabs_graph_model::EditorSizing,
        blocks: KnownBlocks<'_>,
    ) -> Result<Self, EditError> {
        let config = editor_config(canvas, sizing);
        let catalog = blocks.catalog();
        let layout = layout.unwrap_or_else(GraphLayout::empty);
        let (mut doc, report) = GraphDoc::new(graph, layout)?;
        if !report.unplaced.is_empty() {
            let spacing = LayoutSpacing::default();
            // The nodes the arrangement knows stay; the others go beside them.
            let places = easylabs_graph_model::free_places(
                doc.graph(),
                &catalog,
                &config.metrics,
                &spacing,
                &doc.layout().positions,
            );
            doc.place_unrecorded(places, None);
        }
        let mut history = History::new(config.history_limit);
        history.mark_saved();
        // The document as read is what the disk holds.
        let saves = DocSaves::read(history.point());
        let cache = GeometryCache::new(config.metrics, easylabs_graph_model::DEFAULT_CELL);
        let mut session = Self {
            project,
            path,
            doc,
            history,
            saves,
            cache,
            state: EditorState::new(ViewTransform {
                pan: ScreenVec::new(48.0, 48.0),
                zoom: 1.0,
            }),
            config,
            catalog,
            blocks: BTreeMap::new(),
            known: (Vec::new(), blocks.language),
            decor: CanvasDecor::default(),
            check: None,
            inspected: None,
            followed: None,
            placed: None,
            snapshot: None,
            fillings: Cell::default(),
        };
        session.set_blocks(blocks);
        Ok(session)
    }

    /// Takes the blocks of the project as they are now, unless it has them already. Returns
    /// whether a block the graph uses came, went or changed since: then nothing is left of
    /// the last check, and the graph has to be checked again.
    pub fn follow_blocks(&mut self, blocks: KnownBlocks<'_>) -> bool {
        let (before, language) = &self.known;
        if *language == blocks.language && before == blocks.all {
            return false;
        }
        // The blocks of a project are read after its graph; that is no change.
        let changed = !before.is_empty()
            && self.doc.graph().nodes.iter().any(|node| {
                let find = |all: &[BlockInfo]| {
                    let found = all.iter().find(|block| block.spec.id == node.block);
                    found.map(|block| block.spec.clone())
                };
                find(before) != find(blocks.all)
            });
        self.set_blocks(blocks);
        if changed {
            self.check = None;
        }
        changed
    }

    /// Takes the blocks of the project as they are now: ports, titles, looks and descriptions.
    fn set_blocks(&mut self, blocks: KnownBlocks<'_>) {
        self.catalog = blocks.catalog();
        self.known = (blocks.all.to_vec(), blocks.language);
        let by_id = |block: &BlockInfo| (block.spec.id.clone(), block.clone());
        self.blocks = blocks.all.iter().map(by_id).collect();
        let look_of = |block: &BlockInfo| (block.spec.id.clone(), BlockLook::of_spec(&block.spec));
        self.decor.looks = blocks.all.iter().map(look_of).collect();
        self.cache = GeometryCache::new(self.config.metrics, easylabs_graph_model::DEFAULT_CELL);
        self.cache.sync(&self.doc, &self.catalog);
        self.fillings.set(Fillings::default());
    }

    /// The view settings for this document: its flow direction wins over the settings.
    pub fn view_settings(&self, canvas: &CanvasSettings, expert: bool) -> ViewSettings {
        view_settings(canvas, expert, self.doc.flow())
    }

    /// Commits an edit the canvas, a pane or a key planned.
    pub fn commit(&mut self, entry: RecordedEdit) -> Result<(), EditError> {
        self.history.commit(&mut self.doc, entry)?;
        self.after_change();
        Ok(())
    }

    /// Takes back one step.
    pub fn undo(&mut self) -> bool {
        let done = matches!(self.history.undo(&mut self.doc), Ok(Some(_)));
        self.after_change();
        done
    }

    /// Repeats one step.
    pub fn redo(&mut self) -> bool {
        let done = matches!(self.history.redo(&mut self.doc), Ok(Some(_)));
        self.after_change();
        done
    }

    /// Keeps the session in step with the document after a change.
    pub fn after_change(&mut self) {
        self.saves.shown(self.history.point());
        self.cache.sync(&self.doc, &self.catalog);
        if self
            .inspected
            .as_ref()
            .is_some_and(|node| !self.doc.contains(node))
        {
            self.inspected = None;
        }
    }

    /// Goes on with the document as the graph at `path`, where nothing of it is on disk yet.
    /// Only while no write of it is under way. Undo and redo stay.
    pub fn move_to(&mut self, path: String) {
        self.path = path;
        std::mem::replace(&mut self.saves, DocSaves::unwritten()).closed();
    }

    /// How the document as shown stands to the disk.
    pub fn status(&self) -> Status {
        self.saves.status(self.history.point())
    }

    /// Whether the disk does not hold the document as shown and the writes under way will
    /// not put it there.
    pub fn is_unsaved(&self) -> bool {
        self.status() == Status::Unsaved
    }

    /// The last check, if it was made for the document as it is now.
    pub fn current_check(&self) -> Option<&CheckResult> {
        self.check
            .as_ref()
            .filter(|check| check.annotations.is_current(&self.doc))
    }

    /// The graph as it is now, shared; made again only after a change.
    pub fn snapshot(&mut self) -> Arc<Graph> {
        let stamp = self.doc.stamp();
        match &self.snapshot {
            Some((made, graph)) if *made == stamp => Arc::clone(graph),
            _ => {
                let graph = Arc::new(self.doc.graph().clone());
                self.snapshot = Some((stamp, Arc::clone(&graph)));
                graph
            }
        }
    }

    /// The problems of the last check that the graph still has, each with what it lacks if one
    /// click can fill that in. They stay while the next check is under way; what was solved
    /// since the last one is gone at once.
    pub fn open_problems(&self) -> impl Iterator<Item = (&Problem, Option<&Gap>)> {
        let found = self.check.iter();
        let found = found.flat_map(|check| check.problems.iter().zip(&check.gaps));
        found
            .filter(move |(problem, gap)| match gap {
                Some(gap) => gap.is_open(&self.doc),
                None => {
                    let node = problem.place.node();
                    node.is_none_or(|node| self.doc.contains(node))
                }
            })
            .map(|(problem, gap)| (problem, gap.as_ref()))
    }

    /// The open problems at `node`, or all of them with none: those the inspector lists.
    pub fn problems_at(&self, node: Option<&NodeId>) -> Vec<(&Problem, Option<&Gap>)> {
        let sits_at = |problem: &Problem, node: &NodeId| {
            let mut nodes = problem.places.iter().filter_map(Place::node);
            nodes.any(|found| found == node)
        };
        self.open_problems()
            .filter(|(problem, _)| node.is_none_or(|node| sits_at(problem, node)))
            .collect()
    }

    /// The nodes the cards in the inspector speak of, up to the ones that stand in its fold: those
    /// with a problem, and those a button would wire to one.
    pub fn spoken_of(&self, texts: &UiTexts) -> BTreeSet<NodeId> {
        let shown = self.inspected.as_ref();
        let shown = shown.filter(|node| self.doc.contains(node));
        let mut nodes = BTreeSet::new();
        let listed = self.problems_at(shown).into_iter();
        for (problem, gap) in listed.take(PROBLEMS_AT_ONCE) {
            nodes.extend(problem.places.iter().filter_map(Place::node).cloned());
            let filling = gap.and_then(|gap| self.filling(gap, texts));
            if let Some(Edit::Connect { from, .. }) = filling.map(|(_, step)| step.edit) {
                nodes.insert(from.node);
            }
        }
        nodes
    }

    /// Whether something is wrong with the graph. That the model has no output yet is not: its
    /// output is what it gets last.
    pub fn is_wrong(&self) -> bool {
        self.open_problems()
            .any(|(_, gap)| gap != Some(&Gap::Output))
    }

    /// What the first button in the list of the problems beside the graph does: the text of the
    /// button and the step.
    pub fn offered(&self, texts: &UiTexts) -> Option<(String, RecordedEdit)> {
        let node = self.inspected.as_ref();
        let node = node.filter(|node| self.doc.contains(node));
        let mut listed = self.problems_at(node).into_iter();
        listed.find_map(|(_, gap)| self.filling(gap?, texts))
    }

    /// Chooses nothing any more, so that the inspector shows the graph as a whole.
    pub fn show_overview(&mut self) {
        self.state.selection.clear();
        self.state.focus = Focus::None;
        self.inspected = None;
    }

    /// What fills `gap`, as [`Gap::filling`] says it. That is looked for once after each change of
    /// the graph, of the blocks or of their language, because the inspector asks in every frame.
    pub fn filling(&self, gap: &Gap, texts: &UiTexts) -> Option<(String, RecordedEdit)> {
        if *gap == Gap::Output {
            // This follows the block that is chosen, too, and is quickly found.
            return gap.filling(self, texts);
        }
        let graph = self.doc.stamp();
        let mut known = self.fillings.take();
        if known.graph != graph {
            known = Fillings {
                graph,
                found: BTreeMap::new(),
            };
        }
        let look = || gap.filling(self, texts);
        let filling = known.found.entry(gap.clone()).or_insert_with(look).clone();
        self.fillings.set(known);
        filling
    }

    /// What `node` is called in the window: the title of its block.
    pub fn title_of(&self, node: &NodeId) -> String {
        let found = self.doc.node(node);
        safe(found.map_or(node.as_str(), |found| self.catalog.title_of(found)))
    }

    /// The titles several nodes of the graph have.
    pub fn shared_titles(&self) -> HashSet<&str> {
        self.catalog.shared_titles(self.doc.graph())
    }

    /// As [`Session::title_of`], with the id of the node behind it where another node is called
    /// the same, as on the canvas.
    pub fn name_of(&self, node: &NodeId) -> String {
        self.name_among(&self.shared_titles(), node)
    }

    /// As [`Session::name_of`], for many nodes in a row: `shared` are the titles several nodes
    /// have.
    pub fn name_among(&self, shared: &HashSet<&str>, node: &NodeId) -> String {
        let title = self.title_of(node);
        let found = self.doc.node(node);
        if found.is_some_and(|found| shared.contains(self.catalog.title_of(found))) {
            format!("{title} ({})", safe(node.as_str()))
        } else {
            title
        }
    }

    /// The block of `node`, if the project has it.
    pub fn block_of(&self, node: &NodeId) -> Option<&BlockInfo> {
        let node = self.doc.node(node)?;
        self.blocks.get(&node.block)
    }

    /// Whether the view has its place on the canvas.
    pub fn is_placed(&self) -> bool {
        self.placed.is_some()
    }

    /// Gives the view its place on a canvas showing `viewport` (as the model sees it): when the
    /// graph is first seen, and whenever the canvas is another one after that, until the
    /// person moves the view. Without the rows of the running work the canvas reaches `at_rest`
    /// at most: with them it is no other one. Returns whether it did.
    pub fn follow_canvas(&mut self, viewport: ScreenRect, at_rest: ScreenRect) -> bool {
        let stays = self.placed.is_some_and(|placed| {
            placed.is_for(viewport, at_rest)
                || !placed.is_still(&self.state.view)
                || self.state.gesture != Gesture::Idle
        });
        if stays {
            return false;
        }
        let placed = self.place_for(viewport, at_rest);
        self.state.view = placed.view;
        self.placed = Some(placed);
        true
    }

    /// Finds the place once more after the graph was drawn in it, if nobody moved the view
    /// meanwhile: the nodes can have got other sizes with the drawing. Returns whether it is
    /// another one.
    pub fn confirm_place(&mut self, viewport: ScreenRect, at_rest: ScreenRect) -> bool {
        let is_given = (self.placed).is_some_and(|placed| placed.is_still(&self.state.view));
        if !is_given || self.state.gesture != Gesture::Idle {
            return false;
        }
        let placed = self.place_for(viewport, at_rest);
        let is_another = !placed.is_still(&self.state.view);
        self.state.view = placed.view;
        self.placed = Some(placed);
        is_another
    }

    /// Lets the graph find its place on the canvas once more, as when it opened: its nodes were
    /// arranged, and what the view showed before says nothing about where they stand now.
    pub fn place_anew(&mut self) {
        self.placed = None;
        self.doc.set_saved_view(None);
    }

    /// The view the person moved to, as it is saved; `None` while the graph stands where it was
    /// placed.
    pub fn moved_view(&self, viewport: ScreenRect) -> Option<SavedView> {
        let placed = self.placed.as_ref()?;
        (!placed.is_still(&self.state.view)).then(|| self.state.view.to_saved(viewport))
    }

    /// The view that is written with the graph: the one the person moved to, now or before the
    /// graph was opened. Without one the graph finds its place in every window anew.
    pub fn view_to_save(&self, viewport: ScreenRect) -> Option<SavedView> {
        let before = match &self.placed {
            Some(placed) => placed.saved,
            None => self.doc.layout().view,
        };
        self.moved_view(viewport).or(before)
    }

    /// The place of the view on a canvas showing `viewport`: as it was saved, if that shows
    /// anything of the graph; else around all nodes, never larger than their real size; and
    /// where they would be too small to read that way, at the beginning of the graph in its
    /// real size.
    fn place_for(&self, viewport: ScreenRect, at_rest: ScreenRect) -> Placed {
        let from_saved =
            |saved: &SavedView| ViewTransform::from_saved(saved, viewport, self.config.zoom);
        let saved = self
            .doc
            .layout()
            .view
            .filter(|saved| self.shows_something(&from_saved(saved), viewport));
        let range = ZoomRange {
            min: self.config.zoom.min,
            max: self.config.zoom.max.min(1.0).max(self.config.zoom.min),
        };
        let margin = self.config.fit_margin;
        let content = self.cache.content_bounds().zip(self.cache.beginning());
        let view = if let Some(saved) = &saved {
            from_saved(saved)
        } else if let Some((content, start)) = content {
            let whole = ViewTransform::fit(content, start, viewport, margin, range);
            if whole.zoom >= self.config.readable_zoom.min(range.max) {
                whole
            } else {
                ViewTransform::beginning(content, start, viewport, margin, range.max)
            }
        } else {
            ViewTransform {
                pan: ScreenVec::new(viewport.min.x + margin, viewport.min.y + margin),
                zoom: 1.0,
            }
        };
        Placed {
            canvas: viewport,
            at_rest,
            view,
            saved,
        }
    }

    /// Whether anything of the graph is in sight of `view` on a canvas showing `viewport`.
    fn shows_something(&self, view: &ViewTransform, viewport: ScreenRect) -> bool {
        let shown = view.rect_to_canvas(viewport);
        let output = self.cache.output_node();
        !self.cache.nodes_in_rect(shown).is_empty()
            || output.is_some_and(|output| output.rect.intersects(&shown))
    }

    /// Where a new node of `block` goes that reads nothing: below the node in focus, else at the
    /// middle of `viewport`, and where other nodes stand there already, below them.
    pub fn insert_point(&self, block: &BlockId, viewport: ScreenRect) -> CanvasPoint {
        let gap = self.config.grid_step;
        let focused = self
            .state
            .focus
            .node()
            .and_then(|node| self.cache.node(node));
        let wanted = match focused {
            Some(geometry) => {
                CanvasPoint::new(geometry.rect.min.x, geometry.rect.max.y + 2.0 * gap)
            }
            None => self.state.view.to_canvas(viewport.center()),
        };
        self.free_point(block, wanted)
    }

    /// Where a new node of `block` goes that reads the node `source`: behind it along the flow,
    /// and where other nodes stand there already, beside them. The coordinates always run along
    /// the flow; the canvas turns them only when it draws.
    pub fn point_after(&self, block: &BlockId, source: &NodeId) -> Option<CanvasPoint> {
        let rect = self.cache.node(source)?.rect;
        let gap = LayoutSpacing::default().column_gap;
        let wanted = CanvasPoint::new(rect.max.x + gap, rect.min.y);
        Some(self.free_point(block, wanted))
    }

    /// `wanted` for a new node of `block`, as long as it covers no other node there.
    pub fn uncovered(&self, block: &BlockId, wanted: CanvasPoint) -> CanvasPoint {
        let covers = self.catalog.get(block).is_some_and(|ports| {
            let node = layout_node(ports, wanted, 0.0, self.cache.metrics());
            !self.cache.nodes_in_rect(node.rect).is_empty()
        });
        if covers {
            self.free_point(block, wanted)
        } else {
            wanted
        }
    }

    /// The free place for a new node of `block` that is nearest to `wanted` straight down.
    fn free_point(&self, block: &BlockId, wanted: CanvasPoint) -> CanvasPoint {
        let Some(ports) = self.catalog.get(block) else {
            return wanted;
        };
        let node = layout_node(ports, wanted, 0.0, self.cache.metrics());
        let gap = self.config.grid_step;
        self.cache.free_place(&self.doc, node.rect, gap)
    }

    /// Whether the model gives something out. Without an output it cannot be trained, although
    /// the check finds nothing wrong with it.
    pub fn has_output(&self) -> bool {
        !self.doc.graph().outputs.is_empty()
    }

    /// Whether the model has no output, but a layer and an open end that could be it.
    pub fn lacks_output(&self) -> bool {
        !self.has_output() && self.checklist().layer && open_end(self).is_some()
    }

    /// What the guided start of an empty or unfinished graph checks off.
    pub fn checklist(&self) -> Checklist {
        let graph = self.doc.graph();
        let mut list = Checklist {
            input: false,
            layer: false,
            output: self.has_output(),
        };
        for node in &graph.nodes {
            let Some(block) = self.blocks.get(&node.block) else {
                continue;
            };
            if block
                .spec
                .inputs
                .iter()
                .any(|input| input.source == InputSource::Batch)
            {
                list.input = true;
            } else if block.spec.kind == BlockKind::Layer {
                list.layer = true;
            }
        }
        list
    }
}

/// The steps of a first graph and whether each is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checklist {
    /// A node reads data from a batch.
    pub input: bool,
    /// A layer works on it.
    pub layer: bool,
    /// The model gives an output.
    pub output: bool,
}

impl Checklist {
    /// Whether every step is done.
    pub fn done(&self) -> bool {
        self.input && self.layer && self.output
    }
}
