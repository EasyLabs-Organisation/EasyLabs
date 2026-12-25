//! Groups of runs that differ only in their seed, computed by the real worker through the
//! core: every run of a group equals the run started alone with its seed, a group continues
//! where it stopped without repeating a finished run, and what does not belong to a group is
//! refused.

mod common;

use common::{Lab, finish, steps};
use easylabs_core::{
    CoreError, GroupEnd, GroupProgress, GroupRunOptions, JobEnd, MAX_SEEDS_PER_GROUP, PROJECT_FILE,
    RunOptions, RunState, SeedGroup,
};
use easylabs_ir::{Event, ProjectFile, Recipe, RequestedProfile, SafetyProfile, TomlFile};
use std::{collections::BTreeMap, fs, path::Path, time::Duration};

/// The recipe of the tests: the template's, with fewer steps so that a group stays quick.
const SHORT: &str = "recipes/short.json";

fn short_lab(name: &str) -> Lab {
    let lab = Lab::new(name);
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.steps = 12;
    recipe.checkpoint_every = 4;
    lab.write(SHORT, &easylabs_ir::JsonFile::to_json(&recipe).unwrap());
    lab
}

fn code(error: &CoreError) -> &str {
    error.code()
}

/// Every file below `folder`, by its path inside it, with its bytes.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let relative = path.strip_prefix(folder).unwrap().display().to_string();
                found.insert(relative, fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// The names of the run folders of the lab.
fn run_folders(lab: &Lab) -> Vec<String> {
    let runs = lab.project.folder.join("runs");
    let Ok(entries) = fs::read_dir(runs) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// What a run computed: its steps (step, loss, learning rate) and its checkpoints (step,
/// checksum).
type Computed = (Vec<(u64, f64, f64)>, Vec<(u64, String)>);

/// The step events and the checksums of the checkpoints of the run `run_id`.
fn computed(lab: &Lab, run_id: &str) -> Computed {
    let log = lab.log(run_id);
    let checkpoints = log
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Checkpoint { step, sha256, .. } => Some((*step, sha256.clone())),
            _ => None,
        })
        .collect();
    (steps(&log.events), checkpoints)
}

fn run_group(lab: &Lab, group: &str, options: &GroupRunOptions) -> Result<GroupEnd, CoreError> {
    lab.core
        .run_seed_group(&lab.project, group, options, &mut |_| {})
}

fn run_of(group: &SeedGroup, seed: u64) -> String {
    group
        .members
        .iter()
        .find(|member| member.seed == seed)
        .and_then(|member| member.run.as_ref())
        .map(|run| run.run_id.clone())
        .unwrap()
}

fn with_seed(recipe: &Recipe, seed: u64) -> Recipe {
    Recipe {
        seed,
        ..recipe.clone()
    }
}

#[test]
fn each_run_of_a_group_equals_the_same_run_started_alone_with_its_seed() {
    let lab = short_lab("group-equal");
    let group = lab
        .core
        .create_seed_group(&lab.project, SHORT, &[3, 11])
        .unwrap();
    assert_eq!(group.seeds(), [3, 11]);
    assert!(group.members.iter().all(|member| member.run.is_none()));
    let mut seen = Vec::new();
    let end = lab
        .core
        .run_seed_group(
            &lab.project,
            &group.group_id,
            &GroupRunOptions::default(),
            &mut |progress| {
                if let GroupProgress::Run { seed, steps, .. } = progress {
                    seen.push((*seed, *steps));
                }
            },
        )
        .unwrap();
    assert_eq!(end, GroupEnd::Finished);
    // One run after another, in the order of the seeds.
    assert_eq!(seen, [(3, 12), (11, 12)]);
    let group = lab.core.seed_group(&lab.project, &group.group_id).unwrap();
    assert!(group.is_finished());
    let recipe = lab.recipe(SHORT);
    for seed in [3, 11] {
        let alone = lab.start(&with_seed(&recipe, seed), None);
        let (_, end) = finish(&alone);
        assert_eq!(end, JobEnd::Finished);
        let in_group = computed(&lab, &run_of(&group, seed));
        assert_eq!(in_group, computed(&lab, alone.run_id()), "seed {seed}");
        assert_eq!(in_group.0.len(), 12);
    }
    // The seeds made a difference.
    let (first, second) = (
        computed(&lab, &run_of(&group, 3)),
        computed(&lab, &run_of(&group, 11)),
    );
    assert_ne!(first.0, second.0);
    assert_eq!(
        lab.core.seed_groups(&lab.project).unwrap(),
        std::slice::from_ref(&group.group_id)
    );
}

