//! What several parts of the area need to know: whether the recipe fits what it starts from
//! and what it adds, the graph and the dataset it names, and the recipe of the run on screen.
//!
//! A check loads the weights and builds the model in a process of its own, as a start does.
//! It is asked for only when the recipe starts from something or has an adapter, one at a
//! time, and not while a run computes: a recipe that changes meanwhile waits for the answer
//! before it.

use super::dataset::Reading;
use super::state::{Closing, TrainState, project_of};
use crate::AreaContext;
use easylabs_ir::{Graph, Recipe};
use easylabs_workbench::{Area, CoreFailure, Msg, RecipeCheck, RunDetail, RunId, TaskId, WbError};
use std::sync::Arc;

/// How far a run was when its record was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Its job has not reported the start yet. A new run has no record then.
    Begins,
    /// Its job has reported the start.
    Computes,
    /// It has no job in this window.
    Rests,
}

/// What is known of a check of the recipe as it is now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Answer<'a> {
    /// Nothing is asked: the recipe needs no check or cannot be checked now.
    Open,
    /// The check goes on or comes next.
    Checking,
    /// Somebody stopped the check.
    Stopped,
    /// The core has no such check.
    NotOffered,
    /// A run of the recipe could start.
    Fits(&'a RecipeCheck),
    /// It could not, or the check itself failed ([`is_about_recipe`]).
    Refused(&'a CoreFailure),
}

/// What the pane of the run has for the first run of the project ([`super::offer`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Offered {
    /// Nothing: the project has a run, or what that pane has for it is not in sight.
    #[default]
    Nothing,
    /// What is missing for the start.
    Missing,
    /// The start itself.
    Start,
}

/// See the head of this file.
#[derive(Default)]
pub(super) struct Known {
    /// The graph of the recipe and its path, once it is read; from
    /// [`super::dataset::DatasetPart`].
    pub(super) graph: Option<(String, Arc<Graph>)>,
    /// Whether the dataset of the recipe is plain text, as far as it is read; from the same.
    pub(super) learns_text: bool,
    /// Whether the dataset of the recipe has a part held back, once it is read; from the same.
    pub(super) holds_back: Option<bool>,
    /// Whether another machine is chosen for the next run; from [`super::place::PlacePart`],
    /// for the parts, which do not see each other while they are drawn.
    pub(super) elsewhere: bool,
    /// Whether a run of the recipe is what comes next, so that nothing in the pane of the run
    /// stands out; from the pane of the recipe, each time before it draws the parts.
    pub(super) starts_next: bool,
    /// What the pane of the run has for the first run: the pane of the recipe does not say it a
    /// second time.
    pub(super) offered: Offered,
    /// The same, of the frame that is drawn.
    pub(super) offers: Offered,
    /// The names of the datasets that hold preference pairs, once they are read; from
    /// [`super::kind_dpo::DpoPart`].
    pub(super) pairs: Option<Vec<String>>,
    /// Whether those names are read anew, so that one may be missing among them.
    pub(super) pairs_stale: bool,
    check: Reading<RecipeCheck>,
    /// What `check` was asked of.
    checked: Option<Recipe>,
    /// What is to be checked, as of the last frame.
    wanted: Option<Recipe>,
    /// Whether something outside the recipe may have changed since the check.
    outdated: bool,
    in_front: bool,
    detail: Reading<RunDetail>,
    /// The run `detail` was asked of last, and how far it was then.
    asked: Option<(RunId, Stage)>,
}

/// `recipe` without what no check depends on, so that it is not repeated for each of it.
fn checked_part(recipe: &Recipe) -> Recipe {
    Recipe {
        steps: 1,
        seed: 0,
        checkpoint_every: 1,
        ..recipe.clone()
    }
}

/// Where the datasets of a project lie, and how their files end.
const DATASETS: (&str, &str) = ("data/", ".json");

/// Whether `code` says that a recipe cannot be started as it is. Anything else, such as a full
/// memory, may be over at the start.
pub(super) fn is_about_recipe(code: &str) -> bool {
    is_about_adapter(code)
        || is_about_pairs(code)
        || matches!(
            code,
            "EL-CORE-006"
                | "EL-CORE-129"
                | "EL-CORE-130"
                | "EL-CORE-131"
                | "EL-CORE-132"
                | "EL-CORE-133"
                | "EL-CORE-134"
                | "EL-CORE-135"
                | "EL-CORE-139"
                | "EL-WORKER-014"
                | "EL-WORKER-015"
                | "EL-WORKER-016"
        )
}

