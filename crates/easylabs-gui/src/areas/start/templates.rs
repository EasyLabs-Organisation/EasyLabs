//! Templates: where a new project starts from. The area gets them through
//! [`TemplateSource`]; until the computing core brings templates, [`NoTemplates`] says so.

use super::naming::{Decision, Naming, short_title};
use super::text::visible_line;
use super::view::{failure_card, note};
use crate::areas::folders::{named_beside, names_in};
use crate::{AreaContext, GuiError, UiTexts};
use easylabs_egui_kit::{
    ActionButton, Icon, Tile, ViewState, message_card, page, state_view, theme, tile_grid,
};
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{
    Core, CoreFailure, Msg, NewProject, ProjectInfo, TaskContext, TaskHandle, TaskId, TaskPoll,
    TemplateInfo,
};
use egui::{Context, Id, Rect, Ui};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Where the area Start gets its templates from, and how it makes a project from one.
///
/// Both methods that do work are called from a background task, never while a frame is
/// drawn. A source that cannot give templates at all says so with
/// [`TemplateSource::available`]; the area then explains why there are none instead of
/// showing an empty list.
pub trait TemplateSource: Send + Sync {
    /// Whether this source can give templates at all.
    fn available(&self) -> bool;

    /// The templates: name, title and explanation in both languages, and how much each
    /// asks of the person who starts from it.
    fn templates(&self) -> Result<Vec<TemplateInfo>, CoreFailure>;

    /// Makes a project from a template, as `request` says, and gives the project.
    /// Reports progress through `task` and stops early when it is cancelled, leaving
    /// nothing half made.
    fn create_project(
        &self,
        request: &NewProject,
        task: &TaskContext,
    ) -> Result<ProjectInfo, CoreFailure>;
}

/// No templates: what a window without a core shows.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoTemplates;

impl TemplateSource for NoTemplates {
    fn available(&self) -> bool {
        false
    }

    fn templates(&self) -> Result<Vec<TemplateInfo>, CoreFailure> {
        Ok(Vec::new())
    }

    fn create_project(
        &self,
        _request: &NewProject,
        _task: &TaskContext,
    ) -> Result<ProjectInfo, CoreFailure> {
        let error = GuiError::NoTemplates;
        Err(CoreFailure::other(error.code(), error.to_string()))
    }
}

/// The templates of a core, through its gateway [`Core`].
#[derive(Clone)]
pub struct CoreTemplates {
    core: Arc<dyn Core>,
}

impl CoreTemplates {
    /// The templates of `core`.
    pub fn new(core: Arc<dyn Core>) -> Self {
        Self { core }
    }
}

impl std::fmt::Debug for CoreTemplates {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CoreTemplates")
            .finish_non_exhaustive()
    }
}

impl TemplateSource for CoreTemplates {
    fn available(&self) -> bool {
        true
    }

    fn templates(&self) -> Result<Vec<TemplateInfo>, CoreFailure> {
        self.core.templates()
    }

    fn create_project(
        &self,
        request: &NewProject,
        task: &TaskContext,
    ) -> Result<ProjectInfo, CoreFailure> {
        self.core.create_project(request, task)
    }
}

/// What the area knows of the templates.
enum List {
    /// Not asked yet.
    NotAsked,
    /// Being read.
    Reading(TaskHandle<Vec<TemplateInfo>>),
    /// Read.
    Ready(Vec<TemplateInfo>),
    /// Reading failed.
    Failed(CoreFailure),
}

/// A project being made from a template.
struct Making {
    /// What the person answered.
    naming: Naming,
    /// The folder its own folder is made in.
    parent: PathBuf,
    task: TaskHandle<Box<ProjectInfo>>,
}

/// A project that could not be made.
struct Failed {
    naming: Naming,
    /// The folder its own folder was to be made in.
    parent: PathBuf,
    failure: CoreFailure,
    /// Whether the card that says so was scrolled into view, once.
    in_view: bool,
}

/// The templates of the area and the project being made from one.
pub struct Templates {
    source: Arc<dyn TemplateSource>,
    list: List,
    /// The question what the next project is to be called, while it is on screen.
    naming: Option<Naming>,
    making: Option<Making>,
    failed: Option<Failed>,
    /// The template that takes the keyboard focus the next time it is drawn.
    focus: Option<Focus>,
}

/// Which template takes the keyboard focus.
enum Focus {
    /// The first: "New project" asks for it.
    First,
    /// The one with this id: the question about a project from it was cancelled, so whoever
    /// works with the keyboard goes on where they were.
    Back(String),
}

