//! The core as one value: every request of the command line and the window goes through
//! [`Core`].

use crate::{
    CoreConfig, CoreError, Failure, ImportReport, JobEnd, JobHandle, JobId, Project,
    ProjectRequest, RunDetail, RunOptions, RunSummary, TemplateInfo, Wish,
    elsewhere::WishCell,
    import::import_graph,
    job::{Feed, JobEntry, JobRun, spawn_job},
    log_scan::{LogSummary, shown_event, shown_log},
    own_blocks::{UsedBlock, formula_files, may_run, used_blocks},
    project,
    protocol::{BlockSummary, CheckRequest, CheckSummary, DeviceSummary, Request},
    request::{ask, blocks_of, check_of, devices_of},
    run_start::{ChangedInput, changed_input, prepare_new, prepare_resume},
    runs,
    shown_paths::KnownFolders,
    start,
    text::{MAX_SHOWN_BYTES, shown, shown_failure, shown_value},
    train_job::{self, Start, TrainPlan, WorkerSettings},
    training_kind,
    trust_store::TrustStore,
    worker_process::{Inbox, Input},
};
use easylabs_api::CommandSpec;
use easylabs_ir::{
    BlockId, BlockSource, BlockUse, DatasetManifest, DeviceChoice, EngineInfo, Event, Graph,
    JsonFile, Language, Limits, NodeId, Recipe, RunFileRecord, RunManifest, SCHEMA_VERSION,
    SafetyProfile, StartRecord, StartWeights, TrustError, read_in_project,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
        mpsc::SyncSender,
    },
};

/// The core: project folders, runs and the jobs that compute them.
///
/// Every computation happens in a worker process under its cap; the core itself never
/// loads an engine. Methods that start a worker for a short order (devices, blocks, a
/// check) wait for its answer within the [`WorkerTimes`](crate::WorkerTimes) of the
/// configuration; a run is a job that reports through its [`JobHandle`] and never blocks the
/// caller. Dropping the core cancels every job that still runs and waits until its worker
/// is ended, which takes at most the cancel and exit times; a run another machine computes is
/// not cancelled but let go of, and goes on there.
#[derive(Debug)]
pub struct Core {
    config: CoreConfig,
    store: TrustStore,
    settings: WorkerSettings,
    next_job: AtomicU64,
    jobs: Mutex<BTreeMap<JobId, JobEntry>>,
}

impl Core {
    /// A core with `config`. Its messages name the folders of the machine by what they are
    /// ([`KnownFolders::of_machine`]).
    pub fn new(config: CoreConfig) -> Self {
        let folders = KnownFolders::of_machine(&config.settings, &config.worker.program);
        Self::naming(config, folders)
    }

    /// A core with `config` whose messages name the folders of `folders` as it says; for a
    /// caller that names the folders of the machine otherwise, such as the command line by
    /// the variables the user knows them by.
    pub fn naming(config: CoreConfig, folders: KnownFolders) -> Self {
        Self {
            store: TrustStore::new(&config.settings),
            settings: WorkerSettings {
                program: config.worker.clone(),
                times: config.times,
                folders,
            },
            config,
            next_job: AtomicU64::new(1),
            jobs: Mutex::new(BTreeMap::new()),
        }
    }

    /// The folders the messages of the core name by what they are.
    pub fn folders(&self) -> &KnownFolders {
        &self.settings.folders
    }

    /// The settings the core was made with.
    pub fn config(&self) -> &CoreConfig {
        &self.config
    }

    /// How the core starts its workers.
    pub(crate) fn worker_settings(&self) -> &WorkerSettings {
        &self.settings
    }

    /// The decisions of the user about project folders and the free profile.
    pub(crate) fn trust_store(&self) -> &TrustStore {
        &self.store
    }

    /// Starts the job of a run that is prepared.
    pub(crate) fn spawn_plan(&self, plan: TrainPlan) -> JobHandle {
        self.spawn(plan)
    }