/// Whether `code` is about the adapter of a recipe.
pub(super) fn is_about_adapter(code: &str) -> bool {
    matches!(
        code,
        "EL-CORE-149"
            | "EL-ENGINE-401"
            | "EL-ENGINE-402"
            | "EL-ENGINE-403"
            | "EL-ENGINE-404"
            | "EL-ENGINE-405"
            | "EL-ENGINE-406"
            | "EL-ENGINE-407"
            | "EL-ENGINE-408"
    )
}

/// Whether `code` is about training on preference pairs.
fn is_about_pairs(code: &str) -> bool {
    matches!(
        code,
        "EL-CORE-150"
            | "EL-CORE-151"
            | "EL-CORE-152"
            | "EL-CORE-153"
            | "EL-CORE-154"
            | "EL-CORE-155"
            | "EL-WORKER-018"
            | "EL-WORKER-019"
    )
}

/// Whether `failure`, which the check of `recipe` gave, is shown with its preferences and not
/// with what it starts from.
pub(super) fn belongs_to_pairs(recipe: &Recipe, failure: &CoreFailure) -> bool {
    recipe.preference.is_some() && is_about_pairs(&failure.code)
}

/// Whether `failure`, which the check of `recipe` gave, is shown with its adapter and not with
/// what it starts from.
pub(super) fn belongs_to_adapter(recipe: &Recipe, failure: &CoreFailure) -> bool {
    recipe.adapter.is_some() && (recipe.start.is_none() || is_about_adapter(&failure.code))
}

/// Whether `failure` says that the core has no such thing at all.
pub(super) fn is_not_offered(failure: &CoreFailure) -> bool {
    failure.code == WbError::NotAvailable { method: "" }.code()
}

impl Known {
    /// Forgets everything of the project before.
    pub(super) fn forget(&mut self) {
        self.check.cancel();
        self.detail.cancel();
        *self = Self::default();
    }

    /// What is known of `recipe`.
    pub(super) fn answer(&self, recipe: &Recipe) -> Answer<'_> {
        let part = checked_part(recipe);
        if self.checked.as_ref() != Some(&part) || self.outdated {
            return if self.wanted.is_some() {
                Answer::Checking
            } else {
                Answer::Open
            };
        }
        match (&self.check.value, &self.check.failure) {
            _ if self.check.is_running() => Answer::Checking,
            (Some(check), _) => Answer::Fits(check),
            (None, Some(failure)) if is_not_offered(failure) => Answer::NotOffered,
            (None, Some(failure)) => Answer::Refused(failure),
            (None, None) => Answer::Stopped,
        }
    }

    /// Why `recipe` cannot be started, if the check found that.
    pub(super) fn refusal(&self, recipe: &Recipe) -> Option<&CoreFailure> {
        match self.answer(recipe) {
            Answer::Refused(failure) if is_about_recipe(&failure.code) => Some(failure),
            _ => None,
        }
    }

    /// Whether the dataset file `file` holds preference pairs, as far as that is known.
    pub(super) fn holds_pairs(&self, file: &str) -> Option<bool> {
        let (folder, ending) = DATASETS;
        let name = file.strip_prefix(folder)?.strip_suffix(ending)?;
        let listed = self.pairs.as_ref()?.iter().any(|pairs| pairs == name);
        (listed || !self.pairs_stale).then_some(listed)
    }

    /// The recipe is checked once more: something it names may have changed.
    pub(super) fn check_again(&mut self) {
        self.outdated = true;
    }

    /// What is recorded of the run `run`, if it is the one on screen and its record is read.
    pub(super) fn detail_of(&self, run: &RunId) -> Option<&RunDetail> {
        self.detail.value.as_ref().filter(|read| read.run == *run)
    }

    pub(super) fn is_busy(&self) -> bool {
        self.check.is_running() || self.detail.is_running()
    }

    pub(super) fn cancel_task(&mut self, task: TaskId) -> bool {
        self.check.cancel_if(task) || self.detail.cancel_if(task)
    }
}

