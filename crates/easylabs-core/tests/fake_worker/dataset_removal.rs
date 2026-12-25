//! The scenarios of removing a dataset that runs use: it stays while one computes with it, and
//! what was computed stays readable without it.

use super::{Lab, finish, finished_run, hold_lock, lock_frees};
use easylabs_core::{Core, DatasetUse, JobEnd, JobMessage};
use easylabs_ir::Event;
use std::{fs, time::Duration};

/// The dataset of the template.
const TINY: &str = "tiny";

fn used(lab: &Lab, core: &Core) -> DatasetUse {
    core.dataset_use(&lab.project, TINY, &|| false).unwrap()
}

/// Whether every file of the dataset is there.
fn is_there(lab: &Lab) -> bool {
    ["tiny.json", "tiny/train.txt", "tiny/validation.txt"]
        .iter()
        .all(|file| lab.project.folder.join("data").join(file).is_file())
}

/// `core` refuses to remove the dataset and names `run`, and every file stays.
fn refused(lab: &Lab, core: &Core, run: &str) {
    let error = core.remove_dataset(&lab.project, TINY).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-030", "{error}");
    assert!(error.to_string().contains(run), "{error}");
    assert!(is_there(lab));
}

/// A run that was stopped after ten steps, whose job let go of it.
fn stopped_run(lab: &Lab, core: &Core) -> String {
    let job = lab.start(core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let_go(lab, job.run_id());
    job.run_id().to_owned()
}

/// Waits until no job holds `run`.
fn let_go(lab: &Lab, run: &str) {
    let lock = lab.run_path(run).join("run.lock");
    assert!(lock_frees(&lock, Duration::from_secs(20)), "{run}");
}

pub fn kept_while_a_run_computes() {
    let lab = Lab::new("data-in-use");
    // The worker does not finish before it is cancelled, however long the checks below take.
    let core = lab.core("until-cancel");
    let job = lab.start(&core, None);
    loop {
        match job.next(Duration::from_secs(20)) {
            Some(JobMessage::Event(Event::Step { .. })) => break,
            Some(JobMessage::Event(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    let run = job.run_id().to_owned();
    // Another core sees it as another program would.
    let other = lab.core("good");
    for core in [&core, &other] {
        let used = used(&lab, core);
        assert_eq!(used.running, [run.as_str()], "{used:?}");
        assert!(used.unfinished.is_empty(), "{used:?}");
        refused(&lab, core, &run);
    }
    // Once it is stopped, the person decides.
    core.cancel_job(job.job()).unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let_go(&lab, &run);
    let removal = other.remove_dataset(&lab.project, TINY).unwrap();
    assert_eq!(removal.files, 3);
    assert_eq!(removal.used.unfinished, [run]);
}

pub fn kept_for_a_run_nobody_can_see() {
    let lab = Lab::new("data-unseen");
    let core = lab.core("good");
    // A job that has just begun: it holds its run and has not written what it reads.
    fs::create_dir_all(lab.run_path("begun")).unwrap();
    fs::write(lab.run_path("begun").join("run.lock"), b"").unwrap();
    assert_eq!(used(&lab, &core).running, Vec::<String>::new());
    let lock = hold_lock(&lab, "begun");
    assert_eq!(used(&lab, &core).running, ["begun"]);
    refused(&lab, &core, "begun");
    drop(lock);
    // A run whose note about another machine cannot be read may still compute there.
    let run = stopped_run(&lab, &core);
    assert_eq!(used(&lab, &core).unfinished, [run.as_str()]);
    fs::write(lab.run_path(&run).join("remote.json"), b"").unwrap();
    let there = used(&lab, &core);
    assert_eq!(there.running, [run.as_str()], "{there:?}");
    refused(&lab, &core, &run);
}

pub fn runs_outlive_it() {
    let lab = Lab::new("data-removed");
    let core = lab.core("good");
    let done = finished_run(&lab, &core);
    let_go(&lab, &done);
    let stopped = stopped_run(&lab, &core);
    let group = core
        .create_seed_group(&lab.project, "recipes/default.json", &[1, 2])
        .unwrap();
    let runs = core.runs(&lab.project).unwrap();
    let details = [&done, &stopped].map(|run| core.run_detail(&lab.project, run).unwrap());

    let expected = DatasetUse {
        unfinished: vec![stopped.clone(), group.group_id.clone()],
        finished: vec![done.clone()],
        recipes: vec!["recipes/default.json".to_owned()],
        ..DatasetUse::default()
    };
    assert_eq!(used(&lab, &core), expected);
    let removal = core.remove_dataset(&lab.project, TINY).unwrap();
    assert_eq!((removal.files, removal.used), (3, expected));
    assert!(!lab.project.folder.join("data/tiny").exists());

    // The runs, what they recorded and the group read as before.
    assert_eq!(core.runs(&lab.project).unwrap(), runs);
    for (run, before) in [&done, &stopped].into_iter().zip(details) {
        assert_eq!(core.run_detail(&lab.project, run).unwrap(), before, "{run}");
    }
    let again = core.seed_group(&lab.project, &group.group_id).unwrap();
    assert_eq!(again.seeds(), [1, 2]);
}
