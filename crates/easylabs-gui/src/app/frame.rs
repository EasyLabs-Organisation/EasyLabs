//! Drawing one frame: header or rail, status bar, the panes of the area shown, the windows
//! and the dialogs.

use super::App;
use crate::AreaContext;
use crate::areas::{shown_graph_name, visible_line};
use crate::dialogs::{
    FirstStartFacts, FreeProfileAnswer, UnsavedAnswer, first_start_ui, free_profile_ui,
    path_prompt_ui, read_only_card, unsaved_question_ui,
};
use crate::saving::{About, Event};
use crate::shell::dock::{
    DockMode, LOW_BREAKPOINT, NARROW_BREAKPOINT, PaneHost, TAB_ROW_HEIGHT, as_tabs, below_tabs,
    layout_from_tree,
};
use crate::shell::palette::{PaletteOutcome, palette_items, palette_ui};
use crate::shell::rail::rail;
use crate::shell::status_bar::{ChangeApproval, StatusFacts, TaskLine, status_bar};
use crate::shell::top_bar::{HeaderFacts, top_bar};
use crate::shell::undo_router::FrontWindow;
use crate::shell::{Intent, area_icon, area_name, button_height, button_width, folder_name};
use crate::windows::{AgentsFacts, OverWindow, SettingsFacts, WindowPlace, settings_window};
use easylabs_egui_kit::{Icon, button, empty_state, focus::place_of, primary_button, theme};
use easylabs_theme::Role as ColorRole;
use easylabs_workbench::{
    ActionId, Area, AreaContent, Arrangement, Dialog, DockLayout, Navigation, palette_entries,
};
use egui::{Align, Frame, Id, Layout, Rect, ScrollArea, Ui, Vec2, vec2};
use std::path::PathBuf;
use std::time::Duration;

/// The labels of the tasks the status bar does not list: short housekeeping of the frame
/// (opening the download page, reading the licence file, saying that the window an update opened
/// is open and the looks every few seconds included), the reading and saving of the lessons and
/// their progress on Start, and the reading of the machines, of the entry in the menu and of what
/// a run would send to a machine. Also starting and continuing a run, which the pane of the run
/// says itself: neither can be cancelled, and a row that comes with the click and goes with the
/// first step would move the whole window twice. And the check for updates and an update, whose
/// window shows how far they are and has its own "Cancel". And deleting runs, which the question
/// about them shows until its end. And the first look for the devices of this computer in Train
/// and the looks for what other programs did to the runs, which nobody asked for: their rows would
/// move the start button while the person goes for it.
const QUIET_TASKS: [&str; 22] = [
    "task.save_settings",
    "task.load_commands",
    "task.load_learning",
    "task.save_learning",
    "task.check_recent",
    "task.count_runs",
    "task.open_download_page",
    "task.check_updates",
    "task.read_licences",
    "task.update",
    "task.arrive",
    "task.watch_blocks",
    "task.watch_agents",
    "machines.task.read",
    "menu.task.read",
    "train_place.task.files",
    "train.task.devices_first",
    "train.task.other_runs",
    "train.task.start",
    "train.task.resume",
    "remove_runs.task_remove",
    "free_space.task_remove",
];

/// How many seconds before a task was first seen a message still belongs to the step that began
/// the task. A click says something once its frame is drawn, and the next frame sees the task.
const SAME_STEP: f64 = 0.5;

