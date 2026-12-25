//! The scenarios of removing a run: one that computes stays, here and elsewhere; every other one
//! goes whole, also a damaged one and one whose removal is ended hard at any point; and what had
//! to do with it, another run or a group of runs, stays readable.

use super::{
    Lab, copy_folder, finish, finished_run, folder_listing, held, hold_lock, listed, lock_frees,
    none_of, run_folders, starting_from,
};
use crate::run_cases::{self, Case, Lock, Source};
use easylabs_core::{
    Core, CoreError, GROUPS_FOLDER, JobEnd, JobMessage, RunOptions, RunState, RunUse, SeedGroup,
};
use easylabs_ir::{Event, JsonFile as _, Recipe};
use std::{fs, path::PathBuf, time::Duration};

fn used(lab: &Lab, core: &Core, runs: &[&str]) -> Result<RunUse, CoreError> {
    let runs: Vec<String> = runs.iter().map(|run| (*run).to_owned()).collect();
    core.run_use(&lab.project, &runs, &|| false)
}

/// `core` refuses to remove `run` with `code`, before anybody is asked and after, and leaves it
/// as it is. Returns the message.
#[track_caller]
fn refused(lab: &Lab, core: &Core, run: &str, code: &str) -> String {
    let before = folder_listing(&lab.run_path(run));
    let asked = used(lab, core, &[run]).unwrap_err();
    assert_eq!(asked.code(), code, "{asked}");
    let error = core.remove_run(&lab.project, run).unwrap_err();
    assert_eq!(error.code(), code, "{error}");
    assert_eq!(folder_listing(&lab.run_path(run)), before);
    error.to_string()
}

/// Removes `run`, of which nothing stays.
#[track_caller]
fn removed(lab: &Lab, core: &Core, run: &str) -> RunUse {
    let removal = core.remove_run(&lab.project, run).unwrap();
    assert!(removal.bytes > 0 && removal.bytes == removal.used.bytes);
    assert_eq!(removal.left, Vec::<String>::new());
    // The name of another run can begin with this one.
    let rest = format!("-{run}");
    let of_it = |name: &String| name == run || (name.starts_with('.') && name.ends_with(&rest));
    assert!(!run_folders(lab).iter().any(of_it));
    let gone = core.run_detail(&lab.project, run).unwrap_err();
    assert_eq!(gone.code(), "EL-CORE-006", "{gone}");
    removal.used
}

/// Waits until no job holds `run`.
pub fn let_go(lab: &Lab, run: &str) {
    let lock = lab.run_path(run).join("run.lock");
    assert!(lock_frees(&lock, Duration::from_secs(20)), "{run}");
}

/// A run of `recipe` that was stopped after `steps` steps, whose job let go of it.
pub fn stopped_run(lab: &Lab, core: &Core, recipe: &Recipe, steps: u64) -> String {
    let options = RunOptions {
        stop_after: Some(steps),
        ..RunOptions::default()
    };
    let job = core.start_run(&lab.project, recipe, options).unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let_go(lab, job.run_id());
    job.run_id().to_owned()
}

/// Computes the next run of `group`, whose job then let go of it.
fn next_of(lab: &Lab, core: &Core, group: &SeedGroup) -> Option<(u64, String)> {
    let next = core
        .next_seed_group_run(&lab.project, &group.group_id, RunOptions::default())
        .unwrap();
    next.map(|(seed, job)| {
        assert_eq!(finish(&job).1, JobEnd::Finished);
        let_go(lab, job.run_id());
        (seed, job.run_id().to_owned())
    })
}

/// The seeds of `group` with whether each has a run.
fn seeds_of(lab: &Lab, core: &Core, group: &SeedGroup) -> Vec<(u64, bool)> {
    let shown = core.seed_group(&lab.project, &group.group_id).unwrap();
    let members = shown.members.iter();
    members
        .map(|member| (member.seed, member.run.is_some()))
        .collect()
}

/// How a file names `run`, whose name can be the beginning of another one.
fn in_file(run: &str) -> String {
    format!("\"{run}\"")
}

/// The file of `group`.
fn file_of(lab: &Lab, group: &SeedGroup) -> PathBuf {
    let name = format!("{}.json", group.group_id);
    lab.project.folder.join(GROUPS_FOLDER).join(name)
}

