//! Helpers for the tests of the area Compare: a core that hands out runs made up by the
//! test (and leaves everything else to the fake core), runs as the core writes them, and a
//! window with the area opened on a project.

#![allow(dead_code)]

use crate::common::{
    self, FixedFolder, harness_with, open_project, project_folder, save_settings, scratch_folder,
    services_of,
};
use easylabs_api::{CommandSpec, DeviceInfo};
use easylabs_gui::areas::{CompareArea, KnownRunGraphs};
use easylabs_gui::{App, AreaView, Areas, Services};
use easylabs_ir::{
    BlockId, BlockUse, DeviceChoice, EngineInfo, Event, EventLog, Graph, JsonFile as _, ParamValue,
    Recipe, RunManifest, SCHEMA_VERSION, SafetyProfile,
};
use easylabs_workbench::{
    ActiveJob, AppSettings, BlockInfo, ChangedInput, Core, CoreFailure, DatasetAdded, DatasetInfo,
    DatasetPreview, EvaluationChoice, EvaluationInfo, FakeCore, GraphCheck, HoldOut, JobId,
    JobKind, JobTicket, NewProject, ProjectInfo, RunDetail, RunId, RunLog, RunRemoval, RunState,
    RunSummary, RunUse, SeedGroupId, SeedGroupInfo, TaskContext, TemplateInfo, TryOutRequest,
    VariantInfo, WbError,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

pub const DATA_SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
/// A window tall enough that the table shows every made-up run without scrolling.
pub const TALL: egui::Vec2 = egui::vec2(1400.0, 1600.0);

/// The bytes of each made-up run, as a deletion counts them.
pub const RUN_BYTES: u64 = 48 << 20;

pub const OTHER_SHA: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

/// The graph every made-up run is computed from.
pub fn graph() -> Graph {
    Graph::from_json(
        br#"{
          "schema_version": 1,
          "name": "tiny",
          "nodes": [
            { "id": "ids", "block": "std.input_ids", "params": { "vocab": 259 } },
            { "id": "emb", "block": "std.embedding", "inputs": { "x": { "node": "ids", "port": "out" } }, "params": { "width": 16 } },
            { "id": "head", "block": "std.head", "inputs": { "x": { "node": "emb", "port": "out" } } }
          ],
          "outputs": [ { "node": "head", "port": "out" } ]
        }"#,
    )
    .unwrap()
}

/// Another graph, with a wider embedding.
pub fn other_graph() -> Graph {
    let text = String::from_utf8(graph().to_json().unwrap())
        .unwrap()
        .replace("16", "32");
    Graph::from_json(text.as_bytes()).unwrap()
}

fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect::<BTreeMap<_, _>>(),
    }
}

/// A recipe of four steps with AdamW at learning rate `lr`.
pub fn recipe(seed: u64, lr: f64) -> Recipe {
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: "graphs/tiny.json".into(),
        data: "data/tiny.json".into(),
        loss: block_use("std.cross_entropy", &[]),
        optimizer: block_use("std.adamw", &[]),
        schedule: block_use("std.constant", &[("lr", ParamValue::Float(lr))]),
        steps: 4,
        batch: 8,
        seed,
        device: DeviceChoice::Cpu,
        checkpoint_every: 2,
        start: None,
        adapter: None,
        preference: None,
    }
}

/// A run as the core keeps it: its line in the list and everything about it.
#[derive(Debug, Clone)]
pub struct MadeRun {
    pub summary: RunSummary,
    pub detail: RunDetail,
    pub log: EventLog,
}

/// A finished run that went through `losses` with `recipe` and the test graph.
pub fn run(id: &str, recipe: Recipe, losses: &[f64]) -> MadeRun {
    run_with(id, recipe, losses, |_| {})
}

