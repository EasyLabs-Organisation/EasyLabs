//! Every state the core keeps for a run, as the window gets it: a run of the real worker,
//! then its folder brought into the state the way it happens outside a test (a job that
//! holds the run, a program that stopped without a word, a failure, damaged files).

mod common;

use common::{Scratch, follow, live, new_project};
use easylabs_core::RunOptions;
use easylabs_ir::{DatasetManifest, Event, JsonFile as _};
use easylabs_live::LiveCore;
use easylabs_workbench::{
    ChangedInput, Core, JobEnd, ProjectInfo, RunId, RunState, RunSummary, RunTable, TaskContext,
};
use std::{collections::BTreeSet, fs, path::PathBuf};

/// A project with one run of the template recipe that stopped after `stop_after` steps,
/// or ran to its end.
fn project_with_run(
    name: &str,
    stop_after: Option<u64>,
) -> (Scratch, LiveCore, ProjectInfo, RunId) {
    let scratch = Scratch::new(name);
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let opened = core.core().open_project(&project.folder).unwrap();
    let recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    let ticket = core
        .start_run_with(
            &project,
            &recipe,
            RunOptions {
                stop_after,
                ..RunOptions::default()
            },
        )
        .unwrap();
    let (_, end) = follow(&ticket.feed, |_| {});
    let expected = if stop_after.is_some() {
        JobEnd::Cancelled
    } else {
        JobEnd::Finished
    };
    assert_eq!(end, expected);
    (scratch, core, project, ticket.run)
}

fn run_folder(project: &ProjectInfo, run: &RunId) -> PathBuf {
    project.folder.join("runs").join(run.as_str())
}

/// The one run of the project, as the gateway and the run table show it.
fn shown(core: &LiveCore, project: &ProjectInfo) -> RunSummary {
    let mut runs = core.runs(project).unwrap();
    assert_eq!(runs.len(), 1);
    let table = RunTable::from_summaries(&runs);
    assert_eq!(table.rows().len(), 1);
    assert_eq!(table.rows()[0].state, runs[0].state);
    assert_eq!(table.rows()[0].problem, runs[0].problem);
    assert_eq!(table.rows()[0].seed, runs[0].seed);
    runs.remove(0)
}

