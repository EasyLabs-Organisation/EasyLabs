//! The pane Graph: the toolbar, the canvas, and what stands on it (the guided start of an
//! empty graph, a tip, the search for nodes); and the states without a graph.

use super::files::{Choice, graph_list, graphs_of};
use super::insert::{open_end, small_model};
use super::look::{self, Icon, Tone, card, chip, heading, icon_button, quiet};
use super::session::{Checklist, Session};
use super::widgets::{MenuRow, menu_ui, menu_width};
use super::{DesignArea, MAIN_GRAPH, Open, expert, space_pane};
use crate::UiTexts;
use crate::areas::size::{grouped, in_millions};
use crate::areas::{AreaContext, AreaView as _, ShellRequest};
use crate::saving::Status;
use easylabs_egui_kit::{
    CardContent, Icon as KitIcon, Severity, Sign, ViewState, fit, line_field, message_card,
    primary_button, state_view, theme,
};
use easylabs_graph_model::{EditLabel, EditorCommand, FlowDirection, RecordedEdit, find_nodes};
use easylabs_graph_view::{
    GraphCanvas, Projection, ViewRequest, canvas_id, canvas_rect, jump_to_node,
};
use easylabs_ir::{BlockId, NodeId};
use easylabs_theme::Role;
use easylabs_workbench::{ActionId, Area, DesignView, PaneKind};
use egui::{
    Align, Button, Key, Label, Layout, Popup, Rect, RichText, Sense, TextStyle, Ui, UiBuilder, vec2,
};
use std::time::Duration;

/// How long the answer of the last check stays on screen, in milliseconds, while the graph as
/// it is now has none yet. Most checks end sooner, so the toolbar does not flicker while the
/// graph is edited.
const ANSWER_STAYS_MS: u64 = 400;

/// The search for nodes on the canvas (Ctrl+F).
#[derive(Debug, Default)]
pub struct Find {
    /// Whether the search field is shown.
    pub open: bool,
    /// What is searched for.
    pub query: String,
    /// The nodes found, in the order of the graph.
    pub hits: Vec<NodeId>,
    /// The hit shown last.
    pub index: usize,
    /// Whether the field takes the focus in the next frame.
    pub focus: bool,
}

/// What the toolbar asked for in this frame.
#[derive(Debug, Default)]
struct Toolbar {
    /// What was chosen in the list of the graphs, or in the menu of the rarer tools instead.
    file: Option<Choice>,
    undo: bool,
    redo: bool,
    fit: bool,
    /// What was chosen in the menu of the rarer tools.
    tool: Option<ActionId>,
    /// The state of the check was clicked.
    check: bool,
    save: bool,
    /// The main button was clicked while it offered this step.
    next: Option<NextStep>,
    view: Option<DesignView>,
}