/// Like [`run`], with a change to the manifest.
pub fn run_with(
    id: &str,
    mut recipe: Recipe,
    losses: &[f64],
    edit: impl FnOnce(&mut RunManifest),
) -> MadeRun {
    recipe.steps = losses.len() as u64;
    let last = losses.len() as u64;
    let mut events = vec![Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: id.into(),
        step: 0,
        device: "cpu".into(),
        inputs_sha256: None,
    }];
    events.extend(losses.iter().enumerate().map(|(index, loss)| Event::Step {
        step: index as u64 + 1,
        loss: *loss,
        learning_rate: 0.01,
    }));
    events.push(Event::Checkpoint {
        step: last,
        file: format!("checkpoints/step-{last}.safetensors"),
        sha256: DATA_SHA.into(),
    });
    events.push(Event::Finished {
        step: last,
        loss: *losses.last().unwrap(),
    });
    let log = EventLog {
        events,
        torn_tail: false,
    };
    let mut manifest = RunManifest {
        schema_version: SCHEMA_VERSION,
        run_id: id.into(),
        created_utc: "2026-12-19T08:00:00Z".into(),
        recipe_sha256: recipe.fingerprint().unwrap(),
        graph_sha256: graph().fingerprint().unwrap(),
        dataset_sha256: DATA_SHA.into(),
        blocks: Vec::new(),
        engine: EngineInfo {
            name: "burn".into(),
            version: "0.22.1".into(),
        },
        device: "cpu".into(),
        profile: SafetyProfile::Learning,
        free_profile_confirmed: false,
        limits: SafetyProfile::Learning.limits(&FakeCore::HARDWARE),
        start: None,
        files: Vec::new(),
    };
    edit(&mut manifest);
    let run = RunId::new(id);
    MadeRun {
        summary: RunSummary {
            run: run.clone(),
            state: RunState::Finished,
            created_utc: Some(manifest.created_utc.clone()),
            graph: Some(recipe.graph.clone()),
            seed: Some(recipe.seed),
            last_step: log.last_step(),
            last_loss: losses.last().copied(),
            has_checkpoint: true,
            problem: None,
            resumable: false,
            place: None,
        },
        detail: RunDetail {
            run,
            manifest,
            recipe,
            log: said(&log),
        },
        log,
    }
}

/// What `log` says, without its events.
fn said(log: &EventLog) -> RunLog {
    let count =
        |wanted: fn(&Event) -> bool| log.events.iter().filter(|event| wanted(event)).count();
    RunLog {
        status: log.status(),
        segments: count(|event| matches!(event, Event::Started { .. })) as u64,
        events: log.events.len() as u64,
        last_step: log.last_step(),
        last_loss: log.events.iter().rev().find_map(|event| match event {
            Event::Step { loss, .. } => Some(*loss),
            _ => None,
        }),
        checkpoint_step: log.last_checkpoint().map(Event::step),
        torn_tail: log.torn_tail,
    }
}

/// Runs of one variant, one per seed from 1, each with three steps before its final loss.
pub fn variant(prefix: &str, lr: f64, finals: &[f64]) -> Vec<MadeRun> {
    finals
        .iter()
        .enumerate()
        .map(|(index, last)| {
            let seed = index as u64 + 1;
            run(
                &format!("{prefix}-{seed}"),
                recipe(seed, lr),
                &[4.0, 3.0, 2.5, *last],
            )
        })
        .collect()
}