pub fn kept_while_it_computes() {
    let lab = Lab::new("removal-computes");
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
        // Its files change while it computes, so only the answers are looked at.
        let asked = used(&lab, core, &[&run]).unwrap_err();
        assert_eq!(asked.code(), "EL-CORE-005", "{asked}");
        let error = core.remove_run(&lab.project, &run).unwrap_err();
        assert_eq!(error.code(), "EL-CORE-005", "{error}");
    }
    core.cancel_job(job.job()).unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let_go(&lab, &run);
    assert_eq!(listed(&lab, &other, &run).state, RunState::Cancelled);
    removed(&lab, &other, &run);
    assert!(core.runs(&lab.project).unwrap().is_empty());
}

pub fn kept_while_it_may_compute_elsewhere() {
    let lab = Lab::new("removal-elsewhere");
    let core = lab.core("good");
    let run = stopped_run(&lab, &core, &lab.recipe, 10);
    let note = lab.run_path(&run).join("remote.json");
    let noted = |left: &str| {
        let text = format!(
            "{{\"schema_version\":1,\"machine\":\"workshop\",\"connection\":\"c-1\",\"place\":\
             \"easylabs-run-1-part1-1f\",\"segment\":1,\"left\":\"{left}\"}}"
        );
        fs::write(&note, text).unwrap();
    };
    noted("run");
    let said = refused(&lab, &core, &run, "EL-CORE-196");
    assert!(
        said.contains("workshop") && said.contains(run.as_str()),
        "{said}"
    );
    // Nobody can say where it is.
    fs::write(&note, b"").unwrap();
    refused(&lab, &core, &run, "EL-CORE-189");
    // Files that nothing computes with any more are told, and stay there.
    noted("files");
    assert_eq!(removed(&lab, &core, &run).machines, ["workshop"]);

    // Whoever gives the run up there can remove it.
    for left in ["run", ""] {
        let run = stopped_run(&lab, &core, &lab.recipe, 10);
        let note = lab.run_path(&run).join("remote.json");
        let text = format!(
            "{{\"schema_version\":1,\"machine\":\"workshop\",\"connection\":\"c-1\",\"place\":\
             \"easylabs-run-1-part1-1f\",\"segment\":1,\"left\":\"{left}\"}}"
        );
        fs::write(&note, text).unwrap();
        assert!(used(&lab, &core, &[&run]).is_err());
        core.give_up_run(&lab.project, &run).unwrap();
        assert_eq!(removed(&lab, &core, &run).machines, Vec::<String>::new());
    }
}

/// Every seventh combination of the files of a run: seven divides none of the numbers of kinds,
/// so every kind of every file comes with many of every other.
const SAMPLE: usize = 7;

/// Whatever state the files of a run are in, damaged, incomplete or without a record, it goes
/// whole; and while a job holds it, it stays as it is.
pub fn goes_in_every_state() {
    let lab = Lab::new("removal-states");
    let core = lab.core("good");
    let run = stopped_run(&lab, &core, &lab.recipe, 10);
    let second = RunOptions {
        stop_after: Some(20),
        ..RunOptions::default()
    };
    let job = core.resume_run(&lab.project, &run, second).unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let source = Source {
        stopped: lab.scratch.path("source/stopped"),
        finished: lab.scratch.path("source/finished"),
    };
    copy_folder(&lab.run_path(&run), &source.stopped);
    let job = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Finished);
    copy_folder(&lab.run_path(&run), &source.finished);
    let_go(&lab, &run);
    removed(&lab, &core, &run);

    let mut problems = Vec::new();
    for lock in [Lock::Free, Lock::Held] {
        let cases = run_cases::every_case()
            .into_iter()
            .filter(|case| case.lock == lock);
        let sample: Vec<Case> = cases.step_by(SAMPLE).collect();
        assert!(sample.len() > 150, "{}", sample.len());
        for (number, case) in sample.into_iter().enumerate() {
            let name = format!("run-c{number:03}");
            run_cases::make(case, &source, &lab.project.folder, &name);
            let folder = lab.run_path(&name);
            let holder = (lock == Lock::Held).then(|| run_cases::hold(&folder));
            let before = run_cases::snapshot(&folder);
            let removal = core.remove_run(&lab.project, &name);
            let what = run_cases::named(case);
            match (&removal, lock) {
                (Ok(removal), Lock::Free) => {
                    if folder.exists() || !removal.left.is_empty() {
                        problems.push(format!("{what}: something stayed: {removal:?}"));
                    }
                }
                (Err(error), Lock::Held) if error.code() == "EL-CORE-005" => {
                    if run_cases::snapshot(&folder) != before {
                        problems.push(format!("{what}: the refusal changed the run"));
                    }
                }
                _ => problems.push(format!("{what}: {removal:?}")),
            }
            drop(holder);
            let _ = fs::remove_dir_all(&folder);
        }
    }
    assert!(run_folders(&lab).is_empty(), "{:?}", run_folders(&lab));
    none_of(problems);
}

