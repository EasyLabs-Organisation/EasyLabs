//! The area Train: set up a run, start it, follow it live, pause or continue it,
//! and the list of the runs of the project.
//!
//! Three panes: the recipe (left), the run with its loss curve (top right) and the list of
//! runs (bottom right). Everything that asks the core runs as a background task; a frame
//! only looks at what arrived. The messages of a running job are read without waiting, and
//! the job wakes the window when one arrives, so a resting window draws nothing.
//!
//! The area does not pass on what it cannot vouch for: a loss that is not a number is
//! named as such and breaks the curve, the time left of a run that stopped sending is
//! unknown rather than counting down to nothing, a run in the free profile starts or goes
//! on only after the user confirmed it in a dialog that was shown, and a job that ends
//! without a final word, or stays silent, is reported.

mod chart;
mod choice_box;
mod curve;
mod dataset;
mod dialogs;
mod export;
mod first_answer;
mod jobs;
mod keys;
mod kind;
mod kind_dpo;
mod kind_lora;
mod known;
mod limits;
mod live;
mod more;
mod number;
mod offer;
mod pair_measures;
mod pair_view;
mod params;
mod parts;
mod place;
mod recipe;
mod recipe_file;
mod removal;
mod seeds;
mod source;
mod spot;
mod start;
mod state;
mod text;
mod wanted;
mod watch;
mod words;

pub use curve::CURVE_CAPACITY;
pub(crate) use limits::more_nodes_way;
pub use live::Timing;
pub use source::{
    ConsentSubject, FreeConsent, GatewaySource, RunEntry, RunPhase, RunRecord, TrainAbilities,
    TrainSource,
};
pub(crate) use state::in_free_profile;

use super::{
    AreaContext, AreaView, RunBadge, RunInProject, SaveRequest, SaveState, ShellRequest, UndoTarget,
};
use crate::UiTexts;
use crate::dialogs::FreeProfileReply;
use crate::saving::RunQuestion;
use easylabs_ir::{BlockId, Recipe};
use easylabs_workbench::{
    ActionFacts, ActionId, Area, CoreFailure, JobId, PaneKind, RunId, TaskId,
};
use egui::Ui;
use state::TrainState;
use std::sync::Arc;

/// The view of the area Train.
pub struct TrainArea {
    state: TrainState,
}

impl std::fmt::Debug for TrainArea {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("TrainArea").finish_non_exhaustive()
    }
}

impl Default for TrainArea {
    fn default() -> Self {
        Self::new()
    }
}

impl TrainArea {
    /// The area working through the gateway of the core the window is given.
    pub fn new() -> Self {
        Self {
            state: TrainState::new(None, Timing::default(), CURVE_CAPACITY),
        }
    }

    /// The area working with `source`.
    pub fn with_source(source: Arc<dyn TrainSource>) -> Self {
        Self {
            state: TrainState::new(Some(source), Timing::default(), CURVE_CAPACITY),
        }
    }

    /// The same area judging stalls and silence by `timing`.
    #[must_use]
    pub fn with_timing(mut self, timing: Timing) -> Self {
        self.state.timing = timing;
        self
    }

    /// The same area keeping at most `capacity` marks of each curve.
    #[must_use]
    pub fn with_curve_capacity(mut self, capacity: usize) -> Self {
        self.state.capacity = capacity;
        self
    }

    /// The same area beside a library with `catalog` instead of the list that ships with the
    /// program; for tests.
    #[must_use]
    pub fn with_library_catalog(mut self, catalog: &easylabs_components::LibraryCatalog) -> Self {
        self.state.library_has_models = super::library::has_models(catalog);
        self
    }

    /// Whether a background task of the area runs or a job of a run is going.
    pub fn is_busy(&self) -> bool {
        self.state.is_busy()
    }
}

impl AreaView for TrainArea {
    fn area(&self) -> Area {
        Area::Train
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        self.state.update(ctx);
    }

    fn pane_status(&self, pane: PaneKind, texts: &UiTexts) -> String {
        self.state.pane_status(pane, texts)
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        self.state.remember_window(ui.ctx());
        match pane {
            PaneKind::RecipeForm => recipe::recipe_ui(ui, &mut self.state, ctx),
            PaneKind::JobList => jobs::jobs_ui(ui, &mut self.state, ctx),
            _ => chart::run_ui(ui, &mut self.state, ctx),
        }
    }