/// A gate a call of the core waits at until the test opens it.
#[derive(Default)]
pub struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub fn wait(&self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        while !*open {
            open = self
                .changed
                .wait(open)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn open(&self) {
        *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }
}

/// A core that hands out the made-up runs and the graph file of the project the test sets;
/// everything else goes to a fake core.
pub struct RunsCore {
    pub inner: Arc<FakeCore>,
    blocks: Mutex<Vec<BlockInfo>>,
    runs: Mutex<Vec<MadeRun>>,
    project_graph: Mutex<Option<Graph>>,
    list_failure: Mutex<Option<CoreFailure>>,
    list_gate: Mutex<Option<Arc<Gate>>>,
    gate: Mutex<Option<Arc<Gate>>>,
    lost: Mutex<Vec<RunId>>,
    kept: Mutex<Vec<(RunId, CoreFailure)>>,
    changed: Mutex<Option<ChangedInput>>,
    computed: Mutex<Option<RunId>>,
    datasets: Mutex<Vec<DatasetInfo>>,
    groups: Mutex<Vec<SeedGroupInfo>>,
}

impl RunsCore {
    pub fn new(runs: Vec<MadeRun>) -> Self {
        Self {
            inner: common::fake_core(std::time::Duration::ZERO),
            blocks: Mutex::new(Vec::new()),
            runs: Mutex::new(runs),
            project_graph: Mutex::new(None),
            list_failure: Mutex::new(None),
            list_gate: Mutex::new(None),
            gate: Mutex::new(None),
            lost: Mutex::new(Vec::new()),
            kept: Mutex::new(Vec::new()),
            changed: Mutex::new(None),
            computed: Mutex::new(None),
            datasets: Mutex::new(Vec::new()),
            groups: Mutex::new(Vec::new()),
        }
    }

    /// The project has these blocks beside those of the fake core, which still decides whether
    /// reading them waits or fails.
    pub fn set_blocks(&self, blocks: Vec<BlockInfo>) {
        *self.blocks.lock().unwrap() = blocks;
    }

    /// The project has these datasets. The fake core still decides whether reading them
    /// waits or fails.
    pub fn set_datasets(&self, datasets: Vec<DatasetInfo>) {
        *self.datasets.lock().unwrap() = datasets;
    }

    /// The core offers groups of seeds, and the project has these. The fake core still
    /// decides whether reading them waits or fails.
    pub fn set_groups(&self, groups: Vec<SeedGroupInfo>) {
        self.inner
            .fake_seed_groups(|known| known.groups = Some(Vec::new()));
        *self.groups.lock().unwrap() = groups;
    }

    /// The graph file of the project reads as `graph`.
    pub fn set_project_graph(&self, graph: Graph) {
        *self.project_graph.lock().unwrap() = Some(graph);
    }

    /// Listing the runs fails with `failure`.
    pub fn fail_list(&self, failure: Option<CoreFailure>) {
        *self.list_failure.lock().unwrap() = failure;
    }

    /// Puts `made` in the place of the run of the same name, as when it went on.
    pub fn replace(&self, made: MadeRun) {
        let mut runs = self.runs.lock().unwrap();
        let known = runs
            .iter_mut()
            .find(|known| known.summary.run == made.summary.run)
            .expect("the run to replace");
        *known = made;
    }

    /// Lists `made` as well, as when it was trained meanwhile.
    pub fn add(&self, made: MadeRun) {
        self.runs.lock().unwrap().push(made);
    }

    /// A job computes `run` from now on; with none, no job computes any more. What the list says of
    /// the run stays as it is.
    pub fn compute(&self, run: Option<&str>) {
        *self.computed.lock().unwrap() = run.map(RunId::new);
    }

    /// The project does not have `changed` any more as it was for its runs.
    pub fn set_changed(&self, changed: ChangedInput) {
        *self.changed.lock().unwrap() = Some(changed);
    }

    /// Listing the runs for a task waits at `gate`.
    pub fn hold_list(&self, gate: Arc<Gate>) {
        *self.list_gate.lock().unwrap() = Some(gate);
    }

    /// The list still names `run`, but nothing of it can be read.
    pub fn lose(&self, run: &str) {
        self.lost.lock().unwrap().push(RunId::new(run));
    }

    /// The run `run` cannot be deleted because of `failure`; with none it can again.
    pub fn keep(&self, run: &str, failure: Option<CoreFailure>) {
        let run = RunId::new(run);
        let mut kept = self.kept.lock().unwrap();
        kept.retain(|(known, _)| *known != run);
        kept.extend(failure.map(|failure| (run, failure)));
    }

    /// The names of the runs that are there, in their order.
    pub fn left(&self) -> Vec<String> {
        let runs = self.runs.lock().unwrap();
        runs.iter()
            .map(|made| made.summary.run.as_str().to_owned())
            .collect()
    }

    /// Whether `run` can be deleted, or why it cannot.
    fn can_go(&self, run: &RunId) -> Result<(), CoreFailure> {
        let kept = self.kept.lock().unwrap();
        if let Some((_, failure)) = kept.iter().find(|(known, _)| known == run) {
            return Err(failure.clone());
        }
        let runs = self.runs.lock().unwrap();
        let is_there = runs.iter().any(|made| made.summary.run == *run);
        is_there
            .then_some(())
            .ok_or_else(|| CoreFailure::other("EL-CORE-006", format!("no run {run}")))
    }

    /// Every detail of a run waits at `gate`.
    pub fn hold_details(&self, gate: Arc<Gate>) {
        *self.gate.lock().unwrap() = Some(gate);
    }
}

impl Core for RunsCore {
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
        let mut all = self.inner.blocks(project, task)?;
        all.extend(self.blocks.lock().unwrap().iter().cloned());
        Ok(all)
    }

    fn load_recipe(&self, project: &ProjectInfo, path: &str) -> Result<Recipe, CoreFailure> {
        self.inner.load_recipe(project, path)
    }

    fn load_graph(&self, project: &ProjectInfo, path: &str) -> Result<Graph, CoreFailure> {
        match self.project_graph.lock().unwrap().clone() {
            Some(graph) => Ok(graph),
            None => self.inner.load_graph(project, path),
        }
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
        let mut all = self.inner.datasets(project, task)?;
        all.extend(self.datasets.lock().unwrap().iter().cloned());
        Ok(all)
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

    fn runs(&self, _project: &ProjectInfo) -> Result<Vec<RunSummary>, CoreFailure> {
        if let Some(failure) = self.list_failure.lock().unwrap().clone() {
            return Err(failure);
        }
        Ok(self
            .runs
            .lock()
            .unwrap()
            .iter()
            .map(|made| made.summary.clone())
            .collect())
    }

    fn runs_for(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<RunSummary>, CoreFailure> {
        let gate = self.list_gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.wait();
        }
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        self.runs(project)
    }

    fn run_detail(&self, _project: &ProjectInfo, run: &RunId) -> Result<RunDetail, CoreFailure> {
        let gate = self.gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.wait();
        }
        if self.lost.lock().unwrap().contains(run) {
            let message = format!("the files of {run} are damaged");
            return Err(CoreFailure::other("EL-WB-101", message));
        }
        self.runs
            .lock()
            .unwrap()
            .iter()
            .find(|made| made.summary.run == *run)
            .map(|made| made.detail.clone())
            .ok_or_else(|| CoreFailure::other("EL-WB-101", format!("no run {run}")))
    }

    fn run_events(
        &self,
        _project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
        visit: &mut dyn FnMut(&Event),
    ) -> Result<RunLog, CoreFailure> {
        let log = self
            .runs
            .lock()
            .unwrap()
            .iter()
            .find(|made| made.summary.run == *run)
            .map(|made| made.log.clone())
            .ok_or_else(|| CoreFailure::other("EL-WB-101", format!("no run {run}")))?;
        for event in &log.events {
            if task.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            visit(event);
        }
        Ok(said(&log))
    }

    fn run_use(
        &self,
        project: &ProjectInfo,
        runs: &[RunId],
        task: &TaskContext,
    ) -> Result<RunUse, CoreFailure> {
        // The fake core does not know these runs, but decides whether the answer waits or fails.
        self.inner.run_use(project, &[], task)?;
        runs.iter().try_for_each(|run| self.can_go(run))?;
        Ok(RunUse {
            bytes: RUN_BYTES * runs.len() as u64,
            ..RunUse::default()
        })
    }

    fn remove_run(
        &self,
        _project: &ProjectInfo,
        run: &RunId,
        _task: &TaskContext,
    ) -> Result<RunRemoval, CoreFailure> {
        self.can_go(run)?;
        let mut runs = self.runs.lock().unwrap();
        runs.retain(|made| made.summary.run != *run);
        Ok(RunRemoval {
            bytes: RUN_BYTES,
            left: Vec::new(),
        })
    }

    fn changed_since_run(
        &self,
        _project: &ProjectInfo,
        _run: &RunId,
        _task: &TaskContext,
    ) -> Result<Option<ChangedInput>, CoreFailure> {
        Ok(*self.changed.lock().unwrap())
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

    fn active_jobs(&self) -> Vec<ActiveJob> {
        let computed = self.computed.lock().unwrap().clone();
        let mut jobs = self.inner.active_jobs();
        jobs.extend(computed.map(|run| ActiveJob {
            job: JobId(u64::MAX),
            run,
            kind: JobKind::Run,
            machine: None,
        }));
        jobs
    }

    fn seed_groups(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<SeedGroupId>, CoreFailure> {
        let mut names = self.inner.seed_groups(project, task)?;
        let groups = self.groups.lock().unwrap();
        names.extend(groups.iter().map(|group| group.group.clone()));
        Ok(names)
    }

    fn seed_group(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        let groups = self.groups.lock().unwrap().clone();
        match groups.into_iter().find(|known| known.group == *group) {
            Some(known) => Ok(known),
            None => self.inner.seed_group(project, group, task),
        }
    }

    fn evaluate_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        choice: &EvaluationChoice,
        task: &TaskContext,
    ) -> Result<EvaluationInfo, CoreFailure> {
        self.inner.evaluate_run(project, run, choice, task)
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

    /// The commands the program really has, so that a line the window shows is one the
    /// command line takes.
    fn commands(&self) -> Vec<CommandSpec> {
        easylabs_core::command_specs()
    }
}

/// What a test sets up.
pub struct Setup {
    pub runs: Vec<MadeRun>,
    /// Whether the area gets the graph of each run from its source of run graphs.
    pub graphs_known: bool,
    pub settings: Box<dyn FnOnce(&mut AppSettings)>,
    pub area: Box<dyn FnOnce(CompareArea) -> CompareArea>,
    pub core: Box<dyn FnOnce(&RunsCore)>,
    /// What the window reaches outside itself, for example the zone it shows times in.
    pub services: Box<dyn FnOnce(Services) -> Services>,
    /// The folder of the project; `None` for the folder of the scratch folder.
    pub folder: Option<std::path::PathBuf>,
    /// Whether the area chooses the newest runs itself, as the program does; else nothing is
    /// chosen and the test ticks the runs it is about.
    pub first_choice: bool,
    /// What stands in for the area Train.
    pub train: Option<Box<dyn AreaView>>,
}

impl Setup {
    pub fn new(runs: Vec<MadeRun>) -> Self {
        Self {
            runs,
            graphs_known: true,
            settings: Box::new(|_| {}),
            area: Box::new(|area| area),
            core: Box::new(|_| {}),
            services: Box::new(|services| services),
            folder: None,
            first_choice: false,
            train: None,
        }
    }
}

/// The window with the project open and the area Compare in front, after its runs were
/// listed.
pub fn open(test: &str, setup: Setup) -> (Harness<'static, App>, Arc<RunsCore>) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, setup.settings);
    let core = Arc::new(RunsCore::new(setup.runs.clone()));
    let folder = setup
        .folder
        .clone()
        .unwrap_or_else(|| project_folder(&scratch));
    common::create_project_in(&core.inner, &folder);
    (setup.core)(&core);
    let graphs = Arc::new(KnownRunGraphs::new());
    if setup.graphs_known {
        for made in &setup.runs {
            graphs.insert(made.summary.run.clone(), graph());
        }
    }
    let mut area = CompareArea::with_graphs(graphs);
    if !setup.first_choice {
        area = area.with_empty_choice();
    }
    let area = (setup.area)(area);
    let services = services_of(Arc::clone(&core) as Arc<dyn Core>, &scratch)
        .with_files(Arc::new(FixedFolder(folder)));
    let services = (setup.services)(services);
    let mut areas = Areas::standard().with(Box::new(area));
    if let Some(train) = setup.train {
        areas = areas.with(train);
    }
    let mut harness = harness_with(services, areas, TALL);
    open_project(&mut harness);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num5);
    wait(&mut harness);
    (harness, core)
}

/// Goes down the table of the runs until the row of `run` is drawn: only the rows in and near
/// the view are, and in a small window the first one can stand below it.
#[track_caller]
fn scroll_to_row(harness: &mut Harness<'_, App>, run: &str) {
    for _ in 0..100 {
        if harness
            .query_by_role_and_label(Role::CheckBox, run)
            .is_some()
        {
            return;
        }
        let table = harness.query_all_by_role(Role::Table).next();
        let table = table.expect("the area shows the table of the runs");
        // The last row that is drawn, or else the last sort button, right above the first row.
        let last = table.query_all_by_role(Role::CheckBox).next_back();
        let last = last.or_else(|| table.query_all_by_role(Role::Button).next_back());
        last.expect("the table has sort buttons").scroll_to_me();
        harness.run();
    }
    panic!("the table has no row of the run “{run}”");
}

/// Clicks the check box of `run` and waits until the work it started has ended.
#[track_caller]
pub fn choose(harness: &mut Harness<'_, App>, run: &str) {
    scroll_to_row(harness, run);
    // The click lands where the box is drawn: bring it into view first.
    harness
        .get_by_role_and_label(Role::CheckBox, run)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::CheckBox, run).click();
    wait(harness);
}

