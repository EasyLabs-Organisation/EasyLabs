//! The area Start: templates, lessons, the glossary and the projects opened last.
//!
//! The main pane shows one page at a time: the overview (what to go on with, templates and
//! the list of lessons), one lesson step by step, the glossary, or a project of the earlier
//! application that is taken over. The side pane lists the recent projects and the others in
//! the folder all projects go to, once there is one; "Open project…" stands there or, while
//! that pane is not in view, in the strip below the main pane. In that strip a lesson has its
//! one way on, in view at every step, and nothing else: there, "Open project…" stands at the
//! task that needs a project. A template that is chosen asks over the window what the project
//! is to be called; only the first step of someone without a project asks nothing and leads to
//! the training. Everything that reads or writes a file, or asks the core, runs as a background
//! task; a frame only looks at what arrived.

mod acts;
mod facts;
mod files;
mod glossary;
mod learning;
mod lessons;
mod naming;
mod old_project;
mod overview;
mod reader;
mod recent;
mod retry;
mod steps;
mod store;
mod templates;
mod text;
mod view;

pub use templates::{CoreTemplates, NoTemplates, TemplateSource};
pub(crate) use text::visible_line;

use super::{AreaContext, AreaView, ShellRequest};
use crate::UiTexts;
use crate::saving::RunQuestion;
use acts::{Act, LessonPlace};
use easylabs_egui_kit::{a11y, focus, message_card, page, theme};
use easylabs_learn::{LearnLimits, Opened, StepKind};
use easylabs_workbench::{
    ActionId, ActionRegistry, Area, Arrangement, CoreFailure, DockLayout, NoProject, PaneKind,
    RunId, TaskId,
};
use egui::style::ScrollAnimation;
use egui::{Align, Id, IdSalt, Layout, ScrollArea, TextStyle, Ui, UiBuilder};
use facts::{RunCount, WindowFacts};
use files::LearnFiles;
use glossary::{GlossaryPlace, glossary_ui};
use learning::{Learning, State, default_limits};
use lessons::{lessons_ui, title_of};
use old_project::OldProjects;
use overview::overview_ui;
use reader::{reader_ui, step_at, step_buttons, step_of};
use recent::{Recent, open_ui};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use steps::{Answers, StepView};
use templates::Templates;
use view::failure_card;

/// The command a project made from a template stands for on the command line.
const NEW_COMMAND: &str = "new";

/// How wide the overview and a lesson are at most, in lines of body text: longer lines are hard
/// to read, and what belongs together would stand far apart.
const COLUMN_LINES: f32 = 46.0;

/// The page of the main pane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Page {
    /// Templates and the list of lessons.
    #[default]
    Overview,
    /// One lesson.
    Lesson(LessonPlace),
    /// The glossary.
    Glossary(GlossaryPlace),
    /// A project of the earlier application that is taken over.
    OldProject,
}

/// A project made from a template that is not open yet: unsaved changes in the open one are
/// asked about first.
struct Made {
    folder: PathBuf,
    /// What is said once it is open.
    said: String,
    /// Whether it is trained then, instead of showing its model.
    trains: bool,
}

/// A project the person chose that could not be opened.
struct OpenFailed {
    failure: CoreFailure,
    /// Whether the card was scrolled into view, once.
    in_view: bool,
}

impl OpenFailed {
    /// Draws the card; returns whether to choose another folder, or that the person is done
    /// with it.
    fn ui(&mut self, ui: &mut Ui, texts: &UiTexts) -> Option<bool> {
        let content = failure_card(
            texts,
            texts.text("recent.failed_title"),
            texts.text("failure.what"),
            texts.text("failure.fix"),
            &self.failure,
            vec![
                texts.text("recent.other_folder"),
                texts.text("recent.dismiss"),
            ],
        );
        let shown = ui.push_id("open_failed", |ui| message_card(ui, &content));
        if !self.in_view {
            self.in_view = true;
            shown.response.scroll_to_me(None);
        }
        ui.add_space(theme(ui).metrics().gap_m);
        shown.inner.map(|pressed| pressed == 0)
    }
}