    fn overlay_ui(&mut self, egui_ctx: &egui::Context, ctx: &mut AreaContext<'_>) {
        self.state.remember_window(egui_ctx);
        self.state.schedule_check(egui_ctx, ctx);
        self.state.follow_offer(egui_ctx);
        dialogs::dialogs_ui(egui_ctx, &mut self.state, ctx);
        self.state.with_parts(|parts, state| {
            for part in parts.all_mut() {
                part.overlay_ui(egui_ctx, state, ctx);
            }
        });
    }

    fn run_action(&mut self, action: ActionId, ctx: &mut AreaContext<'_>) -> bool {
        match action {
            ActionId::StartRun => {
                self.state.show_start_command(ctx);
                self.state.ask_start(ctx);
                true
            }
            ActionId::PauseRun => {
                self.state.stop(state::StopKind::Pause, ctx);
                true
            }
            ActionId::ResumeRun => {
                // Which run goes on is found here, and only its command names it.
                ctx.request(ShellRequest::HideCommand);
                self.state.ask_resume_default(ctx);
                true
            }
            ActionId::SaveRecipe => {
                self.state.save_recipe(false, ctx);
                true
            }
            ActionId::RemoveRun => {
                // Its command names the run, and stands there once it is deleted.
                ctx.request(ShellRequest::HideCommand);
                self.state.ask_to_remove(ctx);
                true
            }
            _ => {
                let done = self.state.with_parts(|parts, state| {
                    parts
                        .all_mut()
                        .into_iter()
                        .any(|part| part.run_action(action, state, ctx))
                });
                // It turns the switch on: the command is the one of the start that follows.
                if action == ActionId::StartSeedGroup {
                    self.state.show_start_command(ctx);
                }
                done
            }
        }
    }

    fn facts(&self, facts: &mut ActionFacts) {
        self.state.facts(facts);
    }

    fn history(&mut self) -> Option<&mut dyn UndoTarget> {
        self.state
            .setup
            .as_mut()
            .map(|setup| setup as &mut dyn UndoTarget)
    }

    fn project_changed(&mut self, ctx: &mut AreaContext<'_>) {
        self.state.project_changed(ctx);
    }

    /// Which runs can go on depends on the profile in effect.
    fn project_approved(&mut self, ctx: &mut AreaContext<'_>) {
        self.state.read_runs(ctx);
    }

