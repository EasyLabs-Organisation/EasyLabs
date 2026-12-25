//! `FakeCore`: a complete stand-in for the core, held in memory, for the tests of the
//! interface (feature `fake`).
//!
//! It keeps projects, graphs, runs and variants in memory and writes no file at all. Jobs
//! play a script of messages, each due a number of milliseconds after the start of the job
//! by the clock the core was given; [`FakeCore::pump`] sends what is due. With a
//! [`ManualClock`](crate::ManualClock), a test decides exactly when each event arrives.

mod builder;
mod core_impl;
mod jobs;
mod state;

// One file per part of the core that is set on its own, held together by `planned`.
mod agents;
mod dataset_use;
mod evaluate;
mod export;
mod hold_out;
mod lora;
mod machines;
mod media;
mod old_project;
mod own_blocks;
mod planned;
mod preference;
mod run_removal;
mod seed_groups;
mod start;
mod try_out;
mod unusable;

pub use builder::FakeCoreBuilder;
pub use evaluate::FakeEvaluate;
pub use export::FakeExport;
pub use hold_out::FakeHoldOut;
pub use lora::FakeLora;
pub use machines::FakeMachines;
pub use media::FakeMedia;
pub use old_project::FakeOldProject;
pub use preference::FakePreference;
pub use run_removal::FakeRunRemoval;
pub use seed_groups::{FakeSeedGroup, FakeSeedGroups};
pub use start::FakeStart;
pub use try_out::FakeTryOut;

use crate::{
    BlockInfo, Clock, CoreFailure, CoreMethod, DatasetInfo, GraphCheck, JobMessage, ProjectInfo,
    RunId, TaskContext, TemplateInfo, WbError,
};
use easylabs_api::{CommandSpec, DeviceInfo};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{
    EffectiveProfile, Graph, Hardware, ProjectTrust, Recipe, RequestedProfile, SafetyProfile,
    TrustError,
};
use state::{FakeState, trust_failure};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// The messages of a job, each with its time after the start in milliseconds.
#[derive(Debug, Clone)]
struct Script(Vec<(u64, JobMessage)>);

/// How a check of a graph is answered.
enum CheckRule {
    Fixed(GraphCheck),
    Computed(Box<dyn Fn(&Graph) -> GraphCheck + Send + Sync>),
}

/// What the builder prepared; does not change afterwards.
struct Setup {
    clock: Arc<dyn Clock>,
    hardware: Hardware,
    templates: Vec<TemplateInfo>,
    graphs: BTreeMap<String, Graph>,
    recipes: BTreeMap<String, Recipe>,
    blocks: Vec<BlockInfo>,
    check: CheckRule,
    datasets: Vec<DatasetInfo>,
    previews: BTreeMap<(String, String), Vec<String>>,
    devices: Vec<DeviceInfo>,
    commands: Vec<CommandSpec>,
    run_scripts: Vec<Script>,
    run_names: Vec<String>,
}

/// A stand-in for the core, made with [`FakeCore::builder`].
pub struct FakeCore {
    setup: Setup,
    state: Mutex<FakeState>,
    planned: Mutex<planned::Planned>,
}

impl FakeCore {
    /// The hardware new projects are worked out for unless the builder says otherwise:
    /// 16 GiB of memory.
    pub const HARDWARE: Hardware = Hardware { memory_mib: 16_384 };

    /// A builder for a fake core with nothing in it.
    pub fn builder() -> FakeCoreBuilder {
        FakeCoreBuilder::new()
    }

    /// Sends every message of every job whose time has come by the clock, and returns how
    /// many. A job that sent its end is gone afterwards.
    pub fn pump(&self) -> usize {
        let now = self.setup.clock.now_ms();
        self.lock().pump(now)
    }

    /// How often `method` was called.
    pub fn calls(&self, method: CoreMethod) -> usize {
        self.lock().calls.get(&method).copied().unwrap_or(0)
    }

    /// Makes `method` fail with `failure` from now on, or answer again with `None`.
    pub fn set_failure(&self, method: CoreMethod, failure: Option<CoreFailure>) {
        let mut state = self.lock();
        match failure {
            Some(failure) => state.failures.insert(method, failure),
            None => state.failures.remove(&method),
        };
    }

    /// Holds back the run `run` of the project in `folder`: it keeps its state, but it is
    /// not resumable and a continuation is refused, as the core does for a run made under
    /// freer limits than those in effect now. False if there is no such run.
    pub fn hold_back(&self, folder: &Path, run: &RunId) -> bool {
        let mut state = self.lock();
        match state
            .project_mut(folder)
            .ok()
            .and_then(|project| project.runs.get_mut(run))
        {
            Some(known) => {
                known.held_back = true;
                true
            }
            None => false,
        }
    }

    /// Lets the file of the project in `folder` ask for `profile`. The profile in effect stays
    /// until the project is approved again. False if there is no such project.
    pub fn ask_for(&self, folder: &Path, profile: SafetyProfile) -> bool {
        match self.lock().project_mut(folder) {
            Ok(known) => {
                known.info.file.safety_profile = RequestedProfile::new(profile);
                true
            }
            Err(_) => false,
        }
    }

    /// Makes the project in `folder` one the user has not approved, as a folder from elsewhere
    /// is: open for reading only until [`Core::trust_project`](crate::Core::trust_project).
    /// Every call that writes its files is refused until then, as the core refuses it. False if
    /// there is no such project.
    pub fn withdraw_approval(&self, folder: &Path) -> bool {
        let mut state = self.lock();
        match state.project_mut(folder) {
            Ok(known) => {
                let profile = EffectiveProfile::decide(
                    known.info.file.safety_profile,
                    ProjectTrust::ReadOnly,
                );
                known.profile = profile;
                known.info.profile = profile;
                known.info.limits = core_impl::project_limits(&profile, &self.setup.hardware);
                true
            }
            Err(_) => false,
        }
    }