impl Templates {
    /// The templates of `source`; nothing is read before the area is first updated.
    pub fn new(source: Arc<dyn TemplateSource>) -> Self {
        Self {
            source,
            list: List::NotAsked,
            naming: None,
            making: None,
            failed: None,
            focus: None,
        }
    }

    /// Whether the source can give templates at all.
    pub fn available(&self) -> bool {
        self.source.available()
    }

    /// Whether a background task of the templates runs.
    pub fn is_busy(&self) -> bool {
        matches!(self.list, List::Reading(_)) || self.making.is_some()
    }

    /// What is said of the project being made, if one is.
    pub fn being_made(&self, texts: &UiTexts) -> Option<String> {
        let name = visible_line(self.making.as_ref()?.naming.name());
        Some(texts.format("templates.creating", &[("name", name.as_str())]))
    }

    /// Whether the last project could not be made, and the person has not dealt with it.
    pub fn has_failed(&self) -> bool {
        self.failed.is_some()
    }

    /// Says no more of a project that could not be made.
    pub fn forget_failure(&mut self) {
        self.failed = None;
    }

    /// Lets the first template take the keyboard focus the next time it is drawn.
    pub fn focus_first(&mut self) {
        self.focus = Some(Focus::First);
    }

    /// Asks what a project from the first template is to be called; `false` while no template
    /// is known.
    pub fn ask_first(&mut self) -> bool {
        let first = match &self.list {
            List::Ready(list) => list.first().cloned(),
            _ => None,
        };
        let known = first.is_some();
        if let Some(template) = first {
            self.ask(template);
        }
        known
    }

    /// Asks what a project from `template` is to be called.
    fn ask(&mut self, template: TemplateInfo) {
        self.failed = None;
        self.naming = Some(Naming::new(template));
    }

    /// Starts reading the templates if that was not done, and looks at the tasks. Gives the
    /// project once one is made, and whether it is to be trained as soon as it is open.
    pub fn update(&mut self, ctx: &AreaContext<'_>) -> Option<(Box<ProjectInfo>, bool)> {
        if matches!(self.list, List::NotAsked) && self.source.available() {
            self.read(ctx);
        }
        if let List::Reading(task) = &self.list {
            match task.poll() {
                TaskPoll::Running(_) => {}
                TaskPoll::Done(Ok(found)) => self.list = List::Ready(found),
                TaskPoll::Done(Err(failure)) => self.list = List::Failed(failure),
                TaskPoll::Cancelled | TaskPoll::Collected => self.list = List::NotAsked,
            }
        }
        let making = self.making.as_ref()?;
        match making.task.poll() {
            TaskPoll::Running(_) => None,
            TaskPoll::Done(Ok(project)) => {
                let trains = making.naming.trains();
                self.making = None;
                Some((project, trains))
            }
            TaskPoll::Done(Err(failure)) => {
                let Making { naming, parent, .. } = self.making.take()?;
                if !failure.is_cancelled() {
                    self.failed = Some(Failed {
                        naming,
                        parent,
                        failure,
                        in_view: false,
                    });
                }
                None
            }
            TaskPoll::Cancelled | TaskPoll::Collected => {
                self.making = None;
                None
            }
        }
    }

    fn read(&mut self, ctx: &AreaContext<'_>) {
        let source = Arc::clone(&self.source);
        let task = ctx
            .tasks
            .spawn(Msg::new("task.load_templates"), false, move |_| {
                source.templates()
            });
        self.list = List::Reading(task);
    }

    /// Whether the question what the next project is to be called is on screen.
    pub fn asks(&self) -> bool {
        self.naming.is_some()
    }

    /// Takes the question off the screen; no project is made.
    pub fn drop_question(&mut self) {
        if let Some(naming) = self.naming.take() {
            naming.withdraw();
        }
    }

    /// Draws the question, if a template was chosen, and does what the person decides.
    /// `taken` are the names in the folder all projects go to; `listed` says whether the
    /// question lies over the list of the templates.
    pub fn question_ui(
        &mut self,
        window: &Context,
        ctx: &AreaContext<'_>,
        taken: &BTreeSet<String>,
        listed: bool,
    ) {
        let Some(naming) = &mut self.naming else {
            return;
        };
        match naming.ui(window, ctx, taken) {
            None => {}
            Some(Decision::Cancel) => {
                if listed {
                    self.focus = Some(Focus::Back(naming.template().id.clone()));
                }
                self.drop_question();
                window.request_repaint();
            }
            Some(Decision::Make) => {
                if let Some(naming) = self.naming.take() {
                    naming.withdraw();
                    self.make(naming, ctx);
                }
            }
        }
    }

