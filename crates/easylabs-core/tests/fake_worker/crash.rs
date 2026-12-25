//! The core as a program of its own that ends hard at one of its crash points. Started with
//! `--crash-core <point> <settings> <project> <recipe> <run>`, it arms the point, starts a
//! new run of the recipe (with `<run>` = `new`) or continues the run `<run>`, with the
//! honest fake worker, and waits for the job to end. A core that reaches the point ends with
//! [`crash_points::CRASHED`]; one that passes every point ends with 0 and says how many it
//! passed.

use crate::common::{config, no_worker};
use easylabs_core::{Core, CoreError, Project, RunOptions, WorkerProgram, crash_points};
use std::{path::Path, process::ExitCode};

pub fn core(arguments: &[String]) -> ExitCode {
    let [point, settings, project, recipe, run] = arguments else {
        return ExitCode::from(2);
    };
    let Ok(point) = point.parse::<u64>() else {
        return ExitCode::from(2);
    };
    let worker = WorkerProgram {
        program: std::env::current_exe().unwrap(),
        arguments: vec!["--fake-worker".into(), "good".into()],
    };
    let core = Core::new(config(Path::new(settings), worker));
    let project = core.open_project(Path::new(project)).unwrap();
    crash_points::arm(point);
    let job = if run == "new" {
        let recipe = core.load_recipe(&project, recipe).unwrap();
        core.start_run(&project, &recipe, RunOptions::default())
    } else {
        core.resume_run(&project, run, RunOptions::default())
    };
    let end = match job {
        Ok(job) => format!("{:?}", job.wait_with(&mut |_| {})),
        Err(error) => format!("refused: {error}"),
    };
    println!("passed {} points: {end}", crash_points::passed());
    ExitCode::SUCCESS
}

/// Started with `--crash-removal <point> <settings> <project> <run>`, the core arms the point and
/// removes the run. It ends as [`core`] does.
pub fn removal(arguments: &[String]) -> ExitCode {
    removes(arguments, |core, project, run| {
        core.remove_run(project, run)
            .map(|removal| format!("{removal:?}"))
    })
}

/// Started with `--crash-spare <point> <settings> <project> <run>`, the core arms the point and
/// removes the checkpoints of the run that nothing needs. It ends as [`core`] does.
pub fn spare(arguments: &[String]) -> ExitCode {
    removes(arguments, |core, project, run| {
        let spare = core.spare_checkpoints(project, run, None)?;
        core.remove_spare_checkpoints(project, run, &spare.files)
            .map(|removal| format!("{removal:?}"))
    })
}

fn removes(
    arguments: &[String],
    remove: fn(&Core, &Project, &str) -> Result<String, CoreError>,
) -> ExitCode {
    let [point, settings, project, run] = arguments else {
        return ExitCode::from(2);
    };
    let Ok(point) = point.parse::<u64>() else {
        return ExitCode::from(2);
    };
    let core = Core::new(config(Path::new(settings), no_worker()));
    let project = core.open_project(Path::new(project)).unwrap();
    crash_points::arm(point);
    let end = match remove(&core, &project, run) {
        Ok(removal) => removal,
        Err(error) => format!("refused: {error}"),
    };
    println!("passed {} points: {end}", crash_points::passed());
    ExitCode::SUCCESS
}
