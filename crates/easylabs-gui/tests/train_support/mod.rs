//! What the tests of the area Train share: a source of runs whose jobs the test drives
//! message by message, a project in a chosen safety profile, and a window that shows the
//! area with a clock the test sets.

#![allow(dead_code)]

use crate::common::{self, WIDE, press};
use easylabs_api::DeviceInfo;
use easylabs_components::LibraryCatalog;
use easylabs_gui::areas::{
    FreeConsent, RunEntry, RunPhase, RunRecord, TrainAbilities, TrainArea, TrainSource,
};
use easylabs_gui::{App, AreaView, Areas, Services};
use easylabs_i18n::Language;
use easylabs_ir::{
    BlockId, BlockUse, DeviceChoice, Event, EventLog, JsonFile, ParamValue, Recipe, SCHEMA_VERSION,
    SafetyProfile,
};
use easylabs_workbench::{
    AgreedStart, BlockInfo, Clock, Core, CoreFailure, Difficulty, FakeCore, FakeCoreBuilder,
    FakeMachines, GraphBase, JobEnd, JobFeed, JobId, JobMessage, JobSender, JobTicket, LeftThere,
    LocalizedText, MachineConnection, MachineFacts, MachineInfo, ManualClock, NewProject,
    ProjectInfo, RunId, RunPlace, SentFile, TaskContext, TemplateInfo, WbError,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The recipe file of the test project.
pub const RECIPE_FILE: &str = "recipes/train.json";

/// The recipe of the test project: `steps` steps with a learning rate of 0.01, which its
/// schedule states.
pub fn recipe(steps: u64) -> Recipe {
    let use_of = |id: &str| BlockUse {
        id: BlockId::new(id),
        params: BTreeMap::new(),
    };
    let mut schedule = use_of("std.constant");
    schedule
        .params
        .insert("lr".to_owned(), ParamValue::Float(0.01));
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: "graphs/main.json".to_owned(),
        data: "data/tiny.json".to_owned(),
        loss: use_of("std.cross_entropy"),
        optimizer: use_of("std.sgd"),
        schedule,
        steps,
        batch: 4,
        seed: 1,
        device: DeviceChoice::Cpu,
        checkpoint_every: 10,
        start: None,
        adapter: None,
        preference: None,
    }
}

/// What the area asked of the source.
#[derive(Debug, Default)]
pub struct Calls {
    /// Every start, with the consent it came with.
    pub starts: Vec<(Recipe, Option<FreeConsent>)>,
    /// Every resume, with the consent it came with.
    pub resumes: Vec<(RunId, Option<FreeConsent>)>,
    /// Every job asked to stop.
    pub cancels: Vec<JobId>,
    /// The machine of every start on another machine; the start itself is in `starts`.
    pub machines: Vec<String>,
    /// What every start on another machine was agreed to.
    pub agreed: Vec<AgreedStart>,
    /// Every run connected to again.
    pub reconnects: Vec<RunId>,
    /// Those of them whose machine the user confirmed to be the one they were sent to.
    pub same_machine: Vec<RunId>,
    /// Every run given up on its machine.
    pub given_up: Vec<RunId>,
    /// Every job let go of.
    pub leaves: Vec<JobId>,
    /// Every log of a run that was read to its end.
    pub logs_read: Vec<RunId>,
    /// How often the list of runs was read to its end, also if only some of its runs were.
    pub lists_read: usize,
    /// The runs of the lists of which only some runs were read.
    pub runs_read: Vec<RunId>,
    /// How often the area asked for the marks of the runs, also right before it read a list.
    pub looks: usize,
}

/// A source of runs for tests: the project, devices and list come from a `FakeCore`;
/// every job is a channel whose messages the test sends.
pub struct TestSource {
    pub core: Arc<FakeCore>,
    abilities: TrainAbilities,
    /// The recipe files of the project, as they are on disk.
    pub recipes: Mutex<BTreeMap<String, Recipe>>,
    /// How many saves of a recipe may still go on; `None` for all of them.
    pub save_permits: Mutex<Option<usize>>,
    /// How often a recipe file was read.
    pub recipe_reads: AtomicUsize,
    /// The failure every save of a recipe ends with, if a test sets one.
    pub save_failure: Mutex<Option<CoreFailure>>,
    /// The failure every start and every continue of a run ends with, if a test sets one.
    pub start_failure: Mutex<Option<CoreFailure>>,
    extra: Mutex<Vec<(RunEntry, KeptRun)>>,
    jobs: Mutex<Vec<(RunId, Option<JobSender>)>>,
    /// Whether a cancel is answered at once with `Cancelled` and the end of the job.
    pub answer_cancel: bool,
    /// Whether a start waits, as a core that takes its time, until the test lets it go.
    hold_starts: AtomicBool,
    /// Whether the log of a run is read only once the test lets it go, as it was when somebody
    /// asked for it.
    hold_logs: AtomicBool,
    /// Whether the log of no run can be read.
    unreadable_logs: bool,
    /// The name of the runs that are started, instead of "run-1", "run-2", …
    started_name: Option<String>,
    /// Whether the list of runs and the recipe files are read only once the test lets them go.
    hold_reads: AtomicBool,
    /// Whether the recipe files are read only once the test lets them go.
    hold_recipes: AtomicBool,
    /// Whether the list of runs is read only once the test lets it go.
    hold_runs: AtomicBool,
    /// Whether the list of runs is read only once the test lets it go, as it was when somebody
    /// asked for it.
    hold_lists: AtomicBool,
    /// Whether the machines have other connections now than when their runs were sent there.
    moved: AtomicBool,
    /// What the area asked.
    pub calls: Mutex<Calls>,
}

