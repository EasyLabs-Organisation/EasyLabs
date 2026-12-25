//! The application: the window frame, the six areas and the windows over them, run by
//! `eframe`.
//!
//! A frame never waits: everything that reads a file or asks the core runs in the
//! [`TaskRunner`], and a frame only looks at what arrived. The settings and fonts are read
//! once, when the application is made, before the window shows anything.

mod actions;
mod agents_watch;
mod approve;
mod arrival;
mod blocks_watch;
mod dispatch;
mod focus_back;
mod frame;
mod free_space;
mod last_word;
mod live;
mod remove_runs;
mod work;

use last_word::Moment;
use work::WorkEvent;

/// How long the window, when it closes, waits for a save of the settings that still runs.
const EXIT_SAVE_WAIT: Duration = Duration::from_secs(15);

use crate::areas::folders::PlaceChoice;
use crate::dialogs::{FirstStart, LegacyReport, PromptOnScreen};
use crate::look::first_settings;
use crate::shell::dock::DockTrees;
use crate::shell::palette::PaletteState;
use crate::shell::undo_router::FrontWindow;
use crate::windows::{
    AboutWindow, AgentsWindow, SettingsHistory, SettingsWindow, TryOutWindow, UpdateCheck,
    ViewValues,
};
use crate::{
    Areas, GuiError, HEADING_FAMILY, PromptQueue, RunBadge, Services, ShellRequest, UiTexts,
    WindowView, font_definitions, theme_settings,
};

use easylabs_core::TakeOver;
use easylabs_egui_kit::display::one_line;
use easylabs_egui_kit::{
    KitTexts, TITLE_STYLE, apply_theme_settings, set_loading_delay, set_texts,
};
use easylabs_i18n::Language;
use easylabs_theme::DesignTokens;
use easylabs_workbench::{
    ActionId, ActionRegistry, AppSettings, AppState, Area, BlockInfo, Dialog, DockLayout,
    EffectiveSettings, Keymap, RecentActions, SettingsLoad, ShortcutSettings, TaskId, TaskRunner,
    ThemeChoice, Waker, import_legacy_settings,
};
use egui::{Context, FontFamily, TextStyle, Theme, ViewportCommand};
use std::sync::Arc;
use std::time::Duration;
use work::Work;

/// How the application is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppOptions {
    /// Turns every animation off, whatever the settings say (tests ask for that).
    pub reduce_motion: bool,
    /// The number of threads for background tasks: from 1 to
    /// [`MAX_TASK_THREADS`](easylabs_workbench::MAX_TASK_THREADS); more is refused.
    pub threads: usize,
    /// Keeps what the window said last in the status bar however long ago that was. Tests ask
    /// for that: the clock of their window runs much faster than that of a person.
    pub messages_stay: bool,
    /// How long a background task runs before the status bar shows it, and before a pane says
    /// that it is reading. Most tasks end at once: what comes and goes with them flickers, and the
    /// rows of several tasks make the rest of the window jump.
    pub task_rows_after: Duration,
    /// The window is that of a program on a Mac: it names the keys as a Mac does, names the menu
    /// of the system and tells the system whether quitting would ask something. Off unless asked
    /// for: a test has no such menu, and it names the keys as the other systems do.
    pub mac: bool,
}

impl Default for AppOptions {
    fn default() -> Self {
        Self {
            reduce_motion: false,
            threads: 4,
            messages_stay: false,
            task_rows_after: Duration::from_millis(400),
            mac: false,
        }
    }
}

