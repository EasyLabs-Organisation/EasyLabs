//! Machines of the person's own for the runs of the core: the list of them, the check of one,
//! and [`RemoteMachine`], which computes a segment of a run there.
//!
//! The list lies in the settings folder of the user, never in a project: it says where to
//! connect and with which key file. It holds no secret; a key file is only named. A run notes
//! the name of its machine and the random identifier of the connection and nothing else, so a
//! project that comes from somebody else can name a machine but never say where to connect.
//!
//! Nothing here connects by itself. A check, a run and going back to a run each begin with a
//! call that the user asked for.

mod compute;
mod error;
mod limits;
mod list;
mod report;

pub use compute::{RemoteMachine, worker_size};
pub use error::MachineError;
pub use list::{MachineCheck, MachineList, SavedCard, SavedMachine};

use crate::{Cancel, SshRuntime, system_ssh_client};
use std::{
    env,
    path::{Path, PathBuf},
};

/// The one system the worker for other machines is made for, as `uname -s` and `uname -m` name
/// it.
const WORKER_SYSTEM: (&str, &str) = ("Linux", "x86_64");

/// The environment variable that names the worker for other machines, for a program that has
/// none beside it.
pub const MACHINE_WORKER_VARIABLE: &str = "EASYLABS_MACHINE_WORKER";

/// Where the worker for other machines is: the file `EASYLABS_MACHINE_WORKER` names, else
/// `remote/linux-x86_64/easylabs-worker` among the files that come with this program
/// ([`own_files`](easylabs_core::own_files)). It is never fetched from anywhere. Whether it is
/// there says [`worker_size`].
///
/// # Errors
///
/// [`MachineError::WorkerMissing`] if the system does not say where this program is.
pub fn worker_for_machines() -> Result<PathBuf, MachineError> {
    if let Some(file) = env::var_os(MACHINE_WORKER_VARIABLE) {
        return Ok(PathBuf::from(file));
    }
    let program = easylabs_core::own_program().map_err(|_| MachineError::WorkerMissing)?;
    Ok(worker_beside(&program))
}

/// Where the worker for other machines lies beside `program`: at the same place among the files of
/// the package for every system.
fn worker_beside(program: &Path) -> PathBuf {
    easylabs_core::own_files(program)
        .join("remote")
        .join("linux-x86_64")
        .join("easylabs-worker")
}

/// Connects to `machine` and finds out whether runs can be computed there: the login works,
/// the system is one the worker is made for, the working folder can be written. Returns what
/// the machine has; a driver of a graphics card that does not answer is no reason to fail.
/// Nothing stays on the machine, and nothing is written to the list.
///
/// # Errors
///
/// [`MachineError::Remote`] if the machine cannot be reached or used, and
/// [`MachineError::Unfit`] if it has another system.
pub fn check_machine(
    machine: &SavedMachine,
    cancel: &Cancel,
) -> Result<MachineCheck, MachineError> {
    let mut runtime = runtime_for(machine)?;
    check_machine_with(&mut runtime, cancel)
}

/// [`check_machine`] with a runtime of the caller.
pub fn check_machine_with(
    runtime: &mut SshRuntime,
    cancel: &Cancel,
) -> Result<MachineCheck, MachineError> {
    let report = runtime.check_connection(cancel)?;
    if (report.system.as_str(), report.architecture.as_str()) != WORKER_SYSTEM {
        return Err(MachineError::Unfit {
            system: report.system,
            architecture: report.architecture,
        });
    }
    let sample = runtime.sample_memory(cancel)?;
    Ok(MachineCheck {
        at_unix: crate::clock::now_unix(),
        system: report.system.as_str().to_owned(),
        architecture: report.architecture.as_str().to_owned(),
        // A container may use less than the machine has.
        memory_mib: sample.ram_limit_mib.map_or(sample.ram_total_mib, |limit| {
            limit.min(sample.ram_total_mib)
        }),
        cards: report
            .gpus
            .into_iter()
            .map(|card| SavedCard {
                name: card.name,
                memory_mib: card.mem_total_mib,
            })
            .collect(),
        silent_driver: report.silent_driver,
    })
}

/// The way to `machine`, with the SSH client of the system. Nothing is started yet.
fn runtime_for(machine: &SavedMachine) -> Result<SshRuntime, MachineError> {
    let settings = limits::settings(system_ssh_client()?);
    let runtime = SshRuntime::new(machine.target()?, settings, limits::limits())?;
    Ok(runtime)
}

impl RemoteMachine {
    /// The machine `machine` of the list, with the worker for it in the file `worker` (see
    /// [`worker_for_machines`]). Nothing is started or connected yet.
    ///
    /// # Errors
    ///
    /// [`MachineError::NotChecked`] if it was not checked since its connection was entered:
    /// what it has is not known then.
    pub fn of(machine: &SavedMachine, worker: PathBuf) -> Result<Self, MachineError> {
        let check = machine.check.as_ref().ok_or(MachineError::NotChecked)?;
        let hardware = check.hardware();
        let runtime = runtime_for(machine)?;
        let (id, work_dir) = (
            runtime.machine_id().clone(),
            runtime.target().work_dir.clone(),
        );
        let ready = Self::new(
            machine.name.clone(),
            hardware,
            Box::new(runtime),
            id,
            work_dir,
            worker,
        );
        Ok(ready.with_connection(machine.id.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::worker_beside;
    use std::path::Path;

    /// The scripts that make the packages put it there, and the name of the program itself
    /// differs between the systems.
    #[test]
    fn the_worker_for_machines_lies_at_the_same_place_in_every_package() {
        for program in ["easylabs-gui", "easylabs-gui.exe", "easylabs"] {
            let folder = Path::new("a folder").join("EasyLabs");
            let wanted = folder.join("remote/linux-x86_64/easylabs-worker");
            assert_eq!(worker_beside(&folder.join(program)), wanted);
        }
        let bundle = Path::new("EasyLabs.app").join("Contents");
        assert_eq!(
            worker_beside(&bundle.join("MacOS/easylabs-gui")),
            bundle.join("Resources/remote/linux-x86_64/easylabs-worker")
        );
        let scripts = [
            include_str!("../../../../tools/package/package.sh"),
            include_str!("../../../../tools/package/package-macos.sh"),
            include_str!("../../../../tools/package/package.ps1"),
        ];
        let put = r#""$from/easylabs-worker" "$folder/remote/linux-x86_64""#;
        assert!(scripts[0].contains(put));
        assert!(scripts[1].contains("/remote/linux-x86_64/easylabs-worker"));
        assert!(scripts[2].contains(r"remote\linux-x86_64"));
    }
}
