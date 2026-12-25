//! Where the area Train gets its runs from: the narrow trait [`TrainSource`].
//!
//! The trait asks for exactly what the area needs; [`GatewaySource`] answers it with the
//! gateway to the core ([`Core`]). A source that can do less says honestly which parts are
//! not available ([`TrainAbilities`]).

use easylabs_api::DeviceInfo;
use easylabs_ir::{Event, Recipe};
use easylabs_workbench::{
    AgreedStart, Core, CoreFailure, CoreMethod, GraphBase, JobId, JobTicket, MachineInfo,
    ProjectInfo, RunId, RunPlace, RunState, RunSummary, SentFile, TaskContext, WbError,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The state of a run as the core sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunPhase {
    /// A job of the run is working (here or in another program).
    Running,
    /// It has no end yet and nothing works on it: it can go on from its last checkpoint.
    Interrupted,
    /// It did all its steps.
    Finished,
    /// It stopped with an error.
    Failed,
    /// It was stopped on request; it can go on from its last checkpoint.
    Cancelled,
    /// Its files contradict each other; it cannot go on and has no result.
    Damaged,
}

impl RunPhase {
    /// Whether a run in this phase can go on as far as its state says; whether it can be
    /// continued now says [`RunEntry::resumable`].
    pub fn can_resume(self) -> bool {
        matches!(self, Self::Interrupted | Self::Failed | Self::Cancelled)
    }

    /// The key of its name.
    pub fn key(self) -> &'static str {
        match self {
            Self::Running => "train.phase.running",
            Self::Interrupted => "train.phase.interrupted",
            Self::Finished => "train.phase.finished",
            Self::Failed => "train.phase.failed",
            Self::Cancelled => "train.phase.cancelled",
            Self::Damaged => "train.phase.damaged",
        }
    }
}

/// One run of the project, as the list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RunEntry {
    /// The run.
    pub run: RunId,
    /// Its state.
    pub phase: RunPhase,
    /// The step of its last event.
    pub last_step: Option<u64>,
    /// The loss of its last step, finite or not.
    pub last_loss: Option<f64>,
    /// Whether it has a checkpoint.
    pub has_checkpoint: bool,
    /// Why it is damaged, if it is.
    pub problem: Option<CoreFailure>,
    /// Whether it can be continued now, as the core decides: its state allows it and its
    /// files pass the limits of the profile in force
    /// ([`RunSummary::resumable`](easylabs_workbench::RunSummary::resumable)).
    pub resumable: bool,
    /// The other machine it is or was on; none for a run of this computer.
    pub place: Option<RunPlace>,
}

/// What is known of one run that is not running here, besides its events.
#[derive(Debug, Clone, PartialEq)]
pub struct RunRecord {
    /// Whether the end of its log was cut off.
    pub torn_tail: bool,
    /// The steps its recipe asks for, if known.
    pub total_steps: Option<u64>,
}

/// The user's answer "yes" to running in the free profile, given in the window for one
/// run of one project. Only the window makes one, after the user confirmed it in a
/// dialog that was shown; a source can read it but not make it.
#[derive(Debug, Clone, PartialEq)]
pub struct FreeConsent {
    project: PathBuf,
    subject: ConsentSubject,
}

/// What a [`FreeConsent`] was given for.
#[derive(Debug, Clone, PartialEq)]
pub enum ConsentSubject {
    /// A new run of this recipe.
    NewRun(Box<Recipe>),
    /// Continuing this run.
    Resume(RunId),
}

impl FreeConsent {
    /// The consent the user just gave in the window.
    pub(crate) fn given_in_window(project: &Path, subject: ConsentSubject) -> Self {
        Self {
            project: project.to_owned(),
            subject,
        }
    }

    /// The project folder it was given for.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// What it was given for.
    pub fn subject(&self) -> &ConsentSubject {
        &self.subject
    }
}

/// What a source can do; what it cannot do the area shows as "not available yet".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrainAbilities {
    /// It reads recipe files ([`TrainSource::load_recipe`]).
    pub read_recipes: bool,
    /// Its runs come with all six phases, damaged runs and runs going on elsewhere
    /// included; without it, a run without an end is shown as interrupted.
    pub all_phases: bool,
    /// It can continue a run in the free profile with a confirmation given now.
    pub resume_with_consent: bool,
}

/// Everything the area Train asks of the core. Every method may take long: the area calls
/// them only from background tasks. A method that takes a [`TaskContext`] ends early when it
/// is cancelled and answers `WbError::Cancelled`.
pub trait TrainSource: Send + Sync {
    /// What this source can do.
    fn abilities(&self) -> TrainAbilities;