    /// Puts `graph` at `path` of the project in `folder`, as another program that writes the
    /// file would: a save of a graph read before is refused from then on. False if there is
    /// no such project.
    pub fn change_from_outside(&self, folder: &Path, path: &str, graph: Graph) -> bool {
        let mut state = self.lock();
        let Ok(project) = state.project_mut(folder) else {
            return false;
        };
        project.put_graph(path, graph);
        true
    }

    /// Puts `recipe` at `path` of the project in `folder`, as another program that writes
    /// the file would: a save of a recipe read before is refused from then on. False if
    /// there is no such project.
    pub fn change_recipe_from_outside(&self, folder: &Path, path: &str, recipe: Recipe) -> bool {
        let mut state = self.lock();
        let Ok(project) = state.project_mut(folder) else {
            return false;
        };
        project.put_recipe(path, recipe);
        true
    }

    /// Lets the arrangement beside the graph `path` of the project in `folder` be `layout`,
    /// or unusable for the reason given. False if there is no such project.
    pub fn set_layout(
        &self,
        folder: &Path,
        path: &str,
        layout: Result<GraphLayout, CoreFailure>,
    ) -> bool {
        let mut state = self.lock();
        let Ok(project) = state.project_mut(folder) else {
            return false;
        };
        project.layouts.insert(path.to_owned(), layout);
        true
    }

    /// The arrangement kept beside the graph `path` of the project in `folder`, if one is
    /// there that can be used.
    pub fn layout(&self, folder: &Path, path: &str) -> Option<GraphLayout> {
        self.lock()
            .project(folder)
            .ok()?
            .layouts
            .get(path)?
            .clone()
            .ok()
    }

    /// Lets every arrangement fail to be saved with `failure` from now on, while the graph
    /// is saved all the same; `None` saves both again.
    pub fn set_layout_save_failure(&self, failure: Option<CoreFailure>) {
        self.lock().layout_save_failure = failure;
    }

    /// Takes the copy of the graph away from `run` of the project in `folder`, as a run
    /// without one has it. False if there is no such run.
    pub fn forget_run_graph(&self, folder: &Path, run: &RunId) -> bool {
        let mut state = self.lock();
        let Some(known) = state
            .project_mut(folder)
            .ok()
            .and_then(|project| project.runs.get_mut(run))
        else {
            return false;
        };
        known.graph = None;
        true
    }

    /// How many jobs are playing their script.
    pub fn running_jobs(&self) -> usize {
        self.lock().jobs.len()
    }

    fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts the call, waits the delay and returns the failure set for `method`.
    fn enter(&self, method: CoreMethod, task: Option<&TaskContext>) -> Result<(), CoreFailure> {
        let failure = {
            let mut state = self.lock();
            *state.calls.entry(method).or_insert(0) += 1;
            state.failures.get(&method).cloned()
        };
        self.wait(method, task)?;
        match failure {
            Some(failure) => Err(failure),
            None => Ok(()),
        }
    }

    /// Refuses a call that writes files of `project`, or runs something of it, while it is
    /// open for reading only. A project the fake core does not know is refused where the call
    /// looks for it.
    fn refuse_when_read_only(&self, project: &ProjectInfo) -> Result<(), CoreFailure> {
        let state = self.lock();
        let known = state.projects.get(&project.folder);
        if known.is_some_and(|known| known.profile.profile().is_none()) {
            return Err(trust_failure(TrustError::ReadOnly));
        }
        Ok(())
    }

    /// [`Self::refuse_when_read_only`] for a step on `run`, if `needs_approval` says so of the
    /// recipe of the run. A run only the answers of a test know is not refused.
    fn refuse_run_when_read_only(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        needs_approval: impl Fn(&Recipe) -> bool,
    ) -> Result<(), CoreFailure> {
        let refused = {
            let state = self.lock();
            let known = state.projects.get(&project.folder);
            known
                .and_then(|known| known.runs.get(run))
                .is_some_and(|run| needs_approval(&run.recipe))
        };
        if refused {
            self.refuse_when_read_only(project)?;
        }
        Ok(())
    }

    /// Waits the delay in real time and as long as `method` is held back, in short slices,
    /// giving up when `task` is cancelled.
    fn wait(&self, method: CoreMethod, task: Option<&TaskContext>) -> Result<(), CoreFailure> {
        const SLICE: Duration = Duration::from_millis(5);
        // A test that never lets a call go on fails instead of hanging.
        const LONGEST_HOLD: Duration = Duration::from_secs(60);
        let started = Instant::now();
        loop {
            if task.is_some_and(TaskContext::is_cancelled) {
                return Err(WbError::Cancelled.into());
            }
            let waited = started.elapsed();
            let left = self.planned().delay.saturating_sub(waited);
            let held = waited < LONGEST_HOLD && self.planned().held.contains(&method);
            if left.is_zero() && !held {
                return Ok(());
            }
            std::thread::sleep(if left.is_zero() {
                SLICE
            } else {
                SLICE.min(left)
            });
        }
    }
}

impl std::fmt::Debug for FakeCore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FakeCore")
            .field("templates", &self.setup.templates.len())
            .field("blocks", &self.setup.blocks.len())
            .field("delay", &self.planned().delay)
            .finish_non_exhaustive()
    }
}