    /// The templates a project can start from.
    pub fn templates(&self) -> Result<Vec<TemplateInfo>, CoreError> {
        crate::template::templates()
    }

    /// The commands of the core, for the command line and the window.
    pub fn commands(&self) -> Vec<CommandSpec> {
        crate::commands::command_specs()
    }

    /// Makes a project in `folder` (empty or new) from `template` and allows runs in it in
    /// the learning profile, as [`Core::create_project_as`] does. The project file asks for the
    /// standard profile, so that the approval can be raised later. An empty `name` names the
    /// project after its folder.
    pub fn create_project(
        &self,
        folder: &Path,
        name: &str,
        template: &str,
    ) -> Result<Project, CoreError> {
        self.create_project_as(&ProjectRequest {
            folder: folder.to_owned(),
            name: name.to_owned(),
            template: template.to_owned(),
            language: Language::default(),
            profile: SafetyProfile::Learning,
            asks_for: SafetyProfile::Standard,
        })
    }

    /// Opens the project in `folder`.
    pub fn open_project(&self, folder: &Path) -> Result<Project, CoreError> {
        self.open_project_cancellable(folder, &|| false)
    }

    /// Opens the project in `folder` as [`Core::open_project`] does, but the wait for the
    /// lock of the settings, held by another program, ends with an error as soon as
    /// `cancelled` says yes.
    pub fn open_project_cancellable(
        &self,
        folder: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Project, CoreError> {
        project::open(&self.store, &self.config.hardware, folder, cancelled)
            .map_err(self.as_given(folder))
    }

    /// Allows runs in the project in `folder` on this machine, up to the profile `up_to`,
    /// and opens it again.
    pub fn trust_project(&self, folder: &Path, up_to: SafetyProfile) -> Result<Project, CoreError> {
        let project = self.open_project(folder)?;
        self.store
            .approve(&project.folder, up_to)
            .and_then(|()| self.open_project(&project.folder))
            .map_err(self.as_given(folder))
    }

    /// Reads the recipe file `relative` of `project`.
    pub fn load_recipe(&self, project: &Project, relative: &str) -> Result<Recipe, CoreError> {
        self.load_recipe_in(project, relative)
            .map_err(self.within(project))
    }

    fn load_recipe_in(&self, project: &Project, relative: &str) -> Result<Recipe, CoreError> {
        let limits = &project.limits;
        let bytes = read_in_project(
            &project.folder,
            relative,
            limits.graph.max_text_bytes,
            crate::project_write::json_bytes(limits),
        )?;
        Ok(Recipe::from_json(&bytes)?)
    }

    /// The devices a run can compute on, as a worker finds them.
    pub fn devices(&self) -> Result<Vec<DeviceSummary>, CoreError> {
        self.devices_cancellable(&never)
    }

    /// [`Core::devices`], ended at once with its worker once `cancelled` says so.
    pub fn devices_cancellable(
        &self,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<DeviceSummary>, CoreError> {
        let limits = SafetyProfile::Learning.limits(&self.config.hardware);
        let folders = &self.settings.folders;
        let answer = ask(
            &self.settings,
            folders,
            &limits,
            &Request::Devices {
                schema_version: SCHEMA_VERSION,
            },
            cancelled,
        );
        answer
            .and_then(|answer| devices_of(answer, &limits, folders))
            .map_err(|error| self.shown_error(error))
    }

    /// Every block `project` can use: those of the engine and the project's own, each with
    /// its state ([`BlockVerdict`](crate::protocol::BlockVerdict)). Without a project, those of
    /// the engine.
    ///
    /// The worker compiles and checks the blocks of a project the user has allowed. In a
    /// folder open for reading only they are read and named, and nothing of them runs.
    pub fn blocks(&self, project: Option<&Project>) -> Result<Vec<BlockSummary>, CoreError> {
        self.blocks_cancellable(project, &never)
    }

    /// [`Core::blocks`], ended at once with its worker once `cancelled` says so.
    pub fn blocks_cancellable(
        &self,
        project: Option<&Project>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<BlockSummary>, CoreError> {
        match project {
            Some(project) => self
                .blocks_in(Some(project), cancelled)
                .map_err(self.within(project)),
            None => self
                .blocks_in(None, cancelled)
                .map_err(|error| self.shown_error(error)),
        }
    }

    fn blocks_in(
        &self,
        project: Option<&Project>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<BlockSummary>, CoreError> {
        let (folder, limits, blocks, allowed) = match project {
            Some(project) => {
                let project = self.open_project(&project.folder)?;
                let limits = self.check_limits(&project);
                let blocks = formula_files(&project.folder, &limits)?;
                let allowed = project.effective.profile().is_some();
                (Some(project.folder), limits, blocks, allowed)
            }
            None => (
                None,
                SafetyProfile::Learning.limits(&self.config.hardware),
                Vec::new(),
                false,
            ),
        };
        let folders = match &folder {
            Some(folder) => self.settings.folders.with(folder, "."),
            None => self.settings.folders.clone(),
        };
        let answer = ask(
            &self.settings,
            &folders,
            &limits,
            &Request::Blocks {
                schema_version: SCHEMA_VERSION,
                project: folder,
                limits,
                blocks,
                allowed,
            },
            cancelled,
        )?;
        blocks_of(answer, &limits, &folders)
    }

    /// Checks `recipe` of `project` with its graph, data and blocks, without training.
    pub fn check(&self, project: &Project, recipe: &Recipe) -> Result<CheckSummary, CoreError> {
        self.check_cancellable(project, recipe, &never)
    }

    /// [`Core::check`], ended at once with its worker once `cancelled` says so.
    pub fn check_cancellable(
        &self,
        project: &Project,
        recipe: &Recipe,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CheckSummary, CoreError> {
        self.check_in(project, recipe, cancelled)
            .map_err(self.within(project))
    }

    fn check_in(
        &self,
        project: &Project,
        recipe: &Recipe,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CheckSummary, CoreError> {
        let project = self.open_project(&project.folder)?;
        // A check on the graphics card starts its driver: only in a project the user allows
        // runs in.
        if project.effective.profile().is_none() && recipe.device == DeviceChoice::Gpu {
            return Err(TrustError::ReadOnly.into());
        }
        let limits = self.check_limits(&project);
        // What a start of the recipe would refuse, the check refuses too.
        recipe.check(&limits)?;
        start::allow(Self::check_profile(&project), recipe)?;
        training_kind::allow(Self::check_profile(&project), recipe)?;
        let read = |relative: &str| {
            read_in_project(
                &project.folder,
                relative,
                limits.graph.max_text_bytes,
                crate::project_write::json_bytes(&limits),
            )
        };
        let graph = Graph::from_json(&read(&recipe.graph)?)?;
        crate::media::refuse_media_data(&project.folder, &recipe.data, &limits)?;
        let dataset = DatasetManifest::from_json(&read(&recipe.data)?)?;
        dataset.check(&limits)?;
        training_kind::check_data(&project, recipe, &dataset)?;
        let recipe = Some(recipe.clone());
        let report = self.send_check(&project, limits, graph, recipe, Some(dataset), cancelled)?;
        sound(report)
    }

    /// Checks `graph` in `project` without data: the type of every output and the size of
    /// the model.
    ///
    /// # Errors
    ///
    /// The first problem of the graph, if it has any. [`Core::survey_graph`] tells all of them,
    /// and what is known in spite of them.
    pub fn check_graph(&self, project: &Project, graph: &Graph) -> Result<CheckSummary, CoreError> {
        sound(self.survey_graph(project, graph)?)
    }

    /// Looks at the whole of `graph` in `project` without data: the types and the size of every
    /// node that are known, and everything that keeps the graph from running.
    ///
    /// # Errors
    ///
    /// Only what keeps the worker from looking at the nodes: a broken structure, or a block of
    /// the project that cannot be used.
    pub fn survey_graph(
        &self,
        project: &Project,
        graph: &Graph,
    ) -> Result<CheckSummary, CoreError> {
        self.survey_graph_cancellable(project, graph, &never)
    }

    /// [`Core::survey_graph`], ended at once with its worker once `cancelled` says so.
    pub fn survey_graph_cancellable(
        &self,
        project: &Project,
        graph: &Graph,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CheckSummary, CoreError> {
        let project = self.open_project(&project.folder)?;
        let limits = self.check_limits(&project);
        self.send_check(&project, limits, graph.clone(), None, None, cancelled)
            .map_err(self.within(&project))
    }

    fn send_check(
        &self,
        project: &Project,
        limits: Limits,
        graph: Graph,
        recipe: Option<Recipe>,
        dataset: Option<DatasetManifest>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CheckSummary, CoreError> {
        easylabs_ir::order(&graph, &limits.graph)?;
        let used = used_blocks(&project.folder, &graph, recipe.as_ref(), &limits)?;
        may_run(project, used.iter().map(|block| &block.id))?;
        let sources: Vec<BlockSource> = used.iter().map(UsedBlock::record).collect();
        let start = match &recipe {
            Some(recipe) => {
                start::find(project, recipe, &graph, &sources, cancelled)?.map(|found| found.job)
            }
            None => None,
        };
        let blocks = used.iter().map(|block| block.reference(None)).collect();
        let nodes: BTreeSet<NodeId> = graph.nodes.iter().map(|node| node.id.clone()).collect();
        let request = Request::Check {
            schema_version: SCHEMA_VERSION,
            check: Box::new(CheckRequest {
                project: project.folder.clone(),
                limits,
                blocks,
                graph,
                recipe,
                dataset,
                start,
            }),
        };
        let folders = self.inside(project);
        check_of(
            ask(&self.settings, &folders, &limits, &request, cancelled)?,
            &nodes,
            &limits,
            &folders,
        )
    }

    /// The limits a check or the list of blocks of `project` uses. The worker compiles the
    /// graph and the blocks of the project for it, so it gets no freer limits than a run
    /// could: those of the profile in effect, those of the standard profile for the free one
    /// (which needs the confirmation of a run), and those of the learning profile, the
    /// strictest, for a folder open for reading only.
    fn check_limits(&self, project: &Project) -> Limits {
        Self::check_profile(project).limits(&self.config.hardware)
    }

    /// The profile of [`Self::check_limits`].
    fn check_profile(project: &Project) -> SafetyProfile {
        match project.effective.profile() {
            None => SafetyProfile::Learning,
            Some(SafetyProfile::Free) => SafetyProfile::Standard,
            Some(profile) => profile,
        }
    }

    /// Starts a new run of `recipe` in `project` with `options`.
    ///
    /// The run folder is made and filled before this returns; the worker starts on the
    /// thread of the job.
    pub fn start_run(
        &self,
        project: &Project,
        recipe: &Recipe,
        options: RunOptions,
    ) -> Result<JobHandle, CoreError> {
        let project = self.open_project(&project.folder)?;
        let plan = prepare_new(
            &self.store,
            &self.config.hardware,
            &project,
            recipe,
            options,
        )
        .map_err(self.within(&project))?;
        Ok(self.spawn(plan))
    }

    /// Continues the run `run_id` of `project` with `options` from its last checkpoint, or
    /// from the start if it has none.
    pub fn resume_run(
        &self,
        project: &Project,
        run_id: &str,
        options: RunOptions,
    ) -> Result<JobHandle, CoreError> {
        let project = self.open_project(&project.folder)?;
        let plan = prepare_resume(
            &self.store,
            &self.config.hardware,
            &project,
            run_id,
            options,
        )
        .map_err(self.within(&project))?;
        Ok(self.spawn(plan))
    }

    fn spawn(&self, plan: TrainPlan) -> JobHandle {
        let settings = self.settings.clone();
        let run = JobRun {
            run_id: plan.job.run_id.clone(),
            steps: plan.steps,
            recorded_device: match &plan.start {
                Start::Resume { manifest, .. } => Some(shown(&manifest.device)),
                Start::New { .. } => None,
            },
            log: plan.run_path.join("events.jsonl"),
            machine: plan.away.as_ref().map(|away| shown(away.machine.name())),
        };
        let wish = plan.away.as_ref().map(|away| away.wish.clone());
        let handle = self.run_job(run, move |inputs, readers, feed| {
            train_job::run(plan, &settings, inputs, readers, feed)
        });
        self.keep_wish(&handle, wish);
        handle
    }

    /// Keeps the wish about a run that another machine computes beside its job.
    pub(crate) fn keep_wish(&self, handle: &JobHandle, wish: Option<WishCell>) {
        if let Some(entry) = self.jobs().get_mut(&handle.job()) {
            entry.away = wish;
        }
    }

    /// Lets go of the job `job` if another machine computes its run: the job ends, the run goes
    /// on there, and [`Core::reconnect_run`] finds it again. A job on this computer is not
    /// touched. Returns whether the job was let go of.
    pub fn leave_job(&self, job: JobId) -> Result<bool, CoreError> {
        let jobs = self.jobs();
        let entry = jobs.get(&job).ok_or(CoreError::UnknownJob { job: job.0 })?;
        if let Some(wish) = &entry.away {
            wish.set(Wish::Leave);
        }
        Ok(entry.away.is_some())
    }

    /// Runs `body` as a new job that works on `run`, and keeps what is needed to cancel it
    /// and to wait for its thread. Jobs that have ended are forgotten here.
    pub(crate) fn run_job<Body>(&self, run: JobRun, body: Body) -> JobHandle
    where
        Body: FnOnce(Inbox, SyncSender<Input>, &Feed) -> JobEnd + Send + 'static,
    {
        let job = JobId(self.next_job.fetch_add(1, Ordering::Relaxed));
        let (handle, entry) = spawn_job(job, run, body);
        let mut jobs = self.jobs();
        let ended: Vec<JobId> = jobs
            .iter()
            .filter(|(_, entry)| {
                entry
                    .thread
                    .as_ref()
                    .is_none_or(|thread| thread.is_finished())
            })
            .map(|(job, _)| *job)
            .collect();
        for done in ended {
            if let Some(mut entry) = jobs.remove(&done)
                && let Some(thread) = entry.thread.take()
            {
                let _ = thread.join();
            }
        }
        jobs.insert(job, entry);
        handle
    }

    /// Asks the job `job` to stop. A run writes a checkpoint and ends as cancelled; a
    /// worker that does not stop within [`WorkerTimes::cancel`](crate::WorkerTimes::cancel) is
    /// ended.
    pub fn cancel_job(&self, job: JobId) -> Result<(), CoreError> {
        let jobs = self.jobs();
        let entry = jobs.get(&job).ok_or(CoreError::UnknownJob { job: job.0 })?;
        entry.control.cancel();
        Ok(())
    }

    /// The runs of `project`, oldest first. A run whose files are damaged is listed with
    /// its problem; a folder whose job ended before it made the record of its run holds no
    /// run and is not listed.
    pub fn runs(&self, project: &Project) -> Result<Vec<RunSummary>, CoreError> {
        self.runs_until(project, &|| false)
    }

    /// The runs of `project` as [`Core::runs`] lists them. The record and the log of every run
    /// are read, which takes its time with many long runs: once `cancelled` says so, the call
    /// ends with what it has found.
    pub fn runs_until(
        &self,
        project: &Project,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<RunSummary>, CoreError> {
        self.list_runs(project, &|_| true, cancelled)
    }

    /// Those runs of `project` whose names are in `among`, as [`Core::runs_until`] lists them. The
    /// others are not read, so a window that knows from [`Core::run_marks`] which runs changed
    /// gets them at once. A name that no run has is left out.
    pub fn runs_among(
        &self,
        project: &Project,
        among: &BTreeSet<String>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<RunSummary>, CoreError> {
        self.list_runs(project, &|run_id| among.contains(run_id), cancelled)
    }

    fn list_runs(
        &self,
        project: &Project,
        wanted: &dyn Fn(&str) -> bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<RunSummary>, CoreError> {
        let names =
            runs::run_names(&project.folder, &project.limits).map_err(self.within(project))?;
        let folders = self.inside(project);
        Ok(names
            .iter()
            .filter(|run_id| wanted(run_id))
            .take_while(|_| !cancelled())
            .filter_map(|run_id| runs::summary(project, run_id, &self.config.hardware))
            .map(|summary| named_summary(summary, &folders))
            .collect())
    }

    /// A mark of every run of `project`, by the name of the run: another one once the run went
    /// on, ended, was given up on its machine or lost checkpoints to free their space, whichever
    /// program did it. It is taken from the sizes and the times of its files, from the number of
    /// its checkpoints and from its lock, so a window can ask often and read only those runs again
    /// whose mark differs ([`Core::runs_among`]). A folder that holds no run yet has a mark too.
    pub fn run_marks(&self, project: &Project) -> Result<BTreeMap<String, String>, CoreError> {
        runs::marks(project).map_err(self.within(project))
    }

    /// Everything about the run `run_id` of `project`.
    pub fn run_detail(&self, project: &Project, run_id: &str) -> Result<RunDetail, CoreError> {
        let detail =
            runs::detail(project, run_id, &self.config.hardware).map_err(self.within(project))?;
        let folders = self.inside(project);
        Ok(RunDetail {
            summary: named_summary(detail.summary, &folders),
            manifest: shown_manifest(detail.manifest),
            recipe: shown_recipe(detail.recipe),
            log: named_log(detail.log, &folders),
        })
    }

    /// The graph the run `run_id` of `project` was computed from: the copy the core keeps in the
    /// folder of the run, checked against the manifest. `None` if the run has no such copy.
    pub fn run_graph(&self, project: &Project, run_id: &str) -> Result<Option<Graph>, CoreError> {
        runs::graph(project, run_id).map_err(self.within(project))
    }

    /// What `project` no longer has as it was for the run `run_id`, so that another run of its
    /// recipe would not repeat it with another seed: the first of the graph, the data, the blocks
    /// of the project and the weights it started from. `None` if all of them are the same.
    ///
    /// The files of the data and the weights are read whole for it, which takes its time with
    /// large ones: once `cancelled` says so, the answer is
    /// [`DataError::Cancelled`](easylabs_data::DataError::Cancelled).
    pub fn changed_since(
        &self,
        project: &Project,
        run_id: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<ChangedInput>, CoreError> {
        runs::detail(project, run_id, &self.config.hardware)
            .and_then(|detail| changed_input(project, &detail.recipe, &detail.manifest, cancelled))
            .map_err(self.within(project))
    }

    /// Reads the event log of the run `run_id` and passes every event to `visit`, in order,
    /// without the checkpoints that were removed to free their space
    /// ([`Core::remove_spare_checkpoints`]): nothing can be done with them any more.
    pub fn run_events(
        &self,
        project: &Project,
        run_id: &str,
        visit: &mut dyn FnMut(&Event),
    ) -> Result<LogSummary, CoreError> {
        let folders = self.inside(project);
        let (root, limits) = (&project.folder, &project.limits);
        // One that is gone without a later one that is there was not removed: the run lost it,
        // and is damaged.
        let last = runs::last_step_there(root, run_id, limits);
        let mut named = |event: &Event| {
            let removed = last > Some(event.step()) && !runs::is_there(root, run_id, limits, event);
            if !removed {
                visit(&named_event(event, &folders));
            }
        };
        runs::run_events(project, run_id, limits, &mut named)
            .map(|log| named_log(log, &folders))
            .map_err(self.within(project))
    }

    /// Takes the graph file `file` of the earlier application into `project` as the new
    /// graph `graphs/<name>.json`, checked with the limits of its profile. A folder open for
    /// reading only is refused.
    pub fn import_graph(
        &self,
        project: &Project,
        file: &Path,
        name: &str,
    ) -> Result<ImportReport, CoreError> {
        self.writable(project)
            .and_then(|(project, limits)| import_graph(&project.folder, &limits, file, name))
            .map_err(self.within(project))
    }

    fn jobs(&self) -> MutexGuard<'_, BTreeMap<JobId, JobEntry>> {
        match self.jobs.lock() {
            Ok(jobs) => jobs,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let mut jobs = self.jobs();
        for entry in jobs.values() {
            match &entry.away {
                // A run on another machine goes on without this program.
                Some(wish) => wish.set(Wish::Leave),
                None => entry.control.cancel(),
            }
        }
        for entry in jobs.values_mut() {
            if let Some(thread) = entry.thread.take() {
                let _ = thread.join();
            }
        }
        jobs.clear();
    }
}

// Every text the core passes on comes from a file, a worker or a request and may hold
// anything. Each method of the core passes it on with the folders of the machine named by
// what they are, then cleaned of control characters and shortened ([`MAX_SHOWN_BYTES`]):
// errors through `as_given`, `within` or `shown_error`, the rest through the functions
// below.
impl Core {
    /// `error` as the core passes it on ([`CoreError::bounded`]).
    pub(crate) fn shown_error(&self, error: CoreError) -> CoreError {
        error.bounded(MAX_SHOWN_BYTES, &self.settings.folders)
    }

    /// Names the folder `folder` in an error as the caller gave it, with the folders of the
    /// machine in it named by what they are ([`Core::given`]).
    pub(crate) fn as_given<'a>(&'a self, folder: &'a Path) -> impl Fn(CoreError) -> CoreError + 'a {
        move |error| {
            let folders = self.settings.folders.with(folder, &self.given(folder));
            error.bounded(MAX_SHOWN_BYTES, &folders)
        }
    }

    /// How the messages of the core name `folder`, a folder the caller gave: as it was
    /// given, with the folders of the machine in it named by what they are, cleaned of
    /// characters that hide text or turn it around ([`clean_text`](crate::clean_text)).
    pub fn given(&self, folder: &Path) -> String {
        shown(&self.settings.folders.name(&folder.display().to_string()))
    }

    /// Names the paths inside `project` in an error relative to the project.
    pub(crate) fn within<'a>(
        &'a self,
        project: &'a Project,
    ) -> impl Fn(CoreError) -> CoreError + 'a {
        move |error| error.bounded(MAX_SHOWN_BYTES, &self.inside(project))
    }

    /// The folders a message about `project` names: the paths inside it relative to it,
    /// the other folders of the machine by what they are.
    pub(crate) fn inside(&self, project: &Project) -> KnownFolders {
        self.settings.folders.with(&project.folder, ".")
    }
}

/// `failure` with the folders of `folders` named.
fn named_failure(failure: Failure, folders: &KnownFolders) -> Failure {
    let (code, message) = shown_failure(
        &folders.name(&failure.code),
        &folders.name(&failure.message),
    );
    Failure {
        code,
        message,
        ..failure
    }
}

/// `summary` with the folders of `folders` in its failure and problem named. A log written
/// before the core named paths so still holds whole ones.
fn named_summary(summary: RunSummary, folders: &KnownFolders) -> RunSummary {
    RunSummary {
        run_id: shown(&summary.run_id),
        created_utc: summary.created_utc.map(|made| shown(&made)),
        last_failure: summary
            .last_failure
            .map(|failure| named_failure(failure, folders)),
        problem: summary
            .problem
            .map(|failure| named_failure(failure, folders)),
        ..summary
    }
}

/// `log` with the folders of `folders` in its last failure named.
fn named_log(log: LogSummary, folders: &KnownFolders) -> LogSummary {
    shown_log(LogSummary {
        last_failure: log
            .last_failure
            .map(|(code, message)| (folders.name(&code), folders.name(&message))),
        ..log
    })
}

/// `event` with the folders of `folders` in a failure named.
fn named_event(event: &Event, folders: &KnownFolders) -> Event {
    match event {
        Event::Failed {
            step,
            code,
            message,
        } => shown_event(&Event::Failed {
            step: *step,
            code: folders.name(code),
            message: folders.name(message),
        }),
        other => shown_event(other),
    }
}

/// `manifest` as the core passes it on: every text cleaned and shortened. A record that is
/// passed on is shown, never written back or checked again.
fn shown_manifest(manifest: RunManifest) -> RunManifest {
    RunManifest {
        run_id: shown(&manifest.run_id),
        created_utc: shown(&manifest.created_utc),
        recipe_sha256: shown(&manifest.recipe_sha256),
        graph_sha256: shown(&manifest.graph_sha256),
        dataset_sha256: shown(&manifest.dataset_sha256),
        blocks: manifest
            .blocks
            .iter()
            .map(|block| BlockSource {
                id: BlockId::new(shown(block.id.as_str())),
                file: shown(&block.file),
                sha256: shown(&block.sha256),
            })
            .collect(),
        engine: EngineInfo {
            name: shown(&manifest.engine.name),
            version: shown(&manifest.engine.version),
        },
        device: shown(&manifest.device),
        start: manifest.start.map(|start| StartRecord {
            source: shown_start(start.source),
            sha256: shown(&start.sha256),
        }),
        files: manifest
            .files
            .iter()
            .map(|file| RunFileRecord {
                kind: file.kind,
                file: shown(&file.file),
                sha256: shown(&file.sha256),
                bytes: file.bytes,
            })
            .collect(),
        ..manifest
    }
}

/// `start` as the core passes it on: the name of the run or the model cleaned and shortened.
fn shown_start(start: StartWeights) -> StartWeights {
    match start {
        StartWeights::Run { run, step } => StartWeights::Run {
            run: shown(&run),
            step,
        },
        StartWeights::Model { name } => StartWeights::Model { name: shown(&name) },
    }
}

/// `recipe` as the core passes it on: every text cleaned and shortened, also the names and
/// the text values of the parameters of its blocks.
fn shown_recipe(recipe: Recipe) -> Recipe {
    let used = |used: &BlockUse| BlockUse {
        id: BlockId::new(shown(used.id.as_str())),
        params: used
            .params
            .iter()
            .map(|(name, value)| (shown(name), shown_value(value)))
            .collect(),
    };
    Recipe {
        graph: shown(&recipe.graph),
        data: shown(&recipe.data),
        loss: used(&recipe.loss),
        optimizer: used(&recipe.optimizer),
        schedule: used(&recipe.schedule),
        start: recipe.start.map(shown_start),
        ..recipe
    }
}

/// `report`, if it is that of a graph that can run; its first problem otherwise.
fn sound(mut report: CheckSummary) -> Result<CheckSummary, CoreError> {
    let first = report.problems.drain(..).next();
    first.map_or(Ok(report), |problem| {
        Err(CoreError::Worker(problem.failure))
    })
}

/// The answer of a caller that never cancels.
pub(crate) fn never() -> bool {
    false
}