/// What the window frame holds between frames.
#[derive(Default)]
struct ShellUi {
    docks: DockTrees,
    dock_dirty: bool,
    palette: PaletteState,
    recent: Option<RecentActions>,
    notices: Vec<String>,
    /// What the core said about the notices that came from it, by the text of the notice.
    notice_details: std::collections::BTreeMap<String, String>,
    /// What the window said last, as long as it concerns somebody.
    last_word: last_word::LastWord,
    last_command: Option<(ActionId, Vec<(String, String)>)>,
    run_badge: Option<RunBadge>,
    front: Option<FrontWindow>,
    settings_rect: Option<egui::Rect>,
    try_out_rect: Option<egui::Rect>,
    /// The widget that had the keyboard focus at the end of the last frame.
    last_focus: Option<egui::Id>,
    /// Who gets the keyboard back once a question or the palette is closed.
    focus_back: focus_back::FocusBack,
    settings_window: SettingsWindow,
    history: Option<SettingsHistory>,
    restored: bool,
    /// The time of the input the last frame was drawn with.
    drawn_at: Option<f64>,
    first_start: Option<FirstStart>,
    /// Whether the first start has taken light or dark from the computer, or the person chose.
    system_look_taken: bool,
    prompts: Option<Arc<PromptQueue>>,
    prompt: Option<PromptOnScreen>,
    requests: Vec<ShellRequest>,
    /// Where leaving the window or the project stands: working, asking, saving, waiting or
    /// dropping the changes.
    leaving: crate::saving::Leaving,
    /// The save of the graph a run waits for, while it goes on.
    save_to_start: Option<crate::SaveRequest>,
    /// The questions about the free profile, the one shown first.
    free_asks: std::collections::VecDeque<crate::dialogs::FreeProfileAsk>,
    /// The question whether the open project is approved, while it is on screen.
    approval: Option<approve::Approval>,
    /// The form the card of a project that may only be read found, and the room it holds for.
    card: Option<(approve::CardRoom, approve::CardForm)>,
    /// The area in which a limit of the project stopped the person, until they leave it: the
    /// status bar shows the limits then. Not only while the limit is in the way, since a bar that
    /// comes and goes changes the room of the panes, and with it which of them is drawn.
    limits_met: Option<Area>,
    /// When each running task was first seen, in seconds of the window.
    tasks_since: std::collections::BTreeMap<TaskId, f64>,
    /// How many tasks the runner had refused when the status bar last said so.
    refused_seen: u64,
    /// How many dialogs had not opened when the status bar last said so.
    dialogs_not_opened: u64,
    /// The check for a newer version of EasyLabs, asked at start when switched on.
    update: UpdateCheck,
    /// How far this window is with saying that it is open, if an update opened it.
    arrival: arrival::Arrival,
    /// Closing while runs go on, and what the actions on runs may do.
    live: live::LiveUi,
    /// Deleting runs or older checkpoints: the look at them, the question, and what became of
    /// them.
    removal: remove_runs::Removal,
    /// The window "About EasyLabs".
    about: AboutWindow,
    /// The files of the blocks of the open project.
    blocks_watch: blocks_watch::BlocksWatch,
    /// The window "Agents".
    agents: AgentsWindow,
    /// How many proposals of agents wait in the open project.
    agents_watch: agents_watch::AgentsWatch,
}

/// The EasyLabs window.
pub struct App {
    ctx: Context,
    services: Services,
    tasks: TaskRunner,
    tokens: DesignTokens,
    registry: ActionRegistry,
    keymap: Keymap,
    keymap_of: ShortcutSettings,
    settings: AppSettings,
    texts: UiTexts,
    state: AppState,
    areas: Areas,
    try_out: Box<dyn WindowView>,
    reduce_motion: bool,
    messages_stay: bool,
    task_rows_after: Duration,
    mac: bool,
    blocks: Vec<BlockInfo>,
    work: Work,
    ui: ShellUi,
}

impl std::fmt::Debug for App {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("App")
            .field("state", &self.state)
            .field("areas", &self.areas)
            .finish_non_exhaustive()
    }
}

impl App {
    /// The window with the areas as they are built now.
    pub fn new(cc: &eframe::CreationContext<'_>, services: Services) -> Result<Self, GuiError> {
        Self::with_areas(cc, services, Areas::standard(), AppOptions::default())
    }

