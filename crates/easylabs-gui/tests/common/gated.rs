//! A core that holds every call to open a project at a gate until the test opens it, so
//! that a test can look at the window while the core is known to be still at work, without
//! measuring time.

use super::PATIENCE;
use easylabs_api::{CommandSpec, DeviceInfo};
use easylabs_ir::{BlockId, Event, Graph, Recipe, SafetyProfile};
use easylabs_workbench::{
    BlockInfo, Core, CoreFailure, DatasetAdded, DatasetInfo, DatasetPreview, FakeCore, GraphCheck,
    HoldOut, JobId, JobTicket, NewProject, ProjectInfo, RunDetail, RunId, RunLog, RunSummary,
    TaskContext, TemplateInfo, TryOutRequest, VariantInfo,
};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

#[derive(Debug, Default)]
struct GateState {
    open: bool,
    /// Calls that reached the gate so far.
    arrived: usize,
    /// Calls waiting at the gate now.
    waiting: usize,
    /// A call stopped waiting because the test did not open the gate within [`PATIENCE`].
    gave_up: bool,
}

/// A gate that calls wait at until the test opens it.
///
/// A call waits at most [`PATIENCE`]; after that it goes on and the gate remembers it, so
/// that a test whose window waits for the core ends red instead of hanging.
#[derive(Debug, Default)]
pub struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits here until the gate is open or [`PATIENCE`] is over.
    fn pass(&self) {
        let mut state = self.lock();
        state.arrived += 1;
        state.waiting += 1;
        self.changed.notify_all();
        let (mut state, waited) = self
            .changed
            .wait_timeout_while(state, PATIENCE, |state| !state.open)
            .unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            state.gave_up = true;
        }
        state.waiting -= 1;
        self.changed.notify_all();
    }

    /// Waits until a call has reached the gate; panics after [`PATIENCE`].
    #[track_caller]
    pub fn wait_for_arrival(&self) {
        let deadline = Instant::now() + PATIENCE;
        let mut state = self.lock();
        while state.arrived == 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "no call reached the gate");
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Whether a call is waiting at the gate now.
    pub fn is_holding(&self) -> bool {
        self.lock().waiting > 0
    }

    /// Whether a call gave up waiting because the gate stayed shut for [`PATIENCE`].
    pub fn gave_up(&self) -> bool {
        self.lock().gave_up
    }

    /// Opens the gate for every call, now and later.
    pub fn open(&self) {
        self.lock().open = true;
        self.changed.notify_all();
    }
}

/// [`FakeCore`] with a [`Gate`] in front of [`Core::open_project`]; every other call goes
/// straight through.
#[derive(Debug)]
pub struct GatedCore {
    inner: Arc<FakeCore>,
    gate: Arc<Gate>,
}

impl GatedCore {
    /// `inner` behind a shut gate, and the gate.
    pub fn new(inner: Arc<FakeCore>) -> (Arc<Self>, Arc<Gate>) {
        let gate = Arc::new(Gate::default());
        let core = Arc::new(Self {
            inner,
            gate: Arc::clone(&gate),
        });
        (core, gate)
    }
}

impl Core for GatedCore {
    fn templates(&self) -> Result<Vec<TemplateInfo>, CoreFailure> {
        self.inner.templates()
    }

    fn create_project(
        &self,
        request: &NewProject,
        task: &TaskContext,
    ) -> Result<ProjectInfo, CoreFailure> {
        self.inner.create_project(request, task)
    }

    fn open_project(&self, folder: &Path) -> Result<ProjectInfo, CoreFailure> {
        self.gate.pass();
        self.inner.open_project(folder)
    }

    fn trust_project(
        &self,
        folder: &Path,
        up_to: SafetyProfile,
    ) -> Result<ProjectInfo, CoreFailure> {
        self.inner.trust_project(folder, up_to)
    }

    fn blocks(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<BlockInfo>, CoreFailure> {
        self.inner.blocks(project, task)
    }

    fn load_recipe(&self, project: &ProjectInfo, path: &str) -> Result<Recipe, CoreFailure> {
        self.inner.load_recipe(project, path)
    }

    fn load_graph(&self, project: &ProjectInfo, path: &str) -> Result<Graph, CoreFailure> {
        self.inner.load_graph(project, path)
    }

    fn save_graph(
        &self,
        project: &ProjectInfo,
        path: &str,
        graph: &Graph,
    ) -> Result<(), CoreFailure> {
        self.inner.save_graph(project, path, graph)
    }

    fn check_graph(
        &self,
        project: &ProjectInfo,
        graph: &Graph,
        data: Option<&str>,
        task: &TaskContext,
    ) -> Result<GraphCheck, CoreFailure> {
        self.inner.check_graph(project, graph, data, task)
    }

    fn datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<DatasetInfo>, CoreFailure> {
        self.inner.datasets(project, task)
    }

    fn import_dataset(
        &self,
        project: &ProjectInfo,
        file: &Path,
        hold_out: Option<HoldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        self.inner.import_dataset(project, file, hold_out, task)
    }

    fn preview_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        split: &str,
        items: usize,
    ) -> Result<DatasetPreview, CoreFailure> {
        self.inner.preview_dataset(project, dataset, split, items)
    }

    fn devices(&self, task: &TaskContext) -> Result<Vec<DeviceInfo>, CoreFailure> {
        self.inner.devices(task)
    }

    fn runs(&self, project: &ProjectInfo) -> Result<Vec<RunSummary>, CoreFailure> {
        self.inner.runs(project)
    }

    fn run_detail(&self, project: &ProjectInfo, run: &RunId) -> Result<RunDetail, CoreFailure> {
        self.inner.run_detail(project, run)
    }

    fn run_events(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
        visit: &mut dyn FnMut(&Event),
    ) -> Result<RunLog, CoreFailure> {
        self.inner.run_events(project, run, task, visit)
    }

    fn start_run(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.inner.start_run(project, recipe, confirm_free)
    }

    fn resume_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.inner.resume_run(project, run, confirm_free)
    }

    fn cancel_job(&self, job: JobId) -> Result<(), CoreFailure> {
        self.inner.cancel_job(job)
    }

    fn create_variant(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantInfo, CoreFailure> {
        self.inner.create_variant(project, block)
    }

    fn discard_variant(&self, project: &ProjectInfo, block: &BlockId) -> Result<(), CoreFailure> {
        self.inner.discard_variant(project, block)
    }

    fn try_out(
        &self,
        project: &ProjectInfo,
        request: &TryOutRequest,
    ) -> Result<JobTicket, CoreFailure> {
        self.inner.try_out(project, request)
    }

    fn commands(&self) -> Vec<CommandSpec> {
        self.inner.commands()
    }
}
