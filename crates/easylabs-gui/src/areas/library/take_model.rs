//! Taking a model that is on this computer into the open project, so that runs can start
//! from it. Loading a model stays a click of its own in the library; nothing here reaches
//! the network.
//!
//! A model of the project does not bring its graph yet, and the learning profile starts no run
//! from one. Both are said here, before the click and after it, so that nobody takes a model
//! and then finds out at the start of a run.

use super::numbers;
use super::open_data::{Action, Models};
use super::shown::visible;
use super::widgets;
use super::words::Words;
use crate::areas::data::free_name;
use crate::areas::{AreaContext, ShellRequest};
use crate::dialogs::{profile_key, profiles_up_to};
use easylabs_components::{LibraryKind, LibraryRow, LibraryState};
use easylabs_egui_kit::{CardContent, Severity, Sign, message_card, progress_row, theme};
use easylabs_ir::{SafetyProfile, file_name_key};
use easylabs_workbench::{
    ActionFacts, Area, Arg, CoreFailure, ModelInfo, ModelOffer, Msg, Progress, ProjectInfo,
    StartChoice, StartOrigin, TaskHandle, TaskId, TaskPoll, WbError,
};
use egui::Ui;
use std::sync::Arc;

/// The code of the core for a name that another model of the project has.
const NAME_TAKEN: &str = "EL-CORE-136";

/// A model being taken.
#[derive(Debug)]
struct Taking {
    /// The id of its entry.
    id: String,
    /// What the project is to call it.
    name: String,
    task: TaskHandle<ModelInfo>,
    progress: Option<Progress>,
}

/// How taking a model ended.
#[derive(Debug)]
struct Outcome {
    /// The id of its entry.
    id: String,
    /// What the project was to call it.
    name: String,
    result: Result<ModelInfo, CoreFailure>,
}

/// What the part knows of the open project.
#[derive(Debug, Clone)]
struct Project {
    /// The profile in effect; none if the project may only be read.
    profile: Option<SafetyProfile>,
    /// The freest profile it may get.
    wish: SafetyProfile,
}

impl From<&ProjectInfo> for Project {
    fn from(info: &ProjectInfo) -> Self {
        Self {
            profile: info.profile.profile(),
            wish: info.file.safety_profile.wish(),
        }
    }
}

/// Taking models into the project. Its place is in the details of the chosen entry, below
/// what can be done with the entry.
#[derive(Debug, Default)]
pub(crate) struct TakeModelPart {
    in_front: bool,
    project: Option<Project>,
    /// Reads what the project has.
    reading: Option<TaskHandle<Vec<StartChoice>>>,
    /// The models of the project, once read.
    models: Option<Vec<ModelInfo>>,
    /// Whether the core cannot take models at all.
    not_offered: bool,
    taking: Option<Taking>,
    /// How the last one ended.
    outcome: Option<Outcome>,
    /// The names the core refused because another model has them: `models` may be older, or
    /// missing.
    refused: Vec<String>,
}

/// The revision of `row` on this computer, if it is a whole model.
fn installed(row: &LibraryRow) -> Option<&str> {
    let revision = match &row.state {
        LibraryState::Present { revision, .. } => revision,
        LibraryState::UpdateAvailable { installed, .. } => installed,
        _ => return None,
    };
    (row.entry.kind == LibraryKind::Model).then_some(revision.as_str())
}

/// Whether the project may have given the entry `id` the name `name`: its id, or its id with a
/// number behind it, as [`free_name`] makes it.
fn is_name_of(id: &str, name: &str) -> bool {
    let Some(rest) = name.strip_prefix(id) else {
        return false;
    };
    let number = rest.strip_prefix('_').unwrap_or_default();
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    rest.is_empty() || is_number
}

impl TakeModelPart {
    /// Forgets everything of the project before and cancels the task of the part.
    pub(crate) fn forget(&mut self) {
        self.stop_reading();
        if let Some(taking) = self.taking.take() {
            taking.task.cancel();
        }
        *self = Self::default();
    }

    fn stop_reading(&mut self) {
        if let Some(task) = self.reading.take() {
            task.cancel();
        }
    }

    /// Called once per frame: the place to poll the task, and to remember whether a project
    /// is open.
    pub(crate) fn update(&mut self, ctx: &mut AreaContext<'_>) {
        self.project = ctx
            .state
            .project
            .as_ref()
            .map(|open| Project::from(&open.info));
        self.poll_reading();
        self.poll_taking(ctx);
        let in_front = ctx.state.area == Area::Library;
        let came = in_front && !self.in_front;
        self.in_front = in_front;
        if came {
            self.read(ctx);
        }
    }

    /// Reads which models the project has.
    fn read(&mut self, ctx: &AreaContext<'_>) {
        let Some(project) = ctx.state.project.as_ref().map(|open| open.info.clone()) else {
            return;
        };
        self.stop_reading();
        let core = Arc::clone(&ctx.services.core);
        self.reading = Some(ctx.tasks.spawn(
            Msg::new("start_weights.task_choices"),
            true,
            move |task| core.start_choices(&project, task),
        ));
    }