    /// The window as tests want it: the standard areas, no animation, messages that stay, and
    /// every background task shown at once.
    pub fn for_tests(
        cc: &eframe::CreationContext<'_>,
        services: Services,
    ) -> Result<Self, GuiError> {
        let options = AppOptions {
            reduce_motion: true,
            messages_stay: true,
            task_rows_after: Duration::ZERO,
            ..AppOptions::default()
        };
        Self::with_areas(cc, services, Areas::standard(), options)
    }

    /// The window with `areas`. Reads the settings, the settings of the earlier application
    /// (on the first start) and the fonts, once, here.
    pub fn with_areas(
        cc: &eframe::CreationContext<'_>,
        services: Services,
        areas: Areas,
        options: AppOptions,
    ) -> Result<Self, GuiError> {
        let ctx = cc.egui_ctx.clone();
        let tokens = DesignTokens::builtin().map_err(|error| GuiError::Design {
            reason: error.to_string(),
        })?;
        let registry = ActionRegistry::standard().map_err(|error| GuiError::Actions {
            reason: format!("{}: {error}", error.code()),
        })?;
        let waker: Waker = {
            let ctx = ctx.clone();
            Arc::new(move || ctx.request_repaint())
        };
        let tasks =
            TaskRunner::new(Arc::clone(&waker), options.threads.max(1)).map_err(|error| {
                GuiError::Tasks {
                    reason: error.to_string(),
                }
            })?;

        let mut notices = Vec::new();
        let fonts = services.fonts.load().unwrap_or_else(|error| {
            notices.push((error.code().to_owned(), "notice.fonts"));
            Vec::new()
        });
        // The settings alone say how large everything is: `handle_size_keys` does what egui would
        // do with Ctrl+Plus, Ctrl+Minus and Ctrl+0 past them.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        ctx.set_fonts(font_definitions(&fonts));
        // egui's built-in fonts have no arrows; the names of keys then say them in words.
        let plain_keys = fonts.is_empty();

        let mut settings = match AppSettings::load(&services.home) {
            SettingsLoad::Fresh => first_settings(),
            SettingsLoad::Loaded(settings) => settings,
            SettingsLoad::Damaged { error, .. } => {
                notices.push((error.code().to_owned(), "notice.settings_damaged"));
                first_settings()
            }
        };
        // No language chosen yet: this is the first start, even when the earlier
        // application brings one along.
        let first = settings.language.is_none();
        let mut legacy = LegacyReport::NotLooked;
        if first
            && settings.legacy == easylabs_workbench::LegacyImport::NotChecked
            && let Some(folder) = &services.legacy_folder
        {
            let result = import_legacy_settings(folder);
            settings.apply_legacy(&result);
            legacy = LegacyReport::of(&result);
            // The first start proposes the language that came along. Only the answer sets it, as
            // a change that is saved, and with it everything that was taken over.
            settings.language = None;
        }
        let first_start = first.then(|| {
            let imported = match &legacy {
                LegacyReport::Imported { language, .. } => Some(*language),
                _ => None,
            };
            FirstStart {
                chosen: imported.unwrap_or(services.system_language),
                check_updates: settings.updates.check_at_start,
                menu_entry: services.menu_entry.is_some().then_some(true),
                legacy,
                projects: PlaceChoice::default(),
            }
        });
        let language = settings
            .language
            .or(first_start.as_ref().map(|start| start.chosen))
            .unwrap_or(services.system_language);
        let texts = UiTexts::new(language)?
            .with_plain_keys(plain_keys)
            .with_mac_keys(options.mac)
            .with_time_zone(services.time_zone);
        set_texts(&ctx, KitTexts::from_translator(texts.general()));
        set_loading_delay(&ctx, options.task_rows_after);
        let mut notices: Vec<String> = notices
            .into_iter()
            .map(|(code, key)| texts.format(key, &[("code", code.as_str())]))
            .collect();
        let mut notice_details = std::collections::BTreeMap::new();
        if let Some(outcome) = services.settings_take_over.as_ref()
            && let Some(text) = live::take_over_notice(&texts, outcome)
        {
            if let TakeOver::Refused(reason) = outcome {
                notice_details.insert(text.clone(), one_line(reason).into_owned());
            }
            notices.push(text);
        }

        let mut state = AppState::new(settings.workspace.arrangement);
        if first_start.is_some() {
            state.open_dialog(Dialog::FirstStart);
        }
        let prompts = services.files.prompts();
        if let Some(queue) = &prompts {
            queue.set_waker(Arc::clone(&waker));
        }
        let keymap = registry.keymap(&settings.shortcuts);
        let history_limit = usize::try_from(settings.canvas.history_limit).unwrap_or(1_000);
        let work = Work::start(&tasks, &services, settings.clone());
        let mut app = Self {
            ctx,
            keymap_of: settings.shortcuts.clone(),
            services,
            tasks,
            tokens,
            registry,
            keymap,
            settings,
            texts,
            state,
            areas,
            try_out: Box::new(TryOutWindow::default()),
            reduce_motion: options.reduce_motion,
            messages_stay: options.messages_stay,
            task_rows_after: options.task_rows_after,
            mac: options.mac,
            blocks: Vec::new(),
            work,
            ui: ShellUi {
                notices,
                notice_details,
                recent: Some(RecentActions::new(16)),
                history: Some(SettingsHistory::new(history_limit)),
                first_start,
                prompts,
                ..ShellUi::default()
            },
        };
        app.apply_look();
        if app.mac {
            crate::mac::name_menu(&app.texts);
        }
        // Asking for updates at start is the person's choice, off unless switched on;
        // without it, nothing is asked until they click.
        if app.settings.updates.check_at_start {
            app.ui.update.start(&app.tasks, &app.services, true);
        }
        if let Some(update) = app.services.self_update.clone() {
            if let Some(note) = update.note() {
                app.ui.update.tell(note);
            }
            if update.is_awaited() {
                let version = app.services.version.to_string();
                let args = [("version", version.as_str())];
                app.announce(app.texts.format("update.done", &args));
            }
        }
        Ok(app)
    }