#[test]
fn a_group_stopped_in_the_middle_continues_without_repeating_a_finished_run() {
    let lab = short_lab("group-resume");
    let group = lab
        .core
        .create_seed_group(&lab.project, SHORT, &[1, 2, 3])
        .unwrap();
    let id = group.group_id.clone();
    // The first run to its end, by hand.
    let (seed, job) = lab
        .core
        .next_seed_group_run(&lab.project, &id, RunOptions::default())
        .unwrap()
        .unwrap();
    assert_eq!(seed, 1);
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let first = job.run_id().to_owned();
    // The next call stops its run after five steps, which ends the call.
    let stopping = GroupRunOptions {
        run: RunOptions {
            stop_after: Some(5),
            ..RunOptions::default()
        },
        time_limit: None,
    };
    let GroupEnd::Stopped { run_id: second } = run_group(&lab, &id, &stopping).unwrap() else {
        panic!("the call did not stop");
    };
    let state = lab.core.seed_group(&lab.project, &id).unwrap();
    let states: Vec<Option<RunState>> = state
        .members
        .iter()
        .map(|member| member.run.as_ref().map(|run| run.state))
        .collect();
    assert_eq!(
        states,
        [Some(RunState::Finished), Some(RunState::Cancelled), None]
    );
    // The stopped run is an ordinary run: it is continued like any other.
    assert_eq!(
        lab.core
            .run_detail(&lab.project, &second)
            .unwrap()
            .summary
            .checkpoint_step,
        Some(5)
    );
    let finished_before = files(&lab.run_path(&first));
    assert_eq!(
        run_group(&lab, &id, &GroupRunOptions::default()).unwrap(),
        GroupEnd::Finished
    );
    let state = lab.core.seed_group(&lab.project, &id).unwrap();
    assert!(state.is_finished());
    // The finished run was not touched, the stopped one continued, nothing ran twice.
    assert_eq!(files(&lab.run_path(&first)), finished_before);
    assert_eq!(run_of(&state, 1), first);
    assert_eq!(run_of(&state, 2), second);
    assert_eq!(
        lab.core
            .run_detail(&lab.project, &second)
            .unwrap()
            .summary
            .segments,
        2
    );
    assert_eq!(run_folders(&lab).len(), 3);
    // The continued run equals the run of its seed in one piece: the same steps, and the
    // same checkpoints besides the one it wrote when it was stopped.
    let alone = lab.start(&with_seed(&lab.recipe(SHORT), 2), None);
    assert_eq!(finish(&alone).1, JobEnd::Finished);
    let (resumed, mut resumed_checkpoints) = computed(&lab, &second);
    let (whole, whole_checkpoints) = computed(&lab, alone.run_id());
    assert_eq!(resumed, whole);
    resumed_checkpoints.retain(|(step, _)| *step != 5);
    assert_eq!(resumed_checkpoints, whole_checkpoints);
    // A finished group starts nothing more.
    assert!(
        lab.core
            .next_seed_group_run(&lab.project, &id, RunOptions::default())
            .unwrap()
            .is_none()
    );
    let before = run_folders(&lab);
    assert_eq!(
        run_group(&lab, &id, &GroupRunOptions::default()).unwrap(),
        GroupEnd::Finished
    );
    assert_eq!(run_folders(&lab), before);
}

#[test]
fn a_call_whose_time_has_passed_starts_no_further_run() {
    let lab = short_lab("group-time");
    let group = lab
        .core
        .create_seed_group(&lab.project, SHORT, &[1, 2])
        .unwrap();
    let none = GroupRunOptions {
        run: RunOptions::default(),
        time_limit: Some(Duration::ZERO),
    };
    assert_eq!(
        run_group(&lab, &group.group_id, &none).unwrap(),
        GroupEnd::TimeLimit { runs: 0 }
    );
    assert!(run_folders(&lab).is_empty());
    // A generous limit lets every run through.
    let ample = GroupRunOptions {
        run: RunOptions::default(),
        time_limit: Some(Duration::from_secs(86_400)),
    };
    assert_eq!(
        run_group(&lab, &group.group_id, &ample).unwrap(),
        GroupEnd::Finished
    );
    assert_eq!(run_folders(&lab).len(), 2);
}