/// The log of a run of the source.
#[derive(Debug, Clone)]
struct KeptRun {
    log: EventLog,
    total_steps: Option<u64>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits as long as the test holds what `held` stands for.
fn wait_while(held: &AtomicBool) {
    let since = Instant::now();
    while held.load(Ordering::SeqCst) && since.elapsed() < common::PATIENCE {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// How a read ends that was asked to stop: with nothing, as in the core.
fn unless_stopped(task: &TaskContext) -> Result<(), CoreFailure> {
    if task.is_cancelled() {
        return Err(WbError::Cancelled.into());
    }
    Ok(())
}

impl TestSource {
    /// A source that can do everything the trait asks for.
    pub fn new(core: Arc<FakeCore>, recipe: Recipe) -> Self {
        Self {
            core,
            abilities: TrainAbilities {
                read_recipes: true,
                all_phases: true,
                resume_with_consent: true,
            },
            recipes: Mutex::new(BTreeMap::from([(RECIPE_FILE.to_owned(), recipe)])),
            save_permits: Mutex::new(None),
            recipe_reads: AtomicUsize::new(0),
            save_failure: Mutex::new(None),
            start_failure: Mutex::new(None),
            extra: Mutex::new(Vec::new()),
            jobs: Mutex::new(Vec::new()),
            answer_cancel: true,
            hold_starts: AtomicBool::new(false),
            hold_logs: AtomicBool::new(false),
            unreadable_logs: false,
            started_name: None,
            hold_reads: AtomicBool::new(false),
            hold_recipes: AtomicBool::new(false),
            hold_runs: AtomicBool::new(false),
            hold_lists: AtomicBool::new(false),
            moved: AtomicBool::new(false),
            calls: Mutex::new(Calls::default()),
        }
    }

    /// The same source, but the log of no run can be read.
    pub fn with_unreadable_logs(mut self) -> Self {
        self.unreadable_logs = true;
        self
    }

    /// The same source, naming the runs it starts `name`.
    pub fn naming_runs(mut self, name: &str) -> Self {
        self.started_name = Some(name.to_owned());
        self
    }

    /// The same source, but every start waits until [`TestSource::let_starts_go`].
    pub fn holding_starts(self) -> Self {
        self.hold_starts.store(true, Ordering::SeqCst);
        self
    }

    /// Gives the machines other connections than those their runs were sent over.
    pub fn move_machines(&self) {
        self.moved.store(true, Ordering::SeqCst);
    }

    /// Lets the starts that wait, and every later one, go on.
    pub fn let_starts_go(&self) {
        self.hold_starts.store(false, Ordering::SeqCst);
    }

    /// Lets every log wait, as a long one does, until [`TestSource::let_logs_go`].
    pub fn hold_logs(&self) {
        self.hold_logs.store(true, Ordering::SeqCst);
    }

    /// Lets the logs that wait, and every later one, go on.
    pub fn let_logs_go(&self) {
        self.hold_logs.store(false, Ordering::SeqCst);
    }

    /// Lets every read of the list of runs and of a recipe wait until [`TestSource::let_reads_go`].
    pub fn hold_reads(&self) {
        self.hold_reads.store(true, Ordering::SeqCst);
    }

    /// Lets the reads that wait, and every later one, go on.
    pub fn let_reads_go(&self) {
        self.hold_reads.store(false, Ordering::SeqCst);
    }

    /// Lets every read of a recipe wait until [`TestSource::let_recipes_go`].
    pub fn hold_recipes(&self) {
        self.hold_recipes.store(true, Ordering::SeqCst);
    }

    /// Lets the recipes that wait, and every later one, go on.
    pub fn let_recipes_go(&self) {
        self.hold_recipes.store(false, Ordering::SeqCst);
    }

    /// Lets the list of runs wait, as that of a large project does, until
    /// [`TestSource::let_runs_go`].
    pub fn hold_runs(&self) {
        self.hold_runs.store(true, Ordering::SeqCst);
    }

    /// Lets the list of runs that waits, and every later one, go on.
    pub fn let_runs_go(&self) {
        self.hold_runs.store(false, Ordering::SeqCst);
    }

    /// Lets every list of runs wait, as one of many runs does, until
    /// [`TestSource::let_lists_go`].
    pub fn hold_lists(&self) {
        self.hold_lists.store(true, Ordering::SeqCst);
    }

    /// Lets the lists that wait, and every later one, go on.
    pub fn let_lists_go(&self) {
        self.hold_lists.store(false, Ordering::SeqCst);
    }

    /// Waits until a save of a recipe may go on.
    fn await_save_permit(&self) {
        let since = Instant::now();
        while since.elapsed() < common::PATIENCE {
            match &mut *lock(&self.save_permits) {
                None => return,
                Some(0) => {}
                Some(left) => {
                    *left -= 1;
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The same source with other abilities.
    pub fn with_abilities(mut self, abilities: TrainAbilities) -> Self {
        self.abilities = abilities;
        self
    }

    /// Adds a run the list shows, with its log.
    pub fn with_run(self, entry: RunEntry, log: EventLog, total_steps: Option<u64>) -> Self {
        self.made_elsewhere(entry, log, total_steps);
        self
    }

    /// Another program, such as the command line, made this run. The window is not told.
    pub fn made_elsewhere(&self, entry: RunEntry, log: EventLog, total_steps: Option<u64>) {
        lock(&self.extra).push((entry, KeptRun { log, total_steps }));
    }

    /// Another program went on with `run`, and this happened. The window is not told.
    pub fn went_on_elsewhere(&self, run: &str, messages: &[JobMessage]) {
        for message in messages {
            self.note(&RunId::new(run), message);
        }
    }

    /// Another program deleted `run`. The window is not told.
    pub fn deleted_elsewhere(&self, run: &str) {
        lock(&self.extra).retain(|(entry, _)| entry.run.as_str() != run);
    }

    /// Another program deleted the checkpoint of `run` after `step` steps to free its space. The
    /// window is not told, and the list says nothing else of the run.
    pub fn freed_elsewhere(&self, run: &str, step: u64) {
        for (entry, kept) in lock(&self.extra).iter_mut() {
            if entry.run.as_str() == run {
                kept.log.events.retain(
                    |event| !matches!(event, Event::Checkpoint { step: at, .. } if *at == step),
                );
            }
        }
    }

    /// The runs, or only those `among` them, as they are when somebody asks.
    fn list(
        &self,
        among: Option<&BTreeSet<RunId>>,
        task: &TaskContext,
    ) -> Result<Vec<RunEntry>, CoreFailure> {
        wait_while(&self.hold_reads);
        wait_while(&self.hold_runs);
        let listed: Vec<RunEntry> = lock(&self.extra)
            .iter()
            .map(|(entry, _)| entry.clone())
            .filter(|entry| among.is_none_or(|among| among.contains(&entry.run)))
            .collect();
        wait_while(&self.hold_lists);
        unless_stopped(task)?;
        let mut calls = lock(&self.calls);
        calls.lists_read += 1;
        if among.is_some() {
            let read = listed.iter().map(|entry| entry.run.clone());
            calls.runs_read.extend(read);
        }
        Ok(listed)
    }

    /// Sends `message` through job number `index` (counting from 0 in the order started),
    /// and notes in the list of runs what it says, as a core writes its log.
    pub fn send(&self, index: usize, message: JobMessage) {
        let (run, sender) = {
            let jobs = lock(&self.jobs);
            let (run, sender) = &jobs[index];
            (run.clone(), sender.clone().expect("the job is still there"))
        };
        self.note(&run, &message);
        assert!(sender.send(message), "the area still reads the job");
    }

    /// Notes `message` of `run` in its log and its line of the list.
    fn note(&self, run: &RunId, message: &JobMessage) {
        let mut extra = lock(&self.extra);
        let Some((entry, record)) = extra.iter_mut().find(|(entry, _)| entry.run == *run) else {
            return;
        };
        let JobMessage::Event(event) = message else {
            return;
        };
        record.log.events.push(event.clone());
        entry.last_step = Some(event.step());
        entry.resumable = !matches!(event, Event::Finished { .. });
        match event {
            Event::Step { loss, .. } => entry.last_loss = Some(*loss),
            Event::Checkpoint { .. } => entry.has_checkpoint = true,
            Event::Finished { .. } => {
                entry.phase = RunPhase::Finished;
                if let Some(place) = &mut entry.place {
                    place.left = LeftThere::Nothing;
                }
            }
            Event::Failed { .. } => entry.phase = RunPhase::Failed,
            Event::Cancelled { .. } => entry.phase = RunPhase::Cancelled,
            Event::Started { .. } => entry.phase = RunPhase::Interrupted,
            Event::Parameters { .. } | Event::Measures { .. } | Event::File { .. } => {}
        }
    }

    /// Lets job `index` go without a final message, as a crashed worker does.
    pub fn crash(&self, index: usize) {
        lock(&self.jobs)[index].1 = None;
    }

    /// How many jobs were started (new or resumed).
    pub fn jobs(&self) -> usize {
        lock(&self.jobs).len()
    }

    /// Changes what the list knows of `run`.
    fn change(&self, run: &RunId, change: impl FnOnce(&mut RunEntry)) {
        if let Some((entry, _)) = lock(&self.extra)
            .iter_mut()
            .find(|(entry, _)| entry.run == *run)
        {
            change(entry);
        }
    }

    /// Ends job `index`, whose run goes on on its machine, with `message`.
    pub fn goes_on(&self, index: usize, message: &str) {
        self.goes_on_because(index, message, None);
    }

    /// The same, with the code of what lies behind it.
    pub fn goes_on_because(&self, index: usize, message: &str, cause: Option<&str>) {
        let run = lock(&self.jobs)[index].0.clone();
        self.change(&run, |entry| {
            entry.resumable = false;
            if let Some(place) = &mut entry.place {
                place.left = LeftThere::Run;
            }
        });
        let failure =
            CoreFailure::other("EL-CORE-181", message).with_cause(cause.map(str::to_owned));
        self.send(index, JobMessage::Ended(JobEnd::Failed(failure)));
    }

    /// The last step the list knows of the run of job `index`.
    fn last_step(&self, index: usize) -> u64 {
        let run = lock(&self.jobs)[index].0.clone();
        lock(&self.extra)
            .iter()
            .find(|(entry, _)| entry.run == run)
            .and_then(|(entry, _)| entry.last_step)
            .unwrap_or(0)
    }

    fn ticket(&self, run: RunId, total_steps: Option<u64>) -> JobTicket {
        {
            let mut extra = lock(&self.extra);
            if !extra.iter().any(|(entry, _)| entry.run == run) {
                extra.push((
                    RunEntry {
                        run: run.clone(),
                        phase: RunPhase::Interrupted,
                        last_step: None,
                        last_loss: None,
                        has_checkpoint: false,
                        problem: None,
                        resumable: true,
                        place: None,
                    },
                    KeptRun {
                        log: EventLog {
                            events: Vec::new(),
                            torn_tail: false,
                        },
                        total_steps,
                    },
                ));
            }
        }
        let (sender, feed) = JobFeed::channel();
        let mut jobs = lock(&self.jobs);
        jobs.push((run.clone(), Some(sender)));
        JobTicket {
            job: JobId(jobs.len() as u64),
            run,
            feed,
        }
    }

    fn refuse_unconfirmed(
        project: &ProjectInfo,
        free: Option<&FreeConsent>,
    ) -> Result<(), CoreFailure> {
        let free_profile = project.profile.profile() == Some(SafetyProfile::Free);
        if free_profile && free.is_none() {
            return Err(WbError::FreeProfileNotConfirmed.into());
        }
        Ok(())
    }
}

impl TrainSource for TestSource {
    fn abilities(&self) -> TrainAbilities {
        self.abilities
    }

    fn load_recipe(&self, _project: &ProjectInfo, path: &str) -> Result<Recipe, CoreFailure> {
        self.recipe_reads.fetch_add(1, Ordering::SeqCst);
        wait_while(&self.hold_reads);
        wait_while(&self.hold_recipes);
        lock(&self.recipes).get(path).cloned().ok_or_else(|| {
            WbError::NotFound {
                what: "recipe",
                name: path.to_owned(),
            }
            .into()
        })
    }

    fn devices(&self, task: &TaskContext) -> Result<Vec<DeviceInfo>, CoreFailure> {
        self.core.devices(task)
    }

    fn runs(
        &self,
        _project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<RunEntry>, CoreFailure> {
        self.list(None, task)
    }

    fn runs_among(
        &self,
        _project: &ProjectInfo,
        among: &BTreeSet<RunId>,
        task: &TaskContext,
    ) -> Result<Vec<RunEntry>, CoreFailure> {
        self.list(Some(among), task)
    }

    /// What the list and the log say of a run stands for its files.
    fn run_marks(&self, _project: &ProjectInfo) -> Result<BTreeMap<RunId, String>, CoreFailure> {
        lock(&self.calls).looks += 1;
        let runs = lock(&self.extra);
        let marks = runs.iter().map(|(entry, kept)| {
            let mark = format!("{entry:?} {}", kept.log.events.len());
            (entry.run.clone(), mark)
        });
        Ok(marks.collect())
    }

    fn run_log(
        &self,
        _project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
        visit: &mut dyn FnMut(&Event),
    ) -> Result<RunRecord, CoreFailure> {
        let kept = lock(&self.extra)
            .iter()
            .find(|(entry, _)| entry.run == *run)
            .map(|(_, record)| record.clone())
            .ok_or_else(|| {
                CoreFailure::from(WbError::NotFound {
                    what: "run",
                    name: run.to_string(),
                })
            })?;
        wait_while(&self.hold_logs);
        unless_stopped(task)?;
        if self.unreadable_logs {
            return Err(CoreFailure::other("EL-IR-231", "line 7 is no event"));
        }
        for event in &kept.log.events {
            visit(event);
        }
        lock(&self.calls).logs_read.push(run.clone());
        Ok(RunRecord {
            torn_tail: kept.log.torn_tail,
            total_steps: kept.total_steps,
        })
    }

    fn start_run(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        free: Option<&FreeConsent>,
    ) -> Result<JobTicket, CoreFailure> {
        lock(&self.calls)
            .starts
            .push((recipe.clone(), free.cloned()));
        Self::refuse_unconfirmed(project, free)?;
        if let Some(failure) = lock(&self.start_failure).clone() {
            return Err(failure);
        }
        wait_while(&self.hold_starts);
        let name = self
            .started_name
            .clone()
            .unwrap_or_else(|| format!("run-{}", self.jobs() + 1));
        Ok(self.ticket(RunId::new(name), Some(recipe.steps)))
    }

    fn resume_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        free: Option<&FreeConsent>,
    ) -> Result<JobTicket, CoreFailure> {
        lock(&self.calls).resumes.push((run.clone(), free.cloned()));
        Self::refuse_unconfirmed(project, free)?;
        if let Some(failure) = lock(&self.start_failure).clone() {
            return Err(failure);
        }
        Ok(self.ticket(run.clone(), None))
    }

    fn cancel_job(&self, job: JobId) -> Result<(), CoreFailure> {
        lock(&self.calls).cancels.push(job);
        if self.answer_cancel {
            let index = (job.0 - 1) as usize;
            let alive = lock(&self.jobs)[index].1.is_some();
            if alive {
                let step = self.last_step(index);
                self.send(index, JobMessage::Event(Event::Cancelled { step }));
                self.send(index, JobMessage::Ended(JobEnd::Cancelled));
            }
        }
        Ok(())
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
        let machine = agreed.machine.as_str();
        {
            let mut calls = lock(&self.calls);
            calls.machines.push(machine.to_owned());
            calls.agreed.push(agreed.clone());
        }
        let ticket = self.start_run(project, recipe, free)?;
        self.change(&ticket.run, |entry| {
            entry.place = Some(RunPlace {
                machine: Some(machine.to_owned()),
                left: LeftThere::Run,
            });
        });
        Ok(ticket)
    }

    fn reconnect_run(
        &self,
        _project: &ProjectInfo,
        run: &RunId,
        same_machine: bool,
    ) -> Result<JobTicket, CoreFailure> {
        if self.moved.load(Ordering::SeqCst) && !same_machine {
            let message = "the run was sent there over another connection";
            return Err(CoreFailure::other("EL-CORE-185", message));
        }
        {
            let mut calls = lock(&self.calls);
            calls.reconnects.push(run.clone());
            if same_machine {
                calls.same_machine.push(run.clone());
            }
        }
        Ok(self.ticket(run.clone(), None))
    }

    fn give_up_run(&self, _project: &ProjectInfo, run: &RunId) -> Result<String, CoreFailure> {
        lock(&self.calls).given_up.push(run.clone());
        self.change(run, |entry| {
            if let Some(place) = &mut entry.place {
                place.left = LeftThere::Nothing;
            }
        });
        Ok("easylabs-run-1-part1-6f".to_owned())
    }

    fn leave_job(&self, job: JobId) -> Result<bool, CoreFailure> {
        lock(&self.calls).leaves.push(job);
        let index = (job.0 - 1) as usize;
        let alive = lock(&self.jobs)[index].1.is_some();
        if alive {
            self.goes_on(index, "the connection to \"Attic\" was ended");
        }
        Ok(true)
    }

    fn save_recipe(
        &self,
        _project: &ProjectInfo,
        path: &str,
        recipe: &Recipe,
        base: &GraphBase,
    ) -> Result<String, CoreFailure> {
        self.await_save_permit();
        if let Some(failure) = lock(&self.save_failure).clone() {
            return Err(failure);
        }
        let mut recipes = lock(&self.recipes);
        let found = match recipes.get(path) {
            Some(found) => Some(found.fingerprint()?),
            None => None,
        };
        let mine = match base {
            GraphBase::Any => true,
            GraphBase::New => found.is_none(),
            GraphBase::Read(read) => found.is_none_or(|found| found == *read),
        };
        if !mine {
            return Err(CoreFailure::recipe_changed(path));
        }
        recipes.insert(path.to_owned(), recipe.clone());
        Ok(recipe.fingerprint()?)
    }
}

/// A window with the area Train in front, its source and its clock.
pub struct Lab {
    pub harness: Harness<'static, App>,
    pub source: Arc<TestSource>,
    pub clock: Arc<ManualClock>,
    pub folder: PathBuf,
}

/// A change to the settings a window starts with.
pub type SettingsChange = Box<dyn FnOnce(&mut easylabs_workbench::AppSettings)>;

/// A change to the core before it is built, such as its graphs and datasets.
pub type CoreChange = Box<dyn FnOnce(FakeCoreBuilder) -> FakeCoreBuilder>;

/// A change to the services of the window, such as another opener or other dialogs.
pub type ServicesChange = Box<dyn FnOnce(Services) -> Services>;

/// The ways a test changes the window it starts with.
pub struct Setup {
    pub profile: SafetyProfile,
    /// The profile the project file asks for; `None` leaves what a new project asks for, which
    /// is "Standard" at least.
    pub wish: Option<SafetyProfile>,
    pub language: Language,
    pub steps: u64,
    pub expert: bool,
    /// The folder of the project; `None` for the folder of the scratch folder.
    pub folder: Option<PathBuf>,
    /// A change to the settings the window starts with, after the language.
    pub look: Option<SettingsChange>,
    /// The blocks of the project, as the core lists them.
    pub blocks: Vec<BlockInfo>,
    /// What else the core has.
    pub core: Option<CoreChange>,
    /// What else the window reaches outside itself.
    pub services: Option<ServicesChange>,
    /// An area that stands in for the one of the same kind.
    pub stand_in: Option<Box<dyn AreaView>>,
    /// What the library has; `None` for the list that ships with EasyLabs.
    pub library: Option<LibraryCatalog>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            profile: SafetyProfile::Learning,
            wish: None,
            language: Language::En,
            steps: 100,
            expert: false,
            folder: None,
            look: None,
            blocks: Vec::new(),
            core: None,
            services: None,
            stand_in: None,
            library: None,
        }
    }
}

/// Opens a project in `setup.profile` and shows the area Train, with the source `make`
/// builds from the fake core.
pub fn lab(
    test: &str,
    setup: Setup,
    make: impl FnOnce(Arc<FakeCore>, Recipe) -> TestSource,
) -> Lab {
    let scratch = common::scratch_folder(test);
    let language = setup.language;
    let expert = setup.expert;
    let look = setup.look;
    common::save_settings(&scratch, |settings| {
        settings.language = Some(language);
        if expert {
            settings.workspace.arrangement = easylabs_workbench::Arrangement::Expert;
        }
        if let Some(look) = look {
            look(settings);
        }
    });
    let clock = Arc::new(ManualClock::new(0));
    let recipe = recipe(setup.steps);
    let builder = FakeCore::builder()
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .template(TemplateInfo {
            id: "tiny".to_owned(),
            title: LocalizedText {
                en: "Tiny".to_owned(),
                de: "Klein".to_owned(),
            },
            summary: LocalizedText::default(),
            explanation: LocalizedText {
                en: "A small model.".to_owned(),
                de: "Ein kleines Modell.".to_owned(),
            },
            own_text: false,
            difficulty: Difficulty::Beginner,
        })
        .recipe(RECIPE_FILE, recipe.clone());
    let builder = setup
        .blocks
        .into_iter()
        .fold(builder, |builder, block| builder.block(block));
    let builder = match setup.core {
        Some(change) => change(builder),
        None => builder,
    };
    let core = Arc::new(builder.build());
    let folder = setup
        .folder
        .clone()
        .unwrap_or_else(|| common::project_folder(&scratch));
    let request = NewProject {
        template: "tiny".to_owned(),
        folder: folder.clone(),
        name: "Demo".to_owned(),
        profile: setup.profile,
        language,
    };
    core.create_project(&request, &TaskContext::detached())
        .unwrap();
    if let Some(wish) = setup.wish {
        assert!(core.ask_for(&folder, wish));
    }
    let source = Arc::new(make(Arc::clone(&core), recipe));
    let services = common::services(Arc::clone(&core), &scratch)
        .with_files(Arc::new(common::FixedFolder(folder.clone())))
        .with_clock(Arc::clone(&clock) as Arc<dyn Clock>);
    let services = match setup.services {
        Some(change) => change(services),
        None => services,
    };
    let mut train = TrainArea::with_source(Arc::clone(&source) as Arc<dyn TrainSource>);
    if let Some(catalog) = &setup.library {
        train = train.with_library_catalog(catalog);
    }
    let mut areas = Areas::standard().with(Box::new(train));
    if let Some(view) = setup.stand_in {
        areas = areas.with(view);
    }
    let mut harness = common::harness_with(services, areas, WIDE);
    common::open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    Lab {
        harness,
        source,
        clock,
        folder,
    }
}

/// The lines of the choices that are folded until somebody opens them, as they read while the
/// usual applies.
const FOLDED: [&str; 4] = [
    "What to start from? Now: new, with random numbers",
    "Womit beginnen? Jetzt: neu, mit zufälligen Zahlen",
    "Kind of training: Train normally",
    "Art des Trainings: Normal trainieren",
];

/// As [`lab`], with everything of the recipe in view that is folded until somebody opens it.
pub fn unfolded_lab(
    test: &str,
    setup: Setup,
    make: impl FnOnce(Arc<FakeCore>, Recipe) -> TestSource,
) -> Lab {
    let mut lab = lab(test, setup, make);
    lab.open_more();
    for line in FOLDED {
        let folded = lab
            .harness
            .query_by_role_and_label(Role::DisclosureTriangle, line)
            .is_some();
        if folded {
            lab.unfold(line);
        }
    }
    lab
}

/// The source most tests use.
pub fn standard(core: Arc<FakeCore>, recipe: Recipe) -> TestSource {
    TestSource::new(core, recipe)
}

/// `builder` with the commands the program really has, so that a line the window shows is one
/// the command line takes.
pub fn with_real_commands(builder: FakeCoreBuilder) -> FakeCoreBuilder {
    easylabs_core::command_specs()
        .into_iter()
        .fold(builder, FakeCoreBuilder::command)
}

/// How the radio button of the machine of [`attic`] is named.
pub const ATTIC: &str = "Attic at anna@lab.example";

/// One machine of the settings that was checked, with nothing to send to it.
pub fn attic() -> FakeMachines {
    let machine = MachineInfo {
        id: "id-of-attic".to_owned(),
        connection: MachineConnection {
            name: "Attic".to_owned(),
            host: "lab.example".to_owned(),
            port: MachineConnection::SSH_PORT,
            user: "anna".to_owned(),
            key_file: None,
            folder: MachineConnection::usual_folder("anna"),
        },
        facts: Some(MachineFacts {
            system: "Linux".to_owned(),
            architecture: "x86_64".to_owned(),
            memory_mib: 32 * 1024,
            cards: Vec::new(),
            silent_driver: false,
        }),
    };
    FakeMachines {
        machines: Some(vec![machine]),
        files: Some(Vec::new()),
        ..FakeMachines::default()
    }
}

impl Lab {
    /// Whether any node's label contains `text`.
    pub fn shows(&self, text: &str) -> bool {
        self.harness
            .query_all_by_label_contains(text)
            .next()
            .is_some()
    }

    /// Fails unless some node's label contains `text`.
    #[track_caller]
    pub fn expect(&self, text: &str) {
        assert!(self.shows(text), "nothing shows “{text}”");
    }

    /// Clicks the button `label` and waits until the window rests.
    #[track_caller]
    pub fn click(&mut self, label: &str) {
        self.pointer(Role::Button, label);
    }

    /// Clicks the line `title` that folds something away, and waits until the window rests.
    /// Such a line has the role of a disclosure triangle, not of a button.
    #[track_caller]
    pub fn unfold(&mut self, title: &str) {
        self.pointer(Role::DisclosureTriangle, title);
    }

    /// Opens the line of the recipe that folds away what few people change, unless it is open.
    /// It begins with its name and may name what is set there.
    #[track_caller]
    pub fn open_more(&mut self) {
        let name = self.harness.state().texts().text("train.recipe.more");
        let line = self
            .harness
            .query_all_by_role(Role::DisclosureTriangle)
            .map(|line| {
                let line = line.accesskit_node();
                let is_open = line.data().is_expanded() == Some(true);
                (line.label().unwrap_or_default(), is_open)
            })
            .find(|(line, _)| line.starts_with(&name));
        let (line, is_open) = line.expect("the recipe has the line");
        if !is_open {
            self.unfold(&line);
        }
    }

    /// Clicks the control of `role` named `label` and waits until the window rests.
    #[track_caller]
    fn pointer(&mut self, role: Role, label: &str) {
        // A pane scrolls: bring the control into view first, as a person would.
        common::control(&self.harness, role, label).scroll_to_me();
        self.harness.run();
        common::control(&self.harness, role, label).click();
        common::wait_until_idle(&mut self.harness);
    }

    /// Sends `messages` through job `index` and lets the window take them in.
    pub fn send(&mut self, index: usize, messages: Vec<JobMessage>) {
        for message in messages {
            self.source.send(index, message);
        }
        self.harness.run();
    }

    /// Does `meanwhile` while another window has the focus, comes back to this one and waits
    /// until it rests.
    pub fn while_away(&mut self, meanwhile: impl FnOnce(&TestSource)) {
        self.go_and_come_back(meanwhile);
        common::wait_until_idle(&mut self.harness);
    }

    /// Does `meanwhile` while another window has the focus, and comes back to this one.
    pub fn go_and_come_back(&mut self, meanwhile: impl FnOnce(&TestSource)) {
        self.harness.input_mut().focused = false;
        self.harness.step();
        meanwhile(&self.source);
        self.harness.input_mut().focused = true;
        self.harness.step();
    }

    /// Closes the project through the command palette.
    #[track_caller]
    pub fn close_the_project(&mut self) {
        common::press(&mut self.harness, Modifiers::CTRL, Key::K);
        self.harness
            .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
            .type_text("close project");
        self.harness.run();
        common::press(&mut self.harness, Modifiers::NONE, Key::Enter);
    }

    /// Asks the window to close, as the close button of the system does, and runs one
    /// frame.
    pub fn request_close(&mut self) {
        self.harness
            .input_mut()
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .events
            .push(ViewportEvent::Close);
        self.harness.step();
    }

    /// The commands the last frame gave the window.
    pub fn commands(&self) -> Vec<ViewportCommand> {
        self.harness
            .output()
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|viewport| viewport.commands.clone())
            .unwrap_or_default()
    }

    /// What the area asked of the source.
    pub fn calls(&self) -> std::sync::MutexGuard<'_, Calls> {
        lock(&self.source.calls)
    }

    /// How often the log of `run` was read to its end.
    pub fn times_read(&self, run: &str) -> usize {
        let calls = self.calls();
        let read = calls.logs_read.iter();
        read.filter(|read| read.as_str() == run).count()
    }

    /// The command line the status bar shows, without its quotes: each shell needs others.
    pub fn command_line(&self) -> Option<String> {
        let line = self.harness.state().command_line()?;
        Some(line.replace('\'', ""))
    }

    /// Fails unless the command line shown is `command` with exactly `arguments` behind the
    /// project; the core knows its commands from [`with_real_commands`].
    #[track_caller]
    pub fn expect_command(&self, command: &str, arguments: &str) {
        let line = self.command_line().unwrap_or_default();
        let start = format!("easylabs {command} --project ");
        let behind = line.strip_prefix(&start).unwrap_or_default();
        let folder = self.folder.display().to_string();
        let given = behind.strip_prefix(&folder).map(str::trim_start);
        assert_eq!(given, Some(arguments), "{line}");
    }
}

/// The event that starts run `run` at `step`.
pub fn started(run: &str, step: u64) -> JobMessage {
    JobMessage::Event(Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: run.to_owned(),
        step,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    })
}

/// The event of one step.
pub fn step(step: u64, loss: f64) -> JobMessage {
    JobMessage::Event(Event::Step {
        step,
        loss,
        learning_rate: 0.01,
    })
}

/// A checkpoint at `step`.
pub fn checkpoint(step: u64) -> JobMessage {
    JobMessage::Event(Event::Checkpoint {
        step,
        file: format!("checkpoints/part1/step{step}.safetensors"),
        sha256: "0".repeat(64),
    })
}

/// A run of the list that can go on.
pub fn interrupted(run: &str, step_reached: u64) -> (RunEntry, EventLog) {
    let entry = RunEntry {
        run: RunId::new(run),
        phase: RunPhase::Interrupted,
        last_step: Some(step_reached),
        last_loss: Some(1.0),
        has_checkpoint: true,
        problem: None,
        resumable: true,
        place: None,
    };
    let events = [
        started(run, 0),
        step(1, 2.0),
        step(step_reached, 1.0),
        checkpoint(step_reached),
    ]
    .into_iter()
    .filter_map(|message| match message {
        JobMessage::Event(event) => Some(event),
        _ => None,
    })
    .collect();
    (
        entry,
        EventLog {
            events,
            torn_tail: false,
        },
    )
}