    /// The state of the window: area, project, dialogs.
    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// The settings in force.
    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    /// The texts of the window.
    pub fn texts(&self) -> &UiTexts {
        &self.texts
    }

    /// The language of the window.
    pub fn language(&self) -> Language {
        self.texts.language()
    }

    /// Whether background work is still under way: a task runs, a result waits to be
    /// taken, or a task that ended has yet to wake the window. A change of the settings
    /// starts its save in the frame that made it, so it counts from that frame on.
    pub fn is_busy(&self) -> bool {
        self.work.is_busy() || !self.tasks.is_idle()
    }

    /// The keys of the labels of the background tasks that have not ended, oldest first
    /// (for example `task.design_save`), for tests that hold some of them.
    pub fn running_tasks(&self) -> Vec<String> {
        self.tasks
            .active()
            .into_iter()
            .map(|task| task.label.key().to_owned())
            .collect()
    }

    /// The arrangement of the panes of `area` as the settings hold it now.
    pub fn dock_layout(&self, area: Area) -> DockLayout {
        let arrangement = self.effective().workspace.arrangement;
        self.settings.layouts.layout_for(area, arrangement)
    }

    /// The command line shown in the status bar, if there is one.
    pub fn command_line(&self) -> Option<String> {
        match self.command_shown()? {
            crate::shell::status_bar::CommandShown::Line(line) => Some(line),
            crate::shell::status_bar::CommandShown::Note(_) => None,
        }
    }

    /// The messages in the status bar.
    pub fn notices(&self) -> &[String] {
        &self.ui.notices
    }

    /// The places of the window that are built, from the views it really has.
    fn built_places(&self) -> crate::BuiltPlaces {
        crate::BuiltPlaces::of(&self.areas, self.try_out.as_ref())
    }

    /// The settings that apply now, with the overrides of the open project.
    fn effective(&self) -> EffectiveSettings {
        let folder = self
            .state
            .project
            .as_ref()
            .map(|project| project.info.folder.as_path());
        self.settings.effective(folder)
    }