/// Replaces the last line of the event log of `run` with `last`, or removes it.
fn change_last_event(project: &ProjectInfo, run: &RunId, last: Option<Event>) {
    let log = run_folder(project, run).join("events.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    let removed = lines.pop().unwrap();
    assert!(removed.contains("cancelled"), "{removed}");
    let mut changed: String = lines.iter().map(|line| format!("{line}\n")).collect();
    if let Some(event) = last {
        changed.push_str(event.to_line().unwrap().trim_end());
        changed.push('\n');
    }
    fs::write(&log, changed).unwrap();
}

/// The window puts it into the list in place of what it knew of the run before.
#[test]
fn a_run_that_is_read_alone_is_as_the_list_has_it() {
    let (_scratch, core, project, _) = project_with_run("state-alone", None);
    let damaged = run_folder(&project, &RunId::new("run-damaged"));
    fs::create_dir_all(&damaged).unwrap();
    fs::write(damaged.join("manifest.json"), "{ not json").unwrap();
    let all = core.runs(&project).unwrap();
    assert_eq!(all.len(), 2);
    for one in all {
        let among = BTreeSet::from([one.run.clone(), RunId::new("run-gone")]);
        let read = core.runs_among(&project, &among, &TaskContext::detached());
        assert_eq!(read.unwrap(), [one]);
    }
}

#[test]
fn a_run_a_job_holds_is_running() {
    let (_scratch, core, project, run) = project_with_run("state-running", Some(3));
    // A job of another program works on the run: it holds the lock of the run, and the log
    // has no end yet. A lock alone proves nothing: a run whose log ended stays in the state
    // its log names, also under a lock.
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(run_folder(&project, &run).join("run.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    assert_eq!(shown(&core, &project).state, RunState::Cancelled);
    change_last_event(&project, &run, None);
    let summary = shown(&core, &project);
    assert_eq!(summary.state, RunState::Running);
    assert!(!summary.state.can_resume());
    assert!(!summary.resumable);
    assert!(!summary.state.has_result());
    let error = core.resume_run(&project, &run, false).unwrap_err();
    assert_eq!(error.code, "EL-CORE-005", "{error}");
    lock.unlock().unwrap();
    assert_eq!(shown(&core, &project).state, RunState::Interrupted);
}

#[test]
fn a_run_whose_program_stopped_without_a_word_is_interrupted() {
    let (_scratch, core, project, run) = project_with_run("state-interrupted", Some(3));
    change_last_event(&project, &run, None);
    let summary = shown(&core, &project);
    assert_eq!(summary.state, RunState::Interrupted);
    assert!(summary.state.can_resume());
    assert!(summary.resumable);
    assert!(!summary.state.has_result());
    assert_eq!(summary.problem, None);
    let ticket = core.resume_run(&project, &run, false).unwrap();
    let (_, end) = follow(&ticket.feed, |_| {});
    assert_eq!(end, JobEnd::Finished);
    assert_eq!(shown(&core, &project).state, RunState::Finished);
}

#[test]
fn a_run_that_reached_its_last_step_is_finished() {
    let (_scratch, core, project, run) = project_with_run("state-finished", None);
    let summary = shown(&core, &project);
    assert_eq!(summary.state, RunState::Finished);
    assert!(summary.state.has_result());
    assert!(!summary.state.can_resume());
    assert!(!summary.resumable);
    assert_eq!(summary.last_step, Some(30));
    let recipe = core.run_detail(&project, &run).unwrap().recipe;
    assert_eq!(summary.seed, Some(recipe.seed), "the list names the seed");
    assert_eq!(summary.graph, Some(recipe.graph));
    let error = core.resume_run(&project, &run, false).unwrap_err();
    assert_eq!(error.code, "EL-CORE-007", "{error}");
}

#[test]
fn a_run_that_stopped_with_an_error_is_failed() {
    let (_scratch, core, project, run) = project_with_run("state-failed", Some(3));
    change_last_event(
        &project,
        &run,
        Some(Event::Failed {
            step: 3,
            code: "EL-ENG-100".to_owned(),
            message: "the device ran out of memory".to_owned(),
        }),
    );
    let summary = shown(&core, &project);
    assert_eq!(summary.state, RunState::Failed, "{:?}", summary.problem);
    assert!(summary.state.can_resume());
    assert!(summary.resumable);
    assert!(!summary.state.has_result());
    assert_eq!(summary.problem, None, "a failed run is not damaged");
}

#[test]
fn a_run_stopped_on_request_is_cancelled() {
    let (_scratch, core, project, _run) = project_with_run("state-cancelled", Some(3));
    let summary = shown(&core, &project);
    assert_eq!(summary.state, RunState::Cancelled);
    assert!(summary.state.can_resume());
    assert!(summary.resumable);
    assert!(!summary.state.has_result());
    assert_eq!(summary.last_step, Some(3));
}

#[test]
fn a_run_with_damaged_files_is_damaged_and_says_why() {
    let (_scratch, core, project, run) = project_with_run("state-damaged", None);
    fs::write(run_folder(&project, &run).join("manifest.json"), "{").unwrap();
    let summary = shown(&core, &project);
    assert_eq!(summary.state, RunState::Damaged);
    assert!(
        !summary.state.has_result(),
        "a damaged run never counts as finished"
    );
    assert!(!summary.state.can_resume());
    assert!(!summary.resumable);
    let problem = summary.problem.unwrap();
    assert!(problem.code.starts_with("EL-"), "{problem}");
    assert!(
        !problem.message.contains(&*project.folder.to_string_lossy()),
        "the message names the file inside the project: {problem}"
    );
}

/// Of a run whose recipe cannot be read, nobody knows what it trains.
#[test]
fn a_run_without_a_readable_recipe_names_no_graph_and_no_seed() {
    let (_scratch, core, project, run) = project_with_run("state-no-recipe", Some(3));
    assert!(shown(&core, &project).seed.is_some());
    fs::write(run_folder(&project, &run).join("recipe.json"), "{").unwrap();
    let summary = shown(&core, &project);
    assert_eq!(summary.state, RunState::Damaged);
    assert_eq!((summary.graph, summary.seed), (None, None));
}

/// Another run of the recipe of a run repeats it only while the project has what it was made from.
/// What is gone is not there as it was either.
#[test]
fn what_is_no_longer_as_it_was_for_a_run_is_named() {
    let (_scratch, core, project, run) = project_with_run("state-changed-since", None);
    let changed = || {
        core.changed_since_run(&project, &run, &TaskContext::detached())
            .unwrap()
    };
    assert_eq!(changed(), None);
    let recipe = core.run_detail(&project, &run).unwrap().recipe;
    for (file, input) in [
        (&recipe.graph, ChangedInput::Graph),
        (&recipe.data, ChangedInput::Data),
    ] {
        let path = project.folder.join(file);
        let before = fs::read_to_string(&path).unwrap();
        let other = before.replacen("\"name\": \"", "\"name\": \"other-", 1);
        assert_ne!(other, before, "{file} has a name");
        fs::write(&path, other).unwrap();
        assert_eq!(changed(), Some(input), "{file}");
        fs::remove_file(&path).unwrap();
        assert_eq!(changed(), Some(input), "{file} is gone");
        fs::write(&path, before).unwrap();
        assert_eq!(changed(), None, "{file} is as it was again");
    }
}

/// The description of a dataset says what is in its files. A run that would read another text, or
/// none, ends at once with an error.
#[test]
fn a_file_of_the_data_that_is_gone_or_another_one_is_named_too() {
    let (_scratch, core, project, run) = project_with_run("state-changed-data", None);
    let changed = || {
        core.changed_since_run(&project, &run, &TaskContext::detached())
            .unwrap()
    };
    let recipe = core.run_detail(&project, &run).unwrap().recipe;
    let bytes = fs::read(project.folder.join(&recipe.data)).unwrap();
    let dataset = DatasetManifest::from_json(&bytes).unwrap();
    let file = |part: &str| {
        let mut splits = dataset.splits.iter();
        let split = splits.find(|split| split.name == part).unwrap();
        project.folder.join(&split.file)
    };
    let learned = file("train");
    let before = fs::read(&learned).unwrap();
    let mut other = before.clone();
    other[0] ^= 1;
    fs::write(&learned, other).unwrap();
    assert_eq!(changed(), Some(ChangedInput::Data), "as long as before");
    fs::remove_file(&learned).unwrap();
    assert_eq!(changed(), Some(ChangedInput::Data), "gone");
    fs::write(&learned, before).unwrap();
    // A run on text does not read what is kept as unseen.
    fs::remove_file(file("validation")).unwrap();
    assert_eq!(changed(), None);
}