/// The view of the area Start.
pub struct StartArea {
    templates: Templates,
    /// Made at the first update, when the EasyLabs folder is known.
    learning: Option<Learning>,
    recent: Recent,
    old_projects: OldProjects,
    runs: RunCount,
    facts: WindowFacts,
    registry: Option<ActionRegistry>,
    page: Page,
    /// Whether another page was turned to since the main pane was drawn.
    turned: bool,
    /// Whether the first control of the page gets the keyboard, the next time it is drawn.
    takes_keyboard: bool,
    answers: Answers,
    /// What a screen reader is to be told once the page is drawn, which shows it already.
    spoken: Option<String>,
    limits: LearnLimits,
    /// What the window showed when each task step was first opened in this session, by
    /// lesson and step: a task counts only what was done since.
    opened: BTreeMap<(String, String), Opened>,
    /// The project folder the person goes on with: once it is open, its model is shown.
    going_on: Option<PathBuf>,
    /// The project made last, until it is open: then its model is shown or trained.
    made: Option<Made>,
    /// Why the project chosen last could not be opened, until it is dealt with.
    open_failed: Option<OpenFailed>,
    /// Whether the side pane was drawn in the frame before this one.
    side_in_view: bool,
    /// Whether it was drawn in this frame so far.
    side_drawn: bool,
    /// Whether there is no project it could list.
    side_empty: bool,
    /// Whether the window was in front in the frame before this one.
    in_front: bool,
}

impl std::fmt::Debug for StartArea {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StartArea")
            .field("page", &self.page)
            .finish_non_exhaustive()
    }
}

impl Default for StartArea {
    fn default() -> Self {
        Self::new()
    }
}

impl StartArea {
    /// The area without a source of templates: they come with the computing core.
    pub fn new() -> Self {
        Self::with_templates(Arc::new(NoTemplates))
    }

    /// The area with the templates of `source`.
    pub fn with_templates(source: Arc<dyn TemplateSource>) -> Self {
        Self {
            templates: Templates::new(source),
            learning: None,
            recent: Recent::default(),
            old_projects: OldProjects::default(),
            runs: RunCount::default(),
            facts: WindowFacts::default(),
            registry: ActionRegistry::standard().ok(),
            page: Page::Overview,
            turned: false,
            takes_keyboard: false,
            answers: Answers::default(),
            spoken: None,
            limits: default_limits(),
            opened: BTreeMap::new(),
            going_on: None,
            made: None,
            open_failed: None,
            side_in_view: true,
            side_drawn: false,
            side_empty: false,
            in_front: true,
        }
    }

    /// The same area, reading own lessons and the progress files within `limits`.
    #[must_use]
    pub fn with_limits(mut self, limits: LearnLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Whether a background task of the area runs.
    pub fn is_busy(&self) -> bool {
        self.templates.is_busy()
            || self.learning.as_ref().is_some_and(Learning::is_busy)
            || self.recent.is_busy()
            || self.old_projects.is_busy()
            || self.runs.is_busy()
    }

    /// The commands whose running the window sees: making a project, while there are
    /// templates.
    fn observed(&self) -> Vec<&'static str> {
        if self.templates.available() {
            vec![NEW_COMMAND]
        } else {
            Vec::new()
        }
    }

    /// Opens `lesson` at its first step that is not done.
    fn open_lesson(&mut self, lesson: String) {
        let step = self
            .learning
            .as_ref()
            .and_then(Learning::ready)
            .and_then(|ready| {
                let found = ready.catalog.lesson(&lesson)?;
                let next = ready.progress.next_step(found)?;
                found.steps.iter().position(|step| step.id == next.id)
            })
            .unwrap_or(0);
        self.page = Page::Lesson(LessonPlace { lesson, step });
    }

