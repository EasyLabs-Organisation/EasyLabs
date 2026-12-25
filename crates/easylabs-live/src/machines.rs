//! Other machines that compute runs: the machines of the settings of the user, and runs the
//! core has one of them compute. Only a check, a start and connecting again reach a machine.

use crate::{LiveCore, shown::Shown, unless_cancelled};
use easylabs_core::{AwayError, Elsewhere, Left, RemotePlace, RunOptions};
use easylabs_ir::Recipe;
use easylabs_remote::{
    Cancel, MachineError, MachineList, RemoteMachine, SavedMachine, check_machine,
    worker_for_machines, worker_size,
};
use easylabs_workbench::{
    AgreedStart, CoreFailure, JobTicket, LeftThere, MachineCard, MachineConnection, MachineFacts,
    MachineInfo, MachineNews, MachineReport, MachineUse, ProjectInfo, RunId, RunPlace, SentFile,
    SentKind, TaskContext, WbError,
};
use std::{thread, time::Duration};

/// How often a check looks whether it was cancelled.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// The failure of the window for an error of a machine.
fn refused(error: &MachineError, shown: &Shown) -> CoreFailure {
    CoreFailure::other(error.code(), shown.text(&error.to_string()))
}

/// Where a run is or was, for the window.
pub(crate) fn place(place: &RemotePlace) -> RunPlace {
    RunPlace {
        machine: place.machine.clone(),
        left: match place.left {
            Left::Nothing => LeftThere::Nothing,
            Left::Files => LeftThere::Files,
            Left::Run => LeftThere::Run,
        },
    }
}

/// What a machine reports, for the window.
pub(crate) fn report(told: easylabs_core::MachineReport) -> MachineReport {
    use easylabs_core::{MachineNews as News, MachineReport as Told};
    match told {
        Told::News(news) => MachineReport::News(match news {
            News::Connecting => MachineNews::Connecting,
            News::Sending { done, total } => MachineNews::Sending { done, total },
            News::Starting => MachineNews::Starting,
            News::Computing => MachineNews::Computing,
            News::Reconnecting { attempt } => MachineNews::Reconnecting { attempt },
            News::Fetching { done, total } => MachineNews::Fetching { done, total },
            News::Stopping => MachineNews::Stopping,
            News::Clearing => MachineNews::Clearing,
        }),
        Told::Use(uses) => MachineReport::Use(MachineUse {
            cpu_percent: uses.cpu_percent,
            memory_used_mib: uses.memory_used_mib,
            memory_total_mib: uses.memory_total_mib,
            cards_used_mib: uses.cards_used_mib,
            cards_total_mib: uses.cards_total_mib,
            cards_percent: uses.cards_percent,
        }),
    }
}

/// `file` as the core lists it; none for the worker, which is no file of the project.
fn part(file: &SentFile) -> Option<easylabs_core::PartSize> {
    use easylabs_core::PartKind;
    Some(easylabs_core::PartSize {
        kind: match file.kind {
            SentKind::Worker => return None,
            SentKind::Run => PartKind::Run,
            SentKind::Data => PartKind::Data,
            SentKind::Weights => PartKind::Weights,
            SentKind::Checkpoint => PartKind::Checkpoint,
        },
        file: file.file.clone(),
        bytes: file.bytes,
    })
}

fn info(machine: SavedMachine) -> MachineInfo {
    MachineInfo {
        id: machine.id,
        connection: MachineConnection {
            name: machine.name,
            host: machine.host,
            port: machine.port,
            user: machine.user,
            key_file: machine.key_file,
            folder: machine.work_dir,
        },
        facts: machine.check.map(|check| MachineFacts {
            system: check.system,
            architecture: check.architecture,
            memory_mib: check.memory_mib,
            cards: check
                .cards
                .into_iter()
                .map(|card| MachineCard {
                    name: card.name,
                    memory_mib: card.memory_mib,
                })
                .collect(),
            silent_driver: check.silent_driver,
        }),
    }
}

fn saved(connection: &MachineConnection) -> SavedMachine {
    SavedMachine {
        name: connection.name.clone(),
        // The list gives it.
        id: String::new(),
        host: connection.host.clone(),
        port: connection.port,
        user: connection.user.clone(),
        key_file: connection.key_file.clone(),
        work_dir: connection.folder.clone(),
        check: None,
    }
}

impl LiveCore {
    fn list(&self) -> MachineList {
        MachineList::new(&self.core.config().settings)
    }

    fn machine_failure(&self, error: &MachineError) -> CoreFailure {
        refused(error, &self.shown)
    }

    pub(crate) fn listed_machines(&self) -> Result<Vec<MachineInfo>, CoreFailure> {
        let machines = self.list().all();
        Ok(machines
            .map_err(|error| self.machine_failure(&error))?
            .into_iter()
            .map(info)
            .collect())
    }

    pub(crate) fn enter_machine(&self, connection: &MachineConnection) -> Result<(), CoreFailure> {
        self.list()
            .add(&saved(connection))
            .map_err(|error| self.machine_failure(&error))
    }