impl App {
    /// Draws the frame and everything in it.
    pub(super) fn draw(&mut self, ui: &mut Ui, intents: &mut Vec<Intent>) {
        let area = self.state.area;
        if self.ui.limits_met.is_some_and(|met| met != area) {
            self.ui.limits_met = None;
        }
        let effective = self.effective();
        let navigation = effective.workspace.navigation;
        let facts = HeaderFacts {
            texts: &self.texts,
            keymap: &self.keymap,
            area: self.state.area,
            navigation,
            project: self.state.project.as_ref(),
            run: self.ui.run_badge.as_ref(),
            version: &self.services.version,
        };
        top_bar(ui, &facts, &mut self.settings, intents);

        let tasks = self.task_lines();
        // The command line is for those who arrange the window themselves; the palette copies it
        // for everybody.
        let expert = effective.workspace.arrangement == Arrangement::Expert;
        let command = self.command_shown().filter(|_| expert);
        // The limits stand in the menu of the project, in the settings and in the palette. Here
        // the simple view shows them only where they stop the person.
        let only_read = self.may_only_read();
        let limits_shown = expert || only_read || self.ui.limits_met.is_some();
        let profile = self.profile_name().filter(|_| limits_shown);
        let run_goes_on = self.run_goes_on();
        let change_approval = match &profile {
            Some(_) if only_read => ChangeApproval::Hidden,
            Some(_) if run_goes_on => ChangeApproval::RunGoesOn,
            Some(_) => ChangeApproval::Ready,
            None => ChangeApproval::Hidden,
        };
        let first_began = tasks
            .first()
            .and_then(|task| self.ui.tasks_since.get(&task.id));
        let facts = StatusFacts {
            texts: &self.texts,
            tasks: &tasks,
            notices: &self.ui.notices,
            notice_details: &self.ui.notice_details,
            flash: self.ui.last_word.text(),
            flash_is_news: first_began
                .is_some_and(|began| self.ui.last_word.said_since(began - SAME_STEP)),
            run_goes_on,
            profile,
            change_approval,
            proposals: self.ui.agents_watch.waiting(),
            broken_off: self.ui.agents_watch.broken_off(),
            command: command.as_ref(),
            command_lacks_changes: expert && self.command_lacks_changes(),
            asks_at_start: self.settings.updates.check_at_start,
            newer: self.ui.update.newer(),
        };
        let rows_of_tasks = status_bar(ui, &facts, intents);

        if navigation == Navigation::Rail {
            rail(ui, &self.texts, &self.keymap, self.state.area, intents);
        }
        // What the header, the status bar and the rail leave: a window over the areas opens
        // there. A window that had to become lower stays so. The rows of the running tasks are
        // there for a moment only, so no window gives way to them.
        let mut for_windows = ui.available_rect_before_wrap();
        for_windows.max.y += rows_of_tasks;
        let fill = theme(ui).color(ColorRole::WindowBg);
        egui::CentralPanel::default()
            .frame(Frame::new().fill(fill))
            .show(ui, |ui| {
                // The same card in every area, so that the way to more is always at hand.
                let card_in_pane = only_read && self.card_above(ui, intents);
                match self.state.content_of(area) {
                    AreaContent::NeedsProject => self.needs_project(ui, area, intents),
                    AreaContent::Ready => {
                        self.dock(ui, area, card_in_pane, rows_of_tasks, intents);
                    }
                }
            });
        self.windows(for_windows);
        self.dialogs();
    }

    /// The running tasks as the status bar shows them, without the one that started a moment ago
    /// ([`AppOptions::task_rows_after`](super::AppOptions::task_rows_after)).
    fn task_lines(&mut self) -> Vec<TaskLine> {
        let active = self.tasks.active();
        self.ui
            .tasks_since
            .retain(|known, _| active.iter().any(|task| task.id == *known));
        let now = self.ctx.input(|input| input.time);
        let mut lines = Vec::new();
        for task in active {
            if QUIET_TASKS.contains(&task.label.key()) {
                continue;
            }
            let since = *self.ui.tasks_since.entry(task.id).or_insert(now);
            let left = since + self.task_rows_after.as_secs_f64() - now;
            if left > 0.0 {
                self.ctx
                    .request_repaint_after(Duration::from_secs_f64(left));
                continue;
            }
            lines.push(TaskLine {
                id: task.id,
                label: self.texts.msg(&task.label),
                progress: task
                    .progress
                    .as_ref()
                    .and_then(|progress| progress.fraction()),
                cancellable: task.cancellable,
                cancelling: task.cancelling,
            });
        }
        lines
    }