    /// Shows the templates on the overview, the keyboard on the first of them.
    fn show_templates(&mut self, ctx: &mut AreaContext<'_>) {
        self.page = Page::Overview;
        to_front(ctx);
        if self.templates.available() {
            self.templates.focus_first();
        } else {
            let text = ctx.texts.text("templates.coming_title");
            ctx.request(ShellRequest::Announce(text));
        }
    }

    /// Goes on with the project in `folder`: shows its model, once it is open.
    fn go_on(&mut self, folder: PathBuf, ctx: &mut AreaContext<'_>) {
        let open = ctx.state.project.as_ref();
        if open.is_some_and(|project| project.info.folder == folder) {
            ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Design)));
        } else {
            self.going_on = Some(folder.clone());
            ctx.request(ShellRequest::OpenProjectAt(folder));
        }
    }

    /// The task step shown, if the page shows one: its lesson and step.
    fn task_shown(&self) -> Option<(String, String)> {
        let Page::Lesson(place) = &self.page else {
            return None;
        };
        let ready = self.learning.as_ref().and_then(Learning::ready)?;
        let lesson = ready.catalog.lesson(&place.lesson)?;
        let index = place.step.min(lesson.steps.len().saturating_sub(1));
        let step = lesson.steps.get(index)?;
        matches!(step.kind, StepKind::Task { .. }).then(|| (lesson.id.clone(), step.id.clone()))
    }

    /// Records what the window shows when a task step is opened, the first time it is shown
    /// in this session, and what has become known since.
    fn mark_opened(&mut self) {
        if let Some(key) = self.task_shown() {
            let facts = &self.facts;
            self.opened
                .entry(key)
                .or_insert_with(|| Opened::take(facts))
                .catch_up(facts);
        }
    }

    /// Does what the person asked for and, if that shows another step of a lesson, says which.
    /// Without that, what was said about the step before, for example that it is done, would
    /// stay in the status bar as if it were about the one shown now.
    fn act(&mut self, act: Act, ctx: &mut AreaContext<'_>) {
        let before = self.page.clone();
        self.carry_out(act, ctx);
        if self.page == before {
            return;
        }
        self.turned = true;
        // Whoever turns to another page leaves a project that could not be made behind.
        self.templates.forget_failure();
        let Page::Lesson(place) = &self.page else {
            return;
        };
        let ready = self.learning.as_ref().and_then(Learning::ready);
        if let Some(lesson) = ready.and_then(|ready| ready.catalog.lesson(&place.lesson)) {
            let text = step_of(ctx.texts, place.step, lesson.steps.len());
            ctx.request(ShellRequest::Announce(text));
        }
    }

    fn carry_out(&mut self, act: Act, ctx: &mut AreaContext<'_>) {
        if let Act::OpenLesson(lesson) = act {
            self.open_lesson(lesson);
            return;
        }
        if let Act::ContinueProject(folder) = act {
            self.go_on(folder, ctx);
            return;
        }
        if act == Act::MakeModel {
            if let Some(text) = self.templates.being_made(ctx.texts) {
                // One at a time. The button stays as it is, so that it keeps the keyboard.
                ctx.request(ShellRequest::Announce(text));
            } else if !self.templates.ask_first() {
                self.show_templates(ctx);
            }
            return;
        }
        let Some(learning) = self.learning.as_mut() else {
            return;
        };
        match act {
            Act::ShowOverview => self.page = Page::Overview,
            Act::OpenLesson(_) | Act::ContinueProject(_) | Act::MakeModel => {}
            Act::Step(index) => {
                if let Page::Lesson(place) = &mut self.page {
                    place.step = index;
                }
            }
            Act::BackToLesson(place) => self.page = Page::Lesson(place),
            Act::Confirm { lesson, step, next } => {
                if learning.confirm(&lesson, &step).is_ok()
                    && next
                    && let Page::Lesson(place) = &mut self.page
                {
                    place.step += 1;
                }
            }
            Act::Record { lesson, step } => {
                let key = (lesson.clone(), step.clone());
                // A step at a place this window does not have is never checked.
                let place_built = learning
                    .ready()
                    .and_then(|ready| ready.catalog.lesson(&lesson))
                    .and_then(|found| found.steps.iter().find(|one| one.id == step))
                    .is_some_and(|found| found.place.is_none_or(|place| ctx.built.has(place)));
                if place_built
                    && let Some(opened) = self.opened.get(&key)
                    && let Ok(easylabs_learn::ConditionStatus::Met) =
                        learning.check_task_since(&lesson, &step, &self.facts, opened)
                {
                    ctx.request(ShellRequest::Announce(ctx.texts.text("lesson.met")));
                }
            }
            Act::TakeProject { lesson, step } => {
                if ctx.state.project.is_some()
                    && let Ok(easylabs_learn::ConditionStatus::Met) =
                        learning.check_task(&lesson, &step, &self.facts.with_open_project())
                {
                    ctx.request(ShellRequest::Announce(ctx.texts.text("lesson.met")));
                }
            }
            Act::CountRuns { again } => self.runs.ask(ctx, again),
            Act::ByHand { lesson, step } => {
                if learning.tick_off_by_hand(&lesson, &step).is_ok() {
                    let text = ctx.texts.text("lesson.done_by_hand");
                    ctx.request(ShellRequest::Announce(text));
                }
            }
            Act::Answer {
                lesson,
                step,
                chosen,
            } => {
                if let Ok(grade) = learning.answer(&lesson, &step, &chosen) {
                    let key = if grade.passed {
                        "lesson.passed_announced"
                    } else {
                        "lesson.failed_announced"
                    };
                    // It stands below the answer. In the status bar it would stand twice.
                    self.spoken = Some(ctx.texts.text(key));
                    self.answers.chosen = chosen.into_iter().collect();
                    self.answers.grade = Some(grade);
                }
            }
            Act::StartOver(lesson) => {
                learning.start_over(&lesson);
                // What the window showed when the steps were opened before counts for
                // nothing now: each step records it anew when it is opened again.
                self.opened.retain(|(known, _), _| *known != lesson);
                self.answers = Answers::default();
                self.page = Page::Lesson(LessonPlace { lesson, step: 0 });
            }
            Act::OpenGlossary { entry, back } => {
                self.page = Page::Glossary(GlossaryPlace {
                    query: String::new(),
                    entry,
                    back,
                    focus_search: true,
                    just_chosen: true,
                });
            }
            Act::GlossaryEntry(entry) => {
                if let Page::Glossary(place) = &mut self.page {
                    place.entry = Some(entry);
                    place.just_chosen = true;
                }
            }
            Act::ChooseOwnFolder => learning.choose_own_folder(ctx),
            Act::ReadOwnAgain => learning.read_own_again(ctx),
            Act::StopOwnFolder => learning.set_own_folder(None, ctx),
            Act::SetAside => learning.put_damaged_aside(ctx),
            Act::Shell(request) => ctx.request(request),
        }
        // What changed is written at once, so that a window asked to close in this frame
        // waits for it.
        learning.poll_save(ctx);
    }

    /// The main pane: the page shown.
    fn main_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let mut acts = Vec::new();
        let observed = self.observed();
        let project_open = ctx.state.project.is_some();
        self.facts.finished_runs = self.runs.get(ctx);
        self.mark_opened();
        let opened = self.task_shown().and_then(|key| self.opened.get(&key));
        let Some(learning) = self.learning.as_ref() else {
            return;
        };
        if std::mem::take(&mut self.turned) {
            // In a low window the whole pane scrolls. The new page begins at its top, where the
            // strip with the way on stands then.
            ui.scroll_to_cursor_animation(None, ScrollAnimation::none());
        }
        let earlier = self.recent.had_earlier();
        let widest = match &self.page {
            Page::Overview | Page::Lesson(_) => {
                COLUMN_LINES * ui.text_style_height(&TextStyle::Body)
            }
            // Lists and texts side by side.
            Page::Glossary(_) | Page::OldProject => f32::INFINITY,
        };
        let step = match (&self.page, learning.ready()) {
            (Page::Lesson(place), Some(ready)) => {
                step_at(ready, place).map(|(lesson, index)| (ready, lesson, index))
            }
            _ => None,
        };
        if let Some((ready, lesson, index)) = step {
            page::footer(ui, "start.lesson", |ui| {
                column(ui, widest, |ui| {
                    page::button_row(ui, |ui| {
                        step_buttons(ui, ctx.texts, ready, lesson, index, &mut acts);
                    });
                });
            });
        } else if !self.side_in_view {
            page::footer(ui, "start.open", |ui| {
                column(ui, widest, |ui| open_ui(ui, ctx, earlier));
            });
        }
        let salt = match &self.page {
            // Every step begins at its first line.
            Page::Lesson(place) => IdSalt::new(("start.main", &place.lesson, place.step)),
            _ => IdSalt::new("start.main"),
        };
        let mut open_again = None;
        let page_ui = |ui: &mut Ui| {
            if let Some(failed) = &mut self.open_failed {
                open_again = failed.ui(ui, ctx.texts);
            }
            match &mut self.page {
                Page::Overview => overview_ui(
                    ui,
                    ctx,
                    learning,
                    &mut self.templates,
                    &self.recent,
                    &mut acts,
                ),
                Page::Lesson(place) => match learning.ready() {
                    Some(ready) => {
                        // A task may have asked for the project that could not be made.
                        self.templates.failed_ui(ui, ctx);
                        let view = StepView {
                            facts: &self.facts,
                            observed: &observed,
                            project_open,
                            offers_open: !self.side_in_view,
                            registry: self.registry.as_ref(),
                            can_make_projects: self.templates.available(),
                            not_made: self.templates.has_failed(),
                            opened,
                            count_failed: self.runs.has_failed(ctx),
                        };
                        reader_ui(ui, ctx, ready, place, &view, &mut self.answers, &mut acts);
                    }
                    None => lessons_ui(ui, ctx, learning, false, &mut acts),
                },
                Page::Glossary(place) => match &learning.state {
                    State::Ready(ready) => glossary_ui(ui, ctx, ready, place, &mut acts),
                    _ => lessons_ui(ui, ctx, learning, false, &mut acts),
                },
                Page::OldProject => {
                    if self.old_projects.ui(ui, ctx) {
                        acts.push(Act::ShowOverview);
                    }
                }
            }
        };
        // The strip below goes when there is a project to list. With ids that do not depend on
        // it, what has the keyboard focus on the page keeps it.
        let scope = UiBuilder::new().scope_id(Id::unique("easylabs.start.main"));
        // The controls of the page come after all that is drawn already.
        let first = std::mem::take(&mut self.takes_keyboard)
            .then(|| focus::controls(ui.ctx(), ui.layer_id()).len());
        ui.scope_builder(scope, |ui| {
            ScrollArea::vertical()
                .id_salt(salt)
                .auto_shrink([false, false])
                .show(ui, |ui| column(ui, widest, page_ui));
        });
        if let Some(first) = first {
            let controls = focus::controls(ui.ctx(), ui.layer_id());
            if let Some(control) = controls.get(first) {
                ui.memory_mut(|memory| memory.request_focus(*control));
            }
        }
        if let Some(again) = open_again {
            self.open_failed = None;
            if again {
                ctx.request(ShellRequest::Run(ActionId::OpenProject));
            }
        }
        for act in acts {
            self.act(act, ctx);
        }
        if let Some(text) = self.spoken.take() {
            a11y::announce(ui.ctx(), text);
        }
    }
}