    pub(crate) fn replace_machine(
        &self,
        connection: &MachineConnection,
    ) -> Result<(), CoreFailure> {
        self.list()
            .replace(&saved(connection))
            .map_err(|error| self.machine_failure(&error))
    }

    pub(crate) fn drop_machine(&self, name: &str) -> Result<(), CoreFailure> {
        self.list()
            .remove(name)
            .map_err(|error| self.machine_failure(&error))
    }

    pub(crate) fn checked_machine(
        &self,
        name: &str,
        task: &TaskContext,
    ) -> Result<MachineInfo, CoreFailure> {
        let list = self.list();
        let failed = |error: MachineError| unless_cancelled(task, self.machine_failure(&error));
        let machine = list.get(name).map_err(failed)?;
        let cancel = Cancel::new();
        // The check looks at its own signal only.
        let checked = thread::scope(|scope| {
            let check = scope.spawn(|| check_machine(&machine, &cancel));
            while !check.is_finished() {
                if task.is_cancelled() {
                    cancel.cancel();
                }
                thread::sleep(LOOK_AGAIN);
            }
            check.join()
        });
        let checked = checked.map_err(|_| {
            CoreFailure::other(
                "EL-CORE-024",
                "the check of the machine stopped with an internal error",
            )
        })?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        match checked {
            Ok(check) => {
                list.note_check(&machine, Some(check.clone()))
                    .map_err(failed)?;
                Ok(info(SavedMachine {
                    check: Some(check),
                    ..machine
                }))
            }
            Err(error) => {
                // A machine that was not reached is still what it was.
                if matches!(error, MachineError::Unfit { .. }) {
                    list.note_check(&machine, None).map_err(failed)?;
                }
                Err(failed(error))
            }
        }
    }

    pub(crate) fn files_for_machine(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<Vec<SentFile>, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let worker = worker_for_machines()
            .and_then(|worker| worker_size(&worker))
            .map_err(|error| self.machine_failure(&error))?;
        let parts = self
            .core
            .files_to_send(&opened, recipe)
            .map_err(|error| unless_cancelled(task, self.fail(&error, &opened.folder)))?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let program = SentFile {
            kind: SentKind::Worker,
            file: String::new(),
            bytes: worker,
        };
        let files = parts.into_iter().map(|part| SentFile {
            kind: match part.kind {
                easylabs_core::PartKind::Run => SentKind::Run,
                easylabs_core::PartKind::Data => SentKind::Data,
                easylabs_core::PartKind::Weights => SentKind::Weights,
                easylabs_core::PartKind::Checkpoint => SentKind::Checkpoint,
            },
            file: part.file,
            bytes: part.bytes,
        });
        Ok(std::iter::once(program).chain(files).collect())
    }

    /// The machine `name` of the settings, for the core.
    fn machine_named(&self, name: &str) -> Result<Box<dyn Elsewhere>, MachineError> {
        let machine = self.list().get(name)?;
        let machine = RemoteMachine::of(&machine, worker_for_machines()?)?;
        Ok(Box::new(machine))
    }

    pub(crate) fn run_on(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
        agreed: &AgreedStart,
    ) -> Result<JobTicket, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let machine = self
            .machine_named(&agreed.machine)
            .map_err(|error| self.machine_failure(&error))?;
        let shown = easylabs_core::Agreed {
            files: agreed.files.iter().filter_map(part).collect(),
            connection: agreed.connection.clone(),
        };
        let options = RunOptions {
            confirm_free,
            ..RunOptions::default()
        };
        let handle = self
            .core
            .start_run_on(&opened, recipe, options, machine, &shown)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        Ok(self.follow_run(handle, &opened.folder))
    }

    pub(crate) fn given_up(
        &self,
        project: &ProjectInfo,
        run: &RunId,
    ) -> Result<String, CoreFailure> {
        let opened = self.open(&project.folder)?;
        self.core
            .give_up_run(&opened, run.as_str())
            .map(|given_up| given_up.folder)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    pub(crate) fn run_again_from(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        same_machine: bool,
    ) -> Result<JobTicket, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let name = self
            .core
            .machine_of(&opened, run.as_str())
            .and_then(|name| {
                name.ok_or_else(|| {
                    let run = run.to_string();
                    AwayError::NotAway { run }.into()
                })
            })
            .map_err(|error| self.fail(&error, &opened.folder))?;
        let saved = self
            .list()
            .get(&name)
            .map_err(|error| self.machine_failure(&error))?;
        // Asked before the check of the machine: a connection that was changed has none, and
        // checking it helps only if it is the same machine.
        if !same_machine {
            self.core
                .check_connection(&opened, run.as_str(), &saved.name, &saved.id)
                .map_err(|error| self.fail(&error, &opened.folder))?;
        }
        let machine = self
            .machine_named(&name)
            .map_err(|error| self.machine_failure(&error))?;
        let started = if same_machine {
            self.core
                .reconnect_run_same_machine(&opened, run.as_str(), machine)
        } else {
            self.core.reconnect_run(&opened, run.as_str(), machine)
        };
        let handle = started.map_err(|error| self.fail(&error, &opened.folder))?;
        Ok(self.follow_run(handle, &opened.folder))
    }
}