impl DesignArea {
    /// Draws the pane Graph.
    pub(super) fn graph_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        self.ui_ctx = Some(ui.ctx().clone());
        if !self.store.available() {
            unavailable_ui(ui, ctx);
            return;
        }
        // While no graph is shown, another one can be chosen all the same.
        if let Some(path) = self.open.unread_path().map(str::to_owned) {
            self.graphs_row_ui(ui, &path, ctx);
        }
        match &self.open {
            Open::Nothing => {
                let label = ctx.texts.text("design.loading");
                loading_ui(ui, &label, false);
            }
            Open::NoGraph => {
                if no_graph_ui(ui, ctx) {
                    self.start_empty_graph(MAIN_GRAPH.to_owned(), ctx);
                }
            }
            Open::Loading { path } => {
                let label = ctx
                    .texts
                    .format("design.loading_graph", &[("path", &look::safe(path))]);
                if loading_ui(ui, &label, true)
                    && let Some(loading) = &self.work.loading
                {
                    loading.task.cancel();
                }
            }
            Open::Failed { path, failure } => {
                let title = ctx
                    .texts
                    .format("design.failure.load", &[("path", &look::safe(path))]);
                let content = look::failure_card(
                    ctx.texts,
                    Severity::Error,
                    title,
                    failure,
                    vec![ctx.texts.text("design.retry")],
                );
                let path = path.clone();
                let retry = centered_card(ui, |ui| message_card(ui, &content)) == Some(0);
                if retry && let Some(project) = ctx.state.project.as_ref().map(|p| p.info.clone()) {
                    self.load(&project, &path, ctx);
                }
            }
            Open::Ready(_) => self.ready_ui(ui, ctx),
        }
    }

    /// The toolbar and the canvas of the open graph.
    fn ready_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let asked = self.toolbar_ui(ui, ctx);
        self.do_toolbar(asked, ui, ctx);
        if let Some(failure) = &self.failure {
            let title = ctx.texts.text(failure.title);
            let content = look::failure_card(
                ctx.texts,
                Severity::Error,
                title,
                &failure.failure,
                vec![ctx.texts.text("design.dismiss")],
            );
            if ui
                .push_id("design_failure", |ui| message_card(ui, &content))
                .inner
                == Some(0)
            {
                self.failure = None;
            }
        }
        self.questions_ui(ui, ctx);
        self.canvas_ui(ui, ctx);
        if let Some(command) = self.command_asked.take() {
            self.run_command(command, ui.ctx(), ctx);
        }
        if let Some(block) = self.block_wanted.take() {
            self.insert_wanted(&block, ui.ctx(), ctx);
        }
    }

    /// Puts the layer another area or the search of the window asked for into the graph, where the
    /// person goes on with it: the graph gets the keyboard. If it does not go in, the search of the
    /// blocks says why.
    fn insert_wanted(
        &mut self,
        block: &BlockId,
        ui_ctx: &egui::Context,
        ctx: &mut AreaContext<'_>,
    ) {
        let at = self.search.insert_at.take();
        if self.insert_block(block, at, ctx) {
            self.keyboard_to_graph(ui_ctx);
        } else {
            ctx.request(ShellRequest::ShowPane(PaneKind::BlockSearch));
        }
    }

    /// The row of tools above the canvas.
    fn toolbar_ui(&mut self, ui: &mut Ui, ctx: &AreaContext<'_>) -> Toolbar {
        let mut asked = Toolbar::default();
        let texts = ctx.texts;
        let state = self.check_state(ui.ctx(), ctx);
        let check_key = self.key_of(ActionId::CheckGraph, texts);
        let arranging = self.work.arranging.is_some();
        let shown = self.space.view;
        let Some(session) = self.session() else {
            return asked;
        };
        let graphs = graphs_of(ctx);
        // A list of one has nothing to choose from; what stands below the graphs in it is in
        // the menu of the rarer tools then.
        let listed = expert(ctx) || graphs.iter().any(|path| *path != session.path);
        let kit = theme(ui);
        let metrics = *kit.metrics();
        egui::Frame::new()
            .fill(kit.color(Role::HeaderBg))
            .corner_radius(kit.corner(metrics.radius_m))
            .inner_margin(kit.margin_xy(metrics.gap_s, metrics.gap_xs))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.x = metrics.gap_xs;
                // The state of the check and the main button stand at the right end of the row if
                // there is room for the longest texts they take, otherwise at the right end of
                // the next row, and where even that is too narrow for both, in two. Each keeps the
                // room of its longest text: nothing moves while a graph is changed, checked and
                // saved, and the canvas below stays where it is.
                let next = NextStep::of(session, texts);
                let right = RightSide::of(ui, state, next.fills(session, texts), texts);
                let tools = ui.horizontal_wrapped(|ui| {
                    if listed {
                        let writing = session.saves.writing();
                        asked.file = graph_list(ui, texts, graphs, &session.path, Some(!writing));
                    }
                    // Always there, so that nothing beside it moves once there is something to
                    // save. A document that the writes under way will not save can be saved
                    // again at once; its write follows those under way.
                    let (save, unsaved) = match session.status() {
                        Status::Unsaved => ("design.toolbar.save", true),
                        Status::Saving => ("design.toolbar.saving", false),
                        Status::Saved => ("design.toolbar.saved", false),
                    };
                    let save = texts.text(save);
                    let disk = Icon::Kit(KitIcon::Save);
                    asked.save = icon_button(ui, disk, unsaved, false, &save, None).clicked();
                    ui.separator();
                    let undo = texts.text("design.toolbar.undo");
                    asked.undo = icon_button(
                        ui,
                        Icon::Undo,
                        session.history.can_undo(),
                        false,
                        &undo,
                        None,
                    )
                    .clicked();
                    let redo = texts.text("design.toolbar.redo");
                    asked.redo = icon_button(
                        ui,
                        Icon::Redo,
                        session.history.can_redo(),
                        false,
                        &redo,
                        None,
                    )
                    .clicked();
                    ui.separator();
                    asked.view = space_pane::view_switch(ui, shown, texts);
                    let fit = texts.text("design.toolbar.fit");
                    asked.fit = icon_button(ui, Icon::Fit, true, false, &fit, None).clicked();
                    let flat = shown == DesignView::Flat;
                    match more_tools_ui(ui, session, arranging, flat, listed, texts) {
                        Some(Rarer::Tool(tool)) => asked.tool = Some(tool),
                        Some(Rarer::File(choice)) => asked.file = Some(choice),
                        None => {}
                    }
                    let beside = right.width(ui) <= ui.available_size_before_wrap().x;
                    if beside {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            right.next_button(ui, next, texts, &mut asked);
                            right.check_pill(ui, state, &check_key, texts, &mut asked);
                        });
                    }
                    beside
                });
                if tools.inner {
                    return;
                }
                let row = vec2(ui.available_width(), right.height);
                let at_the_right = Layout::right_to_left(Align::Center);
                let in_two = right.width(ui) > row.x;
                if in_two {
                    ui.allocate_ui_with_layout(row, at_the_right, |ui| {
                        right.check_pill(ui, state, &check_key, texts, &mut asked);
                    });
                }
                ui.allocate_ui_with_layout(row, at_the_right, |ui| {
                    right.next_button(ui, next, texts, &mut asked);
                    if !in_two {
                        right.check_pill(ui, state, &check_key, texts, &mut asked);
                    }
                });
            });
        asked
    }

    /// Does what the toolbar asked for.
    fn do_toolbar(&mut self, asked: Toolbar, ui: &Ui, ctx: &mut AreaContext<'_>) {
        if let Some(choice) = asked.file {
            self.choose_graph(choice, ctx);
            ui.ctx().request_repaint();
        }
        if asked.undo {
            use crate::areas::UndoTarget;
            self.undo();
        }
        if asked.redo {
            use crate::areas::UndoTarget;
            self.redo();
        }
        if let Some(view) = asked.view {
            self.switch_view(view, ui.ctx(), ctx);
        }
        if asked.fit {
            match self.space.view {
                DesignView::Flat => self.run_command(EditorCommand::FitView, ui.ctx(), ctx),
                DesignView::Space => self.refit_space(ui.ctx()),
            }
        }
        if let Some(tool) = asked.tool {
            self.run_action(tool, ctx);
        }
        if asked.check {
            self.check_and_go_on(ui.ctx(), ctx);
        }
        if asked.save {
            self.save(ctx);
        }
        if let Some(step) = asked.next {
            self.take_step(step, ui.ctx(), ctx);
        }
    }

    /// Checks the graph because the person asked for it, and goes to the next problem if the
    /// last check found one. After a change that is not known yet: then the check that has just
    /// begun leads there when it ends.
    fn check_and_go_on(&mut self, ui: &egui::Context, ctx: &mut AreaContext<'_>) {
        self.check_now(ctx);
        let Some(session) = self.session() else {
            return;
        };
        let known = session.current_check();
        let found = known.map(|check| !check.problems.is_empty());
        let wrong = session.is_wrong().then(|| session.doc.stamp());
        match found {
            Some(true) => self.next_problem(ui, ctx),
            Some(false) => {}
            None => self.show_after = wrong,
        }
    }

    /// Goes to the next problem of the last check.
    pub(super) fn next_problem(&mut self, ui: &egui::Context, ctx: &mut AreaContext<'_>) {
        self.run_command(EditorCommand::NextProblem, ui, ctx);
        ctx.request(ShellRequest::ShowPane(PaneKind::Inspector));
    }

    /// Does the step the main button offers.
    fn take_step(&mut self, step: NextStep, ui: &egui::Context, ctx: &mut AreaContext<'_>) {
        match step {
            NextStep::NeedsBlock => {}
            NextStep::Fill => {
                let session = self.session();
                let offered = session.and_then(|session| session.offered(ctx.texts));
                if let Some((_, entry)) = offered {
                    self.commit(entry, ctx);
                }
            }
            NextStep::ShowProblem => self.check_and_go_on(ui, ctx),
            NextStep::AddBlock => self.search_blocks(None, ctx),
            NextStep::ConnectOutput => self.connect_output(ctx),
            NextStep::Train => {
                let graph = self.session().map(|session| session.path.clone());
                if let Some(graph) = graph {
                    ctx.request(ShellRequest::TrainGraph { graph });
                }
            }
        }
    }

    /// Makes an output that nothing reads yet the output of the model.
    fn connect_output(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(limits) = ctx.state.project.as_ref().map(|p| p.info.limits.graph) else {
            return;
        };
        let Some(session) = self.session() else {
            return;
        };
        let Some(from) = open_end(session) else {
            return;
        };
        let title = session.title_of(&from.node);
        match session.doc.plan_add_output(from, &limits) {
            Ok(edit) => {
                let entry = RecordedEdit {
                    edit,
                    label: EditLabel::AddOutput,
                    merge: None,
                };
                if self.commit(entry, ctx) {
                    let key = "design.announce.output_connected";
                    let said = ctx.texts.format(key, &[("block", &title)]);
                    ctx.request(ShellRequest::Announce(said));
                }
            }
            Err(error) => {
                let presented = easylabs_workbench::present_edit_error(&error);
                let shown = look::render(&presented, ctx.texts.language());
                ctx.request(ShellRequest::Announce(shown.what));
            }
        }
    }

    /// What the toolbar says about the check. Between a change and the answer of its check the
    /// last answer stays; a check is said to run, or to be missing, only once that takes longer
    /// than a moment.
    fn check_state(&mut self, ui: &egui::Context, ctx: &AreaContext<'_>) -> CheckState {
        let Some(session) = self.session() else {
            return CheckState::Unchecked;
        };
        let stamp = session.doc.stamp();
        let found = CheckState::found(session, expert(ctx));
        if session.current_check().is_some() {
            self.unanswered = None;
            return found.unwrap_or(CheckState::Unchecked);
        }
        let now = ctx.services.clock.now_ms();
        let since = self
            .unanswered
            .filter(|(state, _)| *state == stamp)
            .map_or(now, |(_, since)| since);
        self.unanswered = Some((stamp, since));
        let checking = self.work.checking.is_some();
        let left = ANSWER_STAYS_MS.saturating_sub(now.saturating_sub(since));
        if left == 0 && checking {
            return CheckState::Checking;
        }
        if left == 0 {
            return CheckState::Unchecked;
        }
        if found.is_some() || checking {
            // Nothing else wakes the window at the moment the text is due to change.
            ui.request_repaint_after(Duration::from_millis(left));
        }
        found.unwrap_or(CheckState::Unchecked)
    }

    /// The first key of `action` as the settings bind it, as it is written on the keyboard;
    /// empty if it has none.
    pub(super) fn key_of(&self, action: ActionId, texts: &UiTexts) -> String {
        let keys = self.keys.shortcuts(action);
        keys.first()
            .map(|chord| texts.key_label(chord))
            .unwrap_or_default()
    }

    /// Puts the selected nodes into a new group.
    pub(super) fn group_selection(&mut self, ctx: &mut AreaContext<'_>) {
        let title = ctx.texts.text("design.group_title");
        let Some(session) = self.session() else {
            return;
        };
        let nodes = session.state.selection.nodes().clone();
        match session.doc.plan_group(&nodes, &title) {
            Ok(edit) => {
                let entry = RecordedEdit {
                    edit,
                    label: EditLabel::MakeGroup,
                    merge: None,
                };
                if self.commit(entry, ctx) {
                    ctx.request(ShellRequest::Announce(
                        ctx.texts.text("design.announce.grouped"),
                    ));
                }
            }
            Err(error) => {
                let presented = easylabs_workbench::present_edit_error(&error);
                let shown = look::render(&presented, ctx.texts.language());
                ctx.request(ShellRequest::Announce(shown.what));
            }
        }
    }

    /// The canvas with what stands on it.
    fn canvas_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        if self.space.view == DesignView::Space {
            self.space_ui(ui, ctx);
            return;
        }
        let language = ctx.texts.language();
        let expert = expert(ctx);
        if self.canvas_texts(language).is_none() {
            return;
        }
        let Some(texts) = self.canvas_texts.take() else {
            return;
        };
        let Some(limits) = ctx
            .state
            .project
            .as_ref()
            .map(|project| project.info.limits.graph)
        else {
            self.canvas_texts = Some(texts);
            return;
        };
        let commands = {
            let Some(session) = self.session() else {
                self.canvas_texts = Some(texts);
                return;
            };
            let id = canvas_id(&session.doc.graph().name);
            if ui.ctx().memory(|memory| memory.has_focus(id)) {
                if self.keys.took(ui.ctx(), ActionId::OpenCanvasMenu) {
                    self.menu_asked = true;
                }
                self.keys.take(ui.ctx())
            } else {
                Vec::new()
            }
        };
        for command in commands {
            self.run_command(command, &ui.ctx().clone(), ctx);
        }
        let Some(session) = self.session_mut() else {
            self.canvas_texts = Some(texts);
            return;
        };
        let settings = session.view_settings(&ctx.settings.canvas, expert);
        session.decor.named = session.spoken_of(ctx.texts);
        // The canvas in `rect` as the model sees it, and how far it reaches without the rows of
        // the running work.
        let rows_of_tasks = ctx.rows_of_tasks;
        let seen = |projection: &Projection, rect: Rect| {
            let mut at_rest = rect;
            at_rest.max.y += rows_of_tasks;
            (
                projection.viewport_for_model(rect),
                projection.viewport_for_model(at_rest),
            )
        };
        // The canvas can be another one than a moment ago. A graph that was drawn before takes
        // its place there before it is drawn again: afterwards it would be seen to jump.
        let placed_before = session.is_placed() && {
            let rect = canvas_rect(ui);
            let projection = Projection::new(settings.flow, rect, session.state.view);
            let (viewport, at_rest) = seen(&projection, rect);
            session.follow_canvas(viewport, at_rest)
        };
        let annotations = session.check.as_ref().map(|check| &check.annotations);
        let output = GraphCanvas {
            doc: &session.doc,
            cache: &mut session.cache,
            state: &mut session.state,
            catalog: &session.catalog,
            annotations,
            catalog_texts: &texts,
            config: &session.config,
            limits: &limits,
            settings: &settings,
            decor: &session.decor,
        }
        .show(ui);
        let single = match session.state.selection.len() {
            1 => session.state.selection.iter().next().cloned(),
            _ => None,
        };
        let (viewport, at_rest) = seen(&output.projection, output.rect);
        let moved = if placed_before {
            session.confirm_place(viewport, at_rest)
        } else {
            session.follow_canvas(viewport, at_rest)
        };
        if moved {
            // Drawn once more before anybody sees it: it would jump there a frame later.
            fit::settle(ui.ctx(), "the graph found its place in the view");
        }
        if single != session.followed {
            if let Some(node) = &single {
                session.inspected = Some(node.clone());
            }
            session.followed = single;
        }
        let empty = session.doc.graph().nodes.is_empty();
        let checklist = session.checklist();
        let next = NextStep::of(session, ctx.texts);
        let graph_name = session.doc.graph().name.clone();
        self.canvas_texts = Some(texts);
        self.viewport = viewport;
        for entry in output.edits {
            self.commit(entry, ctx);
        }
        for request in output.requests {
            self.follow_request(request, ui.ctx(), ctx);
        }
        for request in output.view_requests {
            match request {
                ViewRequest::Undo => {
                    use crate::areas::UndoTarget;
                    self.undo();
                }
                ViewRequest::Redo => {
                    use crate::areas::UndoTarget;
                    self.redo();
                }
                ViewRequest::Find => {
                    self.find.open = true;
                    self.find.focus = true;
                }
            }
        }
        if empty {
            self.empty_graph_ui(ui, output.rect, checklist, ctx);
        } else if !checklist.done() {
            self.tip_ui(ui, output.rect, checklist, next, ctx);
        }
        if self.find.open {
            self.find_ui(ui, output.rect, &graph_name, ctx);
        }
        if std::mem::take(&mut self.menu_asked) {
            self.open_canvas_menu_by_key(&output.projection, output.rect, ui.ctx());
        }
        self.canvas_menu_ui(ui, ctx);
    }

    /// The guided start of an empty graph, in the middle of the canvas.
    fn empty_graph_ui(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        checklist: Checklist,
        ctx: &mut AreaContext<'_>,
    ) {
        let texts = ctx.texts;
        let kit = theme(ui);
        let width = (area.width() - 2.0 * kit.metrics().gap_l).clamp(200.0, 460.0);
        let rect = Rect::from_center_size(area.center(), vec2(width, area.height().min(360.0)));
        let project = ctx.state.project.as_ref();
        let limits = project.map(|project| project.info.limits.graph);
        let small = limits.and_then(|limits| small_model(self.session()?, &limits));
        let mut put_in = false;
        let mut search = false;
        let mut template = false;
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            card(ui, |ui| {
                heading(ui, &texts.text("design.empty.title"));
                ui.add_space(kit.metrics().gap_xs);
                quiet(ui, &texts.text("design.empty.hint"));
                ui.add_space(kit.metrics().gap_s);
                checklist_ui(ui, checklist, ctx);
                ui.add_space(kit.metrics().gap_s);
                ui.horizontal_wrapped(|ui| {
                    let text = texts.text("design.empty.search");
                    if small.is_some() {
                        put_in = primary_button(ui, &texts.text("design.empty.small")).clicked();
                        search = ui.button(text).clicked();
                    } else {
                        search = primary_button(ui, &text).clicked();
                    }
                });
                if small.is_some() {
                    let hint = RichText::new(texts.text("design.empty.small_hint"));
                    let hint = hint.small().color(kit.color(Role::TextMuted));
                    ui.add(Label::new(hint).wrap());
                }
                ui.add_space(kit.metrics().gap_s);
                template = ui.link(texts.text("design.empty.template")).clicked();
            });
        });
        if put_in && let Some(small) = small {
            self.put_in_small_model(small, ui.ctx(), ctx);
        }
        if search {
            self.search_blocks(None, ctx);
        }
        if template {
            ctx.request(ShellRequest::Run(ActionId::NewProject));
        }
    }

    /// Fills the empty graph with the small model, all of it in sight. The card with the button
    /// is gone then, so the keyboard goes on at the canvas.
    fn put_in_small_model(
        &mut self,
        small: RecordedEdit,
        ui_ctx: &egui::Context,
        ctx: &mut AreaContext<'_>,
    ) {
        if !self.commit(small, ctx) {
            return;
        }
        self.run_command(EditorCommand::FitView, ui_ctx, ctx);
        if let Some(session) = self.session() {
            let canvas = canvas_id(&session.doc.graph().name);
            ui_ctx.memory_mut(|memory| memory.request_focus(canvas));
        }
        let text = ctx.texts.text("design.announce.small_model");
        ctx.request(ShellRequest::Announce(text));
    }

    /// A tip at the lower left of the canvas: the next step of a first graph. `next` is the step
    /// of the main button above. With a problem that button and the mark at the block lead on, and
    /// a step the button does not offer is not named either.
    fn tip_ui(
        &self,
        ui: &mut Ui,
        area: Rect,
        checklist: Checklist,
        next: NextStep,
        ctx: &AreaContext<'_>,
    ) {
        let wrong = matches!(next, NextStep::Fill | NextStep::ShowProblem);
        if !ctx.settings.workspace.explanations || wrong {
            return;
        }
        let texts = ctx.texts;
        let tip = if !checklist.input {
            let key = self.key_of(ActionId::AddNode, texts);
            texts.format("design.tip.input", &[("key", &key)])
        } else if !checklist.layer {
            texts.text("design.tip.layer")
        } else if next == NextStep::ConnectOutput {
            texts.text("design.tip.output")
        } else {
            return;
        };
        super::widgets::tip(ui, area, &tip);
    }

    /// The search for nodes at the top right of the canvas, as wide as the canvas allows.
    fn find_ui(&mut self, ui: &mut Ui, area: Rect, graph: &str, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        let kit = theme(ui);
        let gap = kit.metrics().gap_s;
        let width = (area.width() - 2.0 * gap).clamp(1.0, 320.0);
        let rect = Rect::from_min_size(
            area.right_top() + vec2(-width - gap, gap),
            vec2(width, 80.0),
        );
        let mut close = false;
        let mut go = false;
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            card(ui, |ui| {
                let field = ui.add(
                    line_field(&mut self.find.query)
                        .hint_text(texts.text("design.find.hint"))
                        .desired_width(f32::INFINITY),
                );
                easylabs_egui_kit::a11y::name(
                    ui.ctx(),
                    field.id,
                    &texts.text("design.find.label"),
                    None,
                );
                if std::mem::take(&mut self.find.focus) {
                    field.request_focus();
                }
                if field.changed() {
                    self.find.hits = self
                        .session()
                        .map(|session| find_nodes(&session.doc, &session.catalog, &self.find.query))
                        .unwrap_or_default();
                    self.find.index = 0;
                }
                let enter = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                // Escape has taken the keyboard from the field before it is drawn.
                close = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape));
                ui.horizontal(|ui| {
                    let count = self.find.hits.len();
                    let found = if self.find.query.trim().is_empty() {
                        String::new()
                    } else if count == 0 {
                        texts.text("design.find.none")
                    } else {
                        texts.format("design.find.count", &[("count", &count.to_string())])
                    };
                    ui.add(Label::new(RichText::new(found).small()).wrap());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close |= ui.button(texts.text("design.find.close")).clicked();
                        go |= ui
                            .add_enabled(count > 0, Button::new(texts.text("design.find.next")))
                            .clicked();
                    });
                });
                go |= enter;
            });
        });
        if go && !self.find.hits.is_empty() {
            let index = self.find.index % self.find.hits.len();
            let node = self.find.hits[index].clone();
            self.find.index = index + 1;
            jump_to_node(ui.ctx(), graph, node.clone());
            if let Some(session) = self.session_mut() {
                session.inspected = Some(node);
            }
            ui.ctx()
                .memory_mut(|memory| memory.request_focus(canvas_id(graph)));
        }
        if close {
            self.find.open = false;
            ui.ctx()
                .memory_mut(|memory| memory.request_focus(canvas_id(graph)));
        }
    }
}