    /// Reads the recipe file `path` (relative to the project folder, with `/`).
    fn load_recipe(&self, project: &ProjectInfo, path: &str) -> Result<Recipe, CoreFailure>;

    /// The devices a run can compute on.
    fn devices(&self, task: &TaskContext) -> Result<Vec<DeviceInfo>, CoreFailure>;

    /// The runs of the project, oldest first.
    fn runs(&self, project: &ProjectInfo, task: &TaskContext)
    -> Result<Vec<RunEntry>, CoreFailure>;

    /// Those runs of the project that are in `among`, as [`TrainSource::runs`] lists them; one
    /// that is gone is left out. Without a way of its own, a source reads every run for it.
    fn runs_among(
        &self,
        project: &ProjectInfo,
        among: &BTreeSet<RunId>,
        task: &TaskContext,
    ) -> Result<Vec<RunEntry>, CoreFailure> {
        let mut runs = self.runs(project, task)?;
        runs.retain(|entry| among.contains(&entry.run));
        Ok(runs)
    }

    /// A mark of every run of the project: another one once something happened to the run,
    /// whichever program did it, as [`Core::run_marks`] says. Without marks the area sees what
    /// another program did only when it reads the list for another reason.
    fn run_marks(&self, _project: &ProjectInfo) -> Result<BTreeMap<RunId, String>, CoreFailure> {
        not_available(CoreMethod::RunMarks)
    }

    /// Passes the events of `run` so far to `visit`, in order, as they stream by, and says
    /// what else is known of the run. A log may hold millions of events: nobody keeps them.
    fn run_log(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
        visit: &mut dyn FnMut(&Event),
    ) -> Result<RunRecord, CoreFailure>;

    /// Starts a run of `recipe`. `free` is the consent the user gave in the window for
    /// this run; without it a run in the free profile must be refused.
    fn start_run(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        free: Option<&FreeConsent>,
    ) -> Result<JobTicket, CoreFailure>;

    /// Continues `run` from its last checkpoint; `free` as for [`start_run`](Self::start_run).
    fn resume_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        free: Option<&FreeConsent>,
    ) -> Result<JobTicket, CoreFailure>;

    /// Stops `job`. The end arrives through its feed.
    fn cancel_job(&self, job: JobId) -> Result<(), CoreFailure>;

    /// The machines of the settings that can compute runs besides this computer. Connects to
    /// none. A source without machines says that this is not available.
    fn machines(&self, _task: &TaskContext) -> Result<Vec<MachineInfo>, CoreFailure> {
        not_available(CoreMethod::Machines)
    }

    /// Everything that would go to another machine for a new run of `recipe`. Sends nothing.
    fn files_to_send(
        &self,
        _project: &ProjectInfo,
        _recipe: &Recipe,
        _task: &TaskContext,
    ) -> Result<Vec<SentFile>, CoreFailure> {
        not_available(CoreMethod::FilesToSend)
    }

    /// Starts a run of `recipe` that the machine of `agreed` computes, which holds what the
    /// window showed; `free` as for [`start_run`](Self::start_run).
    fn start_run_on(
        &self,
        _project: &ProjectInfo,
        _recipe: &Recipe,
        _free: Option<&FreeConsent>,
        _agreed: &AgreedStart,
    ) -> Result<JobTicket, CoreFailure> {
        not_available(CoreMethod::StartRunOn)
    }

    /// Gives `run` up on its machine and returns the name of its folder there. Only after the
    /// user confirmed it.
    fn give_up_run(&self, _project: &ProjectInfo, _run: &RunId) -> Result<String, CoreFailure> {
        not_available(CoreMethod::GiveUpRun)
    }

    /// Connects again to `run`, which is or was on another machine. `same_machine` says that the
    /// user confirmed that it is the one the run was sent to, although its connection is another
    /// one now.
    fn reconnect_run(
        &self,
        _project: &ProjectInfo,
        _run: &RunId,
        _same_machine: bool,
    ) -> Result<JobTicket, CoreFailure> {
        not_available(CoreMethod::ReconnectRun)
    }

    /// Lets go of `job` if another machine computes its run, which goes on there; says whether
    /// it did.
    fn leave_job(&self, _job: JobId) -> Result<bool, CoreFailure> {
        Ok(false)
    }

    /// Writes `recipe` to the recipe file `path` and gives its fingerprint, as
    /// [`Core::save_recipe`] does. A source without a way of its own says that this is not
    /// available.
    fn save_recipe(
        &self,
        _project: &ProjectInfo,
        _path: &str,
        _recipe: &Recipe,
        _base: &GraphBase,
    ) -> Result<String, CoreFailure> {
        not_available(CoreMethod::SaveRecipe)
    }
}