    /// The language the window speaks: while the first start is open the one chosen there,
    /// else the one of the settings, else the language of the computer.
    fn wanted_language(&self) -> Language {
        self.ui
            .first_start
            .as_ref()
            .map(|start| start.chosen)
            .or(self.settings.language)
            .unwrap_or(self.services.system_language)
    }

    /// At the first start the window takes light from a computer that is set to it. The computer
    /// says so only with a frame, so this waits until it does, and then looks once.
    fn follow_system_look(&mut self) {
        let Some(start) = &self.ui.first_start else {
            return;
        };
        if self.ui.system_look_taken {
            return;
        }
        let Some(theme) = self.ctx.system_theme() else {
            return;
        };
        self.ui.system_look_taken = true;
        let taken_over = matches!(start.legacy, LegacyReport::Imported { .. });
        let as_at_first = self.settings.appearance == first_settings().appearance;
        if theme == Theme::Light && !taken_over && as_at_first {
            self.settings.appearance.theme = ThemeChoice::Light;
            // The person chose nothing, so there is nothing to undo.
            self.ui.restored = true;
        }
    }

    /// Brings the look, the texts and the keys in line with the settings. Costs a few
    /// comparisons when nothing changed, and asks for a new frame when something did.
    fn apply_look(&mut self) {
        let language = self.wanted_language();
        if language != self.texts.language()
            && let Ok(texts) = UiTexts::new(language)
        {
            self.texts = texts
                .with_plain_keys(self.texts.plain_keys())
                .with_mac_keys(self.mac)
                .with_time_zone(self.services.time_zone);
            if self.mac {
                crate::mac::name_menu(&self.texts);
            }
            set_texts(&self.ctx, KitTexts::from_translator(self.texts.general()));
        }
        let effective = self.effective();
        let theme = theme_settings(&effective.appearance, self.reduce_motion);
        if apply_theme_settings(&self.ctx, &self.tokens, &theme) {
            let heading = FontFamily::Name(HEADING_FAMILY.into());
            for slot in [Theme::Dark, Theme::Light] {
                self.ctx.style_mut_of(slot, |style| {
                    for (name, font) in &mut style.text_styles {
                        let is_heading = *name == TextStyle::Heading
                            || *name == TextStyle::Name(TITLE_STYLE.into());
                        if is_heading {
                            font.family = heading.clone();
                        }
                    }
                });
            }
        }
        if self.settings.shortcuts != self.keymap_of {
            self.keymap = self.registry.keymap(&self.settings.shortcuts);
            self.keymap_of = self.settings.shortcuts.clone();
        }
        self.state.arrangement = effective.workspace.arrangement;
    }

    /// The time as the last word of the window counts it; none if it stays.
    fn moment(&self) -> Option<Moment> {
        (!self.messages_stay).then(|| {
            self.ctx.input(|input| Moment {
                now: input.time,
                attended: input.focused,
            })
        })
    }

    /// Ends the frame for what the window said last, and asks for the frame in which it goes: a
    /// window at rest draws none by itself.
    fn follow_last_word(&mut self) {
        self.ui.last_word.frame_over(self.state.area);
        let wait = self
            .moment()
            .and_then(|moment| self.ui.last_word.goes_in(moment));
        if let Some(wait) = wait {
            self.ctx
                .request_repaint_after(Duration::from_secs_f64(wait));
        }
    }

    /// Records a change of the settings of the view for "Undo" in the settings window.
    fn record_settings(&mut self, before: ViewValues) {
        let after = ViewValues::of(&self.settings);
        if self.ui.restored {
            self.ui.restored = false;
            return;
        }
        if before != after
            && let Some(history) = &mut self.ui.history
        {
            history.commit(before, after, None);
        }
    }
}

impl App {
    /// Follows everything that goes on in the background and does what it asks for, a wish to
    /// close the window included. Draws nothing.
    fn follow_background(&mut self) {
        self.arrive();
        self.poll_update();
        self.live_frame();
        self.show_questions();
        self.poll_removal();
        self.poll_free_space();
        self.update_views();
        self.poll_save_to_start();
        self.handle_requests();
        // The ends of saves the areas just took count in this frame, and a question a wish
        // to close asks is drawn in it.
        self.leave_tick();
        self.follow_close();
    }
}

