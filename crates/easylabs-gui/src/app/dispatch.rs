//! What reaches the window: keys, the choices of the palette and the buttons of the frame,
//! the requests of the areas, the answers of background work, and a wish to close.
//!
//! Every way to leave (closing the window, closing or replacing the project) goes through the
//! one machine of [`crate::saving`]: this module hands it the events of the window, lets it
//! read the window through [`Look`], and carries out the [`Effect`]s it answers with.

use super::App;
use super::free_space::Wanted;
use super::work::WorkEvent;
use crate::dialogs::{
    FreeProfileReply, PromptOnScreen, approve_dialog_id, bring_forward, first_start_dialog_id,
    free_profile_dialog_id, run_question_id, unsaved_dialog_id,
};
use crate::saving::{About, Effect, Event, Look, Pending, RunQuestion, UnsavedState, Waiting};
use crate::shell::Intent;
use crate::shell::keys::{take_actions, take_size_steps};
use crate::shell::palette::PaletteChoice;
use crate::windows::{OverWindow, capture_key};
use crate::{AreaContext, AreaView, SaveRequest, SaveState, ShellRequest};
use easylabs_egui_kit::a11y;
use easylabs_egui_kit::display::one_line;
use easylabs_workbench::{
    ActionId, AppSettings, Area, Arrangement, CoreFailure, Dialog, KeyChord, PaletteTarget,
    ProjectInfo, ProjectSession, SaveReport, ShortcutScope, TaskId,
};
use egui::{Key, LayerId, Modifiers, Order, ViewportCommand};

/// How many rounds of requests one frame handles; a request may cause another.
const REQUEST_ROUNDS: usize = 8;