/// What a line in the menu of the rarer tools does.
enum Rarer {
    /// An action of the window.
    Tool(ActionId),
    /// What the list of the graphs offers below them, where that list is not shown.
    File(Choice),
}

/// The rarer tools of the canvas in a menu, each with its picture and its name. They work on the
/// flat canvas alone, so in space the button is greyed out and says so. `listed`: whether the
/// list of the graphs is shown.
fn more_tools_ui(
    ui: &mut Ui,
    session: &Session,
    arranging: bool,
    flat: bool,
    listed: bool,
    texts: &UiTexts,
) -> Option<Rarer> {
    let name = texts.text("design.toolbar.more");
    let only_flat = texts.text("action_reason.only_flat");
    let hint = (!flat).then_some(only_flat.as_str());
    let dots = icon_button(ui, Icon::Kit(KitIcon::More), flat, false, &name, hint);
    let mut lines: Vec<(Rarer, MenuRow)> = more_tools(session, arranging, texts)
        .into_iter()
        .map(|(tool, row)| (Rarer::Tool(tool), row))
        .collect();
    if !listed {
        lines.extend(file_rows(session, texts));
    }
    let (offers, rows): (Vec<Rarer>, Vec<MenuRow>) = lines.into_iter().unzip();
    let width = menu_width(ui, &rows);
    let menu = Popup::menu(&dots).width(width).accessible_name(name);
    let shown = menu.show(|ui| menu_ui(ui, &rows));
    // Escape gives the keyboard back to the button, also from a line of the menu.
    let closes = shown
        .as_ref()
        .is_some_and(|shown| shown.response.should_close());
    if closes && ui.input(|input| input.key_pressed(Key::Escape)) {
        dots.request_focus();
    }
    let chosen = shown?.inner?;
    // The line that had the keyboard is gone with the menu.
    dots.request_focus();
    offers.into_iter().nth(chosen)
}