    /// The empty state of an area that needs a project while none is open. Its main button opens
    /// the project opened last, or leads to a new one where there is none yet; the other ways
    /// stand below it.
    fn needs_project(&self, ui: &mut Ui, area: Area, intents: &mut Vec<Intent>) {
        let texts = &self.texts;
        let name = area_name(texts, area);
        let title = texts.format("needs_project.title", &[("area", name.as_str())]);
        let hint = texts.text("needs_project.hint");
        let create = texts.text("needs_project.create");
        let open = texts.text("needs_project.open");
        // Whether its folder is still there shows when it is opened: a look at the disk here
        // could hold up the window.
        let last = self.settings.recent_projects.first();
        let open_last = last.map(|folder| {
            let name = folder_name(folder);
            texts.format("needs_project.open_recent", &[("name", name.as_str())])
        });
        // One project is opened at a time.
        let free = self.work.opening().is_none();
        // With large text the buttons may stand below the end of a low window.
        ScrollArea::vertical()
            .id_salt("easylabs.needs_project")
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .show(ui, |ui| {
                let ways = |ui: &mut Ui| {
                    let main = open_last.as_deref().unwrap_or(&create);
                    let mut main = primary_button(ui, main);
                    if let Some(folder) = last {
                        main = main.on_hover_text(visible_line(folder));
                    }
                    if main.clicked() {
                        match last {
                            Some(folder) => {
                                intents.push(Intent::OpenProjectAt(PathBuf::from(folder)));
                            }
                            None => intents.push(Intent::Run(ActionId::NewProject)),
                        }
                    }
                    let others = [
                        (Icon::Add, create.as_str(), ActionId::NewProject),
                        (Icon::Folder, open.as_str(), ActionId::OpenProject),
                    ];
                    let others = if last.is_some() {
                        &others[..]
                    } else {
                        &others[1..]
                    };
                    if let Some(action) = buttons_in_the_middle(ui, others) {
                        intents.push(Intent::Run(action));
                    }
                };
                empty_state(ui, area_icon(area), &title, &hint, |ui| {
                    ui.add_enabled_ui(free, ways);
                });
            });
    }

    /// The panes of `area`, docked. With `card_in_pane` they are tabs, and the one shown starts
    /// with the card of a project that may only be read. `rows_of_tasks` is how high the rows of
    /// the running tasks below them are.
    fn dock(
        &mut self,
        ui: &mut Ui,
        area: Area,
        card_in_pane: bool,
        rows_of_tasks: f32,
        intents: &mut Vec<Intent>,
    ) {
        let effective = self.effective();
        let arrangement = effective.workspace.arrangement;
        let room = ui.available_size();
        let narrow = card_in_pane
            || ui.ctx().content_rect().width() < NARROW_BREAKPOINT
            || room.y < LOW_BREAKPOINT;
        let (mode, layout) = if narrow {
            let shown = self.settings.layouts.layout_for(area, arrangement);
            (DockMode::Narrow, as_tabs(&shown))
        } else if arrangement == Arrangement::Expert {
            let layout = self.settings.layouts.layout_for(area, Arrangement::Expert);
            (DockMode::Expert, layout)
        } else {
            let wished = self.areas.get(area).and_then(|view| view.simple_layout());
            let layout =
                wished.unwrap_or_else(|| DockLayout::default_for(area, Arrangement::Simple));
            (DockMode::Simple, layout)
        };
        let built = self.built_places();
        let unsaved_graph = self.unsaved_graph();
        let Some(view) = self.areas.get_mut(area) else {
            return;
        };
        let tree = self.ui.docks.tree(area, mode, &layout);
        let mut ctx = AreaContext::new(
            &self.services,
            &self.tasks,
            &self.texts,
            &mut self.state,
            &effective,
            &self.blocks,
            &mut self.ui.requests,
        )
        .with_recent_projects(&self.settings.recent_projects)
        .with_projects_folder(self.settings.projects_folder_or(&self.services.projects))
        .with_shortcuts(&self.settings.shortcuts)
        .with_views(&self.settings.views)
        .with_recipes(&self.settings.recipes)
        .with_built(built)
        .with_unsaved_graph(unsaved_graph)
        .with_rows_of_tasks(rows_of_tasks);
        let mut approve = false;
        let mut card = |ui: &mut Ui| approve |= read_only_card(ui, &self.texts, true);
        let mut host = PaneHost {
            view,
            ctx: &mut ctx,
            movable: mode == DockMode::Expert,
            edited: false,
            below_tabs: below_tabs(tree),
            tab_row: match mode {
                DockMode::Narrow => TAB_ROW_HEIGHT,
                DockMode::Simple | DockMode::Expert => theme(ui).metrics().header_height,
            },
            above: if card_in_pane { Some(&mut card) } else { None },
            front_tab: std::cell::Cell::default(),
        };
        // The panes take the room the frame leaves them, as far as it is seen, and no more:
        // each tile clips only to its own rectangle, so a tree taller than the room would be
        // drawn over the status bar and take its clicks. A low room scrolls inside the panes.
        let seen = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        ui.scope_builder(egui::UiBuilder::new().max_rect(seen), |ui| {
            tree.ui(&mut host, ui);
        });
        if host.edited && mode == DockMode::Expert {
            self.ui.dock_dirty = true;
        }
        if approve {
            intents.push(Intent::ApproveProject);
        }
        // The status bar is drawn before the panes, so it knows in the next frame.
        if ctx.has_met_limits() && self.ui.limits_met.is_none() {
            self.ui.limits_met = Some(area);
            self.ctx.request_repaint();
        }
    }

