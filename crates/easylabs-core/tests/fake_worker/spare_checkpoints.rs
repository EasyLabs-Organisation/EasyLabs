//! The scenarios of freeing the space of a finished run: its last checkpoint stays, and with it
//! the run and its result, and so does every one something else begins with.

use super::{
    Lab, checkpoint_file, copy_folder, finish, finished_run, folder_listing, held, hold_lock,
    listed, none_of,
    run_removal::{crash_removal, let_go, stopped_run},
    starting_from,
};
use easylabs_core::{
    CheckpointRemoval, Core, CoreError, GROUPS_FOLDER, JobEnd, RunOptions, RunState,
    SpareCheckpoints,
};
use easylabs_ir::{Event, JsonFile as _};
use std::fs;

/// A finished run of three checkpoints, after 10, 20 and 30 steps, whose job let go of it.
fn finished(lab: &Lab, core: &Core) -> String {
    let run = finished_run(lab, core);
    let_go(lab, &run);
    run
}

/// The steps of the checkpoints of `run` whose files are there.
fn there(lab: &Lab, run: &str) -> Vec<u64> {
    let mut steps = vec![10, 20, 30];
    steps.retain(|step| checkpoint_file(lab, run, *step).is_file());
    steps
}

/// The bytes the checkpoints of `run` after `steps` hold.
fn size(lab: &Lab, run: &str, steps: &[u64]) -> u64 {
    let sizes = steps.iter().map(|step| {
        let file = checkpoint_file(lab, run, *step);
        fs::metadata(file).unwrap().len()
    });
    sizes.sum()
}

/// The files of the checkpoints of `run` after `steps`, inside the project.
fn files(run: &str, steps: &[u64]) -> Vec<String> {
    let file = |step| format!("runs/{run}/checkpoints/part1/step{step}.safetensors");
    steps.iter().map(file).collect()
}

/// Removes the checkpoints of `run` that nothing needs, all of those the core tells of.
fn free(lab: &Lab, core: &Core, run: &str) -> Result<CheckpointRemoval, CoreError> {
    let spare = core.spare_checkpoints(&lab.project, run, None)?;
    core.remove_spare_checkpoints(&lab.project, run, &spare.files)
}

/// Writes the recipe `name`, which begins with the checkpoint of `run` after `step` steps.
fn recipe_from(lab: &Lab, name: &str, run: &str, step: u64) {
    let recipe = starting_from(lab, run, Some(step));
    let file = lab.project.folder.join(format!("recipes/{name}.json"));
    fs::write(file, recipe.to_json().unwrap()).unwrap();
}

pub fn all_but_the_last_go() {
    let lab = Lab::new("spare-checkpoints");
    let core = lab.core("good");
    let run = finished(&lab, &core);
    let project = &lab.project;
    let log = lab.run_path(&run).join("events.jsonl");
    let (detail, history) = (
        core.run_detail(project, &run).unwrap(),
        fs::read(&log).unwrap(),
    );
    let offered = |core: &Core| {
        let mut steps = Vec::new();
        let read = core.run_events(project, &run, &mut |event| {
            if let Event::Checkpoint { step, .. } = event {
                steps.push(*step);
            }
        });
        read.unwrap();
        let starts = core.start_offers(project, &|| false).unwrap();
        assert_eq!(starts.runs[0].steps, steps);
        steps
    };
    assert_eq!(offered(&core), [10, 20, 30]);

    let expected = SpareCheckpoints {
        bytes: size(&lab, &run, &[10, 20]),
        files: files(&run, &[10, 20]),
        all: 3,
        begun_with: Vec::new(),
    };
    assert!(expected.bytes > 0);
    let spare = core.spare_checkpoints(project, &run, None).unwrap();
    assert_eq!(spare, expected);
    // Asking changes nothing.
    assert_eq!(there(&lab, &run), [10, 20, 30]);
    let removal = core.remove_spare_checkpoints(project, &run, &spare.files);
    let removal = removal.unwrap();
    let freed = CheckpointRemoval {
        bytes: expected.bytes,
        left: Vec::new(),
    };
    assert_eq!(removal, freed);
    assert_eq!(there(&lab, &run), [30]);

    // The run is what it was, and its log tells the whole history. Nobody is offered what is gone.
    assert_eq!(core.run_detail(project, &run).unwrap(), detail);
    assert_eq!(fs::read(&log).unwrap(), history);
    assert_eq!(offered(&core), [30]);
    let options = RunOptions::default;
    let gone = core.start_run(project, &starting_from(&lab, &run, Some(10)), options());
    let gone = gone.map(drop).unwrap_err();
    assert_eq!(gone.code(), "EL-CORE-131", "{gone}");
    let job = core.start_run(project, &starting_from(&lab, &run, None), options());
    assert_eq!(finish(&job.unwrap()).1, JobEnd::Finished);

    // There is nothing more to free.
    let expected = SpareCheckpoints {
        all: 1,
        ..SpareCheckpoints::default()
    };
    let spare = core.spare_checkpoints(project, &run, None).unwrap();
    assert_eq!(spare, expected);
    // Neither does a second yes to the same question take anything, and least of all the last one.
    for agreed in [&[10, 20][..], &[10, 20, 30]] {
        let removal = core.remove_spare_checkpoints(project, &run, &files(&run, agreed));
        assert_eq!(removal.unwrap(), CheckpointRemoval::default());
    }
    assert_eq!(there(&lab, &run), [30]);
}