/// What the list of the graphs offers below them, as lines of the menu.
fn file_rows(session: &Session, texts: &UiTexts) -> [(Rarer, MenuRow); 2] {
    let new = MenuRow {
        apart: true,
        ..MenuRow::new(Icon::Kit(KitIcon::Add), texts.text("design.files.new"))
    };
    let save_as = MenuRow {
        enabled: !session.saves.writing(),
        ..MenuRow::new(Icon::Kit(KitIcon::Save), texts.text("design.files.save_as"))
    };
    [
        (Rarer::File(Choice::New), new),
        (Rarer::File(Choice::SaveAs), save_as),
    ]
}

/// The rarer tools with their lines in the menu, in the order they stand there. Each is an
/// action of the window, so the search finds it under the name it has here.
fn more_tools(session: &Session, arranging: bool, texts: &UiTexts) -> Vec<(ActionId, MenuRow)> {
    let name = |tool: ActionId| texts.msg(&tool.title());
    let flow = |tool: ActionId, flow: FlowDirection, icon: Icon| {
        let row = MenuRow {
            hint: texts.text("design.toolbar.flow_hint"),
            enabled: !arranging,
            chosen: Some(session.doc.flow() == flow),
            ..MenuRow::new(icon, name(tool))
        };
        (tool, row)
    };
    let arrange = if arranging {
        texts.text("design.toolbar.arranging")
    } else {
        name(ActionId::Arrange)
    };
    let arrange = MenuRow {
        hint: texts.text("design.toolbar.arrange_hint"),
        enabled: !arranging && !session.doc.graph().nodes.is_empty(),
        ..MenuRow::new(Icon::Arrange, arrange)
    };
    let group = MenuRow {
        hint: texts.text("design.toolbar.group_hint"),
        enabled: session.state.selection.len() > 1,
        apart: true,
        ..MenuRow::new(Icon::Group, name(ActionId::GroupSelection))
    };
    let percent = (session.state.view.zoom * 100.0).round().to_string();
    let full = name(ActionId::ZoomReset);
    let values = [("name", full.as_str()), ("percent", percent.as_str())];
    let full = texts.format("design.toolbar.zoom_now", &values);
    let (across, down) = (FlowDirection::LeftToRight, FlowDirection::TopToBottom);
    vec![
        (ActionId::Arrange, arrange),
        flow(ActionId::FlowAcross, across, Icon::FlowAcross),
        flow(ActionId::FlowDown, down, Icon::FlowDown),
        (ActionId::GroupSelection, group),
        (
            ActionId::ZoomReset,
            MenuRow::new(Icon::Kit(KitIcon::Search), full),
        ),
    ]
}