/// The answer of a source that does not offer `method`.
fn not_available<T>(method: CoreMethod) -> Result<T, CoreFailure> {
    Err(WbError::NotAvailable {
        method: method.name(),
    }
    .into())
}

/// The area's runs through the gateway [`Core`].
#[derive(Clone)]
pub struct GatewaySource {
    core: Arc<dyn Core>,
}

impl GatewaySource {
    /// The source of `core`.
    pub fn new(core: Arc<dyn Core>) -> Self {
        Self { core }
    }
}

impl std::fmt::Debug for GatewaySource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GatewaySource")
            .finish_non_exhaustive()
    }
}

impl From<RunState> for RunPhase {
    fn from(state: RunState) -> Self {
        match state {
            RunState::Running => Self::Running,
            RunState::Interrupted => Self::Interrupted,
            RunState::Finished => Self::Finished,
            RunState::Failed => Self::Failed,
            RunState::Cancelled => Self::Cancelled,
            RunState::Damaged => Self::Damaged,
        }
    }
}

impl From<RunSummary> for RunEntry {
    fn from(summary: RunSummary) -> Self {
        Self {
            run: summary.run,
            phase: summary.state.into(),
            last_step: summary.last_step,
            last_loss: summary.last_loss,
            has_checkpoint: summary.has_checkpoint,
            problem: summary.problem,
            resumable: summary.resumable,
            place: summary.place,
        }
    }
}

impl TrainSource for GatewaySource {
    fn abilities(&self) -> TrainAbilities {
        TrainAbilities {
            read_recipes: true,
            all_phases: true,
            resume_with_consent: true,
        }
    }

    fn load_recipe(&self, project: &ProjectInfo, path: &str) -> Result<Recipe, CoreFailure> {
        self.core.load_recipe(project, path)
    }

    fn devices(&self, task: &TaskContext) -> Result<Vec<DeviceInfo>, CoreFailure> {
        self.core.devices(task)
    }

    fn runs(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<RunEntry>, CoreFailure> {
        let runs = self.core.runs_for(project, task)?;
        Ok(runs.into_iter().map(RunEntry::from).collect())
    }

    fn runs_among(
        &self,
        project: &ProjectInfo,
        among: &BTreeSet<RunId>,
        task: &TaskContext,
    ) -> Result<Vec<RunEntry>, CoreFailure> {
        let runs = self.core.runs_among(project, among, task)?;
        Ok(runs.into_iter().map(RunEntry::from).collect())
    }

    fn run_marks(&self, project: &ProjectInfo) -> Result<BTreeMap<RunId, String>, CoreFailure> {
        self.core.run_marks(project)
    }

    fn run_log(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
        visit: &mut dyn FnMut(&Event),
    ) -> Result<RunRecord, CoreFailure> {
        let detail = self.core.run_detail_for(project, run, task)?;
        let log = self.core.run_events(project, run, task, visit)?;
        Ok(RunRecord {
            torn_tail: log.torn_tail,
            total_steps: Some(detail.recipe.steps),
        })
    }

    fn start_run(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        free: Option<&FreeConsent>,
    ) -> Result<JobTicket, CoreFailure> {
        self.core.start_run(project, recipe, free.is_some())
    }

    fn resume_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        free: Option<&FreeConsent>,
    ) -> Result<JobTicket, CoreFailure> {
        // Only the answer given now counts: the core binds it to this resume, and grants
        // nothing from a confirmation given for an earlier start.
        self.core.resume_run(project, run, free.is_some())
    }

    fn cancel_job(&self, job: JobId) -> Result<(), CoreFailure> {
        self.core.cancel_job(job)
    }

    fn machines(&self, task: &TaskContext) -> Result<Vec<MachineInfo>, CoreFailure> {
        self.core.machines(task)
    }

    fn files_to_send(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<Vec<SentFile>, CoreFailure> {
        self.core.files_to_send(project, recipe, task)
    }

    fn start_run_on(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        free: Option<&FreeConsent>,
        agreed: &AgreedStart,
    ) -> Result<JobTicket, CoreFailure> {
        self.core
            .start_run_on(project, recipe, free.is_some(), agreed)
    }

    fn reconnect_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        same_machine: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.core.reconnect_run(project, run, same_machine)
    }

    fn give_up_run(&self, project: &ProjectInfo, run: &RunId) -> Result<String, CoreFailure> {
        self.core.give_up_run(project, run)
    }

    fn leave_job(&self, job: JobId) -> Result<bool, CoreFailure> {
        self.core.leave_job(job)
    }

    fn save_recipe(
        &self,
        project: &ProjectInfo,
        path: &str,
        recipe: &Recipe,
        base: &GraphBase,
    ) -> Result<String, CoreFailure> {
        self.core.save_recipe(project, path, recipe, base)
    }
}
