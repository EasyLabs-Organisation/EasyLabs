//! The command that deletes a run, and what it says of everything that had to do with it.

use crate::{
    args::Invocation,
    commands::{project, shown, tell_names},
};
use easylabs_core::{Core, CoreError, RunRemoval};

/// `remove-run`: deletes a run with everything in its folder, and says what needed it.
pub fn remove(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let run_id = invocation.text("run", "");
    let removal = core.remove_run(&project, run_id)?;
    println!(
        "deleted the run {} ({} bytes); the data, the graph and the recipe stay",
        shown(run_id),
        removal.bytes
    );
    tell_used(&removal);
    Ok(())
}

/// What had to do with the run that was deleted, and what is left of it for now.
fn tell_used(removal: &RunRemoval) {
    let used = &removal.used;
    for (what, names) in [
        (
            "runs and groups that cannot go on without it",
            &used.needed_by,
        ),
        (
            "recipes that begin with it and need another start",
            &used.recipes,
        ),
        (
            "runs that build on it; they stay, but which data they learned from first is no longer \
             known",
            &used.built_on_by,
        ),
        (
            "groups in which its seed counts as not computed yet",
            &used.groups,
        ),
        (
            "machines on which files of it may still lie; they stay there",
            &used.machines,
        ),
        (
            "files another program holds; they go when the project is opened again in the window, \
             or with the next run that is deleted",
            &removal.left,
        ),
    ] {
        tell_names(what, names);
    }
}