/// The step the main button of the toolbar offers: always the next one on the way to a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NextStep {
    /// Training, as soon as the empty graph has a block.
    NeedsBlock,
    /// What the first button in the list of the problems beside the graph does, under the same
    /// name.
    Fill,
    /// Going to a problem the last check found.
    ShowProblem,
    /// Putting a layer into the graph.
    AddBlock,
    /// Making an open end the output of the model.
    ConnectOutput,
    /// Training the graph.
    Train,
}

impl NextStep {
    /// The texts of the button, one after the other in the same place. That of [`Self::Fill`] is
    /// taken from the list of the problems.
    const TEXTS: [&'static str; 4] = [
        "design.toolbar.show_problem",
        "design.toolbar.add_block",
        "design.toolbar.connect_output",
        "design.toolbar.train",
    ];

    /// The first step that `session` still lacks.
    fn of(session: &Session, texts: &UiTexts) -> Self {
        if session.doc.graph().nodes.is_empty() {
            Self::NeedsBlock
        } else if session.is_wrong() && session.offered(texts).is_some() {
            Self::Fill
        } else if session.is_wrong() {
            Self::ShowProblem
        } else if session.blocks.is_empty() {
            // The blocks of a project are read after its graph: nothing is known to be missing.
            Self::Train
        } else if !session.checklist().layer {
            Self::AddBlock
        } else if session.lacks_output() {
            Self::ConnectOutput
        } else {
            Self::Train
        }
    }