impl AreaView for StartArea {
    fn area(&self) -> Area {
        Area::Start
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        let limits = self.limits;
        self.learning
            .get_or_insert_with(|| Learning::new(LearnFiles::in_home(&ctx.services.home), limits))
            .update(ctx);
        if let Some((project, trains)) = self.templates.update(ctx) {
            // Its folder is there now, also if the list called it gone a moment ago.
            self.recent.look_again();
            self.facts.commands.push(NEW_COMMAND.to_owned());
            let name = title_of_project(&project);
            self.made = Some(Made {
                folder: project.folder.clone(),
                said: ctx
                    .texts
                    .format("templates.created", &[("name", name.as_str())]),
                trains,
            });
            // It is listed also if the person stays with the open project after all.
            self.recent.look_again();
            ctx.request(ShellRequest::ProjectOpened(project));
        }
        self.recent.update(ctx);
        let empty = self.recent.is_empty(ctx);
        if empty != self.side_empty {
            self.side_empty = empty;
            if ctx.state.arrangement == Arrangement::Simple {
                // The side pane comes or goes with this frame ([`AreaView::simple_layout`]). Where
                // it is a tab, because the window is small, the next frame sets this right.
                self.side_in_view = !empty;
            }
        }
        if self.old_projects.update(ctx) {
            self.page = Page::OldProject;
            to_front(ctx);
        }
        if self.facts.milestones != ctx.state.milestones {
            self.facts.milestones.clone_from(&ctx.state.milestones);
        }
        if self.runs.update(ctx) {
            self.facts.finished_runs = self.runs.get(ctx);
        }
    }