    /// Keeps a changed expert arrangement once the pointer is released.
    pub(super) fn commit_dock(&mut self) {
        if !self.ui.dock_dirty || self.ctx.input(|input| input.pointer.any_down()) {
            return;
        }
        self.ui.dock_dirty = false;
        let area = self.state.area;
        let shown = self.settings.layouts.layout_for(area, Arrangement::Expert);
        let tree = self.ui.docks.tree(area, DockMode::Expert, &shown);
        let Some(layout) = layout_from_tree(tree) else {
            return;
        };
        if layout != shown
            && self
                .settings
                .layouts
                .set_expert(area, layout.clone())
                .is_ok()
        {
            self.ui.docks.remember(area, DockMode::Expert, layout);
        }
    }

    /// The windows over the areas: settings, "Try it", updates, "About EasyLabs", "Agents".
    fn windows(&mut self, areas: Rect) {
        let ctx = self.ctx.clone();
        let place = WindowPlace::over_areas(&ctx, areas);
        if self
            .state
            .dialogs
            .iter()
            .any(|dialog| matches!(dialog, Dialog::Settings(_)))
        {
            if std::mem::take(&mut self.state.show_machines) {
                // The part about other machines stands only among all settings.
                self.ui.settings_window.show_all = Some(true);
                self.ui.settings_window.machines.show();
            }
            let profile = self.profile_name();
            let run_goes_on = self.run_goes_on();
            let outcome = match &self.ui.history {
                Some(history) => {
                    let facts = SettingsFacts {
                        texts: &self.texts,
                        area: self.state.area,
                        history,
                        registry: &self.registry,
                        keymap: &self.keymap,
                        project_open: self.state.project.is_some(),
                        profile: profile.as_deref(),
                        run_goes_on,
                        tasks: &self.tasks,
                        services: &self.services,
                    };
                    settings_window(
                        &ctx,
                        &facts,
                        &mut self.settings,
                        &mut self.ui.settings_window,
                    )
                }
                None => return,
            };
            self.ui.settings_rect = outcome.rect;
            if outcome.undo {
                self.ui.front = Some(FrontWindow::Settings);
                self.run_user_action(ActionId::Undo);
            }
            if outcome.redo {
                self.ui.front = Some(FrontWindow::Settings);
                self.run_user_action(ActionId::Redo);
            }
            if outcome.close {
                self.close_settings();
                self.window_behind_comes_forward();
            }
            if outcome.check_updates {
                self.ui.update.start(&self.tasks, &self.services, false);
            }
            if outcome.limits {
                self.ask_to_approve();
            }
            if outcome.agents {
                self.open_agents();
            }
        } else {
            self.ui.settings_rect = None;
            self.ui.settings_window.stop_recording();
            self.ui.settings_window.projects.withdraw();
        }
        self.ui.try_out_rect = None;
        if self.state.try_out_open {
            let title = self.try_out.title(&self.texts);
            self.ui.try_out_rect = self.window_view(&ctx, &title, place);
        }
        if !self.state.try_out_open && self.ui.front == Some(FrontWindow::TryOut) {
            self.ui.front = None;
        }
        if self.ui.settings_rect.is_none() && self.ui.front == Some(FrontWindow::Settings) {
            self.ui.front = None;
        }
        let outcome = self
            .ui
            .update
            .ui(&ctx, &self.texts, &self.tasks, &self.services);
        if let Some(text) = outcome.say {
            self.announce(text);
        }
        if outcome.close {
            self.close_for_update();
        }
        if let Some(text) = self
            .ui
            .about
            .ui(&ctx, &self.texts, &self.tasks, &self.services)
        {
            self.announce(text);
        }
        let question = self.question_open();
        let facts = AgentsFacts {
            texts: &self.texts,
            project: self.state.project.as_ref(),
            place,
            question,
        };
        let outcome = self.ui.agents.ui(&ctx, &facts, &self.tasks, &self.services);
        if let Some(text) = outcome.say {
            self.announce(text);
        }
        if outcome.approve {
            self.ask_to_approve();
        }
    }