impl App {
    /// Lets `f` work with the view of `area` and a context for it; the requests it makes
    /// are handled after the frame.
    pub(super) fn with_area<R>(
        &mut self,
        area: Area,
        f: impl FnOnce(&mut dyn AreaView, &mut AreaContext<'_>) -> R,
    ) -> Option<R> {
        let effective = self.effective();
        let built = self.built_places();
        let unsaved_graph = self.unsaved_graph();
        let update_follows = self.ui.update.follows();
        let view = self.areas.get_mut(area)?;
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
        .with_update_following(update_follows);
        Some(f(view, &mut ctx))
    }

    /// The graph file that lacks what the area Design shows, if there is one.
    pub(super) fn unsaved_graph(&self) -> Option<String> {
        let view = self.areas.get(Area::Design)?;
        view.unsaved_graph().map(str::to_owned)
    }

    /// Saves the graph shown because a run of it is to start; the run waits until the end of
    /// the save is known.
    fn save_graph_to_start(&mut self) {
        let request = SaveRequest::fresh();
        let state = self.with_area(Area::Design, |view, ctx| {
            view.save_for_leaving(request, ctx)
        });
        self.ui.save_to_start = Some(request);
        self.tell_graph_saved(state.unwrap_or(SaveState::Failed));
    }

    /// Looks how the save a run waits for goes. Comes after the areas took in the ends of
    /// their writes.
    pub(super) fn poll_save_to_start(&mut self) {
        if let Some(request) = self.ui.save_to_start {
            let view = self.areas.get(Area::Design);
            let state = view.map_or(SaveState::Failed, |view| view.save_state(request));
            self.tell_graph_saved(state);
        }
    }

    /// Tells the area Train how the save its run waits for ended, once it has.
    fn tell_graph_saved(&mut self, state: SaveState) {
        let saved = match state {
            SaveState::Running => return,
            SaveState::Saved => Ok(()),
            SaveState::Failed => {
                let view = self.areas.get(Area::Design);
                Err(view.and_then(|view| view.save_failure()))
            }
        };
        self.ui.save_to_start = None;
        self.with_area(Area::Train, |view, ctx| view.graph_saved(saved, ctx));
    }

    /// Lets every area and window look at its background tasks.
    pub(super) fn update_views(&mut self) {
        let effective = self.effective();
        let built = self.built_places();
        let unsaved_graph = self.unsaved_graph();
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
        .with_unsaved_graph(unsaved_graph);
        for view in self.areas.iter_mut() {
            view.update(&mut ctx);
        }
        self.try_out.update(&mut ctx);
    }

    /// Does what the areas asked for. While a question waits for the user, no request takes
    /// them past it: running an action, opening a folder and showing a project are refused,
    /// and the question comes to the front.
    pub(super) fn handle_requests(&mut self) {
        for _ in 0..REQUEST_ROUNDS {
            let requests = std::mem::take(&mut self.ui.requests);
            if requests.is_empty() {
                return;
            }
            for request in requests {
                match request {
                    ShellRequest::Run(action) => {
                        if !self.refused_behind_question() {
                            self.run_action(action);
                        }
                    }
                    ShellRequest::SaveGraphToStart => self.save_graph_to_start(),
                    ShellRequest::TrainWith { data } => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Train));
                            self.with_area(Area::Train, |view, ctx| view.train_with(&data, ctx));
                        }
                    }
                    ShellRequest::LearnFrom { data } => {
                        // Nothing that is shown changes, so this also goes past a question. The
                        // keyboard goes along with somebody who waits for it.
                        let waits = self.state.area == Area::Train
                            && self.front_question().is_none()
                            && !self.ctx.text_edit_focused();
                        self.with_area(Area::Train, |view, ctx| {
                            if waits {
                                view.train_with(&data, ctx);
                            } else {
                                view.learn_from(&data, ctx);
                            }
                        });
                    }
                    ShellRequest::TrainNow => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Train));
                            self.with_area(Area::Train, |view, ctx| view.train_now(ctx));
                        }
                    }
                    ShellRequest::TrainGraph { graph } => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Train));
                            self.with_area(Area::Train, |view, ctx| view.train_graph(&graph, ctx));
                        }
                    }
                    ShellRequest::TrainRecipe { recipe, seeds } => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Train));
                            self.with_area(Area::Train, |view, ctx| {
                                view.train_recipe(*recipe, seeds, ctx);
                            });
                        }
                    }
                    ShellRequest::UseInTraining { block } => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Train));
                            self.with_area(Area::Train, |view, ctx| {
                                view.use_in_training(&block, ctx);
                            });
                        }
                    }
                    ShellRequest::PutIntoGraph { block } => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Design));
                            self.with_area(Area::Design, |view, ctx| {
                                view.put_into_graph(&block, ctx);
                            });
                        }
                    }
                    ShellRequest::ShowBlock { block } => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Library));
                            self.with_area(Area::Library, |view, ctx| {
                                view.show_block(&block, ctx);
                            });
                        }
                    }
                    ShellRequest::AddTextToTrain { file } => {
                        if !self.refused_behind_question() {
                            self.with_area(Area::Data, |view, ctx| {
                                view.add_text_to_train(file, ctx);
                            });
                        }
                    }
                    ShellRequest::AddData { file } => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Data));
                            self.with_area(Area::Data, |view, ctx| view.add_data(file, ctx));
                        }
                    }
                    ShellRequest::ShowPane(pane) => self.ui.docks.show(pane),
                    ShellRequest::Announce(text) => self.announce(text),
                    ShellRequest::Notice(text) => {
                        a11y::announce(&self.ctx, text.clone());
                        self.notice(text);
                    }
                    ShellRequest::ShowCommand { action, args } => {
                        self.ui.last_command = Some((action, args));
                    }
                    ShellRequest::HideCommand => self.ui.last_command = None,
                    ShellRequest::SetRunBadge(badge) => self.ui.run_badge = badge,
                    ShellRequest::WakeAfter(delay) => self.ctx.request_repaint_after(delay),
                    ShellRequest::ProjectOpened(info) => {
                        self.leave_step(Event::Wish(Pending::ProjectOpened(info)));
                    }
                    ShellRequest::OpenProjectAt(folder) => {
                        // Asked about unsaved changes once the folder has opened.
                        if !self.refused_behind_question() {
                            self.work
                                .open_project_at(&self.tasks, &self.services, folder);
                        }
                    }
                    ShellRequest::ShowGraph(graph) => {
                        self.leave_step(Event::Wish(Pending::ShowGraph(graph)));
                    }
                    ShellRequest::ForgetProject(folder) => {
                        self.settings.forget_project(&folder);
                    }
                    ShellRequest::CloseWindow => {
                        self.ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    ShellRequest::AskFreeProfile(ask) => {
                        // It waits in line until no other question is on screen.
                        self.ui.free_asks.push_back(*ask);
                        self.state.close_dialog(&Dialog::Palette);
                        self.show_questions();
                    }
                    // Saved with the settings at the end of the frame, as every change.
                    ShellRequest::RememberViews(views) => self.settings.views = views,
                    ShellRequest::RememberRecipe { folder, file } => {
                        self.settings.remember_recipe(&folder, file);
                    }
                    ShellRequest::ReadBlocksAgain => {
                        if let Some(info) = self.state.project.as_ref().map(|p| p.info.clone()) {
                            self.work.load_blocks(&self.tasks, &self.services, info);
                        }
                    }
                    ShellRequest::TakeEditedBlocks => self.read_edited_blocks(),
                    ShellRequest::EvaluateRun(run) => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Compare));
                            self.with_area(Area::Compare, |view, ctx| view.evaluate(&run, ctx));
                        }
                    }
                    ShellRequest::RemoveRuns(runs) => {
                        if !self.refused_behind_question() {
                            self.ask_to_remove(runs);
                        }
                    }
                    ShellRequest::FreeSpace { run, needed } => {
                        if !self.refused_behind_question() {
                            self.ask_to_free(Wanted { run, needed });
                        }
                    }
                    ShellRequest::ShowTerm(term) => {
                        if !self.refused_behind_question() {
                            self.run_action(ActionId::GoTo(Area::Start));
                            self.with_area(Area::Start, |view, ctx| view.show_term(&term, ctx));
                        }
                    }
                }
            }
        }
    }

    /// Whether a question waits for the user; it then comes to the front, and the status
    /// bar names it.
    fn refused_behind_question(&mut self) -> bool {
        match self.front_question() {
            Some(waiting) => {
                self.answer_first(waiting, true);
                true
            }
            None => false,
        }
    }

    /// Says `text` to screen readers and shows it in the status bar until it concerns nobody any
    /// more, as one line without hidden characters (it may hold names and messages from
    /// outside).
    pub(super) fn announce(&mut self, text: String) {
        let text = one_line(&text).into_owned();
        a11y::announce(&self.ctx, text.clone());
        let now = self.ctx.input(|input| input.time);
        self.ui.last_word.say(text, now);
    }

    /// Adds a notice to the status bar, as one line without hidden characters: it may hold
    /// a message of the core or of the system. A new one is said to screen readers; one that
    /// stands there already is not said again, however often it comes.
    pub(super) fn notice(&mut self, text: String) {
        let text = one_line(&text).into_owned();
        if !self.ui.notices.contains(&text) {
            a11y::announce(&self.ctx, text.clone());
            self.ui.notices.push(text);
        }
    }

    /// Adds the notice `key` about `failure` of the core: its code, and what its explanation
    /// says in the language of the window. The message of the core, always in English, goes
    /// with it as a detail. `args` are the further values of the text. Returns the notice.
    pub(super) fn failure_notice(
        &mut self,
        key: &str,
        failure: &CoreFailure,
        args: &[(&str, &str)],
    ) -> String {
        let explained = self.texts.explained_with(&failure.code, &failure.values());
        let mut values = vec![
            ("code", failure.code.as_str()),
            ("what", explained.what.as_str()),
            ("fix", explained.fix.as_str()),
        ];
        values.extend_from_slice(args);
        let text = one_line(&self.texts.format(key, &values)).into_owned();
        let details = one_line(&failure.message).into_owned();
        if !details.is_empty() {
            self.ui.notice_details.insert(text.clone(), details);
        }
        self.notice(text.clone());
        text
    }

    /// Says that a project could not be opened: the area Start explains it on a card if it
    /// is in front; anywhere else the status bar does.
    fn open_failed(&mut self, failure: &CoreFailure) {
        let explained = self.state.area == Area::Start
            && self
                .with_area(Area::Start, |view, ctx| view.open_failed(failure, ctx))
                .unwrap_or(false);
        if explained {
            let text = self.texts.format(
                "notice.open_failed_short",
                &[("code", failure.code.as_str())],
            );
            self.announce(text);
        } else {
            let text = self.failure_notice("notice.open_failed", failure, &[]);
            a11y::announce(&self.ctx, text);
        }
    }

    /// Says in the status bar when background work was not started because too much other
    /// work waited, with how many since the last notice.
    pub(super) fn notice_refused_tasks(&mut self) {
        let refused = self.tasks.refused();
        if refused > self.ui.refused_seen {
            let count = (refused - self.ui.refused_seen).to_string();
            self.ui.refused_seen = refused;
            let text = self
                .texts
                .format("notice.tasks_refused", &[("count", &count)]);
            self.notice(text);
        }
    }

    /// Says that a dialog for a file or a folder did not open. Whoever asked takes that for a
    /// cancel, and without a word it looks as if the click had done nothing.
    pub(super) fn say_dialog_not_opened(&mut self) {
        let not_opened = self.services.files.not_opened();
        if not_opened > self.ui.dialogs_not_opened {
            self.ui.dialogs_not_opened = not_opened;
            self.announce(self.texts.text("notice.dialog_not_opened"));
        }
    }

    /// Tells the areas that wait for the blocks of the project that they do not come.
    fn blocks_not_read(&mut self) {
        for area in [Area::Train, Area::Library] {
            self.with_area(area, |view, ctx| view.blocks_not_read(ctx));
        }
    }

    /// Looks at the background work of the frame.
    pub(super) fn poll_work(&mut self) {
        for event in self.work.poll() {
            match event {
                WorkEvent::ProjectOpened(info, _) if self.is_open_with_a_run(&info) => {
                    self.say_it_is_open(&info);
                }
                WorkEvent::ProjectOpened(info, task) => {
                    self.leave_step(Event::Opened {
                        task,
                        project: Box::new(info),
                    });
                }
                WorkEvent::OpenFailed(failure) => self.open_failed(&failure),
                WorkEvent::NoProject(folder, what) => {
                    if !self.refused_behind_question() {
                        self.state.go_to(Area::Start);
                        self.with_area(Area::Start, |view, ctx| view.take_over(folder, what, ctx));
                    }
                }
                WorkEvent::Approved(info) => self.project_approved(info),
                WorkEvent::ApproveFailed(failure) => self.approve_failed(failure),
                WorkEvent::BlocksLoaded(read) => self.blocks_read(read),
                WorkEvent::BlocksFailed(failure) => {
                    // Not read again by itself: the next try may fail the same way.
                    self.ui.blocks_watch.forget();
                    self.failure_notice("notice.blocks_failed", &failure, &[]);
                    self.blocks_not_read();
                }
                WorkEvent::BlocksStopped => self.blocks_not_read(),
                WorkEvent::SaveFailed(failure) => {
                    self.failure_notice("notice.settings_not_saved", &failure, &[]);
                }
                WorkEvent::SettingsSaved {
                    snapshot,
                    saved,
                    report,
                } => self.settings_saved(&snapshot, &saved, &report),
            }
        }
    }

    /// Looks at the check for updates and at an update; what comes of them is said to screen
    /// readers too.
    pub(super) fn poll_update(&mut self) {
        let outcome = self.ui.update.poll(&self.texts, &self.services.version);
        if let Some(text) = outcome.say {
            a11y::announce(&self.ctx, text);
        }
        if outcome.close {
            self.close_for_update();
        }
        let machines = self.ui.settings_window.machines.poll(&self.texts);
        if machines.changed {
            self.state.machines_changed = self.state.machines_changed.wrapping_add(1);
        }
        if let Some(text) = machines.say {
            self.announce(text);
        }
        match self.ui.settings_window.menu.poll() {
            Some(Ok(said)) => self.announce(self.texts.text(said)),
            // The first start is over by now and the settings may be closed: the status bar
            // says it, whoever asked.
            Some(Err(failure)) => {
                let text = self.failure_notice("notice.menu_entry", &failure, &[]);
                a11y::announce(&self.ctx, text);
            }
            None => {}
        }
    }

    /// Closes the window like a click on its X, so that the version that lies ready can take
    /// the place of this one: whatever is asked before every close is asked here, too.
    pub(super) fn close_for_update(&mut self) {
        self.ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Takes over what a save of the settings brought: what another window saved, with the
    /// changes made here since the save started kept. A change of another window that this
    /// save replaced is said, not lost unseen, and so is a temporary file that stays.
    pub(super) fn settings_saved(
        &mut self,
        snapshot: &AppSettings,
        saved: &AppSettings,
        report: &SaveReport,
    ) {
        self.settings = self.settings.rebased(snapshot, saved).0;
        for left in &report.left_over {
            let text = self.left_behind_text(&left.shown, &left.reason);
            self.notice(text);
        }
        if !report.overridden.is_empty() {
            let text = self.texts.text("notice.settings_overridden");
            self.notice(text);
        }
    }

    pub(super) fn project_opened(&mut self, info: ProjectInfo) {
        self.settings.remember_project(&info.folder);
        self.state.open_project(ProjectSession::new(info.clone()));
        self.blocks.clear();
        self.ui.blocks_watch.forget();
        self.ui.agents_watch.forget();
        self.ui.agents.forget();
        self.ui.run_badge = None;
        self.work.load_blocks(&self.tasks, &self.services, info);
        self.project_changed();
    }

    pub(super) fn project_changed(&mut self) {
        self.withdraw_free_asks();
        self.ui.approval = None;
        self.ui.removal.forget();
        self.ui.limits_met = None;
        for area in Area::ALL {
            self.with_area(area, |view, ctx| view.project_changed(ctx));
        }
    }

    /// Shows the next question that waits in line, if no question is on screen: one at a
    /// time, a path before the free profile. Only the question for a path also opens over the
    /// one about a new project, which may wait for that path. The question about unsaved
    /// changes never waits in line: it is asked only while no other question is on screen.
    pub(super) fn show_questions(&mut self) {
        // A question whose task gave up waiting goes away.
        if self
            .ui
            .prompt
            .as_ref()
            .is_some_and(|shown| shown.prompt.is_withdrawn())
        {
            self.ui.prompt = None;
        }
        let of_an_area = self.run_question();
        let new_project = of_an_area == Some(RunQuestion::NewProject);
        // The first start asks for a folder itself, and nothing else can ask while it is open.
        let first_start = self.ui.first_start.as_ref();
        let on_screen = first_start.is_some_and(|start| !start.projects.is_open())
            || self.ui.prompt.is_some()
            || self.ui.approval.is_some()
            || self.ui.leaving.asking().is_some()
            || self.state.dialogs.contains(&Dialog::ConfirmFreeProfile)
            || of_an_area.is_some() && !new_project;
        if on_screen {
            return;
        }
        if let Some(prompt) = self.ui.prompts.as_ref().and_then(|queue| queue.take()) {
            self.ui.prompt = Some(PromptOnScreen {
                prompt,
                text: String::new(),
                focus_pending: true,
            });
        } else if !new_project && !self.ui.free_asks.is_empty() {
            // A question is not answered behind the palette.
            self.state.close_dialog(&Dialog::Palette);
            self.state.open_dialog(Dialog::ConfirmFreeProfile);
        }
    }

    /// Hands `event` to the machine of leaving and does what it answers.
    pub(super) fn leave_step(&mut self, event: Event) {
        let mut leaving = std::mem::take(&mut self.ui.leaving);
        let effects = leaving.step(event, &*self);
        self.ui.leaving = leaving;
        for effect in effects {
            self.leave_effect(effect);
        }
    }

    /// Lets the machine of leaving look at the window: a question whose dialog went away,
    /// saves and writes that ended. Asks for no frame: the end of a write and every input
    /// wake the window.
    pub(super) fn leave_tick(&mut self) {
        if self.ui.leaving.asking().is_some()
            && !self.state.dialogs.contains(&Dialog::UnsavedChanges)
        {
            self.leave_step(Event::QuestionGone);
        }
        self.leave_step(Event::Tick);
    }

    /// Hands a wish to close the window to the machine of leaving. Runs before the frame
    /// draws, so that a question it asks is drawn in this frame, and again at the end of the
    /// frame, after everything the frame did, so that a change or a write started in the
    /// frame in which the window would close keeps it open.
    ///
    /// The machine decides alone: a run that goes on or is being started is asked about first
    /// ([`Effect::AskAboutRuns`]), unless a question waits already, which is then answered
    /// first; unsaved changes come after it. Whoever asked about the runs asks for the close
    /// again, which then goes through the machine like any other.
    pub(super) fn follow_close(&mut self) {
        if !self.ctx.input(|input| input.viewport().close_requested()) {
            return;
        }
        for view in self.areas.iter_mut() {
            view.drop_question();
        }
        self.leave_step(Event::CloseRequested);
    }

    /// Carries out one effect of the machine of leaving.
    fn leave_effect(&mut self, effect: Effect) {
        match effect {
            Effect::LetClose => {}
            Effect::CancelClose => self.ctx.send_viewport_cmd(ViewportCommand::CancelClose),
            Effect::SendClose => self.ctx.send_viewport_cmd(ViewportCommand::Close),
            Effect::Ask { .. } => {
                // A question is not answered behind the palette.
                self.state.close_dialog(&Dialog::Palette);
                self.state.open_dialog(Dialog::UnsavedChanges);
            }
            Effect::AskAboutRuns => self.ask_about_runs(),
            Effect::CloseQuestion => {
                self.state.close_dialog(&Dialog::UnsavedChanges);
            }
            Effect::AnswerFirst { waiting, say } => self.answer_first(waiting, say),
            Effect::SaveForLeaving(request) => {
                let areas = self.save_for_leaving(request);
                self.leave_step(Event::Asked { request, areas });
            }
            Effect::Proceed(next) => self.proceed(next),
            Effect::Notice(key) => {
                let text = self.texts.text(key);
                self.notice(text);
            }
            Effect::AskedAgain => {
                let text = self.texts.text("unsaved.asked_again");
                self.announce(text);
            }
        }
    }

    /// Asks whether the runs may be stopped so that the window closes: the area that follows
    /// them, else the window itself. Never both: once the area lets go, its jobs count as
    /// asked about ([`AreaView::jobs_stopped_for_close`]).
    fn ask_about_runs(&mut self) {
        // A question is not answered behind the palette.
        self.state.close_dialog(&Dialog::Palette);
        let holding = Area::ALL
            .into_iter()
            .find(|area| self.areas.get(*area).is_some_and(|view| view.holds_close()));
        match holding {
            Some(area) => {
                self.with_area(area, |view, ctx| view.ask_before_closing(ctx));
            }
            None => self.ask_to_stop_runs(),
        }
    }

    /// Does what waited, as the machine of leaving decided.
    fn proceed(&mut self, next: Pending) {
        match next {
            // The machine closes the window only through the system's close, which comes
            // back to it; it never asks for this.
            Pending::CloseWindow => {}
            Pending::CloseProject | Pending::ProjectOpened(_) => self.leave_project(next),
            Pending::OpenProject => {
                let title = self.texts.text("task.choose_folder");
                self.work.open_project(&self.tasks, &self.services, title);
                let task = self.work.opening();
                self.leave_step(Event::OpeningStarted(task));
            }
            Pending::ShowGraph(graph) => {
                self.with_area(Area::Design, |view, ctx| view.show_graph(graph, ctx));
            }
        }
    }

    /// The question in front, the one to answer first: the one about unsaved changes, else
    /// the other question on screen or in line.
    pub(super) fn front_question(&self) -> Option<Waiting> {
        self.ui
            .leaving
            .asking_about()
            .map(Waiting::Unsaved)
            .or_else(|| self.other_question())
    }

    /// Something meets the question `waiting`: it comes to the front with the focus on its
    /// safe answer, and with `say`, the status bar names it.
    fn answer_first(&mut self, waiting: Waiting, say: bool) {
        match waiting {
            Waiting::Path => {
                if let Some(shown) = &mut self.ui.prompt {
                    shown.focus_pending = true;
                }
                self.ctx.request_repaint();
            }
            Waiting::FirstStart => bring_forward(&self.ctx, first_start_dialog_id()),
            Waiting::FreeProfile(ask) => bring_forward(&self.ctx, free_profile_dialog_id(ask)),
            Waiting::Approve(question) => bring_forward(&self.ctx, approve_dialog_id(question)),
            Waiting::Run(_) => bring_forward(&self.ctx, run_question_id()),
            Waiting::Unsaved(_) => {
                if let Some(question) = self.ui.leaving.asking() {
                    bring_forward(&self.ctx, unsaved_dialog_id(question));
                }
            }
        }
        if say {
            let name = self.texts.text(waiting.name_key());
            let text = self
                .texts
                .format("notice.answer_first", &[("question", name.as_str())]);
            self.notice(text);
        }
    }

    /// Asks every area that holds unsaved changes to save them, as one save with its own
    /// number; says how each started. Before another graph is shown only the area Design is
    /// asked: the changes of the others stay.
    fn save_for_leaving(&mut self, request: SaveRequest) -> Vec<(Area, SaveState)> {
        let graph_only = self.ui.leaving.saving_for() == Some(About::ShowGraph);
        let mut asked = Vec::new();
        for area in Area::ALL {
            if graph_only && area != Area::Design {
                continue;
            }
            let holds = self.areas.get(area).is_some_and(|view| view.has_unsaved());
            if holds
                && let Some(state) =
                    self.with_area(area, |view, ctx| view.save_for_leaving(request, ctx))
            {
                asked.push((area, state));
            }
        }
        asked
    }

    /// Closes the open project.
    pub(super) fn close_project(&mut self) {
        self.state.close_project();
        self.blocks.clear();
        self.ui.blocks_watch.forget();
        self.ui.agents_watch.forget();
        self.ui.agents.forget();
        self.ui.run_badge = None;
        self.work.forget_blocks();
        self.project_changed();
    }

    /// Whether a question waits for the user: the first start, a path, unsaved changes, the
    /// free profile, the approval of a project, or a question about runs, which stays on screen
    /// while runs are deleted. While one does, no shortcut, palette, button or request behind it
    /// acts; this is the one place that decides it.
    pub(super) fn question_open(&self) -> bool {
        self.front_question().is_some()
            || self.state.dialogs.contains(&Dialog::ConfirmFreeProfile)
            || self.ui.removal.is_removing()
    }

    /// Runs `action` the user chose with a key, the palette, a button of the frame or a
    /// window, unless a question waits for the user.
    pub(super) fn run_user_action(&mut self, action: ActionId) {
        if !self.question_open() {
            self.run_action(action);
        }
    }

    /// Runs the actions of the keys pressed this frame.
    pub(super) fn handle_keys(&mut self) {
        if self.question_open() {
            return;
        }
        // A new key is awaited in the settings: the key pressed is for it, not for an action.
        if self.ui.settings_window.recording.is_some() {
            capture_key(&self.ctx, &mut self.ui.settings_window);
            return;
        }
        // An open list or menu takes Escape first: it closes, and the window around it stays.
        let in_list = egui::Popup::is_any_open(&self.ctx);
        if in_list
            && self.ctx.input(|input| input.key_pressed(Key::Escape))
            && let Some(opener) = self.ui.last_focus
        {
            // Escape took the keyboard away before this frame; the control that opened the list
            // keeps it.
            self.ctx.memory_mut(|memory| memory.request_focus(opener));
        }
        // Escape belongs to "About EasyLabs" while the person works in it.
        if !in_list
            && self.ui.about.is_front()
            && !self.state.dialogs.contains(&Dialog::Palette)
            && self
                .ctx
                .input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.ui.about.escape();
            self.ctx.request_repaint();
        }
        // Escape belongs to "Agents" while the person works in it.
        if !in_list
            && self.ui.agents.is_front()
            && !self.state.dialogs.contains(&Dialog::Palette)
            && self
                .ctx
                .input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.ui.agents.escape();
            self.ctx.request_repaint();
        }
        // Escape belongs to the window "Updates" while it is open, unless another window or the
        // palette was opened over it.
        if !in_list
            && self.ui.update.is_open()
            && !self.opened_over_updates()
            && !self.state.dialogs.contains(&Dialog::Palette)
            && self
                .ctx
                .input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
            && let Some(text) = self.ui.update.escape(&self.texts)
        {
            self.announce(text);
        }
        // The keys of the area behind "About EasyLabs" or "Agents" rest while the person
        // works in one of them, and behind "Updates" while it is open.
        let in_window =
            self.ui.about.is_front() || self.ui.agents.is_front() || self.ui.update.is_open();
        let at = if self.state.dialogs.is_empty() && !in_window {
            ShortcutScope::Area(self.state.area)
        } else {
            ShortcutScope::Global
        };
        if !in_list && self.escape_closes_window() {
            self.window_behind_comes_forward();
            return;
        }
        let typing = self.ctx.text_edit_focused();
        let plain = |chord: &KeyChord| {
            let function_key = chord.key().len() > 1 && chord.key().starts_with('F');
            !chord.ctrl() && !chord.alt() && !function_key
        };
        // The keys a text field uses with Ctrl: select all, copy, cut, paste, undo, redo,
        // and moving or deleting by words and to the ends.
        let edits_text = |chord: &KeyChord| {
            chord.ctrl()
                && !chord.alt()
                && matches!(
                    chord.key(),
                    "A" | "C"
                        | "V"
                        | "X"
                        | "Z"
                        | "Y"
                        | "ArrowLeft"
                        | "ArrowRight"
                        | "ArrowUp"
                        | "ArrowDown"
                        | "Home"
                        | "End"
                        | "Backspace"
                        | "Delete"
                )
        };
        let actions = take_actions(&self.ctx, &self.keymap, at, |action, chord| {
            typing
                && (matches!(action, ActionId::Undo | ActionId::Redo)
                    || plain(chord)
                    || edits_text(chord))
        });
        for action in actions {
            self.run_action(action);
        }
    }

    /// Whether the settings or "Try it" lie over the window "Updates": their keys work while it is
    /// open.
    fn opened_over_updates(&self) -> bool {
        let layer = |window: OverWindow| LayerId::new(Order::Middle, window.id());
        self.ctx.memory(|memory| {
            memory.top_modal_layer() == Some(layer(OverWindow::Settings))
                || self.state.try_out_open && memory.is_above_modal_layer(layer(OverWindow::TryOut))
        })
    }

    /// The window worked in last was closed: "About EasyLabs" or "Agents" behind it takes the keys
    /// again.
    pub(super) fn window_behind_comes_forward(&mut self) {
        if self.ui.about.is_open() {
            self.ui.about.come_forward();
        } else {
            self.ui.agents.come_forward();
        }
    }

    /// Changes the size of everything with the keys for it that nothing else in the window took:
    /// an action first, then the canvas, which zooms the graph with them while it has the focus.
    /// They work while a question waits, too: who cannot read it makes it larger.
    pub(super) fn handle_size_keys(&mut self) {
        for step in take_size_steps(&self.ctx) {
            let size = &mut self.settings.appearance.scale_percent;
            *size = step.size_from(*size);
        }
    }

    /// Does what the frame reported.
    pub(super) fn do_intents(&mut self, intents: Vec<Intent>) {
        for intent in intents {
            match intent {
                Intent::Run(action) => self.run_user_action(action),
                Intent::CancelTask(task) => {
                    self.keyboard_to_next_control();
                    self.cancel_task(task);
                }
                Intent::CopyCommand => self.copy_command(),
                Intent::DismissNotice(index) => {
                    if index < self.ui.notices.len() {
                        self.keyboard_to_next_control();
                        let gone = self.ui.notices.remove(index);
                        self.ui.notice_details.remove(&gone);
                    }
                }
                Intent::CheckForUpdates => {
                    self.ui.update.start(&self.tasks, &self.services, false);
                }
                Intent::ApproveProject => self.ask_to_approve(),
                Intent::ShowAgents => self.open_agents(),
                // As the page Start asks for it: not past a question that waits.
                Intent::OpenProjectAt(folder) => {
                    self.ui.requests.push(ShellRequest::OpenProjectAt(folder));
                }
                Intent::MessageUnderPointer => self.ui.last_word.is_under_pointer(),
            }
        }
    }

    /// Does what the palette chose.
    pub(super) fn palette_choice(&mut self, choice: PaletteChoice) {
        match choice {
            PaletteChoice::Action(action) => self.run_user_action(action),
            PaletteChoice::Setting(setting) => setting.apply(&mut self.settings),
            PaletteChoice::Block(block) => {
                if self.question_open() {
                    return;
                }
                if let Some(recent) = &mut self.ui.recent {
                    recent.record(PaletteTarget::AddBlock(block.clone()));
                }
                self.state.go_to(Area::Design);
                self.with_area(Area::Design, |view, ctx| view.put_into_graph(&block, ctx));
            }
        }
    }

    pub(super) fn cancel_task(&mut self, task: TaskId) {
        if let Some(text) = self.ui.update.cancel_task(task, &self.texts) {
            self.announce(text);
            return;
        }
        // The task that asks for a folder withdraws its question itself when it sees the
        // cancel; the question of another task stays.
        let settings = &mut self.ui.settings_window;
        let first_start = self.ui.first_start.as_ref();
        if self.work.cancel(task)
            || self.ui.removal.cancel_task(task)
            || settings.projects.cancel(task)
            || first_start.is_some_and(|start| start.projects.cancel(task))
            || settings.machines.cancel_task(task)
        {
            return;
        }
        for area in Area::ALL {
            if self
                .with_area(area, |view, _| view.cancel_task(task))
                .unwrap_or(false)
            {
                return;
            }
        }
        self.try_out.cancel_task(task);
    }

    /// Copies the command line of the last action and says so. Whether it lacks changes on screen
    /// is said with it in the simple arrangement: there the window shows neither the command nor
    /// the sentence about them that stands beside it in the free one.
    pub(super) fn copy_command(&mut self) {
        let Some(line) = self.command_line() else {
            return;
        };
        self.ctx.copy_text(line);
        let mut text = self.texts.text("shell.copied");
        let simple = self.effective().workspace.arrangement == Arrangement::Simple;
        if simple && self.command_lacks_changes() {
            let lacks = self.texts.text("shell.command_saved_only");
            text = format!("{text} {lacks}");
        }
        self.announce(text);
    }

    pub(super) fn not_built(&mut self, action: ActionId) {
        let title = action.title().render(self.texts.actions());
        let text = self
            .texts
            .format("shell.not_built", &[("action", title.as_str())]);
        self.announce(text);
    }
}