impl TrainState {
    /// Looks at what is being checked and read, and asks for what is needed next. Comes after
    /// the parts, which may change the recipe.
    pub(super) fn update_known(&mut self, ctx: &AreaContext<'_>) {
        self.known.check.poll();
        self.known.detail.poll();
        self.read_detail(ctx);
        let in_front = ctx.state.area == Area::Train;
        if in_front && !self.known.in_front {
            // A graph, a run or a model may have changed in another area.
            self.known.outdated = true;
        }
        self.known.in_front = in_front;
        let recipe = self.to_check(ctx);
        self.known.wanted = recipe.as_ref().map(checked_part);
        let (Some(recipe), Some(project)) = (recipe, project_of(ctx)) else {
            return;
        };
        if self.known.check.is_running()
            || (self.known.checked == self.known.wanted && !self.known.outdated)
        {
            return;
        }
        self.known.checked.clone_from(&self.known.wanted);
        self.known.outdated = false;
        self.known.check.value = None;
        self.known.check.failure = None;
        let core = Arc::clone(&ctx.services.core);
        let task = ctx
            .tasks
            .spawn(Msg::new("start_weights.task_check"), true, move |task| {
                core.check_recipe(&project, &recipe, task)
            });
        self.known.check.start(task);
    }

    /// Why `recipe` cannot be started, if the check found that and still stands for it: while
    /// the graph on screen is to be saved first, the check looked at a file that is replaced.
    pub(super) fn standing_refusal(
        &self,
        recipe: &Recipe,
        ctx: &AreaContext<'_>,
    ) -> Option<&CoreFailure> {
        self.known
            .refusal(recipe)
            .filter(|_| !self.saves_first(ctx))
    }

    /// The recipe, if it is one to check now.
    fn to_check(&self, ctx: &AreaContext<'_>) -> Option<Recipe> {
        let project = &ctx.state.project.as_ref()?.info;
        let form = &self.setup.as_ref()?.form;
        let recipe = form.recipe();
        // Targets that are still to come are no mistake of the person.
        let complete = recipe
            .adapter
            .as_ref()
            .is_none_or(|adapter| !adapter.targets.is_empty());
        let asks = recipe.start.is_some() || recipe.adapter.is_some();
        let free = ctx.state.area == Area::Train
            && self.job.is_none()
            && self.starting.is_none()
            && self.closing == Closing::Open;
        (asks
            && complete
            && free
            && project.profile.profile().is_some()
            && !recipe.data.trim().is_empty()
            && form.is_ready(&project.limits))
        .then(|| recipe.clone())
    }

    /// Whether the recipe on screen is the one the run on screen was made from: only then a run
    /// started now is that run once more. Not before the record of the run is read. Of a run
    /// whose record cannot be read nothing speaks against it.
    pub(super) fn has_recipe_of_run(&self) -> bool {
        let recorded = self
            .run_on_screen()
            .and_then(|run| self.known.detail_of(run));
        match (recorded, &self.setup) {
            (Some(recorded), Some(setup)) => recorded.recipe == *setup.form.recipe(),
            _ => !self.known.detail.is_running(),
        }
    }

    /// Reads the record of the run on screen, once. The core writes the record of a new run
    /// right before it reports the start and knows no such run until then, so a record that
    /// could not be read is asked for again with the start and when the job has ended.
    fn read_detail(&mut self, ctx: &AreaContext<'_>) {
        let (Some(run), Some(project)) = (self.run_on_screen().cloned(), project_of(ctx)) else {
            return;
        };
        let stage = match &self.job {
            Some(job) if job.live.device().is_none() => Stage::Begins,
            Some(_) => Stage::Computes,
            None => Stage::Rests,
        };
        let asked = Some((run.clone(), stage));
        if self.known.detail.is_running()
            || self.known.detail_of(&run).is_some()
            || self.known.asked == asked
        {
            return;
        }
        self.known.asked = asked;
        let core = Arc::clone(&ctx.services.core);
        let task = ctx
            .tasks
            .spawn(Msg::new("start_weights.task_run"), true, move |task| {
                core.run_detail_for(&project, &run, task)
            });
        self.known.detail.start(task);
    }
}