    /// The text of the button for [`Self::Fill`].
    fn fills(self, session: &Session, texts: &UiTexts) -> Option<String> {
        let offered = (self == Self::Fill).then(|| session.offered(texts));
        offered.flatten().map(|(label, _)| label)
    }

    /// The text of the button; for [`Self::Fill`] the one it has where that text has no room.
    fn key(self) -> &'static str {
        match self {
            Self::Fill | Self::ShowProblem => Self::TEXTS[0],
            Self::AddBlock => Self::TEXTS[1],
            Self::ConnectOutput => Self::TEXTS[2],
            Self::NeedsBlock | Self::Train => Self::TEXTS[3],
        }
    }
}

/// The right end of the toolbar: the state of the check and the main button, each with the
/// room of the longest text it takes.
struct RightSide {
    /// How wide the state of the check gets.
    state: f32,
    /// How wide the state is now.
    chip: f32,
    /// How wide the main button gets.
    button: f32,
    /// How high both are.
    height: f32,
    /// The text of the main button for [`NextStep::Fill`], as wide as it comes.
    fills: Option<String>,
}

impl RightSide {
    /// The room the texts take, also that of `state` if it is longer than usual. `fills` is not
    /// among them: it is shown where the row has room for it.
    fn of(ui: &Ui, state: CheckState, fills: Option<String>, texts: &UiTexts) -> Self {
        let width = |state: CheckState| {
            let (status, tone) = state.shown(texts);
            look::chip_width(ui, &status, tone)
        };
        let chip = width(state);
        let state = CheckState::EACH.into_iter().map(width).fold(chip, f32::max);
        let label = NextStep::TEXTS
            .into_iter()
            .map(|key| look::one_row(ui, texts.text(key), TextStyle::Button).size())
            .fold(egui::Vec2::ZERO, egui::Vec2::max);
        let button = label + 2.0 * ui.spacing().button_padding;
        // Each of them may begin at the next whole pixel.
        Self {
            state: state.ceil() + 1.0,
            chip: chip.ceil() + 1.0,
            button: button.x.ceil() + 1.0,
            height: button.y.max(ui.spacing().interact_size.y),
            fills,
        }
    }