    /// Closes the settings, if they are open.
    pub(super) fn close_settings(&mut self) {
        self.state
            .dialogs
            .retain(|dialog| !matches!(dialog, Dialog::Settings(_)));
        self.ui.settings_rect = None;
        self.ui.settings_window.stop_recording();
    }

    /// Draws "Try it" in a window at `place`; where it is then.
    fn window_view(
        &mut self,
        ctx: &egui::Context,
        title: &str,
        place: WindowPlace,
    ) -> Option<Rect> {
        let built = self.built_places();
        let effective = self.effective();
        let view = &mut self.try_out;
        let mut area_ctx = AreaContext::new(
            &self.services,
            &self.tasks,
            &self.texts,
            &mut self.state,
            &effective,
            &self.blocks,
            &mut self.ui.requests,
        )
        .with_recent_projects(&self.settings.recent_projects)
        .with_projects_folder(self.settings.projects_folder_or(&self.services.projects))
        .with_shortcuts(&self.settings.shortcuts)
        .with_views(&self.settings.views)
        .with_recipes(&self.settings.recipes)
        .with_built(built);
        // The body draws the head, with the title and the cross.
        let mut window = egui::Window::new(title)
            .id(OverWindow::TryOut.id())
            .title_bar(false)
            .collapsible(false)
            .default_width(view.default_width())
            .constrain_to(place.room_of(ctx, OverWindow::TryOut.id()));
        if let Some(height) = view.default_height() {
            window = window.default_height(height.min(place.height));
        }
        window
            .show(ctx, |ui| view.ui(ui, &mut area_ctx))
            .map(|shown| shown.response.rect)
    }