impl App {
    /// Answers the question about the free profile shown first with `confirmed`, for the
    /// area that asked it only; the next question follows in the next frame.
    pub(super) fn answer_free_ask(&mut self, confirmed: bool) {
        self.state.close_dialog(&Dialog::ConfirmFreeProfile);
        let Some(ask) = self.ui.free_asks.pop_front() else {
            return;
        };
        let reply = FreeProfileReply::new(ask.id, confirmed);
        self.with_area(ask.question.area, |view, ctx| {
            view.free_profile_answer(reply, ctx);
        });
        self.show_questions();
    }

    /// The project changes: the questions about runs in it go away, each answered "no" for
    /// the area that asked it.
    fn withdraw_free_asks(&mut self) {
        while !self.ui.free_asks.is_empty() {
            self.answer_free_ask(false);
        }
        self.state.close_dialog(&Dialog::ConfirmFreeProfile);
    }
}

/// What the machine of leaving reads of the window.
impl Look for App {
    fn unsaved(&self) -> UnsavedState {
        UnsavedState {
            project: self
                .state
                .project
                .as_ref()
                .map(|project| (project.info.folder.clone(), project.unsaved)),
            areas: self
                .areas
                .iter()
                .map(|view| (view.area(), view.has_unsaved(), view.unsaved_mark()))
                .collect(),
        }
    }

