//! Other machines that compute runs, in [`FakeCore`].

use super::{FakeCore, planned::offered, state::not_found};
use crate::{
    AgreedStart, CoreFailure, CoreMethod, JobKind, JobTicket, MachineConnection, MachineFacts,
    MachineInfo, ProjectInfo, RunId, RunState, SentFile, TaskContext,
};
use easylabs_ir::Recipe;

/// What [`FakeCore`] answers about other machines. The default offers nothing.
///
/// - Empty: `machines: Some(vec![])`.
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::Machines`], [`CoreMethod::CheckMachine`]
///   or [`CoreMethod::FilesToSend`].
/// - Failure, such as a machine that is not reached: [`FakeCore::set_failure`].
///
/// A run on a machine plays the script of the next run, as any other; a script can say what
/// the machine does ([`JobMessage::Machine`](crate::JobMessage::Machine)). Letting go of it
/// ends the job, and connecting again plays the next script. Once the machine has another
/// connection, the user has to confirm it first.
#[derive(Debug, Clone, Default)]
pub struct FakeMachines {
    /// The machines of the settings; [`Core::add_machine`](crate::Core::add_machine) and the
    /// other calls change them.
    pub machines: Option<Vec<MachineInfo>>,
    /// What a check finds.
    pub facts: Option<MachineFacts>,
    /// The answer of [`Core::files_to_send`](crate::Core::files_to_send).
    pub files: Option<Vec<SentFile>>,
    /// The names of the machines runs were started on, in order.
    pub started_on: Vec<String>,
}

impl FakeMachines {
    /// The machine `name`, asked for by `method`.
    fn named(&mut self, name: &str, method: CoreMethod) -> Result<&mut MachineInfo, CoreFailure> {
        offered(self.machines.as_mut(), method)?
            .iter_mut()
            .find(|machine| machine.connection.name == name)
            .ok_or_else(unknown_machine)
    }
}

/// The failure for a name that no machine has.
fn unknown_machine() -> CoreFailure {
    CoreFailure::other(
        "EL-REMOTE-114",
        "there is no machine of this name in the settings",
    )
}

/// An identifier of `connection` that is the same in every run of a test.
fn id_of(connection: &MachineConnection) -> String {
    format!("{} {}", connection.address(), connection.folder)
}

impl FakeCore {
    pub(super) fn answer_machines(
        &self,
        task: &TaskContext,
    ) -> Result<Vec<MachineInfo>, CoreFailure> {
        self.enter(CoreMethod::Machines, Some(task))?;
        offered(
            self.planned().machines.machines.clone(),
            CoreMethod::Machines,
        )
    }

    pub(super) fn answer_add_machine(
        &self,
        connection: &MachineConnection,
    ) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::AddMachine, None)?;
        let set = &mut self.planned().machines;
        let machines = offered(set.machines.as_mut(), CoreMethod::AddMachine)?;
        if machines
            .iter()
            .any(|machine| machine.connection.name == connection.name)
        {
            return Err(CoreFailure::other(
                "EL-REMOTE-113",
                "there is a machine of this name already",
            ));
        }
        machines.push(MachineInfo {
            id: id_of(connection),
            connection: connection.clone(),
            facts: None,
        });
        Ok(())
    }

    pub(super) fn answer_change_machine(
        &self,
        connection: &MachineConnection,
    ) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::ChangeMachine, None)?;
        let machines = &mut self.planned().machines;
        let there = machines.named(&connection.name, CoreMethod::ChangeMachine)?;
        if there.connection != *connection {
            *there = MachineInfo {
                id: id_of(connection),
                connection: connection.clone(),
                facts: None,
            };
        }
        Ok(())
    }

    pub(super) fn answer_remove_machine(&self, name: &str) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::RemoveMachine, None)?;
        let machines = &mut self.planned().machines;
        machines.named(name, CoreMethod::RemoveMachine)?;
        if let Some(all) = &mut machines.machines {
            all.retain(|machine| machine.connection.name != name);
        }
        Ok(())
    }

    pub(super) fn answer_check_machine(
        &self,
        name: &str,
        task: &TaskContext,
    ) -> Result<MachineInfo, CoreFailure> {
        self.enter(CoreMethod::CheckMachine, Some(task))?;
        let machines = &mut self.planned().machines;
        let facts = offered(machines.facts.clone(), CoreMethod::CheckMachine)?;
        let machine = machines.named(name, CoreMethod::CheckMachine)?;
        machine.facts = Some(facts);
        Ok(machine.clone())
    }

    pub(super) fn answer_files_to_send(
        &self,
        task: &TaskContext,
    ) -> Result<Vec<SentFile>, CoreFailure> {
        self.enter(CoreMethod::FilesToSend, Some(task))?;
        offered(
            self.planned().machines.files.clone(),
            CoreMethod::FilesToSend,
        )
    }

    pub(super) fn answer_start_run_on(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
        agreed: &AgreedStart,
    ) -> Result<JobTicket, CoreFailure> {
        let machine = agreed.machine.as_str();
        self.enter(CoreMethod::StartRunOn, None)?;
        self.refuse_when_read_only(project)?;
        {
            let machines = &mut self.planned().machines;
            let chosen = machines.named(machine, CoreMethod::StartRunOn)?;
            if chosen.facts.is_none() {
                return Err(CoreFailure::other(
                    "EL-REMOTE-115",
                    "the machine has not been checked yet; check it first",
                ));
            }
            let same_way = chosen.id == agreed.connection;
            let same_files = machines
                .files
                .as_ref()
                .is_none_or(|files| *files == agreed.files);
            if !same_way || !same_files {
                return Err(CoreFailure::other(
                    "EL-CORE-188",
                    format!("what would go to \"{machine}\" is not what was shown"),
                ));
            }
            machines.started_on.push(machine.to_owned());
        }
        let ticket = self.new_run(project, recipe, confirm_free)?;
        let mut state = self.lock();
        if let Some(run) = state
            .project_mut(&project.folder)?
            .runs
            .get_mut(&ticket.run)
        {
            run.machine = Some(machine.to_owned());
            run.connection.clone_from(&agreed.connection);
        }
        Ok(ticket)
    }

    pub(super) fn answer_give_up_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
    ) -> Result<String, CoreFailure> {
        self.enter(CoreMethod::GiveUpRun, None)?;
        self.refuse_when_read_only(project)?;
        let mut state = self.lock();
        let running = state.is_running(run);
        let kept = state
            .project_mut(&project.folder)?
            .runs
            .get_mut(run)
            .ok_or_else(|| not_found("run", run))?;
        let there = kept
            .summary(run, running)
            .place
            .is_some_and(|place| place.can_reconnect());
        if running || !there {
            return Err(CoreFailure::other(
                "EL-CORE-183",
                format!("nothing of the run \"{run}\" is on another machine"),
            ));
        }
        kept.machine = None;
        Ok(format!("easylabs-{run}-part1-1"))
    }

    pub(super) fn answer_reconnect_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        same_machine: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.enter(CoreMethod::ReconnectRun, None)?;
        self.refuse_when_read_only(project)?;
        let entered = self.planned().machines.machines.clone();
        let mut state = self.lock();
        let running = state.is_running(run);
        let kept = state
            .project_mut(&project.folder)?
            .runs
            .get_mut(run)
            .ok_or_else(|| not_found("run", run))?;
        let interrupted = kept.summary(run, running).state == RunState::Interrupted;
        let Some(name) = kept.machine.as_ref().filter(|_| interrupted) else {
            return Err(CoreFailure::other(
                "EL-CORE-183",
                format!("nothing of the run \"{run}\" is on another machine"),
            ));
        };
        let machine = entered
            .iter()
            .flatten()
            .find(|machine| machine.connection.name == *name)
            .ok_or_else(unknown_machine)?;
        if kept.connection != machine.id && !same_machine {
            return Err(CoreFailure::other(
                "EL-CORE-185",
                format!("the run \"{run}\" was sent to \"{name}\" over another connection"),
            ));
        }
        kept.connection.clone_from(&machine.id);
        let script = self.next_run_script(&mut state, run);
        Ok(self.start_job(
            &mut state,
            JobKind::Run,
            &project.folder,
            run.clone(),
            script,
        ))
    }
}
