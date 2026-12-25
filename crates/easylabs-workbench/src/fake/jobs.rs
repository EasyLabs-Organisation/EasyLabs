//! The runs of [`FakeCore`]: the jobs that play a script.

use super::state::{FakeJob, FakeRun, FakeState, not_found, trust_failure};
use super::{FakeCore, Script};
use crate::{
    CoreFailure, JobEnd, JobFeed, JobId, JobKind, JobMessage, JobTicket, ProjectInfo, RunId,
    WbError,
};
use easylabs_ir::{
    DeviceChoice, EngineInfo, Event, FreeConfirmation, JsonFile, Recipe, RunIdentity, RunManifest,
    RunStatus, SCHEMA_VERSION, TrustError,
};
use std::path::Path;

impl FakeCore {
    /// Starts a new run of `recipe`, after the checks the core makes first.
    pub(super) fn new_run(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure> {
        let mut state = self.lock();
        let run = self.next_run_name(&state);
        let known = state.project(&project.folder)?;
        let identity = RunIdentity {
            project: project.folder.clone(),
            run_id: run.as_str().to_owned(),
            recipe_sha256: recipe.fingerprint()?,
        };
        // `confirm_free` is the answer the user gave in the window for this very run.
        let confirmation = confirm_free.then(|| FreeConfirmation::given_by_user(identity.clone()));
        let profile = known
            .profile
            .profile()
            .ok_or_else(|| trust_failure(TrustError::ReadOnly))?;
        let limits = known
            .profile
            .run_limits(&self.setup.hardware, &identity, confirmation.as_ref())
            .map_err(trust_failure)?;
        recipe.check(&limits)?;
        let graph_sha256 = match known.graphs.get(&recipe.graph) {
            Some(graph) => graph.fingerprint()?,
            None => String::new(),
        };
        state.next_run += 1;
        let manifest = RunManifest {
            schema_version: SCHEMA_VERSION,
            run_id: run.as_str().to_owned(),
            created_utc: format!("fake+{}ms", self.setup.clock.now_ms()),
            recipe_sha256: identity.recipe_sha256.clone(),
            graph_sha256,
            dataset_sha256: String::new(),
            blocks: Vec::new(),
            engine: EngineInfo {
                name: "fake".to_owned(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            device: match recipe.device {
                DeviceChoice::Cpu => "cpu".to_owned(),
                DeviceChoice::Gpu => "gpu".to_owned(),
            },
            profile,
            free_profile_confirmed: profile.requires_confirmation() && confirmation.is_some(),
            limits,
            start: None,
            files: Vec::new(),
        };
        let script = self.next_run_script(&mut state, &run);
        let known = state.project_mut(&project.folder)?;
        let graph = known.graphs.get(&recipe.graph).cloned();
        known.runs.insert(
            run.clone(),
            FakeRun {
                manifest,
                recipe: recipe.clone(),
                graph,
                events: Vec::new(),
                held_back: false,
                machine: None,
                connection: String::new(),
            },
        );
        Ok(self.start_job(&mut state, JobKind::Run, &project.folder, run, script))
    }

    /// Continues `run`, unless it is finished or still running. `confirm_free` is the answer
    /// the user gave in the window for this resume.
    pub(super) fn continue_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure> {
        let mut state = self.lock();
        let owner = state.project(&project.folder)?;
        let known = owner.runs.get(run).ok_or_else(|| not_found("run", run))?;
        let refused = |reason: &str| -> CoreFailure {
            WbError::RunNotResumable {
                run: run.to_string(),
                reason: reason.to_owned(),
            }
            .into()
        };
        if known.log().status() == RunStatus::Finished {
            return Err(refused("it is finished"));
        }
        if state.is_running(run) {
            return Err(refused("it is running"));
        }
        if known.held_back {
            return Err(refused(
                "it is not continued under the limits in effect now",
            ));
        }
        if known.machine.is_some() && known.log().status() == RunStatus::Incomplete {
            return Err(refused("it may still compute on another machine"));
        }
        // A run goes on only under the profile in effect now, with the confirmation the
        // user gives for going on; its manifest and earlier confirmations grant nothing.
        let identity = RunIdentity {
            project: project.folder.clone(),
            run_id: run.as_str().to_owned(),
            recipe_sha256: known.recipe.fingerprint()?,
        };
        // `confirm_free` is the answer the user gave in the window for going on with this
        // run, just now; it counts for this continuation only.
        let given = confirm_free.then(|| FreeConfirmation::given_by_user(identity.clone()));
        owner
            .profile
            .run_limits(&self.setup.hardware, &identity, given.as_ref())
            .map_err(trust_failure)?;
        // It goes on here, wherever it was before.
        if let Some(known) = state.project_mut(&project.folder)?.runs.get_mut(run) {
            known.machine = None;
        }
        let script = self.next_run_script(&mut state, run);
        Ok(self.start_job(
            &mut state,
            JobKind::Run,
            &project.folder,
            run.clone(),
            script,
        ))
    }

    /// What the run that is started next is called.
    fn next_run_name(&self, state: &FakeState) -> RunId {
        let given = usize::try_from(state.next_run - 1)
            .ok()
            .and_then(|index| self.setup.run_names.get(index));
        match given {
            Some(name) => RunId::new(name.as_str()),
            None => RunId::new(format!("run-{}", state.next_run)),
        }
    }

    /// The script of the next run; without any, a run that starts and finishes at once.
    pub(super) fn next_run_script(&self, state: &mut FakeState, run: &RunId) -> Script {
        let index = state.runs_started;
        state.runs_started += 1;
        match self
            .setup
            .run_scripts
            .get(index)
            .or(self.setup.run_scripts.last())
        {
            Some(script) => script.clone(),
            None => Script(vec![
                (
                    0,
                    JobMessage::Event(Event::Started {
                        schema_version: SCHEMA_VERSION,
                        run_id: run.to_string(),
                        step: 0,
                        device: "cpu".to_owned(),
                        inputs_sha256: None,
                    }),
                ),
                (0, JobMessage::Event(Event::Finished { step: 0, loss: 0.0 })),
                (0, JobMessage::Ended(JobEnd::Finished)),
            ]),
        }
    }

    pub(super) fn start_job(
        &self,
        state: &mut FakeState,
        kind: JobKind,
        folder: &Path,
        run: RunId,
        script: Script,
    ) -> JobTicket {
        let id = state.next_job;
        state.next_job += 1;
        let (sender, feed) = JobFeed::channel();
        state.jobs.insert(
            id,
            FakeJob {
                kind,
                project: folder.to_path_buf(),
                run: run.clone(),
                sender,
                start_ms: self.setup.clock.now_ms(),
                script,
                next: 0,
            },
        );
        JobTicket {
            job: JobId(id),
            run,
            feed,
        }
    }
}