    /// How wide both are side by side.
    fn width(&self, ui: &Ui) -> f32 {
        self.state + ui.spacing().item_spacing.x + self.button
    }

    /// The state of the check: a click checks the graph now and, with problems, goes to the
    /// next one. The chip stands at the right end of its room, beside the main button.
    fn check_pill(
        &self,
        ui: &mut Ui,
        state: CheckState,
        key: &str,
        texts: &UiTexts,
        asked: &mut Toolbar,
    ) {
        let (mut status, tone) = state.shown(texts);
        // A longer main button takes of the room that the text of now does not need.
        let mut width = self.state.min(ui.available_width());
        if let Some(longer) = state.with_parameters(texts) {
            // To the left of the room there may be more: what a longer text takes of that moves
            // nothing.
            let needed = look::chip_width(ui, &longer, tone).ceil() + 1.0;
            if needed <= ui.available_width() {
                status = longer;
                width = width.max(needed);
            }
        }
        let (_, room) = ui.allocate_space(vec2(width, self.height));
        let place = UiBuilder::new()
            .id_salt("design_check_status")
            .max_rect(room)
            .layout(Layout::right_to_left(Align::Center));
        // The chip is made to be clicked from the start: one that only becomes so afterwards
        // loses the keyboard in every frame, and Tab never gets past it.
        let clickable = UiBuilder::new().sense(Sense::click());
        let pill = ui
            .new_child(place)
            .scope_builder(clickable, |ui| chip(ui, &status, tone))
            .response;
        let check = texts.text("design.toolbar.check");
        let name = match state {
            CheckState::Problems(_) => {
                format!("{status}: {}", texts.text("design.toolbar.next_problem"))
            }
            _ => format!("{status}: {check}"),
        };
        pill.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        easylabs_egui_kit::a11y::name(ui.ctx(), pill.id, &name, None);
        let tip = if key.is_empty() {
            check
        } else {
            texts.format("design.toolbar.check_now", &[("key", key)])
        };
        asked.check = pill.on_hover_text(tip).clicked();
    }

    /// The main button with the step `next`, greyed out with the reason while the graph has no
    /// block.
    fn next_button(&self, ui: &mut Ui, next: NextStep, texts: &UiTexts, asked: &mut Toolbar) {
        let ready = next != NextStep::NeedsBlock;
        let (mut next, mut label) = (next, texts.text(next.key()));
        let mut width = self.button;
        if let Some(fills) = &self.fills {
            let text = look::one_row(ui, fills.as_str(), TextStyle::Button)
                .size()
                .x;
            let needed = (text + 2.0 * ui.spacing().button_padding.x).ceil() + 1.0;
            let beside = ui.spacing().item_spacing.x + self.chip;
            if needed + beside <= ui.available_width() {
                label.clone_from(fills);
                width = width.max(needed);
            } else {
                // It never does more than it says.
                next = NextStep::ShowProblem;
            }
        }
        let size = vec2(width.min(ui.available_width()), self.height);
        let button = ui.add_sized(size, |ui: &mut Ui| {
            if !ready {
                ui.disable();
            }
            primary_button(ui, &label)
        });
        if button.clicked() {
            asked.next = Some(next);
        }
        if !ready {
            let hint = texts.text("design.toolbar.needs_block");
            easylabs_egui_kit::a11y::name(ui.ctx(), button.id, &label, Some(&hint));
            button.on_disabled_hover_text(hint);
        }
    }
}

