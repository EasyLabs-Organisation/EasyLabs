//! What a [`FakeCore`](super::FakeCore) remembers: projects, runs and running jobs.

use super::{Script, agents::FakeAgents, own_blocks::EditedSource};
use crate::{
    BlockInfo, CoreFailure, CoreMethod, DatasetInfo, JobEnd, JobKind, JobMessage, JobSender,
    LeftThere, ProjectInfo, RunDetail, RunId, RunLog, RunPlace, RunState, RunSummary, WbError,
};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{
    EffectiveProfile, Event, EventLog, Graph, Recipe, RunManifest, RunStatus, TrustError,
};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
};

/// Everything that changes while the fake core is used.
pub(super) struct FakeState {
    pub(super) projects: BTreeMap<PathBuf, FakeProject>,
    pub(super) jobs: BTreeMap<u64, FakeJob>,
    pub(super) next_job: u64,
    pub(super) next_run: u64,
    pub(super) runs_started: usize,
    pub(super) calls: BTreeMap<CoreMethod, usize>,
    pub(super) failures: BTreeMap<CoreMethod, CoreFailure>,
    /// Why an arrangement is not saved with its graph, if a test says so.
    pub(super) layout_save_failure: Option<CoreFailure>,
    /// The last messages of cancelled jobs whose feeds were full: sent before anything else
    /// at the next pump. Each holds at most the two messages of a cancel.
    pub(super) outbox: Vec<(JobSender, VecDeque<JobMessage>)>,
}

/// A project of the fake core.
pub(super) struct FakeProject {
    pub(super) info: ProjectInfo,
    /// The profile in effect, decided with the user's approval; never read from the
    /// project file.
    pub(super) profile: EffectiveProfile,
    pub(super) graphs: BTreeMap<String, Graph>,
    pub(super) recipes: BTreeMap<String, Recipe>,
    /// Where the nodes of a graph stand, by the path of the graph; none for a graph without
    /// an arrangement, the failure for one whose arrangement cannot be used.
    pub(super) layouts: BTreeMap<String, Result<GraphLayout, CoreFailure>>,
    pub(super) variants: Vec<BlockInfo>,
    /// The sources an editor saved, until they are taken over.
    pub(super) edited: Vec<EditedSource>,
    /// Counts the changes of the files of blocks.
    pub(super) blocks_mark: u64,
    pub(super) datasets: Vec<DatasetInfo>,
    pub(super) runs: BTreeMap<RunId, FakeRun>,
    /// What agents may see and what they did.
    pub(super) agents: FakeAgents,
}

impl FakeProject {
    /// Puts `graph` at the file `path`. What agents proposed for that file was made for
    /// another state of it from then on.
    pub(super) fn put_graph(&mut self, path: &str, graph: Graph) {
        self.graphs.insert(path.to_owned(), graph);
        self.info.graphs = self.graphs.keys().cloned().collect();
        self.agents.file_changed(path);
    }

    /// Puts `recipe` at the file `path`, as [`put_graph`](Self::put_graph) does with a graph.
    pub(super) fn put_recipe(&mut self, path: &str, recipe: Recipe) {
        self.recipes.insert(path.to_owned(), recipe);
        self.info.recipes = self.recipes.keys().cloned().collect();
        self.agents.file_changed(path);
    }
}

/// A run and the events it got so far.
pub(super) struct FakeRun {
    pub(super) manifest: RunManifest,
    pub(super) recipe: Recipe,
    /// The graph the run is computed from, if the project had it when the run started.
    pub(super) graph: Option<Graph>,
    pub(super) events: Vec<Event>,
    /// Whether the run is not continued now although its state would let it go on, as the
    /// core does under a profile stricter than the one the run was made under.
    pub(super) held_back: bool,
    /// The machine that computes the run; none for this computer.
    pub(super) machine: Option<String>,
    /// The identifier of the connection the run was sent over; empty for this computer.
    pub(super) connection: String,
}

