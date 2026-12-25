//! The settings of the core for the program of the window.

use easylabs_core::{CoreConfig, WorkerProgram, WorkerTimes, own_program};
use easylabs_ir::Hardware;
use easylabs_workbench::CoreFailure;
use std::{env, path::PathBuf, time::Duration};

/// How long the core waits for a worker at each point before it ends it: the times of the
/// command line, generous for a slow machine, and still ending a worker that hangs.
pub const TIMES: WorkerTimes = WorkerTimes {
    greeting: Duration::from_secs(120),
    answer: Duration::from_secs(600),
    silence: Duration::from_secs(900),
    cancel: Duration::from_secs(60),
    exit: Duration::from_secs(30),
};

/// The environment variable that names the worker program, as for the command line.
pub const WORKER_VARIABLE: &str = "EASYLABS_WORKER";

/// The settings of the core for a program with the settings folder `settings`: the worker
/// named by `EASYLABS_WORKER`, else `easylabs-worker` next to the program, and the memory
/// of this machine. A worker that is missing is reported when the core first needs it.
pub fn program_config(settings: PathBuf) -> Result<CoreConfig, CoreFailure> {
    let worker = match env::var_os(WORKER_VARIABLE) {
        Some(program) => PathBuf::from(program),
        None => {
            let own = own_program().map_err(|error| {
                CoreFailure::other(
                    "EL-CORE-009",
                    format!("the folder of this program is not known: {error}"),
                )
            })?;
            own.with_file_name(format!("easylabs-worker{}", env::consts::EXE_SUFFIX))
        }
    };
    let memory_mib = easylabs_caps::machine_memory_mib().map_err(|error| {
        CoreFailure::other(
            error.code(),
            format!("the memory of this machine could not be read: {error}"),
        )
    })?;
    Ok(CoreConfig {
        settings,
        hardware: Hardware { memory_mib },
        worker: WorkerProgram::new(worker),
        times: TIMES,
    })
}