/// What the toolbar says about the check of the graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckState {
    /// It runs, for longer than a moment.
    Checking,
    /// It found nothing, and the model gives something out. For experts with the number of the
    /// parameters of the model.
    Clean(Option<u64>),
    /// It found nothing, but the model gives nothing out yet.
    NoOutput,
    /// It found so many problems.
    Problems(usize),
    /// There is none of the graph as it is now, and none under way.
    Unchecked,
}

impl CheckState {
    /// Each of them, with a usual number of problems.
    const EACH: [Self; 5] = [
        Self::Checking,
        Self::Clean(None),
        Self::NoOutput,
        Self::Problems(99),
        Self::Unchecked,
    ];

    /// What the last check found, if there was one. What was solved since does not count any
    /// more; with all of it solved the last answer stays until the next one.
    fn found(session: &Session, expert: bool) -> Option<Self> {
        let check = session.check.as_ref()?;
        let open = session.open_problems().count();
        Some(match check.problems.len() {
            0 if session.has_output() => Self::Clean(check.parameter_count.filter(|_| expert)),
            0 => Self::NoOutput,
            found if open == 0 => Self::Problems(found),
            _ if session.is_wrong() => Self::Problems(open),
            _ => Self::NoOutput,
        })
    }

    /// Its text as a chip with its tone: a state comes with its sign.
    fn shown(self, texts: &UiTexts) -> (String, Tone) {
        let (key, tone) = match self {
            Self::Checking => ("design.status.checking", Tone::Plain(Role::Info)),
            Self::Clean(_) => ("design.status.clean", Tone::State(Sign::Done)),
            Self::NoOutput => ("design.status.no_output", Tone::State(Sign::Attention)),
            Self::Problems(count) => {
                let count = count.to_string();
                let text = texts.format("design.status.problems", &[("count", count.as_str())]);
                return (text, Tone::State(Sign::Problem));
            }
            Self::Unchecked => ("design.status.unchecked", Tone::Plain(Role::TextMuted)),
        };
        (texts.text(key), tone)
    }

    /// Its text with the number of the parameters behind it, where it has one.
    fn with_parameters(self, texts: &UiTexts) -> Option<String> {
        let Self::Clean(Some(count)) = self else {
            return None;
        };
        let language = texts.language();
        let (key, count) = match in_millions(count, language) {
            Some(millions) => ("design.status.clean_millions", millions),
            None => ("design.status.clean_count", grouped(count, language)),
        };
        Some(texts.format(key, &[("count", &count)]))
    }
}

/// The steps of a first graph, each with whether it is done.
pub(super) fn checklist_ui(ui: &mut Ui, checklist: Checklist, ctx: &AreaContext<'_>) {
    let texts = ctx.texts;
    for (index, (done, key)) in [
        (checklist.input, "design.check_step.input"),
        (checklist.layer, "design.check_step.layer"),
        (checklist.output, "design.check_step.output"),
    ]
    .into_iter()
    .enumerate()
    {
        super::widgets::check_step(ui, index + 1, &texts.text(key), done);
    }
}

/// A card in the middle of the available space; gives what `add` gives.
fn centered_card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let area = ui.available_rect_before_wrap();
    let width = area.width().clamp(200.0, 520.0);
    let rect = Rect::from_center_size(
        area.center_top() + vec2(0.0, area.height().min(480.0) / 2.0),
        vec2(width, area.height().min(480.0)),
    );
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.with_layout(Layout::top_down(Align::Min), add).inner
    })
    .inner
}

/// The waiting state; `true` if "Cancel" was chosen.
fn loading_ui(ui: &mut Ui, label: &str, cancel: bool) -> bool {
    centered_card(ui, |ui| {
        state_view(
            ui,
            ViewState::Loading {
                label,
                progress: None,
                cancel,
            },
        )
        .cancel
    })
}

/// The project has no graph yet; `true` if an empty graph was asked for.
fn no_graph_ui(ui: &mut Ui, ctx: &mut AreaContext<'_>) -> bool {
    let texts = ctx.texts;
    let mut start = false;
    let mut template = false;
    centered_card(ui, |ui| {
        card(ui, |ui| {
            heading(ui, &texts.text("design.no_graph.title"));
            quiet(ui, &texts.text("design.no_graph.hint"));
            ui.add_space(theme(ui).metrics().gap_s);
            ui.horizontal_wrapped(|ui| {
                start = primary_button(ui, &texts.text("design.no_graph.start")).clicked();
                template = ui.button(texts.text("design.no_graph.template")).clicked();
            });
        });
    });
    if template {
        ctx.request(ShellRequest::Run(ActionId::NewProject));
    }
    start
}

/// Graphs cannot be read yet: says so, why, and what works meanwhile.
fn unavailable_ui(ui: &mut Ui, ctx: &mut AreaContext<'_>) {
    let texts = ctx.texts;
    let error = crate::GuiError::NoGraphStore;
    let content = CardContent {
        severity: Severity::Info,
        title: texts.text("design.unavailable.title"),
        what: texts.text("design.unavailable.what"),
        why: texts.text("design.unavailable.why"),
        fix: texts.text("design.unavailable.fix"),
        code: error.code().to_owned(),
        technical: error.to_string(),
        actions: vec![texts.text("design.unavailable.lessons")],
    };
    if centered_card(ui, |ui| message_card(ui, &content)) == Some(0) {
        ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Start)));
    }
}