#[test]
fn seeds_that_make_no_group_are_refused_with_their_code() {
    let lab = short_lab("group-seeds");
    let create = |seeds: &[u64]| {
        lab.core
            .create_seed_group(&lab.project, SHORT, seeds)
            .unwrap_err()
    };
    assert_eq!(code(&create(&[])), "EL-CORE-101");
    assert_eq!(code(&create(&[4, 5, 4])), "EL-CORE-103");
    let many: Vec<u64> = (0..=MAX_SEEDS_PER_GROUP as u64).collect();
    assert_eq!(code(&create(&many)), "EL-CORE-102");
    assert!(lab.core.seed_groups(&lab.project).unwrap().is_empty());
    let unknown = lab.core.seed_group(&lab.project, "group-none").unwrap_err();
    assert_eq!(code(&unknown), "EL-CORE-105");
    let odd = lab.core.seed_group(&lab.project, "../runs").unwrap_err();
    assert_eq!(code(&odd), "EL-CORE-105");
}

/// Replaces the run of `seed` in the group file `group` by `run_id`.
fn point_member(lab: &Lab, group: &str, seed: u64, run_id: &str) {
    let path = lab.project.folder.join(format!("groups/{group}.json"));
    let mut file: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for member in file["members"].as_array_mut().unwrap() {
        if member["seed"] == seed {
            member["run_id"] = serde_json::Value::from(run_id);
        }
    }
    fs::write(&path, serde_json::to_vec_pretty(&file).unwrap()).unwrap();
}

#[test]
fn a_run_that_differs_from_its_group_in_more_than_the_seed_is_refused() {
    let lab = short_lab("group-mismatch");
    let group = lab
        .core
        .create_seed_group(&lab.project, SHORT, &[1, 2])
        .unwrap();
    let id = group.group_id;
    let recipe = lab.recipe(SHORT);
    // Another recipe: a larger learning rate.
    let mut other = with_seed(&recipe, 2);
    other
        .schedule
        .params
        .insert("lr".to_owned(), easylabs_ir::ParamValue::Float(0.05));
    let foreign = lab.start(&other, None);
    assert_eq!(finish(&foreign).1, JobEnd::Finished);
    point_member(&lab, &id, 2, foreign.run_id());
    let refused = lab.core.seed_group(&lab.project, &id).unwrap_err();
    assert_eq!(code(&refused), "EL-CORE-107", "{refused}");
    assert!(refused.to_string().contains("recipe"), "{refused}");
    let refused = run_group(&lab, &id, &GroupRunOptions::default()).unwrap_err();
    assert_eq!(code(&refused), "EL-CORE-107");
    // The right recipe with the wrong seed.
    let wrong_seed = lab.start(&with_seed(&recipe, 5), None);
    assert_eq!(finish(&wrong_seed).1, JobEnd::Finished);
    point_member(&lab, &id, 2, wrong_seed.run_id());
    let refused = lab.core.seed_group(&lab.project, &id).unwrap_err();
    assert_eq!(code(&refused), "EL-CORE-107");
    assert!(refused.to_string().contains("seed is 5"), "{refused}");
    // The same run named for two seeds.
    point_member(&lab, &id, 1, wrong_seed.run_id());
    let refused = lab.core.seed_group(&lab.project, &id).unwrap_err();
    assert_eq!(code(&refused), "EL-CORE-106");
}

#[test]
fn a_graph_changed_after_the_group_was_made_stops_the_group_before_a_run_starts() {
    let lab = short_lab("group-changed");
    let group = lab
        .core
        .create_seed_group(&lab.project, SHORT, &[1, 2])
        .unwrap();
    let graph = lab.project.folder.join("graphs/main.json");
    let text = fs::read_to_string(&graph).unwrap();
    fs::write(&graph, text.replace("\"width\": 64", "\"width\": 48")).unwrap();
    let refused = run_group(&lab, &group.group_id, &GroupRunOptions::default()).unwrap_err();
    assert_eq!(code(&refused), "EL-CORE-108", "{refused}");
    // The run folder that was being made is gone again, and the group names no run.
    assert!(run_folders(&lab).is_empty());
    let state = lab.core.seed_group(&lab.project, &group.group_id).unwrap();
    assert!(state.members.iter().all(|member| member.run.is_none()));
}