pub fn those_begun_with_stay() {
    let lab = Lab::new("spare-begun-with");
    let core = lab.core("good");
    let run = finished(&lab, &core);
    let project = &lab.project;
    let begun_with = |steps: &[u64], spare: &[u64]| {
        let expected = SpareCheckpoints {
            bytes: size(&lab, &run, spare),
            files: files(&run, spare),
            all: 3,
            begun_with: steps.to_vec(),
        };
        let told = core.spare_checkpoints(project, &run, None).unwrap();
        assert_eq!(told, expected);
    };
    begun_with(&[], &[10, 20]);
    // One that a recipe on screen begins with, of which no file says anything yet.
    let told = core.spare_checkpoints(project, &run, Some(10)).unwrap();
    assert_eq!(
        (told.files, told.begun_with),
        (files(&run, &[20]), vec![10])
    );
    // Whoever begins with the run and names no step means the last one, which stays anyway.
    let job = core.start_run(
        project,
        &starting_from(&lab, &run, None),
        RunOptions::default(),
    );
    assert_eq!(finish(&job.unwrap()).1, JobEnd::Finished);
    begun_with(&[], &[10, 20]);
    stopped_run(&lab, &core, &starting_from(&lab, &run, Some(20)), 10);
    begun_with(&[20], &[10]);
    recipe_from(&lab, "from-ten", &run, 10);
    begun_with(&[10, 20], &[]);
    let removal = core.remove_spare_checkpoints(project, &run, &files(&run, &[10, 20]));
    assert_eq!(removal.unwrap(), CheckpointRemoval::default());

    // A group goes on beginning with it after its recipe is gone.
    let group = core.create_seed_group(project, "recipes/from-ten.json", &[1, 2]);
    group.unwrap();
    fs::remove_file(project.folder.join("recipes/from-ten.json")).unwrap();
    begun_with(&[10, 20], &[]);
    // A recipe that begins with another run says nothing of this one.
    let other = finished(&lab, &core);
    recipe_from(&lab, "from-ten", &run, 10);
    let spare = core.spare_checkpoints(project, &other, None).unwrap();
    assert_eq!((spare.files.len(), spare.begun_with), (2, Vec::new()));
    free(&lab, &core, &other).unwrap();
    assert_eq!(there(&lab, &other), [30]);
    assert_eq!(there(&lab, &run), [10, 20, 30]);
}