    /// Makes the project the person asked for with `naming`.
    fn make(&mut self, naming: Naming, ctx: &AreaContext<'_>) {
        self.failed = None;
        let source = Arc::clone(&self.source);
        let language = ctx.texts.language();
        let template = naming.template().id.clone();
        let name = naming.name().to_owned();
        let parent = naming.parent(ctx.projects_folder).to_path_buf();
        let place = parent.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("task.create_project"), true, move |task| {
                // Looked up again: the name may be taken since the question was asked.
                let free = named_beside(&names_in(&place), &name, &template);
                let request = NewProject {
                    template,
                    folder: place.join(free.folder),
                    name: free.name,
                    profile: SafetyProfile::Learning,
                    language,
                };
                source.create_project(&request, task).map(Box::new)
            });
        self.making = Some(Making {
            naming,
            parent,
            task,
        });
    }

    /// Cancels the task `id` if it is one of the templates; `true` if it was.
    pub fn cancel(&self, id: TaskId) -> bool {
        match &self.making {
            Some(making) if making.task.id() == id => making.task.cancel(),
            _ => self.naming.as_ref().is_some_and(|naming| naming.cancel(id)),
        }
    }

    /// Whether the page can put one first step in front ([`Templates::first_model_ui`]). It can
    /// while the list is still read, too, so that the page has its shape from the first frame
    /// on; without templates the section of the list says why there are none.
    pub fn offers_first_model(&self) -> bool {
        let none = match &self.list {
            List::NotAsked | List::Reading(_) => false,
            List::Ready(list) => list.is_empty(),
            List::Failed(_) => true,
        };
        self.source.available() && !none
    }

    /// Draws the first step of someone who has no project yet: one button that makes a project
    /// from the first template, without a question, and has it trained. This card also says
    /// what becomes of a project from the list below it.
    pub fn first_model_ui(&mut self, ui: &mut Ui, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        let title = texts.text("templates.first_title");
        let hint = texts.text("templates.first_hint");
        page::section(ui, "start.first_step", &title, Some(&hint), |ui| {
            self.failed_ui(ui, ctx);
            let first = match &self.list {
                List::Ready(list) if self.making.is_none() => list.first(),
                _ => None,
            };
            let button = ActionButton::new(&texts.text("templates.train_now")).icon(Icon::Play);
            // After a failure the main action is the one of its card: to try again.
            let button = if self.failed.is_none() {
                button.primary()
            } else {
                button
            };
            let pressed = ui.add_enabled(first.is_some(), button).clicked();
            if let Some(template) = first.filter(|_| pressed).cloned() {
                self.failed = None;
                let name = texts.text("templates.first_name");
                self.make(Naming::first(template, name), ctx);
            }
            self.making_ui(ui, texts);
        });
    }

    /// Draws all templates in a section called `title`. With `states` the section says what
    /// becomes of a project being made; otherwise the card of the first step does.
    pub fn list_section_ui(
        &mut self,
        ui: &mut Ui,
        ctx: &AreaContext<'_>,
        title: &str,
        states: bool,
    ) {
        let texts = ctx.texts;
        let listed = matches!(&self.list, List::Ready(list) if !list.is_empty());
        let hint = listed.then(|| texts.text("templates.hint"));
        page::section(ui, "start.templates", title, hint.as_deref(), |ui| {
            if !self.source.available() {
                let title = texts.text("templates.coming_title");
                let hint = texts.text("templates.coming_hint");
                note(ui, &title, &hint);
                return;
            }
            if states {
                self.failed_ui(ui, ctx);
                self.making_ui(ui, texts);
            }
            self.content_ui(ui, ctx);
        });
    }

    /// The templates, or what is read, why they could not be read, or that there are none. One
    /// project is made at a time; until it is there, the templates wait.
    fn content_ui(&mut self, ui: &mut Ui, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        let mut retry = false;
        match &self.list {
            List::NotAsked | List::Reading(_) => {
                let label = texts.text("templates.loading");
                state_view(
                    ui,
                    ViewState::Loading {
                        label: &label,
                        progress: None,
                        cancel: false,
                    },
                );
            }
            List::Failed(failure) => {
                let content = failure_card(
                    texts,
                    texts.text("templates.failed_title"),
                    texts.text("templates.failed_what"),
                    texts.text("templates.failed_fix"),
                    failure,
                    vec![texts.text("templates.retry")],
                );
                retry = ui
                    .push_id("read_failed", |ui| message_card(ui, &content))
                    .inner
                    == Some(0);
            }
            List::Ready(list) if list.is_empty() => {
                note(
                    ui,
                    &texts.text("templates.empty_title"),
                    &texts.text("templates.empty_hint"),
                );
            }
            List::Ready(_) => {
                ui.add_enabled_ui(self.making.is_none(), |ui| self.list_ui(ui, ctx));
            }
        }
        if retry {
            self.read(ctx);
        }
    }

    /// Which project is being made, and the way to stop that.
    fn making_ui(&self, ui: &mut Ui, texts: &UiTexts) {
        let (Some(making), Some(label)) = (&self.making, self.being_made(texts)) else {
            return;
        };
        let shown = state_view(
            ui,
            ViewState::Loading {
                label: &label,
                progress: None,
                cancel: true,
            },
        );
        if shown.cancel {
            making.task.cancel();
        }
    }

    /// Why the last project could not be made, and the ways on: the same once more, or
    /// another name or place.
    pub fn failed_ui(&mut self, ui: &mut Ui, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        let Some(failed) = &mut self.failed else {
            return;
        };
        let name = visible_line(failed.naming.name());
        let folder = visible_line(&failed.parent.to_string_lossy());
        let what = texts.format(
            "templates.create_failed_what",
            &[("name", name.as_str()), ("folder", folder.as_str())],
        );
        let mut content = failure_card(
            texts,
            texts.text("templates.create_failed_title"),
            what.clone(),
            texts.text("templates.failed_fix"),
            &failed.failure,
            vec![
                texts.text("templates.retry"),
                texts.text("templates.other_place"),
            ],
        );
        // The explanation of a known error says what went wrong, but not with which project and
        // where. That follows it: it ends with the path of a folder.
        if content.what != what {
            content.what = format!("{} {what}", content.what);
        }
        let shown = ui.push_id("create_failed", |ui| message_card(ui, &content));
        if !failed.in_view {
            // The button that was pressed may stand far from here.
            failed.in_view = true;
            shown.response.scroll_to_me(None);
        }
        ui.add_space(theme(ui).metrics().gap_m);
        let Some(pressed) = shown.inner else {
            return;
        };
        if let Some(Failed { naming, .. }) = self.failed.take() {
            if pressed == 0 {
                self.make(naming, ctx);
            } else {
                self.naming = Some(naming.ask_again());
            }
        }
    }

    /// The templates, a tile for each. Whoever chooses one is asked what the project is to be
    /// called; that question also tells the rest there is to know about it.
    fn list_ui(&mut self, ui: &mut Ui, ctx: &AreaContext<'_>) {
        let List::Ready(list) = &self.list else {
            return;
        };
        let texts = ctx.texts;
        let language = texts.language();
        let names: Vec<String> = list
            .iter()
            .map(|template| {
                let title = template.title.get(language);
                texts.format("templates.create", &[("title", title)])
            })
            .collect();
        let tiles: Vec<Tile<'_>> = list
            .iter()
            .zip(&names)
            .map(|(template, name)| {
                let title = short_title(template.title.get(language));
                Tile::new(title, template.summary.get(language))
                    .name(name)
                    .icon(picture(template))
            })
            .collect();
        let focus = self.focus.take().and_then(|focus| match focus {
            Focus::First => Some(0),
            Focus::Back(id) => list.iter().position(|template| template.id == id),
        });
        // The grid does not say which control a tile is, but it adds one for each, in order.
        let focus = focus.map(|index| clickable(ui).len() + index);
        let label = texts.text("templates.list");
        let chosen = tile_grid(ui, "start.template_tiles", &label, &tiles);
        if let Some((id, place)) = focus.and_then(|at| clickable(ui).get(at).copied()) {
            ui.ctx().memory_mut(|memory| memory.request_focus(id));
            ui.scroll_to_rect(place, None);
        }
        if let Some(template) = chosen.and_then(|index| list.get(index)).cloned() {
            self.ask(template);
        }
    }
}

/// The picture of a template: whether its model reads plain text or examples made for it.
fn picture(template: &TemplateInfo) -> Icon {
    if template.own_text {
        Icon::Text
    } else {
        Icon::Model
    }
}

/// What can be clicked in the layer of `ui`, in the order it was added in this frame, each with
/// its place.
fn clickable(ui: &Ui) -> Vec<(Id, Rect)> {
    let layer = ui.layer_id();
    ui.ctx().viewport(|viewport| {
        let widgets = viewport.this_pass.widgets.get_layer(layer);
        widgets
            .filter(|widget| widget.sense.senses_click())
            .map(|widget| (widget.id, widget.rect))
            .collect()
    })
}