    fn pane_status(&self, pane: PaneKind, texts: &UiTexts) -> String {
        if pane != PaneKind::Templates {
            return String::new();
        }
        match &self.page {
            Page::Overview => String::new(),
            Page::Glossary(_) => texts.text("glossary.title"),
            Page::OldProject => old_project::title(texts),
            Page::Lesson(place) => self
                .learning
                .as_ref()
                .and_then(Learning::ready)
                .and_then(|ready| ready.catalog.lesson(&place.lesson))
                .map(|lesson| title_of(lesson, texts.language()))
                .unwrap_or_default(),
        }
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        match pane {
            PaneKind::Recent => {
                self.side_drawn = true;
                self.recent.ui(ui, ctx);
            }
            _ => {
                // The side pane comes when there is a project to list, for example in the middle
                // of a lesson. With ids that do not depend on it, the page keeps the keyboard
                // focus then and stays scrolled where it is.
                let scope = UiBuilder::new().scope_id(Id::unique("easylabs.start.page"));
                ui.scope_builder(scope, |ui| self.main_ui(ui, ctx));
            }
        }
    }

    fn take_keyboard(&mut self) {
        self.takes_keyboard = true;
    }

    /// Without a project to list, the side pane would only say that there is none.
    fn simple_layout(&self) -> Option<DockLayout> {
        self.side_empty
            .then_some(DockLayout::Pane(PaneKind::Templates))
    }