/// Between the question and its answer the project can change. What goes is what the person was
/// told of, less what something began to need since.
pub fn no_more_goes_than_was_told() {
    let lab = Lab::new("spare-agreed");
    let core = lab.core("good");
    let run = finished(&lab, &core);
    let project = &lab.project;
    recipe_from(&lab, "from-twenty", &run, 20);
    let told = core.spare_checkpoints(project, &run, None).unwrap();
    assert_eq!(told.files, files(&run, &[10]));
    // Nothing needs the other one any more, but nobody agreed to that.
    fs::remove_file(project.folder.join("recipes/from-twenty.json")).unwrap();
    recipe_from(&lab, "from-ten", &run, 10);
    let removal = core.remove_spare_checkpoints(project, &run, &told.files);
    assert_eq!(removal.unwrap(), CheckpointRemoval::default());
    assert_eq!(there(&lab, &run), [10, 20, 30]);
    fs::remove_file(project.folder.join("recipes/from-ten.json")).unwrap();
    let removal = core.remove_spare_checkpoints(project, &run, &told.files);
    assert_eq!(removal.unwrap().left, Vec::<String>::new());
    assert_eq!(there(&lab, &run), [20, 30]);
}

/// A recipe with a typing error is repaired in a minute, and a checkpoint that is deleted does
/// not come back: while a file cannot be read that may begin with one of them, all of them stay.
pub fn in_doubt_all_of_them_stay() {
    let lab = Lab::new("spare-in-doubt");
    let core = lab.core("good");
    let project = &lab.project;
    let run = finished(&lab, &core);
    let other = finished(&lab, &core);
    let spoil = |file: &str| {
        let path = project.folder.join(file);
        let text = fs::read(&path).unwrap();
        // The last brackets are missing, as after a slip in an editor.
        fs::write(&path, &text[..text.len() - 3]).unwrap();
        text
    };
    let refused = |file: &str| {
        let looked = core.spare_checkpoints(project, &run, None);
        let removed = core.remove_spare_checkpoints(project, &run, &files(&run, &[10, 20]));
        for error in [looked.unwrap_err(), removed.unwrap_err()] {
            assert_eq!(error.code(), "EL-CORE-197", "{error}");
            assert!(
                error.to_string().contains(&format!("\"{file}\"")),
                "{error}"
            );
        }
        assert_eq!(there(&lab, &run), [10, 20, 30]);
        // It says nothing of another run.
        let spare = core.spare_checkpoints(project, &other, None).unwrap();
        assert_eq!(spare.files, files(&other, &[10, 20]), "{file}");
    };

    recipe_from(&lab, "from-ten", &run, 10);
    let group = core.create_seed_group(project, "recipes/from-ten.json", &[1, 2]);
    let group = format!("{GROUPS_FOLDER}/{}.json", group.unwrap().group_id);
    let recipe = "recipes/from-ten.json";
    let whole = spoil(recipe);
    refused(recipe);
    fs::write(project.folder.join(recipe), whole).unwrap();

    let whole = spoil(&group);
    refused(&group);
    fs::write(project.folder.join(&group), whole).unwrap();

    // A run says it in two files, and one of them is enough.
    let begun = stopped_run(&lab, &core, &starting_from(&lab, &run, Some(20)), 10);
    let (record, copy) = (
        format!("runs/{begun}/manifest.json"),
        format!("runs/{begun}/recipe.json"),
    );
    spoil(&record);
    let spare = core.spare_checkpoints(project, &run, None).unwrap();
    assert_eq!(spare.begun_with, [10, 20]);
    spoil(&copy);
    refused(&record);
    core.remove_run(project, &begun).unwrap();
    let spare = core.spare_checkpoints(project, &run, None).unwrap();
    assert_eq!(spare.begun_with, [10]);
}