impl eframe::App for App {
    /// While the window is minimized or covered, `eframe` draws no frame and calls only this. Not
    /// every system says that a window is covered; the time of the input then stands still, since
    /// only a frame moves it on.
    /// What a frame does besides drawing goes on here: the runs are followed, the next run of a
    /// group starts, and a wish to close is not taken without the questions it raises. A window
    /// that asks one comes back into view.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let (hidden, closes) = ctx.input(|input| {
            let window = input.viewport();
            let hidden = window.visible() == Some(false) || self.ui.drawn_at == Some(input.time);
            (hidden, window.close_requested())
        });
        // A frame that is drawn twice before anybody sees it has the same time both times.
        if !hidden || ctx.current_pass_index() > 0 {
            // The frame that follows does it.
            return;
        }
        let before = ViewValues::of(&self.settings);
        let asked = self.ui.leaving.asking().is_some();
        self.poll_work();
        self.follow_background();
        self.record_settings(before);
        self.work
            .save_changes(&self.tasks, &self.services, &self.settings);
        let asks = !asked && self.ui.leaving.asking().is_some();
        if asks || closes && self.question_open() {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.ui.drawn_at = Some(self.ctx.input(|input| input.time));
        let before = ViewValues::of(&self.settings);
        self.poll_work();
        self.watch_blocks();
        self.watch_agents();
        self.follow_background();
        self.live_dialogs();
        self.follow_system_look();
        self.apply_look();
        self.handle_keys();
        let moment = self.moment();
        self.ui.last_word.let_go(self.state.area, moment);
        let mut intents = Vec::new();
        self.draw(ui, &mut intents);
        self.handle_size_keys();
        self.do_intents(intents);
        self.handle_requests();
        self.commit_dock();
        self.give_focus_back();
        self.give_focus_back_after_windows();
        self.hand_the_keyboard_on();
        self.track_front();
        self.record_settings(before);
        self.apply_look();
        // What the frame changed may undo the leave to close the window in this frame.
        self.leave_tick();
        self.follow_close();
        self.notice_refused_tasks();
        self.say_dialog_not_opened();
        self.follow_last_word();
        if self.mac {
            crate::mac::may_quit(self.ui.leaving.lets_close(&*self));
        }
        // A change made in this frame starts its save now: a further frame may never come.
        self.work
            .save_changes(&self.tasks, &self.services, &self.settings);
    }

    fn on_exit(&mut self) {
        // The last change may still wait for its save in the background; the window is
        // gone now, so waiting here blocks nobody. The save that runs ends first, so that
        // the last one starts from what it wrote and an older copy never wins.
        if let Some(WorkEvent::SettingsSaved {
            snapshot, saved, ..
        }) = self.work.finish_saving(EXIT_SAVE_WAIT)
        {
            self.settings = self.settings.rebased(&snapshot, &saved).0;
        }
        // No window is left to show anything in; the error output is the last place.
        if self.work.is_saving() {
            eprintln!("EasyLabs: the settings were still being saved when the program closed");
        } else if self.work.unsaved_settings(&self.settings) {
            let base = self.work.saved().clone();
            match self.settings.save_changes(&base, &self.services.home) {
                Ok((_, report)) => {
                    if !report.overridden.is_empty() {
                        eprintln!(
                            "EasyLabs: {}",
                            self.texts.text("notice.settings_overridden")
                        );
                    }
                    for left in &report.left_over {
                        eprintln!(
                            "EasyLabs: {}",
                            self.left_behind_text(&left.shown, &left.reason)
                        );
                    }
                }
                Err(error) => eprintln!(
                    "EasyLabs: the settings could not be saved ({}): {error}",
                    error.code()
                ),
            }
        }
        self.ui.update.leave(&self.services);
    }
}