    fn file_replaced(&mut self, file: &str, ctx: &mut AreaContext<'_>) -> Option<&'static str> {
        self.state.file_replaced(file, ctx)
    }

    fn runs_removed(&mut self, gone: &[RunId], ctx: &mut AreaContext<'_>) {
        self.state.runs_removed(gone, ctx);
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        self.state.cancel_task(task)
    }

    /// A save of the recipe and a part that writes a file or a folder are waited for.
    fn is_saving(&self) -> bool {
        !self.state.recipe_writes.is_empty()
            || self.state.parts.all().iter().any(|part| part.is_saving())
    }

    fn has_unsaved(&self) -> bool {
        self.state.recipe_unsaved()
    }

    fn unsaved_mark(&self) -> u64 {
        self.state.recipe_mark()
    }

    fn save_for_leaving(&mut self, request: SaveRequest, ctx: &mut AreaContext<'_>) -> SaveState {
        self.state.save_recipe_for_leaving(request, ctx)
    }

    fn save_state(&self, request: SaveRequest) -> SaveState {
        self.state.recipe_save_state(request)
    }

    fn recipe_to_save(&self) -> bool {
        self.state.recipe_to_save()
    }

    fn holds_close(&self) -> bool {
        self.state.holds_close()
    }

    fn ask_before_closing(&mut self, _ctx: &mut AreaContext<'_>) {
        self.state.ask_before_closing();
    }

    fn question(&self) -> Option<RunQuestion> {
        let of_a_part = || {
            self.state
                .parts
                .all()
                .iter()
                .find_map(|part| part.question())
        };
        self.state.question().or_else(of_a_part)
    }

    fn run_in_project(&self, texts: &UiTexts) -> Option<RunInProject> {
        self.state.is_in_project().then(|| RunInProject {
            fate: dialogs::fate_of_run(texts, &self.state),
            away: self.state.goes_on_at().is_some(),
        })
    }

    fn jobs_stopped_for_close(&self) -> Vec<JobId> {
        self.state.stopped_for_close.clone()
    }

    fn train_with(&mut self, data: &str, ctx: &mut AreaContext<'_>) -> bool {
        self.state
            .with_parts(|parts, state| parts.data.take(data, state, ctx));
        true
    }

    fn learn_from(&mut self, data: &str, ctx: &mut AreaContext<'_>) {
        self.state
            .with_parts(|parts, state| parts.data.put(data, state, ctx));
    }

    fn train_now(&mut self, ctx: &mut AreaContext<'_>) {
        self.state.train_now(ctx);
    }

    fn train_graph(&mut self, graph: &str, ctx: &mut AreaContext<'_>) {
        self.state.train_graph(graph, ctx);
    }

    fn train_recipe(&mut self, recipe: Recipe, seeds: Vec<u64>, ctx: &mut AreaContext<'_>) {
        self.state.train_recipe(recipe, seeds, ctx);
    }

    fn use_in_training(&mut self, block: &BlockId, ctx: &mut AreaContext<'_>) {
        self.state.use_in_training(block, ctx);
    }

    fn blocks_not_read(&mut self, ctx: &mut AreaContext<'_>) {
        self.state.blocks_not_read(ctx);
    }

    fn graph_saved(&mut self, saved: Result<(), Option<CoreFailure>>, ctx: &mut AreaContext<'_>) {
        self.state.graph_saved(saved, ctx);
    }

    fn free_profile_answer(&mut self, reply: FreeProfileReply, ctx: &mut AreaContext<'_>) {
        self.state.with_parts(|parts, state| {
            let mut left = Some(reply);
            for part in parts.all_mut() {
                left = left.and_then(|reply| part.free_profile_answer(reply, state, ctx));
            }
        });
    }
}

/// The line of the header for a running run.
fn badge_of(state: &TrainState, texts: &UiTexts) -> Option<RunBadge> {
    let job = state.job.as_ref()?;
    let live = &job.live;
    let step = text::count(texts, live.last_step());
    let short = match live.total_steps() {
        Some(total) => texts.format(
            "train.badge.with_total",
            &[("step", &step), ("total", &text::count(texts, total))],
        ),
        None => texts.format("train.badge.without_total", &[("step", &step)]),
    };
    let called = state.names.name(job.run.as_str(), texts);
    let file = text::visible_line(job.run.as_str());
    Some(RunBadge {
        text: texts.format("train.badge.line", &[("run", &called), ("done", &short)]),
        short,
        progress: live.progress(),
        technical: (called != file).then_some(file),
    })
}

/// Sends the header line of the run when it changed.
fn sync_badge(state: &mut TrainState, ctx: &mut AreaContext<'_>) {
    let badge = badge_of(state, ctx.texts);
    if badge != state.badge {
        state.badge.clone_from(&badge);
        ctx.request(ShellRequest::SetRunBadge(badge));
    }
}

/// Calls `look` with an area that did nothing yet and with what it is given in a window without a
/// project.
#[cfg(test)]
fn without_a_project(look: impl FnOnce(&mut TrainState, &mut AreaContext<'_>)) {
    use easylabs_workbench::{
        AppSettings, AppState, Arrangement, EasyLabsHome, FakeCore, TaskRunner,
    };
    let home = EasyLabsHome::at(std::env::temp_dir().join("easylabs-no-such-home"));
    let services = crate::Services::new(Arc::new(FakeCore::builder().build()), home);
    let tasks = TaskRunner::new(Arc::new(|| {}), 1).unwrap();
    let texts = UiTexts::new(easylabs_i18n::Language::En).unwrap();
    let mut window = AppState::new(Arrangement::Simple);
    let settings = AppSettings::default().effective(None);
    let mut requests = Vec::new();
    let mut ctx = AreaContext::new(
        &services,
        &tasks,
        &texts,
        &mut window,
        &settings,
        &[],
        &mut requests,
    );
    look(
        &mut TrainState::new(None, Timing::default(), CURVE_CAPACITY),
        &mut ctx,
    );
}
