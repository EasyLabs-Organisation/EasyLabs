//! Every combination of the files of a run, as the window gets it: a run of the real worker
//! in three segments, then for each combination a copy of its folder with changed files
//! (the cases of the core, `easylabs-core/tests/common/run_cases.rs`). The list of runs of the
//! gateway, the run table of the window, the details of a run and its continuation must each
//! give the state of the one table of the core.

mod common;
#[path = "../../easylabs-core/tests/common/run_cases.rs"]
mod run_cases;

use common::{Scratch, follow, live, new_project};
use easylabs_core::RunOptions;
use easylabs_ir::Event;
use easylabs_workbench::{Core, JobEnd, RunId, RunState, RunTable};
use run_cases::{
    Case, Expected, Lock, Source, copy_folder, every_case, hold, make, named, snapshot,
};

#[test]
fn every_combination_of_the_files_of_a_run_has_the_state_of_the_one_table_in_the_window() {
    let scratch = Scratch::new("state-table");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let opened = core.core().open_project(&project.folder).unwrap();
    let recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    let stop_at = |step| RunOptions {
        stop_after: Some(step),
        ..RunOptions::default()
    };
    let first = core.start_run_with(&project, &recipe, stop_at(10)).unwrap();
    assert_eq!(follow(&first.feed, |_| {}).1, JobEnd::Cancelled);
    let run = first.run.clone();
    let second = core.resume_run_with(&project, &run, stop_at(20)).unwrap();
    assert_eq!(follow(&second.feed, |_| {}).1, JobEnd::Cancelled);
    let run_folder = project.folder.join("runs").join(run.as_str());
    let source = Source {
        stopped: scratch.path("source/stopped"),
        finished: scratch.path("source/finished"),
    };
    copy_folder(&run_folder, &source.stopped);
    let third = core
        .resume_run_with(&project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(follow(&third.feed, |_| {}).1, JobEnd::Finished);
    copy_folder(&run_folder, &source.finished);

    let cases = every_case();
    for (number, chunk) in cases.chunks(48).enumerate() {
        let info = new_project(&core, &scratch.path(&format!("table-{number}")));
        let mut made: Vec<(RunId, Case, Expected)> = Vec::new();
        for (index, case) in chunk.iter().enumerate() {
            let name = format!("run-c{number:02}-{index:02}");
            let expected = make(*case, &source, &info.folder, &name);
            made.push((RunId::new(&name), *case, expected));
        }
        let mut locks = Vec::new();
        for (run, case, _) in &made {
            if case.lock == Lock::Held {
                locks.push(hold(&info.folder.join("runs").join(run.as_str())));
            }
        }
        let listed = core.runs(&info).unwrap();
        let unlisted = made
            .iter()
            .filter(|(_, _, expected)| *expected == Expected::Unlisted)
            .count();
        assert_eq!(listed.len(), made.len() - unlisted);
        let table = RunTable::from_summaries(&listed);
        for (run, case, expected) in &made {
            let what = named(*case);
            // A folder that holds no run is not listed, and it has no details.
            if *expected == Expected::Unlisted {
                assert!(
                    listed.iter().all(|summary| summary.run != *run),
                    "{what}: listed"
                );
                assert!(table.rows().iter().all(|row| row.run != *run), "{what}");
                let detail = core.run_detail(&info, run);
                assert_eq!(
                    detail.map(drop).map_err(|error| error.code),
                    Err("EL-CORE-006".to_owned()),
                    "{what}"
                );
                continue;
            }
            let state = match expected {
                Expected::Unlisted => unreachable!("handled above"),
                Expected::Running => RunState::Running,
                Expected::Interrupted { .. } => RunState::Interrupted,
                Expected::Cancelled { .. } => RunState::Cancelled,
                Expected::Finished => RunState::Finished,
                Expected::Damaged => RunState::Damaged,
            };
            let summary = listed.iter().find(|summary| summary.run == *run).unwrap();
            assert_eq!(summary.state, state, "{what}: {:?}", summary.problem);
            assert_eq!(
                summary.problem.is_some(),
                state == RunState::Damaged,
                "{what}"
            );
            let free = case.lock == Lock::Free;
            assert_eq!(
                summary.resumable,
                expected.resumes_from().is_some() && free,
                "{what}"
            );
            let row = table.rows().iter().find(|row| row.run == *run).unwrap();
            assert_eq!(row.state, state, "{what}: the run table");
            let detail = core.run_detail(&info, run);
            let readable =
                state != RunState::Damaged && case.manifest != run_cases::Manifest::Missing;
            assert_eq!(detail.is_ok(), readable, "{what}: {detail:?}");
        }

        for (run, case, expected) in &made {
            let what = named(*case);
            let folder = info.folder.join("runs").join(run.as_str());
            let before = snapshot(&folder);
            let resumed = core.resume_run(&info, run, false);
            match (expected.resumes_from(), case.lock) {
                (Some(from), Lock::Free) => {
                    let ticket = resumed.unwrap_or_else(|error| panic!("{what}: {error}"));
                    let (seen, end) = follow(&ticket.feed, |_| {});
                    assert_eq!(end, JobEnd::Finished, "{what}");
                    assert!(
                        matches!(seen.first(), Some(Event::Started { step, .. }) if *step == from),
                        "{what}: continued from {:?}",
                        seen.first()
                    );
                }
                _ => {
                    let error = match resumed {
                        Err(error) => error,
                        Ok(ticket) => {
                            panic!(
                                "{what}: continued, ending {:?}",
                                follow(&ticket.feed, |_| {})
                            )
                        }
                    };
                    match (case.lock, expected) {
                        (Lock::Held, _) => assert_eq!(error.code, "EL-CORE-005", "{what}"),
                        (Lock::Free, Expected::Finished) => {
                            assert_eq!(error.code, "EL-CORE-007", "{what}");
                        }
                        _ => assert!(error.code.starts_with("EL-"), "{what}: {error}"),
                    }
                    assert!(
                        snapshot(&folder) == before,
                        "{what}: the refusal changed the run"
                    );
                }
            }
        }
        drop(locks);
    }
}