/// Opens the menu "…" above the table of runs, which holds the way into the evaluation,
/// copying the chosen rows and reading the runs again.
#[track_caller]
pub fn open_more(harness: &mut Harness<'_, App>) {
    harness
        .get_by_role_and_label(Role::Button, "More for the runs")
        .click();
    wait(harness);
}

/// Opens how sure the result is, with the statistics and key figures, where that is not open
/// already. Only for two runs or more: a single run has no statistics to look for.
#[track_caller]
pub fn open_details(harness: &mut Harness<'_, App>) {
    if shows(harness, "What the statistics say") {
        return;
    }
    let details = "How sure is this? Statistics and key figures";
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, details)
        .scroll_to_me();
    harness.run();
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, details)
        .click();
    wait(harness);
}

/// Whether some node of the window has a name that contains `text`.
pub fn shows(harness: &Harness<'_, App>, text: &str) -> bool {
    harness.query_all_by_label_contains(text).next().is_some()
}

/// Every text in the window, for the message of a test that fails: the names of the controls and
/// what the plain texts say.
pub fn labels(harness: &Harness<'_, App>) -> Vec<String> {
    let nodes = harness.root().children_recursive();
    nodes
        .map(|node| node.accesskit_node())
        // A plain text stands there once more in a part for each of its lines.
        .filter(|node| node.role() != Role::TextRun)
        .filter_map(|node| node.label().or_else(|| node.value()))
        .collect()
}

