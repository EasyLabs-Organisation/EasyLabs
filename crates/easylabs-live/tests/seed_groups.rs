//! Groups of runs through the gateway of the window, with the real core and its worker: a
//! group goes on where it was stopped, and one that is refused leaves nothing in the project.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::{Scratch, follow, live, new_project_from, steps};
use easylabs_core::PROJECT_FILE;
use easylabs_ir::{ProjectFile, Recipe, RequestedProfile, SafetyProfile, TomlFile};
use easylabs_live::LiveCore;
use easylabs_workbench::{
    Core, JobEnd, ProjectInfo, RunState, SeedGroupId, SeedGroupInfo, TaskContext, WbError,
};
use std::{fs, path::Path};

/// The recipe of the project with `count` steps.
fn recipe(core: &LiveCore, project: &ProjectInfo, count: u64) -> Recipe {
    let mut recipe = core.load_recipe(project, "recipes/default.json").unwrap();
    recipe.steps = count;
    recipe.checkpoint_every = 1;
    recipe
}

/// The names in the folder `name` of the project, sorted; none if there is no such folder.
fn names(project: &ProjectInfo, name: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(project.folder.join(name)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The runs of `group` as (seed, state).
fn states(group: &SeedGroupInfo) -> Vec<(u64, Option<RunState>)> {
    let state = |run: &easylabs_workbench::RunSummary| run.state;
    group
        .members
        .iter()
        .map(|member| (member.seed, member.run.as_ref().map(state)))
        .collect()
}

#[test]
fn a_group_stopped_after_its_first_run_goes_on_to_exactly_one_run_for_each_seed() {
    let scratch = Scratch::new("groups-go-on");
    let core = live(&scratch.path("home"));
    let project = new_project_from(&core, &scratch.path("lab"), "tiny-mlp");
    let task = TaskContext::detached();
    assert!(core.seed_groups(&project, &task).unwrap().is_empty());

    let changed = recipe(&core, &project, 2);
    let made = core
        .create_seed_group(&project, &changed, &[4, 5, 6], &task)
        .unwrap();
    assert_eq!((made.steps, made.finished_runs()), (2, 0));
    assert_eq!(made.graph, changed.graph);
    assert_eq!(states(&made), [(4, None), (5, None), (6, None)]);
    assert_eq!(
        core.seed_groups(&project, &task).unwrap(),
        std::slice::from_ref(&made.group)
    );
    // The recipes a person chooses from stay as they are.
    assert_eq!(names(&project, "recipes"), ["default.json"]);

    let first = core
        .next_seed_group_run(&project, &made.group, false)
        .unwrap()
        .expect("a run is left");
    assert_eq!(first.seed, 4);
    let (events, end) = follow(&first.ticket.feed, |_| {});
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert_eq!(steps(&events), [1, 2]);
    // Here the window stops: another one goes on later.
    let again = live(&scratch.path("home"));
    let between = again.seed_group(&project, &made.group, &task).unwrap();
    assert_eq!(between.finished_runs(), 1);
    assert!(!between.is_finished());

    for seed in [5, 6] {
        let next = again
            .next_seed_group_run(&project, &made.group, false)
            .unwrap()
            .expect("a run is left");
        assert_eq!(next.seed, seed);
        assert_eq!(follow(&next.ticket.feed, |_| {}).1, JobEnd::Finished);
    }
    let none = again
        .next_seed_group_run(&project, &made.group, false)
        .unwrap();
    assert!(none.is_none(), "every run is finished");
    let done = again.seed_group(&project, &made.group, &task).unwrap();
    assert!(done.is_finished());
    assert_eq!(names(&project, "runs").len(), 3);
}

#[test]
fn a_recipe_the_project_has_as_a_file_is_not_written_again() {
    let scratch = Scratch::new("groups-known-recipe");
    let core = live(&scratch.path("home"));
    let project = new_project_from(&core, &scratch.path("lab"), "tiny-mlp");
    let task = TaskContext::detached();
    let mut known = core.load_recipe(&project, "recipes/default.json").unwrap();
    known.seed += 7;
    let made = core
        .create_seed_group(&project, &known, &[1, 2], &task)
        .unwrap();
    assert_eq!(
        names(&project, "groups"),
        [format!("{}.json", made.group.as_str())]
    );
}

#[test]
fn a_group_that_is_refused_or_cancelled_leaves_nothing_in_the_project() {
    let scratch = Scratch::new("groups-refused");
    let core = live(&scratch.path("home"));
    let project = new_project_from(&core, &scratch.path("lab"), "tiny-mlp");
    let task = TaskContext::detached();
    let changed = recipe(&core, &project, 2);
    // The learning profile keeps a group small, whatever the window asks for.
    let most = SafetyProfile::Learning.beginner_bounds().max_seeds as u64;
    let too_many: Vec<u64> = (0..=most).collect();
    for (seeds, code) in [
        (vec![], "EL-CORE-101"),
        (too_many, "EL-CORE-102"),
        (vec![3, 3], "EL-CORE-103"),
    ] {
        let failure = core
            .create_seed_group(&project, &changed, &seeds, &task)
            .unwrap_err();
        assert_eq!(failure.code, code, "{}", failure.message);
    }
    let mut no_graph = changed.clone();
    no_graph.graph = "graphs/missing.json".to_owned();
    core.create_seed_group(&project, &no_graph, &[1, 2], &task)
        .unwrap_err();
    let cancelled = TaskContext::detached();
    cancelled.cancel();
    let failure = core
        .create_seed_group(&project, &changed, &[1, 2], &cancelled)
        .unwrap_err();
    assert_eq!(failure.code, WbError::Cancelled.code());
    assert!(!project.folder.join("groups").exists());

    let failure = core
        .seed_group(&project, &SeedGroupId::new("group-none"), &task)
        .unwrap_err();
    assert_eq!(failure.code, "EL-CORE-105");
}

#[test]
fn seeds_are_read_as_a_person_writes_them() {
    let scratch = Scratch::new("groups-seeds");
    let core = live(&scratch.path("home"));
    assert_eq!(core.parse_seeds("1, 4-6").unwrap(), [1, 4, 5, 6]);
    assert_eq!(core.parse_seeds("").unwrap_err().code, "EL-CORE-101");
    assert_eq!(core.parse_seeds("one").unwrap_err().code, "EL-CORE-104");
}

/// A project that asks for the free profile, approved up to it.
fn free_project(core: &LiveCore, folder: &Path) -> ProjectInfo {
    new_project_from(core, folder, "tiny-mlp");
    let path = folder.join(PROJECT_FILE);
    let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
    file.safety_profile = RequestedProfile::new(SafetyProfile::Free);
    fs::write(&path, file.to_toml().unwrap()).unwrap();
    core.trust_project(folder, SafetyProfile::Free).unwrap()
}

#[test]
fn in_the_free_profile_every_run_of_a_group_needs_its_own_confirmation() {
    let scratch = Scratch::new("groups-free");
    let core = live(&scratch.path("home"));
    let project = free_project(&core, &scratch.path("lab"));
    let changed = recipe(&core, &project, 1);
    let group = core
        .create_seed_group(&project, &changed, &[1, 2], &TaskContext::detached())
        .unwrap()
        .group;
    for finished in 0..2 {
        let failure = core
            .next_seed_group_run(&project, &group, false)
            .unwrap_err();
        assert_eq!(failure.code, "EL-CORE-109", "{}", failure.message);
        assert_eq!(names(&project, "runs").len(), finished);
        let run = core
            .next_seed_group_run(&project, &group, true)
            .unwrap()
            .expect("a run is left");
        assert_eq!(follow(&run.ticket.feed, |_| {}).1, JobEnd::Finished);
    }
}

#[test]
fn nothing_in_the_files_of_a_group_names_the_machine_the_person_or_a_folder() {
    let keyword = "QZXKENNWORT7731";
    let scratch = Scratch::new(&format!("groups-private-{keyword}"));
    let core = live(&scratch.path(&format!("home-{keyword}")));
    let folder = scratch.path(&format!("lab-{keyword}"));
    let project = new_project_from(&core, &folder, "tiny-mlp");
    let task = TaskContext::detached();
    // No recipe of the project has these steps, so the group gets a file of its own.
    let changed = recipe(&core, &project, 1);
    let group = core
        .create_seed_group(&project, &changed, &[1, 2], &task)
        .unwrap()
        .group;
    let run = core
        .next_seed_group_run(&project, &group, false)
        .unwrap()
        .expect("a run is left");
    assert_eq!(follow(&run.ticket.feed, |_| {}).1, JobEnd::Finished);

    let mut forbidden = vec![
        keyword.to_owned(),
        project.folder.display().to_string(),
        std::env::temp_dir().display().to_string(),
    ];
    for variable in [
        "USERNAME",
        "USER",
        "COMPUTERNAME",
        "HOSTNAME",
        "USERPROFILE",
        "HOME",
    ] {
        if let Ok(value) = std::env::var(variable)
            && value.len() >= 3
        {
            forbidden.push(value);
        }
    }
    let files = names(&project, "groups");
    let group_file = format!("{}.json", group.as_str());
    for wanted in ["recipe-1.recipe".to_owned(), group_file] {
        assert!(files.contains(&wanted), "{wanted} is missing: {files:?}");
    }
    for name in files {
        let bytes = fs::read(project.folder.join("groups").join(&name)).unwrap();
        let text = String::from_utf8_lossy(&bytes).to_lowercase();
        for word in &forbidden {
            // JSON writes each backslash twice.
            let word = word.to_lowercase();
            for word in [word.replace('\\', "\\\\"), word] {
                assert!(!text.contains(&word), "{name} holds \"{word}\"");
            }
        }
        assert!(
            !text.contains(":\\") && !text.contains("/users/"),
            "{name} holds a path"
        );
    }
}