    /// The dialogs over the window, the topmost last.
    fn dialogs(&mut self) {
        let ctx = self.ctx.clone();
        for area in Area::ALL {
            self.with_area(area, |view, area_ctx| view.overlay_ui(&ctx, area_ctx));
        }
        if self.state.dialogs.contains(&Dialog::Palette) {
            if self.question_open() {
                // A question is answered first; the palette does not act behind it.
                self.state.close_dialog(&Dialog::Palette);
            } else {
                self.palette(&ctx);
            }
        }
        if self.state.dialogs.contains(&Dialog::UnsavedChanges) {
            match self.ui.leaving.asking() {
                // Opened without a question of the window: there is nothing to answer.
                None => {
                    self.state.close_dialog(&Dialog::UnsavedChanges);
                }
                Some(id) => {
                    let leaves_graph = self.ui.leaving.asking_about() == Some(About::ShowGraph);
                    let open = self.state.project.as_ref().filter(|_| leaves_graph);
                    let graph = open.and_then(|p| p.graph.as_deref()).map(shown_graph_name);
                    let answer = unsaved_question_ui(&ctx, &self.texts, id, graph.as_deref());
                    if answer != UnsavedAnswer::Open {
                        // The answer counts only for the question it was given to.
                        self.leave_step(Event::Answer {
                            question: id,
                            answer,
                        });
                    }
                }
            }
        }
        if self.state.dialogs.contains(&Dialog::ConfirmFreeProfile) {
            match self.ui.free_asks.front() {
                // Opened without a question that was asked through the window: there is
                // nobody to answer, and nothing is allowed.
                None => {
                    self.state.close_dialog(&Dialog::ConfirmFreeProfile);
                }
                Some(ask) => {
                    let more = self.ui.free_asks.len() - 1;
                    let confirmed = match free_profile_ui(&ctx, &self.texts, ask, more) {
                        FreeProfileAnswer::Open => None,
                        FreeProfileAnswer::Confirm => Some(true),
                        FreeProfileAnswer::Decline => Some(false),
                    };
                    if let Some(confirmed) = confirmed {
                        self.answer_free_ask(confirmed);
                    }
                }
            }
        }
        self.approve_dialog();
        self.removal_dialog();
        self.free_space_dialog();
        self.first_start(&ctx);
        if let Some(shown) = &mut self.ui.prompt
            && let Some(answer) = path_prompt_ui(&ctx, &self.texts, shown)
            && let Some(shown) = self.ui.prompt.take()
        {
            shown.prompt.answer(answer);
        }
    }

    /// The page of the first start. The look, the layout and the folder of the projects take
    /// effect at once; the answer sets the language, and with it nobody is asked again.
    fn first_start(&mut self, ctx: &egui::Context) {
        let Some(start) = &mut self.ui.first_start else {
            return;
        };
        let facts = FirstStartFacts {
            texts: &self.texts,
            tasks: &self.tasks,
            services: &self.services,
        };
        let theme = self.settings.appearance.theme;
        let started = first_start_ui(ctx, &facts, start, &mut self.settings);
        // Who chose a look keeps it, however the computer is set.
        self.ui.system_look_taken |= self.settings.appearance.theme != theme;
        // Nothing "Undo" takes back: without a language the first start would come again.
        self.ui.restored = true;
        if !started {
            return;
        }
        let Some(start) = self.ui.first_start.take() else {
            return;
        };
        self.state.close_dialog(&Dialog::FirstStart);
        self.keyboard_to_page();
        start.projects.withdraw();
        self.settings.language = Some(start.chosen);
        self.settings.updates.check_at_start = start.check_updates;
        // The folder is named after the language of today and stays when another one is chosen
        // later. Where the language does not decide, there is nothing to remember.
        if self.settings.projects_folder.is_none() && self.services.projects_in_german.is_some() {
            let folder = self.services.projects_for(start.chosen);
            self.settings.projects_folder = folder.to_str().map(str::to_owned);
        }
        if start.menu_entry == Some(true)
            && let Some(entry) = &self.services.menu_entry
        {
            self.ui.settings_window.menu.make(&self.tasks, entry);
        }
    }

    fn palette(&mut self, ctx: &egui::Context) {
        let facts = self.facts();
        let entries = palette_entries(
            &self.registry,
            &self.keymap,
            &self.state,
            &facts,
            &self.blocks,
            self.texts.language(),
        );
        let Some(recent) = &self.ui.recent else {
            return;
        };
        let items = palette_items(&self.ui.palette.query, &entries, &self.texts, recent);
        match palette_ui(ctx, &mut self.ui.palette, &items, &self.texts) {
            PaletteOutcome::Stay => {}
            PaletteOutcome::Close => {
                self.state.close_dialog(&Dialog::Palette);
            }
            PaletteOutcome::Run(choice) => {
                self.state.close_dialog(&Dialog::Palette);
                self.palette_choice(choice);
            }
            PaletteOutcome::Refused(reason) => self.announce(reason),
        }
    }

    /// The window over the areas that holds the keyboard focus: `None` with the focus
    /// nowhere, `Some(None)` with the focus in an area, `Some(Some(window))` in a window.
    fn focus_window(&self, focus: Option<Id>) -> Option<Option<OverWindow>> {
        let (layer, _) = focus.and_then(|id| place_of(&self.ctx, id))?;
        Some(OverWindow::of_layer(layer))
    }