/// Starts the core of `lab` as a program of its own that removes something of `run`, as `mode`
/// says, and ends hard at the crash point `point`. Returns whether it did, and what it wrote.
pub fn crash_removal(lab: &Lab, mode: &str, point: u64, run: &str) -> (bool, String) {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .arg(mode)
        .arg(point.to_string())
        .arg(lab.scratch.path("settings"))
        .arg(&lab.project.folder)
        .arg(run)
        .output()
        .unwrap();
    let said = format!(
        "{} {}",
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    match output.status.code() {
        Some(easylabs_core::crash_points::CRASHED) => (true, said),
        Some(0) => (false, said),
        other => panic!("the core ended with {other:?}: {said}"),
    }
}

/// What is wrong once a program that removed the first run of `group` ended (`said` says where),
/// if anything is: the run is whole or gone, the group says the same, and whoever opens the
/// project or removes something next clears the rest away.
fn after_the_end(
    lab: &Lab,
    group: &SeedGroup,
    run: &str,
    whole: &[(String, u64)],
    said: &str,
) -> Result<bool, String> {
    let core = lab.core("good");
    let there = lab.run_path(run).exists();
    if there && folder_listing(&lab.run_path(run)) != whole {
        return Err(format!("{said}: half of the run is there"));
    }
    let runs = core.runs(&lab.project).unwrap();
    let state = runs.iter().find(|summary| summary.run_id == run);
    let expected = there.then_some(RunState::Finished);
    if state.map(|summary| summary.state) != expected {
        return Err(format!("{said}: it is listed as {state:?}"));
    }
    if runs
        .iter()
        .any(|summary| summary.run_id.contains("removed"))
    {
        return Err(format!("{said}: a rest is listed: {runs:?}"));
    }
    let shown = core.seed_group(&lab.project, &group.group_id);
    let seen = match &shown {
        Ok(shown) => shown.members[0].run.is_some(),
        // The last run of a group takes the group with it.
        Err(error) if error.code() == "EL-CORE-105" => false,
        Err(error) => return Err(format!("{said}: the group cannot be read: {error}")),
    };
    if seen != there {
        return Err(format!("{said}: the group says {seen}, the folder {there}"));
    }
    core.finish_run_removals(&lab.project)
        .map_err(|error| format!("{said}: {error}"))?;
    let rest: Vec<String> = run_folders(lab)
        .into_iter()
        .filter(|name| name.starts_with('.'))
        .collect();
    if !rest.is_empty() {
        return Err(format!("{said}: {rest:?} stays"));
    }
    if !there {
        let named = fs::read_to_string(file_of(lab, group)).unwrap_or_default();
        if named.contains(&in_file(run)) {
            return Err(format!("{said}: the group still names the run: {named}"));
        }
    }
    Ok(there)
}

/// A removal that ends hard before any of its steps, every step and not a sample, each time from
/// the same files, for the first run of a group with the seeds `seeds`.
fn ended_at_every_point(name: &str, seeds: &[u64]) {
    let lab = Lab::new(name);
    let core = lab.core("good");
    let group = core
        .create_seed_group(&lab.project, "recipes/default.json", seeds)
        .unwrap();
    let (_, run) = next_of(&lab, &core, &group).unwrap();
    while next_of(&lab, &core, &group).is_some() {}
    let kept = lab.scratch.path("kept-run");
    copy_folder(&lab.run_path(&run), &kept);
    let whole = folder_listing(&kept);
    let of_the_group = fs::read(file_of(&lab, &group)).unwrap();
    let mut problems = Vec::new();
    let (mut whole_after, mut gone_after) = (0, 0);
    let mut point = 1;
    loop {
        let _ = fs::remove_dir_all(lab.run_path(&run));
        copy_folder(&kept, &lab.run_path(&run));
        fs::write(file_of(&lab, &group), &of_the_group).unwrap();
        let (crashed, said) = crash_removal(&lab, "--crash-removal", point, &run);
        match after_the_end(&lab, &group, &run, &whole, &said) {
            Ok(true) if !crashed => problems.push(format!("{said}: the run is still there")),
            Ok(true) => whole_after += 1,
            Ok(false) => gone_after += 1,
            Err(problem) => problems.push(problem),
        }
        if !crashed {
            break;
        }
        point += 1;
    }
    none_of(problems);
    // The lock and the new name come first; then the group, each file and each folder.
    assert!(
        whole_after >= 2 && gone_after > whole.len(),
        "whole after {whole_after} points, gone after {gone_after}"
    );
}

pub fn ended_hard_at_any_point() {
    ended_at_every_point("removal-crash", &[1, 2]);
}

pub fn the_last_of_a_group_ended_hard_at_any_point() {
    ended_at_every_point("removal-crash-last", &[7]);
}

pub fn what_needs_it_is_told() {
    let lab = Lab::new("removal-needed");
    let core = lab.core("good");
    let first = finished_run(&lab, &core);
    let_go(&lab, &first);
    let recipe = starting_from(&lab, &first, None);
    let from_first = lab.project.folder.join("recipes/from-first.json");
    fs::write(&from_first, recipe.to_json().unwrap()).unwrap();
    // Without a checkpoint of its own a run begins again with the weights it started from.
    let needs = stopped_run(&lab, &core, &recipe, 0);
    let has_its_own = stopped_run(&lab, &core, &recipe, 10);
    let job = core
        .start_run(&lab.project, &recipe, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let done = job.run_id().to_owned();
    // Nothing goes on from a damaged run, so it needs nothing.
    let damaged = stopped_run(&lab, &core, &recipe, 0);
    fs::write(lab.run_path(&damaged).join("manifest.json"), b"{").unwrap();
    let group = core
        .create_seed_group(&lab.project, "recipes/from-first.json", &[1, 2])
        .unwrap();

    // Those that need nothing of it any more learned first what it learned all the same.
    let expected = RunUse {
        needed_by: vec![needs.clone(), group.group_id.clone()],
        built_on_by: vec![has_its_own.clone(), done.clone()],
        recipes: vec!["recipes/from-first.json".to_owned()],
        ..RunUse::default()
    };
    let told = used(&lab, &core, &[&first]).unwrap();
    assert!(told.bytes > 0);
    assert_eq!(RunUse { bytes: 0, ..told }, expected);
    // A run that goes as well needs nothing any more, and neither does a group that loses every
    // run it has.
    let both = used(&lab, &core, &[&needs, &first]).unwrap();
    assert_eq!(both.needed_by, [group.group_id.as_str()]);
    let (_, of_the_group) = next_of(&lab, &core, &group).unwrap();
    let all = used(&lab, &core, &[&needs, &first, &of_the_group]).unwrap();
    assert_eq!(all.needed_by, Vec::<String>::new());
    assert_eq!(all.groups, [group.group_id.as_str()]);
    // Nothing starts from the others.
    let others = used(&lab, &core, &[&needs, &has_its_own, &done]).unwrap();
    assert_eq!(RunUse { bytes: 0, ..others }, RunUse::default());

    let runs = core.runs(&lab.project).unwrap();
    let removal = removed(&lab, &core, &first);
    let expected = RunUse {
        built_on_by: vec![has_its_own.clone(), done, of_the_group],
        ..expected
    };
    assert_eq!(
        RunUse {
            bytes: 0,
            ..removal
        },
        expected
    );
    // Every other run reads as before; the one that needed it says so when it is to go on.
    let after = core.runs(&lab.project).unwrap();
    assert_eq!(after, runs[1..]);
    let refused = core.resume_run(&lab.project, &needs, RunOptions::default());
    assert!(refused.map(drop).is_err());
    let job = core
        .resume_run(&lab.project, &has_its_own, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Finished);
}

/// A run learned first what the one learned whose weights it began with, and so did every run
/// built on it in turn. Whoever removes a run hears which others that concerns.
pub fn what_is_built_on_it_is_told() {
    let lab = Lab::new("removal-built-on");
    let core = lab.core("good");
    let built_on = |run: &str| {
        let recipe = starting_from(&lab, run, None);
        let job = core
            .start_run(&lab.project, &recipe, RunOptions::default())
            .unwrap();
        assert_eq!(finish(&job).1, JobEnd::Finished);
        let_go(&lab, job.run_id());
        job.run_id().to_owned()
    };
    let first = finished_run(&lab, &core);
    let_go(&lab, &first);
    let second = built_on(&first);
    let third = built_on(&second);
    let other = finished_run(&lab, &core);
    let_go(&lab, &other);

    let told = |runs: &[&str]| used(&lab, &core, runs).unwrap().built_on_by;
    assert_eq!(told(&[&first]), [second.as_str(), third.as_str()]);
    assert_eq!(told(&[&second]), [third.as_str()]);
    // One that goes as well is named with those that go.
    assert_eq!(told(&[&first, &second]), [third.as_str()]);
    for run in [&third, &other] {
        assert_eq!(told(&[run]), Vec::<String>::new());
    }
    // Behind one that is gone nobody knows the way to the first any more, so removing that one
    // takes nothing from the third.
    assert_eq!(removed(&lab, &core, &second).built_on_by, [third.as_str()]);
    assert_eq!(told(&[&first]), Vec::<String>::new());
}

pub fn its_groups_stay_readable() {
    let lab = Lab::new("removal-groups");
    let core = lab.core("good");
    let make = |seeds: &[u64]| {
        core.create_seed_group(&lab.project, "recipes/default.json", seeds)
            .unwrap()
    };
    let (group, other) = (make(&[1, 2, 3]), make(&[4, 5]));
    let (_, one) = next_of(&lab, &core, &group).unwrap();
    let (_, two) = next_of(&lab, &core, &group).unwrap();
    let of_the_other = fs::read(file_of(&lab, &other)).unwrap();

    assert_eq!(removed(&lab, &core, &one).groups, [group.group_id.as_str()]);
    assert_eq!(
        seeds_of(&lab, &core, &group),
        [(1, false), (2, true), (3, false)]
    );
    let named = fs::read_to_string(file_of(&lab, &group)).unwrap();
    assert!(
        !named.contains(&in_file(&one)) && named.contains(&in_file(&two)),
        "{named}"
    );
    // On Unix the new name is claimed with an empty folder first. One that is left beside its
    // run says nothing of it: the run stays, and so does its place in the group.
    let claim = lab.run_path(&format!(".removed-1-{two}"));
    fs::create_dir(&claim).unwrap();
    core.finish_run_removals(&lab.project).unwrap();
    assert!(!claim.exists());
    assert_eq!(listed(&lab, &core, &two).state, RunState::Finished);
    assert_eq!(fs::read_to_string(file_of(&lab, &group)).unwrap(), named);
    // Its seed counts as one that was not computed yet.
    let (seed, again) = next_of(&lab, &core, &group).unwrap();
    assert_eq!(seed, 1);
    let (seed, three) = next_of(&lab, &core, &group).unwrap();
    assert_eq!(seed, 3);
    assert_eq!(next_of(&lab, &core, &group), None);

    // A run somebody removed without EasyLabs is still to be made as well.
    fs::remove_dir_all(lab.run_path(&again)).unwrap();
    let data = core.dataset_use(&lab.project, "tiny", &|| false).unwrap();
    let mut waiting = vec![group.group_id.clone(), other.group_id.clone()];
    waiting.sort();
    assert_eq!(data.unfinished, waiting);

    // The last run takes the group with it.
    removed(&lab, &core, &two);
    assert_eq!(core.seed_groups(&lab.project).unwrap().len(), 2);
    assert_eq!(
        used(&lab, &core, &[&three]).unwrap().groups,
        [group.group_id.as_str()]
    );
    removed(&lab, &core, &three);
    assert_eq!(
        core.seed_groups(&lab.project).unwrap(),
        [other.group_id.as_str()]
    );
    let file = file_of(&lab, &group);
    assert!(!file.exists() && !file.with_extension("lock").exists());
    assert_eq!(fs::read(file_of(&lab, &other)).unwrap(), of_the_other);

    // A group of one seed repeats nothing, and nobody has to know of it.
    let single = make(&[6]);
    let (_, run) = next_of(&lab, &core, &single).unwrap();
    assert_eq!(removed(&lab, &core, &run).groups, Vec::<String>::new());
    assert!(!file_of(&lab, &single).exists());
}

/// A call that works on the group holds it. The run goes all the same, its seed counts as not
/// computed at once, and the file follows as soon as the group is free.
pub fn goes_while_its_group_is_busy() {
    let lab = Lab::new("removal-group-busy");
    let core = lab.core("good");
    let group = core
        .create_seed_group(&lab.project, "recipes/default.json", &[1, 2])
        .unwrap();
    let (_, one) = next_of(&lab, &core, &group).unwrap();
    next_of(&lab, &core, &group).unwrap();
    let lock = file_of(&lab, &group).with_extension("lock");
    let holder = fs::OpenOptions::new().write(true).open(lock).unwrap();
    holder.lock().unwrap();
    let removal = core.remove_run(&lab.project, &one).unwrap();
    assert_eq!(removal.left, Vec::<String>::new());
    assert_eq!(seeds_of(&lab, &core, &group), [(1, false), (2, true)]);
    drop(holder);
    core.finish_run_removals(&lab.project).unwrap();
    let named = fs::read_to_string(file_of(&lab, &group)).unwrap();
    assert!(!named.contains(&in_file(&one)), "{named}");
    assert_eq!(run_folders(&lab).len(), 1);
}

/// Windows gives no folder another name while something in it is open. Elsewhere that keeps
/// nobody, and what does is a folder nobody may change.
pub fn kept_while_another_program_holds_a_file() {
    let lab = Lab::new("removal-held");
    let core = lab.core("good");
    let run = finished_run(&lab, &core);
    let_go(&lab, &run);
    let file = lab.run_path(&run).join("events.jsonl");
    let before = folder_listing(&lab.run_path(&run));
    let holder = held(&file);
    let error = core.remove_run(&lab.project, &run).unwrap_err();
    let (code, named) = if cfg!(windows) {
        ("EL-CORE-195", format!("runs/{run}/events.jsonl"))
    } else {
        ("EL-CORE-194", format!("runs/{run}"))
    };
    assert_eq!(error.code(), code, "{error}");
    assert!(error.to_string().contains(&named), "{error}");
    assert_eq!(folder_listing(&lab.run_path(&run)), before);
    assert_eq!(listed(&lab, &core, &run).state, RunState::Finished);
    drop(holder);

    // A program that lets others remove what it reads keeps the folder all the same on Windows,
    // but nobody can say which file it has open.
    let reader = fs::File::open(&file).unwrap();
    match core.remove_run(&lab.project, &run) {
        Ok(removal) => assert_eq!(removal.left, Vec::<String>::new()),
        Err(error) if !cfg!(windows) => panic!("{error}"),
        Err(error) => {
            assert_eq!(error.code(), "EL-CORE-195", "{error}");
            assert!(error.to_string().contains(&run), "{error}");
            assert_eq!(folder_listing(&lab.run_path(&run)), before);
            drop(reader);
            removed(&lab, &core, &run);
        }
    }
    assert!(run_folders(&lab).is_empty());
}

/// Whoever looks at a finished run, to export it for example, holds it for that time.
pub fn kept_while_somebody_reads_it() {
    let lab = Lab::new("removal-read");
    let core = lab.core("good");
    let run = finished_run(&lab, &core);
    let_go(&lab, &run);
    let reader = hold_lock(&lab, &run);
    refused(&lab, &core, &run, "EL-CORE-005");
    drop(reader);
    removed(&lab, &core, &run);
}