/// A job that plays its script.
pub(super) struct FakeJob {
    pub(super) kind: JobKind,
    pub(super) project: PathBuf,
    pub(super) run: RunId,
    pub(super) sender: JobSender,
    pub(super) start_ms: u64,
    pub(super) script: Script,
    pub(super) next: usize,
}

impl FakeState {
    pub(super) fn new(failures: BTreeMap<CoreMethod, CoreFailure>) -> Self {
        Self {
            projects: BTreeMap::new(),
            jobs: BTreeMap::new(),
            next_job: 1,
            next_run: 1,
            runs_started: 0,
            calls: BTreeMap::new(),
            failures,
            layout_save_failure: None,
            outbox: Vec::new(),
        }
    }

    pub(super) fn project(&self, folder: &Path) -> Result<&FakeProject, CoreFailure> {
        self.projects
            .get(folder)
            .ok_or_else(|| not_found("project", &folder.display()))
    }

    pub(super) fn project_mut(&mut self, folder: &Path) -> Result<&mut FakeProject, CoreFailure> {
        self.projects
            .get_mut(folder)
            .ok_or_else(|| not_found("project", &folder.display()))
    }

    /// Whether a job of kind run is still playing for `run`.
    pub(super) fn is_running(&self, run: &RunId) -> bool {
        self.jobs
            .values()
            .any(|job| job.kind == JobKind::Run && job.run == *run)
    }

    /// Sends every message whose time has come; returns how many. A feed that is full
    /// gets the rest at a later pump: the job keeps it in its script, and never waits.
    pub(super) fn pump(&mut self, now_ms: u64) -> usize {
        let mut sent = self.flush_outbox();
        let mut ended = Vec::new();
        for (id, job) in &mut self.jobs {
            while let Some((at, message)) = job.script.0.get(job.next) {
                if job.start_ms.saturating_add(*at) > now_ms {
                    break;
                }
                if job.sender.try_send(message.clone()).is_err() {
                    break;
                }
                job.next += 1;
                sent += 1;
                if let (JobKind::Run, JobMessage::Event(event)) = (job.kind, message)
                    && let Some(run) = self
                        .projects
                        .get_mut(&job.project)
                        .and_then(|project| project.runs.get_mut(&job.run))
                {
                    run.events.push(event.clone());
                }
                if matches!(message, JobMessage::Ended(_)) {
                    ended.push(*id);
                    break;
                }
            }
        }
        for id in ended {
            self.jobs.remove(&id);
        }
        sent
    }

    /// Stops job `id`: a run gets the event `Cancelled` at its last step.
    pub(super) fn cancel(&mut self, id: u64) -> Result<(), CoreFailure> {
        let job = self
            .jobs
            .remove(&id)
            .ok_or_else(|| not_found("job", &id.to_string()))?;
        let mut last = VecDeque::new();
        if job.kind == JobKind::Run {
            let run = self
                .projects
                .get_mut(&job.project)
                .and_then(|project| project.runs.get_mut(&job.run));
            let step = run
                .as_ref()
                .and_then(|run| run.events.last())
                .map_or(0, Event::step);
            let cancelled = Event::Cancelled { step };
            if let Some(run) = run {
                run.events.push(cancelled.clone());
            }
            last.push_back(JobMessage::Event(cancelled));
        }
        last.push_back(JobMessage::Ended(JobEnd::Cancelled));
        self.outbox.push((job.sender, last));
        self.flush_outbox();
        Ok(())
    }

    /// Lets go of job `id` if another machine computes its run: the run goes on there, so it
    /// gets no event. Returns whether it was let go of.
    pub(super) fn leave(&mut self, id: u64) -> Result<bool, CoreFailure> {
        let missing = || not_found("job", &id.to_string());
        let job = self.jobs.get(&id).ok_or_else(missing)?;
        let machine = self
            .projects
            .get(&job.project)
            .and_then(|project| project.runs.get(&job.run))
            .and_then(|run| run.machine.clone());
        let Some(machine) = machine else {
            return Ok(false);
        };
        let job = self.jobs.remove(&id).ok_or_else(missing)?;
        let end = JobEnd::Failed(CoreFailure::other(
            "EL-CORE-181",
            format!("the connection to \"{machine}\" is gone, the run goes on there"),
        ));
        self.outbox
            .push((job.sender, VecDeque::from([JobMessage::Ended(end)])));
        self.flush_outbox();
        Ok(true)
    }