    fn poll_reading(&mut self) {
        let Some(task) = &self.reading else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(Ok(choices)) => {
                self.not_offered = false;
                self.models = Some(
                    choices
                        .into_iter()
                        .filter_map(|choice| match choice.origin {
                            StartOrigin::Model(model) => Some(model),
                            StartOrigin::Run { .. } => None,
                        })
                        .collect(),
                );
            }
            // Which models the project has is only a help here: the core says it again when
            // one is taken.
            TaskPoll::Done(Err(failure)) => {
                self.not_offered = failure.code == WbError::NotAvailable { method: "" }.code();
            }
            TaskPoll::Cancelled | TaskPoll::Collected => {}
        }
        self.reading = None;
    }

    fn poll_taking(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(taking) = &mut self.taking else {
            return;
        };
        let result = match taking.task.poll() {
            TaskPoll::Running(progress) => {
                taking.progress = progress;
                return;
            }
            TaskPoll::Done(result) => Some(result),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        let Some(Taking { id, name, .. }) = self.taking.take() else {
            return;
        };
        let Some(result) = result else {
            return;
        };
        if let Ok(words) = Words::new(ctx.texts) {
            let key = if result.is_ok() {
                "take_model.announce_done"
            } else {
                "take_model.announce_failed"
            };
            let line = words.f(key, &[("name", &visible(&name, false))]);
            ctx.request(ShellRequest::Announce(line));
        }
        if matches!(&result, Err(failure) if failure.code == NAME_TAKEN)
            && !self.refused.contains(&name)
        {
            self.refused.push(name.clone());
        }
        self.outcome = Some(Outcome { id, name, result });
        self.read(ctx);
    }

    /// The model of the project that is the entry `id` in `revision`, if the project has it.
    fn there(&self, id: &str, revision: &str) -> Option<&ModelInfo> {
        self.models.iter().flatten().find(|model| {
            model.revision == revision
                && is_name_of(id, &model.name)
                && !self.refused.contains(&model.name)
        })
    }

    /// What the project calls the entry `id` in `revision`, or is to call it: its id, with a
    /// number behind it if another model has that name. The runs of the project find a model by
    /// its name, so the other one keeps it.
    fn name_for(&self, id: &str, revision: &str) -> String {
        if let Some(model) = self.there(id, revision) {
            return model.name.clone();
        }
        let models = self.models.iter().flatten().map(|model| &model.name);
        let taken: Vec<String> = models
            .chain(&self.refused)
            .map(|name| file_name_key(name))
            .collect();
        free_name(id.to_owned(), |name| taken.contains(&file_name_key(name)))
    }

    /// Whether a model is being written into the project now.
    pub(crate) fn writes(&self) -> bool {
        self.taking.is_some()
    }

    /// Why nothing can go into a project now, as the key of the reason: none is open, or it may
    /// only be read.
    pub(crate) fn no_place(&self) -> Option<&'static str> {
        match &self.project {
            None => Some("take_model.no_project"),
            Some(Project { profile: None, .. }) => Some("take_model.read_only"),
            Some(_) => None,
        }
    }

    /// Why no model can be taken now, as the key of the reason; none if one can.
    fn blocked(&self) -> Option<&'static str> {
        self.no_place()
            .or_else(|| self.taking.is_some().then_some("take_model.busy"))
    }

    /// Draws the part for `row`, whatever its state; what was clicked goes into `actions`
    /// ([`Action::TakeIntoProject`]).
    pub(crate) fn detail_ui(
        &mut self,
        ui: &mut Ui,
        row: &LibraryRow,
        words: &Words<'_>,
        actions: &mut Vec<Action>,
    ) {
        let Some(revision) = installed(row).filter(|_| !self.not_offered) else {
            return;
        };
        let id = row.entry.id.as_str();
        ui.add_space(theme(ui).metrics().gap_m);
        widgets::subheading(ui, &words.t("take_model.title"));
        if let Some(taking) = self.taking.as_ref().filter(|taking| taking.id == id) {
            let share = taking.progress.as_ref().and_then(Progress::fraction);
            progress_row(ui, &words.t("take_model.taking"), share, false);
            widgets::quiet(ui, &words.t("take_model.cannot_stop"));
            return;
        }
        let outcome = self.outcome.as_ref().filter(|outcome| outcome.id == id);
        if let Some(Outcome {
            name,
            result: Err(failure),
            ..
        }) = outcome
        {
            message_card(ui, &failure_card(words, name, failure));
        }
        let just_taken = outcome
            .and_then(|outcome| outcome.result.as_ref().ok())
            .filter(|model| model.revision == revision)
            .map(|model| ("take_model.done", model));
        let is_there = || {
            self.there(id, revision)
                .map(|model| ("take_model.is_there", model))
        };
        if let Some((key, model)) = just_taken.or_else(is_there) {
            let line = words.f(key, &[("name", &visible(&model.name, false))]);
            widgets::marked(ui, &line, Sign::Done);
            self.limits_ui(ui, words);
            return;
        }
        let size = numbers::size(row.used_bytes, words.language());
        widgets::quiet(ui, &words.f("take_model.hint", &[("size", &size)]));
        let name = self.name_for(id, revision);
        if name != id {
            let line = words.f(
                "take_model.other_name",
                &[
                    ("name", &visible(&name, false)),
                    ("taken", &visible(id, false)),
                ],
            );
            widgets::marked(ui, &line, Sign::Hint);
        }
        self.limits_ui(ui, words);
        let blocked = self.blocked();
        let button = ui
            .add_enabled_ui(blocked.is_none(), |ui| {
                ui.button(words.t("take_model.take"))
            })
            .inner;
        if button.clicked() {
            actions.push(Action::TakeIntoProject { id: id.to_owned() });
        }
        if let Some(reason) = blocked {
            widgets::marked(ui, &words.t(reason), Sign::Hint);
        }
    }

    /// What a model of the project cannot do yet: bring its graph, and start a run in the
    /// learning profile.
    fn limits_ui(&self, ui: &mut Ui, words: &Words<'_>) {
        widgets::marked(ui, &words.t("take_model.no_graph"), Sign::Hint);
        let Some(Project {
            profile: Some(profile),
            wish,
        }) = &self.project
        else {
            return;
        };
        let allows = |profile: SafetyProfile| profile.beginner_bounds().library_models_allowed;
        if allows(*profile) {
            return;
        }
        let freer = profiles_up_to(*wish)
            .iter()
            .copied()
            .find(|profile| allows(*profile));
        let line = match freer {
            Some(profile) => words.f(
                "take_model.other_profile",
                &[
                    ("profile", &words.shell(profile_key(profile))),
                    ("button", &words.shell("approve.change_button")),
                ],
            ),
            None => words.t("take_model.learning_only"),
        };
        widgets::marked(ui, &line, Sign::Attention);
    }

    /// Adds the number of installed models to the facts that decide which actions can run.
    pub(crate) fn facts(&self, models: &Models, facts: &mut ActionFacts) {
        if !self.not_offered && models.snapshot.is_some() {
            let count = models
                .rows()
                .iter()
                .filter(|row| installed(row).is_some())
                .count();
            facts.installed_models = Some(count);
        }
    }

    /// Cancels the task `task` if this part started it; `true` if it did.
    pub(crate) fn cancel(&mut self, task: TaskId) -> bool {
        let is_it = self
            .reading
            .as_ref()
            .is_some_and(|reading| reading.id() == task);
        if is_it {
            self.stop_reading();
        }
        is_it
    }
}