    fn run_action(&mut self, action: ActionId, ctx: &mut AreaContext<'_>) -> bool {
        if action == ActionId::TakeOverProject {
            self.page = Page::OldProject;
            self.old_projects.open();
            to_front(ctx);
            return true;
        }
        if action != ActionId::NewProject {
            return false;
        }
        self.show_templates(ctx);
        true
    }

    fn take_over(&mut self, folder: PathBuf, what: NoProject, ctx: &mut AreaContext<'_>) {
        self.open_failed = None;
        self.page = Page::OldProject;
        self.old_projects.offer(folder, what, ctx);
        to_front(ctx);
    }

    /// The panes of the frame are drawn: whether the side pane is in view decides whether
    /// "Open project…" stands on the page as well, from the next frame on.
    fn overlay_ui(&mut self, window: &egui::Context, ctx: &mut AreaContext<'_>) {
        let drawn = std::mem::take(&mut self.side_drawn);
        // While another program was in front, the person may have moved or deleted a project.
        let in_front = window.input(|input| input.focused);
        if in_front && !self.in_front {
            self.recent.look_again();
        }
        self.in_front = in_front;
        // A take-over goes on while another area is shown.
        self.old_projects.closing_ui(window, ctx);
        if ctx.state.area != Area::Start {
            self.templates.drop_question();
            return;
        }
        if drawn != self.side_in_view {
            self.side_in_view = drawn;
            window.request_repaint();
        }
        let listed = self.page == Page::Overview;
        self.templates
            .question_ui(window, ctx, self.recent.names(), listed);
    }