    /// Sends what waits in the outbox as far as the feeds take it; returns how many.
    fn flush_outbox(&mut self) -> usize {
        let mut sent = 0;
        self.outbox.retain_mut(|(sender, waiting)| {
            while let Some(message) = waiting.pop_front() {
                if let Err(message) = sender.try_send(message) {
                    waiting.push_front(message);
                    return true;
                }
                sent += 1;
            }
            false
        });
        sent
    }
}

impl FakeRun {
    pub(super) fn log(&self) -> EventLog {
        EventLog {
            events: self.events.clone(),
            torn_tail: false,
        }
    }

    /// The line of the run in the table. A run whose job plays is running; the fake core
    /// never damages a run, so it is never [`RunState::Damaged`]. Every run its state lets
    /// continue is resumable unless it was held back ([`FakeCore::hold_back`](super::FakeCore::hold_back)).
    pub(super) fn summary(&self, run: &RunId, running: bool) -> RunSummary {
        let log = self.log();
        let last_loss = self.events.iter().rev().find_map(|event| match event {
            Event::Step { loss, .. } | Event::Finished { loss, .. } => Some(*loss),
            _ => None,
        });
        let state = match log.status() {
            _ if running => RunState::Running,
            RunStatus::Incomplete => RunState::Interrupted,
            RunStatus::Finished => RunState::Finished,
            RunStatus::Failed => RunState::Failed,
            RunStatus::Cancelled => RunState::Cancelled,
        };
        let place = self.machine.clone().map(|machine| RunPlace {
            machine: Some(machine),
            left: match state {
                RunState::Running | RunState::Interrupted => LeftThere::Run,
                _ => LeftThere::Nothing,
            },
        });
        let elsewhere = place.as_ref().is_some_and(RunPlace::can_reconnect);
        RunSummary {
            run: run.clone(),
            state,
            created_utc: Some(self.manifest.created_utc.clone()),
            graph: Some(self.recipe.graph.clone()),
            seed: Some(self.recipe.seed),
            last_step: log.last_step(),
            last_loss,
            has_checkpoint: log.last_checkpoint().is_some(),
            problem: None,
            resumable: state.can_resume() && !self.held_back && !elsewhere,
            place,
        }
    }

    pub(super) fn detail(&self, run: &RunId) -> RunDetail {
        let log = self.log();
        let last_loss = self.events.iter().rev().find_map(|event| match event {
            Event::Step { loss, .. } => Some(*loss),
            _ => None,
        });
        RunDetail {
            run: run.clone(),
            manifest: self.manifest.clone(),
            recipe: self.recipe.clone(),
            log: RunLog {
                status: log.status(),
                segments: count(
                    self.events
                        .iter()
                        .filter(|event| matches!(event, Event::Started { .. }))
                        .count(),
                ),
                events: count(self.events.len()),
                last_step: log.last_step(),
                last_loss,
                checkpoint_step: log.last_checkpoint().map(Event::step),
                torn_tail: log.torn_tail,
            },
        }
    }
}

/// The failure for a run the profile in effect does not let start or go on.
pub(super) fn trust_failure(error: TrustError) -> CoreFailure {
    match error {
        TrustError::FreeNotConfirmed { .. } => WbError::FreeProfileNotConfirmed.into(),
        TrustError::ReadOnly => CoreFailure::other(error.code(), error.to_string()),
    }
}

/// The failure for a `what` called `name` that does not exist.
pub(super) fn not_found(
    what: &'static str,
    name: &(impl std::fmt::Display + ?Sized),
) -> CoreFailure {
    WbError::NotFound {
        what,
        name: name.to_string(),
    }
    .into()
}

/// `number` as a count of the gateway.
fn count(number: usize) -> u64 {
    u64::try_from(number).unwrap_or(u64::MAX)
}