pub fn a_run_that_needs_them_keeps_them() {
    let lab = Lab::new("spare-needed");
    let core = lab.core("good");
    let project = &lab.project;
    let nothing_spare = |run: &str| {
        let before = folder_listing(&lab.run_path(run));
        let spare = core.spare_checkpoints(project, run, None).unwrap();
        assert_eq!(spare, SpareCheckpoints::default());
        let removal = core.remove_spare_checkpoints(project, run, &files(run, &[10, 20]));
        assert_eq!(removal.unwrap(), CheckpointRemoval::default());
        assert_eq!(folder_listing(&lab.run_path(run)), before);
    };
    // It can go on.
    nothing_spare(&stopped_run(&lab, &core, &lab.recipe, 20));

    let run = finished(&lab, &core);
    // Files of it may lie on another machine.
    let note = lab.run_path(&run).join("remote.json");
    let text = "{\"schema_version\":1,\"machine\":\"workshop\",\"connection\":\"c-1\",\"place\":\
                \"easylabs-run-1-part1-1f\",\"segment\":1,\"left\":\"files\"}";
    fs::write(&note, text).unwrap();
    nothing_spare(&run);
    fs::remove_file(&note).unwrap();

    let refused = |code: &str| {
        let before = folder_listing(&lab.run_path(&run));
        let removal = core.remove_spare_checkpoints(project, &run, &files(&run, &[10, 20]));
        let error = removal.unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        assert_eq!(folder_listing(&lab.run_path(&run)), before);
    };
    // Somebody reads it, to export it for example.
    let reader = hold_lock(&lab, &run);
    refused("EL-CORE-005");
    drop(reader);
    // Without its last checkpoint the others are all that is left of its work.
    let last = checkpoint_file(&lab, &run, 30);
    let whole = fs::read(&last).unwrap();
    fs::write(&last, b"something else").unwrap();
    refused("EL-CORE-025");
    fs::remove_file(&last).unwrap();
    refused("EL-CORE-025");
    fs::write(&last, whole).unwrap();
    free(&lab, &core, &run).unwrap();
    assert_eq!(there(&lab, &run), [30]);
    let unknown = core.spare_checkpoints(project, "run-of-nobody", None);
    assert_eq!(unknown.unwrap_err().code(), "EL-CORE-006");
}

/// Windows removes no file another program keeps for itself. Elsewhere that keeps nobody, and
/// what does is a folder nobody may change, with every checkpoint in it.
pub fn one_that_is_held_goes_later() {
    let lab = Lab::new("spare-held");
    let core = lab.core("good");
    let run = finished(&lab, &core);
    let file = checkpoint_file(&lab, &run, 10);
    let holder = held(&file);
    let removal = free(&lab, &core, &run).unwrap();
    let named = |file: &String| file.starts_with(&format!("runs/{run}/checkpoints/part1/step"));
    assert!(removal.left.iter().all(named), "{removal:?}");
    assert!(
        removal
            .left
            .iter()
            .any(|file| file.ends_with("/step10.safetensors")),
        "{removal:?}"
    );
    let held = if cfg!(windows) {
        vec![10]
    } else {
        vec![10, 20]
    };
    assert_eq!(removal.left.len(), held.len(), "{removal:?}");
    let rest = size(&lab, &run, &held);
    let mut stay = held;
    stay.push(30);
    assert_eq!(there(&lab, &run), stay);
    assert_eq!(listed(&lab, &core, &run).state, RunState::Finished);
    drop(holder);

    let removal = free(&lab, &core, &run).unwrap();
    let freed = CheckpointRemoval {
        bytes: rest,
        left: Vec::new(),
    };
    assert_eq!(removal, freed);
    assert_eq!(there(&lab, &run), [30]);
}

pub fn ended_hard_at_any_point() {
    let lab = Lab::new("spare-crash");
    let core = lab.core("good");
    let run = finished(&lab, &core);
    let kept = lab.scratch.path("kept-run");
    copy_folder(&lab.run_path(&run), &kept);
    let mut problems = Vec::new();
    let mut seen = Vec::new();
    for point in 1.. {
        let _ = fs::remove_dir_all(lab.run_path(&run));
        copy_folder(&kept, &lab.run_path(&run));
        let (crashed, said) = crash_removal(&lab, "--crash-spare", point, &run);
        let (stay, state) = (there(&lab, &run), listed(&lab, &core, &run).state);
        if state != RunState::Finished || !stay.contains(&30) {
            problems.push(format!("{said}: {state:?} with {stay:?}"));
        }
        free(&lab, &core, &run).unwrap();
        let after = there(&lab, &run);
        if after != [30] {
            problems.push(format!("{said}: the next one leaves {after:?}"));
        }
        seen.push(stay.len());
        if !crashed {
            break;
        }
    }
    none_of(problems);
    // Before the first of the two goes, before the second, and after both.
    assert!(
        seen.contains(&3) && seen.contains(&2) && seen.last() == Some(&1),
        "{seen:?}"
    );
}