#[test]
fn a_run_that_never_got_to_its_first_event_is_made_again() {
    let lab = short_lab("group-never");
    let group = lab
        .core
        .create_seed_group(&lab.project, SHORT, &[1])
        .unwrap();
    // A folder that was made but whose worker never started: no record, no event.
    fs::create_dir_all(lab.run_path("run-never")).unwrap();
    point_member(&lab, &group.group_id, 1, "run-never");
    let state = lab.core.seed_group(&lab.project, &group.group_id).unwrap();
    assert!(state.members[0].run.is_none());
    assert_eq!(
        run_group(&lab, &group.group_id, &GroupRunOptions::default()).unwrap(),
        GroupEnd::Finished
    );
    let state = lab.core.seed_group(&lab.project, &group.group_id).unwrap();
    assert_ne!(run_of(&state, 1), "run-never");
    assert!(state.is_finished());
}

#[test]
fn a_group_another_call_works_on_is_refused() {
    let lab = short_lab("group-busy");
    let group = lab
        .core
        .create_seed_group(&lab.project, SHORT, &[1])
        .unwrap();
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(
            lab.project
                .folder
                .join(format!("groups/{}.lock", group.group_id)),
        )
        .unwrap();
    lock.lock().unwrap();
    let refused = run_group(&lab, &group.group_id, &GroupRunOptions::default()).unwrap_err();
    assert_eq!(code(&refused), "EL-CORE-111");
    assert!(run_folders(&lab).is_empty());
    drop(lock);
    assert_eq!(
        run_group(&lab, &group.group_id, &GroupRunOptions::default()).unwrap(),
        GroupEnd::Finished
    );
}

#[test]
fn in_the_free_profile_one_confirmation_counts_for_one_call_of_one_group() {
    let lab = short_lab("group-free");
    let path = lab.project.folder.join(PROJECT_FILE);
    let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
    file.safety_profile = RequestedProfile::new(SafetyProfile::Free);
    fs::write(&path, file.to_toml().unwrap()).unwrap();
    let project = lab
        .core
        .trust_project(&lab.project.folder, SafetyProfile::Free)
        .unwrap();
    assert_eq!(project.effective.profile(), Some(SafetyProfile::Free));
    let core = &lab.core;
    let confirmed = |stop_after| GroupRunOptions {
        run: RunOptions {
            confirm_free: true,
            stop_after,
            allow_other_device: false,
        },
        time_limit: None,
    };
    let first = core.create_seed_group(&project, SHORT, &[1, 2]).unwrap();
    // Without the confirmation nothing starts.
    let refused = core
        .run_seed_group(
            &project,
            &first.group_id,
            &GroupRunOptions::default(),
            &mut |_| {},
        )
        .unwrap_err();
    assert_eq!(code(&refused), "EL-CORE-109", "{refused}");
    assert!(run_folders(&lab).is_empty());
    // With it the call runs, here until it stops the first run after four steps.
    let end = core
        .run_seed_group(&project, &first.group_id, &confirmed(Some(4)), &mut |_| {})
        .unwrap();
    assert!(matches!(end, GroupEnd::Stopped { .. }), "{end:?}");
    // A later call of the same group needs a confirmation of its own.
    let refused = core
        .run_seed_group(
            &project,
            &first.group_id,
            &GroupRunOptions::default(),
            &mut |_| {},
        )
        .unwrap_err();
    assert_eq!(code(&refused), "EL-CORE-109");
    // So does another group.
    let second = core.create_seed_group(&project, SHORT, &[7]).unwrap();
    let refused = core
        .run_seed_group(
            &project,
            &second.group_id,
            &GroupRunOptions::default(),
            &mut |_| {},
        )
        .unwrap_err();
    assert_eq!(code(&refused), "EL-CORE-109");
    assert_eq!(run_folders(&lab).len(), 1);
    // With a confirmation the first group goes on to its end.
    let end = core
        .run_seed_group(&project, &first.group_id, &confirmed(None), &mut |_| {})
        .unwrap();
    assert_eq!(end, GroupEnd::Finished);
    assert!(
        core.seed_group(&project, &first.group_id)
            .unwrap()
            .is_finished()
    );
    assert_eq!(run_folders(&lab).len(), 2);
    // A finished group asks for nothing.
    assert_eq!(
        core.run_seed_group(
            &project,
            &first.group_id,
            &GroupRunOptions::default(),
            &mut |_| {}
        )
        .unwrap(),
        GroupEnd::Finished
    );
}