/// The card for a model that was not taken; the project was to call it `name`.
fn failure_card(words: &Words<'_>, name: &str, failure: &CoreFailure) -> CardContent {
    let name = visible(name, false);
    let details = words.t("take_model.see_details");
    let fields = [
        ("name", name.as_str()),
        ("file", details.as_str()),
        ("reason", details.as_str()),
    ];
    let explained = words.explain(&failure.code, &fields);
    CardContent {
        severity: Severity::Error,
        title: words.t("take_model.failed"),
        what: visible(&explained.what, true),
        why: visible(&explained.why, true),
        fix: visible(&explained.fix, true),
        code: visible(&failure.code, false),
        technical: visible(&failure.message, true),
        actions: Vec::new(),
    }
}

/// Takes the entry `id` into the open project; `false` if the window does not offer it.
pub(crate) fn take(models: &mut Models, id: &str, ctx: &mut AreaContext<'_>) -> bool {
    let Some(version) = models.row(id).and_then(installed).map(str::to_owned) else {
        return false;
    };
    let Some(folder) = models.files_place(id).filter(|_| !models.take.not_offered) else {
        return false;
    };
    if let Some(reason) = models.take.blocked() {
        if let Ok(words) = Words::new(ctx.texts) {
            ctx.request(ShellRequest::Announce(words.t(reason)));
        }
        return true;
    }
    let Some(project) = ctx.state.project.as_ref().map(|open| open.info.clone()) else {
        return true;
    };
    let name = models.take.name_for(id, &version);
    let offer = ModelOffer {
        entry: id.to_owned(),
        name: name.clone(),
        version,
        folder,
    };
    let core = Arc::clone(&ctx.services.core);
    let label = Msg::new("start_weights.task_take").with("name", Arg::Text(models.name_of(id)));
    models.take.outcome = None;
    models.take.taking = Some(Taking {
        id: id.to_owned(),
        name,
        task: ctx.tasks.spawn(label, false, move |task| {
            core.take_model(&project, &offer, task)
        }),
        progress: None,
    });
    true
}