    fn writing(&self) -> bool {
        // An approval is a write too: into the settings of the user. So are what the user
        // decided about agents, a machine that is entered or removed, the entry in the menu, and
        // runs that are being deleted.
        self.areas.iter().any(|view| view.is_saving())
            || self.work.is_approving()
            || self.ui.agents.writes()
            || self.ui.settings_window.machines.writes()
            || self.ui.settings_window.menu.writes()
            || self.ui.removal.is_removing()
    }

    fn runs(&self) -> bool {
        self.areas.iter().any(|view| view.holds_close()) || self.runs_go_on()
    }

    fn other_question(&self) -> Option<Waiting> {
        // A question for a path stands over the first start, which may have asked it.
        if self.ui.prompt.is_some() {
            Some(Waiting::Path)
        } else if self.ui.first_start.is_some() {
            Some(Waiting::FirstStart)
        } else if let Some(approval) = &self.ui.approval {
            Some(Waiting::Approve(approval.question_id()))
        } else {
            // The one on screen comes before one that waits in line.
            let free = self.ui.free_asks.front();
            let on_screen = self.state.dialogs.contains(&Dialog::ConfirmFreeProfile);
            // While runs or checkpoints are deleted there is nothing to answer any more: whoever
            // wants to close waits for the end of that ([`Look::writing`]), and is not sent to the
            // question.
            let is_answered = |question: &RunQuestion| {
                matches!(question, RunQuestion::RemoveRuns | RunQuestion::FreeSpace)
                    && self.ui.removal.is_removing()
            };
            let of_runs = self
                .run_question()
                .filter(|question| !is_answered(question));
            free.filter(|_| on_screen)
                .map(|ask| Waiting::FreeProfile(ask.id))
                .or_else(|| of_runs.map(Waiting::Run))
                .or_else(|| free.map(|ask| Waiting::FreeProfile(ask.id)))
        }
    }

    fn save_state(&self, area: Area, request: SaveRequest) -> SaveState {
        self.areas
            .get(area)
            .map_or(SaveState::Failed, |view| view.save_state(request))
    }

    fn opening(&self) -> Option<TaskId> {
        self.work.opening()
    }
}