    /// Remembers which window the user worked in last, for "Undo": the one clicked in, or
    /// the one the keyboard focus moved into.
    pub(super) fn track_front(&mut self) {
        let focus = self.ctx.memory(|memory| memory.focused());
        let moved = focus != self.ui.last_focus;
        self.ui.last_focus = focus;
        let pressed = self.ctx.input(|input| {
            input
                .pointer
                .any_pressed()
                .then(|| input.pointer.interact_pos())
                .flatten()
        });
        let worked_in = match pressed {
            Some(at) => Some(self.ctx.layer_id_at(at).and_then(OverWindow::of_layer)),
            None if moved => self.focus_window(focus),
            None => None,
        };
        let Some(window) = worked_in else {
            return;
        };
        self.ui.front = match window {
            Some(OverWindow::Settings) => Some(FrontWindow::Settings),
            Some(OverWindow::TryOut) => Some(FrontWindow::TryOut),
            None => None,
        };
    }

    /// Whether the person typed in a text field of an area until this frame. Escape takes the
    /// keyboard from a field before anything is drawn, so the focus of now does not tell.
    fn typed_in_area(&self) -> bool {
        let Some(last) = self.ui.last_focus else {
            return false;
        };
        egui::text_edit::TextEditState::load(&self.ctx, last).is_some()
            && self.focus_window(Some(last)) == Some(None)
    }

    /// Escape closes a window over the areas: the one with the keyboard focus; with the
    /// focus nowhere, the one worked in last, else the one opened last. With the focus in an
    /// area or a text field, or a dialog open, Escape is left to them. `true` if a window
    /// closed.
    pub(super) fn escape_closes_window(&mut self) -> bool {
        let modal = self.state.dialogs.iter().any(|dialog| {
            matches!(
                dialog,
                Dialog::Palette | Dialog::UnsavedChanges | Dialog::ConfirmFreeProfile
            )
        });
        if modal || self.ctx.text_edit_focused() || self.typed_in_area() {
            return false;
        }
        let escape = self
            .ctx
            .input(|input| input.key_pressed(egui::Key::Escape) && input.modifiers.is_none());
        if !escape {
            return false;
        }
        let focus = self.ctx.memory(|memory| memory.focused());
        let target = match self.focus_window(focus) {
            Some(window) => window,
            None => match self.ui.front {
                Some(FrontWindow::Settings) => Some(OverWindow::Settings),
                Some(FrontWindow::TryOut) => Some(OverWindow::TryOut),
                None => self
                    .state
                    .dialogs
                    .iter()
                    .rev()
                    .find_map(|dialog| match dialog {
                        Dialog::Settings(_) => Some(OverWindow::Settings),
                        _ => None,
                    })
                    .or(self.state.try_out_open.then_some(OverWindow::TryOut)),
            },
        };
        let Some(target) = target else {
            return false;
        };
        match target {
            OverWindow::Settings => self.close_settings(),
            OverWindow::TryOut => {
                self.state.try_out_open = false;
                self.ui.try_out_rect = None;
            }
        }
        self.ctx
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        true
    }
}

/// Draws `buttons` in the middle of the width, side by side where they fit and else one below
/// the other; the action of the one chosen.
fn buttons_in_the_middle(ui: &mut Ui, buttons: &[(Icon, &str, ActionId)]) -> Option<ActionId> {
    let gap = theme(ui).metrics().gap_s;
    let width = buttons
        .iter()
        .map(|(_, text, _)| button_width(ui, text, true) + gap)
        .sum::<f32>()
        - gap;
    let mut chosen = None;
    let mut draw = |ui: &mut Ui| {
        for (icon, text, action) in buttons {
            if button(ui, *icon, text).clicked() {
                chosen = Some(*action);
            }
        }
    };
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        if width <= ui.available_width() {
            let row = vec2(width, button_height(ui));
            ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), draw);
        } else {
            draw(ui);
        }
    });
    chosen
}