    fn holds_close(&self) -> bool {
        self.old_projects.holds_close()
    }

    fn ask_before_closing(&mut self, _ctx: &mut AreaContext<'_>) {
        self.old_projects.ask_before_closing();
    }

    fn question(&self) -> Option<RunQuestion> {
        if self.old_projects.asks_before_closing() {
            return Some(RunQuestion::BreakOffTakeOver);
        }
        self.templates.asks().then_some(RunQuestion::NewProject)
    }

    fn drop_question(&mut self) {
        self.templates.drop_question();
    }

    fn project_changed(&mut self, ctx: &mut AreaContext<'_>) {
        let open = ctx.state.project.as_ref();
        let open = open.map(|project| project.info.folder.clone());
        let going_on = self.going_on.take();
        let made = self
            .made
            .take()
            .filter(|made| open.as_ref() == Some(&made.folder));
        let trains = made.as_ref().is_some_and(|made| made.trains);
        // A lesson stays where it is while the person follows it: its step says by itself that
        // the project is there, and the next one leads on.
        let in_lesson = matches!(self.page, Page::Lesson(_));
        let shows_model = if made.is_some() {
            !in_lesson
        } else {
            going_on.is_some() && going_on == open
        };
        if let Some(made) = made {
            ctx.request(ShellRequest::Announce(made.said));
        }
        if trains {
            ctx.request(ShellRequest::TrainNow);
        } else if shows_model {
            ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Design)));
        }
        self.open_failed = None;
        self.runs.forget();
        self.facts.finished_runs = None;
        for opened in self.opened.values_mut() {
            opened.project_changed();
        }
    }

    fn runs_removed(&mut self, _gone: &[RunId], _ctx: &mut AreaContext<'_>) {
        self.runs.runs_changed();
    }

    fn is_saving(&self) -> bool {
        self.learning.as_ref().is_some_and(Learning::is_saving)
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        self.templates.cancel(task)
            || self.old_projects.cancel(task)
            || self
                .learning
                .as_ref()
                .is_some_and(|learning| learning.cancel(task))
    }

    fn open_failed(&mut self, failure: &CoreFailure, ctx: &mut AreaContext<'_>) -> bool {
        self.going_on = None;
        self.open_failed = Some(OpenFailed {
            failure: failure.clone(),
            in_view: false,
        });
        to_front(ctx);
        true
    }

    /// A lesson that was open stays one click away.
    fn show_term(&mut self, term: &str, ctx: &mut AreaContext<'_>) {
        let back = match &self.page {
            Page::Overview | Page::OldProject => None,
            Page::Lesson(place) => Some(place.clone()),
            Page::Glossary(place) => place.back.clone(),
        };
        let entry = Some(term.to_owned());
        self.act(Act::OpenGlossary { entry, back }, ctx);
        to_front(ctx);
    }
}

/// Brings the page to the front. In a small window the projects can stand in its place, behind a
/// tab of their own: what was asked for there, with a key or in another area would not be seen.
fn to_front(ctx: &mut AreaContext<'_>) {
    ctx.request(ShellRequest::ShowPane(PaneKind::Templates));
}

/// Draws `add` in a column in the middle of `ui`, at most `widest` wide.
fn column<R>(ui: &mut Ui, widest: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut place = ui.available_rect_before_wrap();
    let spare = (place.width() - widest).max(0.0);
    place.min.x += f32::midpoint(0.0, spare).round();
    place.set_width(place.width().min(widest));
    let builder = UiBuilder::new()
        .max_rect(place)
        .layout(Layout::top_down(Align::Min));
    ui.scope_builder(builder, add).inner
}

/// The name of a project for people, with hidden characters written out.
fn title_of_project(project: &easylabs_workbench::ProjectInfo) -> String {
    text::visible_line(&project.file.name)
}