/// Every text of the window that names the run of the minute `minute` ("23 Dec, 01:51") without
/// its seconds, also where only a screen reader hears it.
pub fn without_seconds(harness: &Harness<'_, App>, minute: &str) -> Vec<String> {
    let short = |text: &String| {
        let mut after = text.split(minute).skip(1);
        after.any(|rest| !rest.starts_with(':'))
    };
    let nodes = harness.root().children_recursive();
    nodes
        .map(|node| node.accesskit_node())
        // A plain text stands there once more in a part for each of its lines.
        .filter(|node| node.role() != Role::TextRun)
        .flat_map(|node| [node.label(), node.value(), node.description()])
        .flatten()
        .filter(short)
        .collect()
}

/// Steps frames until no background work is under way, then until the window is at rest.
///
/// When a comparison arrives, many controls appear at once; egui styles each of them in
/// the frame after it first appears and sizes each table in its first frames, so coming to
/// rest can take more frames than one `Harness::run` allows. Giving up after
/// [`common::PATIENCE`] only keeps a broken test from hanging.
#[track_caller]
pub fn wait(harness: &mut Harness<'_, App>) {
    // A click is handled while the frame is drawn; the area starts the work it asks for
    // in the update of the next frame.
    harness.step();
    let started = std::time::Instant::now();
    loop {
        harness.step();
        if !harness.state().is_busy() {
            // A task may have ended between two frames, its result not yet taken, and
            // taking it may start the next task: come to rest, then look again.
            let mut rested = false;
            for _ in 0..8 {
                if harness.try_run().is_ok() {
                    rested = true;
                    break;
                }
            }
            assert!(rested, "the window does not come to rest");
            if !harness.state().is_busy() {
                return;
            }
        }
        assert!(
            started.elapsed() < common::PATIENCE,
            "gave up waiting for the background work"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Waits as [`wait`] does until some node has a name that contains `text`; fails after
/// [`common::PATIENCE`].
#[track_caller]
pub fn wait_for(harness: &mut Harness<'_, App>, text: &str) {
    let started = std::time::Instant::now();
    loop {
        wait(harness);
        if shows(harness, text) {
            return;
        }
        assert!(
            started.elapsed() < common::PATIENCE,
            "gave up waiting for {text:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
