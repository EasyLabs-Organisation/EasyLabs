//! Folders of pictures and sounds as datasets of a project, through the core: taken in,
//! listed, checked, described and removed; an import that was stopped; and a recipe that names
//! such a dataset. None of it needs a worker.

mod common;
#[path = "common/media_files.rs"]
mod media_files;

use common::{Scratch, config, no_worker};
use easylabs_core::{
    Core, CoreError, DatasetFailure, MediaFolderState, MediaImportChoice, MediaImportReport,
    MediaKind, MediaLabels, Project, RunOptions, Stage,
};
use easylabs_data::{AnyManifest, Progress};
use easylabs_ir::{JsonFile, ProjectFile, RequestedProfile, SafetyProfile, TomlFile, TrustError};
use media_files::{PETS, png, stop_import, wav, write_pets};
use std::{
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
};

/// A project in the learning profile and, beside it, the folder `photos`.
struct Lab {
    scratch: Scratch,
    core: Core,
    project: Project,
}

impl Lab {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let core = Core::new(config(&scratch.path("settings"), no_worker()));
        let project = core
            .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
            .unwrap();
        write_pets(&scratch.path("photos"));
        Self {
            scratch,
            core,
            project,
        }
    }

    fn import(&self, choice: &MediaImportChoice) -> Result<MediaImportReport, DatasetFailure> {
        self.core
            .import_media(&self.project, &self.scratch.path("photos"), choice, &mut go)
    }

    fn data(&self, name: &str) -> PathBuf {
        self.scratch.path("lab/data").join(name)
    }
}

fn pets() -> MediaImportChoice {
    MediaImportChoice {
        name: "pets".to_owned(),
        labels: MediaLabels::FirstFolder,
        depth: None,
    }
}

fn go(_: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn code<T>(result: Result<T, DatasetFailure>) -> String {
    match result {
        Ok(_) => panic!("it was not refused"),
        Err(failure) => failure.code().to_owned(),
    }
}

#[test]
fn a_folder_is_taken_in_listed_checked_described_and_removed() {
    let lab = Lab::new("media-walk");
    let (core, project) = (&lab.core, &lab.project);
    let report = lab.import(&pets()).unwrap();
    assert_eq!(report.files, PETS);
    assert_eq!(report.unlabeled, 1);
    let skipped: Vec<(&str, &str)> = report
        .skipped
        .iter()
        .map(|file| (file.name.as_str(), file.reason.code()))
        .collect();
    assert_eq!(skipped, [("notes.txt", "EL-DATA-211")]);

    let list = core.media_datasets(project).unwrap();
    assert!(list.unfinished.is_empty(), "{list:?}");
    assert_eq!(list.datasets.len(), 1, "{list:?}");
    assert_eq!(list.datasets[0].name, "pets");
    assert_eq!(list.datasets[0].manifest.as_ref(), Ok(&report.manifest));
    // The list of every dataset says of which kind each is.
    let kinds: Vec<(String, bool)> = core
        .datasets(project)
        .unwrap()
        .into_iter()
        .map(|state| {
            let media = matches!(state.manifest, Ok(AnyManifest::Media(_)));
            (state.name, media)
        })
        .collect();
    assert_eq!(
        kinds,
        [("pets".to_owned(), true), ("tiny".to_owned(), false)]
    );

    let checked = core.check_media(project, "pets", &mut go).unwrap();
    assert_eq!((checked.files, checked.bytes), (PETS, report.bytes));
    let described = core.describe_media(project, "pets", &mut go).unwrap();
    assert_eq!(
        described.kinds,
        [(MediaKind::Image, 2), (MediaKind::Audio, 2)]
    );
    assert_eq!(
        described.labels,
        [("cats".to_owned(), 2), ("dogs".to_owned(), 1)]
    );

    // A changed copy is noticed, and then nothing is removed.
    let copy = lab.scratch.path("lab").join(&report.manifest.files[0].file);
    let original = fs::read(&copy).unwrap();
    let mut changed = original.clone();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(&copy, &changed).unwrap();
    assert_eq!(
        code(core.check_media(project, "pets", &mut go)),
        "EL-DATA-024"
    );
    assert_eq!(code(core.remove_media(project, "pets")), "EL-DATA-025");
    fs::write(&copy, &original).unwrap();

    // The copies and the manifest go, the files they were made from stay.
    assert_eq!(core.remove_media(project, "pets").unwrap(), PETS + 1);
    assert!(!lab.data("pets").exists());
    assert!(!lab.data("pets.json").exists());
    assert!(lab.scratch.path("photos/cats/a.png").is_file());
    assert!(core.media_datasets(project).unwrap().datasets.is_empty());
}

#[test]
fn an_import_cancelled_while_it_copies_makes_no_dataset_and_can_be_done_again() {
    let lab = Lab::new("media-cancel");
    // Large enough that the copy reports in its middle.
    fs::write(lab.scratch.path("photos/long.wav"), wav(500_000)).unwrap();
    let mut stages = Vec::new();
    let mut copied = 0;
    let cancelled = lab.core.import_media(
        &lab.project,
        &lab.scratch.path("photos"),
        &pets(),
        &mut |progress| {
            if !stages.contains(&progress.stage) {
                stages.push(progress.stage);
            }
            if progress.stage == Stage::Copying && progress.done_bytes > 0 {
                copied = progress.done_bytes;
                assert!(copied < progress.total_bytes, "the copy was done");
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(())
        },
    );
    assert_eq!(code(cancelled), "EL-DATA-003");
    assert_eq!(stages, [Stage::Collecting, Stage::Copying]);
    assert!(copied > 0);
    let list = lab.core.media_datasets(&lab.project).unwrap();
    assert!(
        list.datasets.is_empty() && list.unfinished.is_empty(),
        "{list:?}"
    );
    assert!(!lab.data("pets").exists());
    assert_eq!(lab.import(&pets()).unwrap().files, PETS + 1);
}

#[test]
fn what_a_stopped_import_left_is_listed_and_removed_before_the_next_one() {
    let lab = Lab::new("media-stopped");
    let (core, project) = (&lab.core, &lab.project);
    stop_import(&lab.scratch.path("lab"), "pets");
    // A step on text that was stopped, and one that was stopped before it said what it takes
    // in, are none of the media imports.
    let text = "{\"journal\":{\"version\":1,\"dataset\":\"words\"}}\n\
                {\"folder\":{\"path\":\"data/words\"}}\n";
    fs::write(lab.data(".words.journal"), text).unwrap();
    fs::write(lab.data(".early.journal"), b"").unwrap();
    let list = core.media_datasets(project).unwrap();
    assert_eq!(list.unfinished, ["pets"]);
    assert!(list.datasets.is_empty(), "{list:?}");
    assert_eq!(code(lab.import(&pets())), "EL-DATA-019");
    assert_eq!(code(core.remove_media(project, "pets")), "EL-DATA-019");

    assert_eq!(core.remove_media_leftovers(project, "pets").unwrap(), 1);
    lab.import(&pets()).unwrap();
    // Nothing is left of an import that was done; its dataset stays.
    assert_eq!(core.remove_media_leftovers(project, "pets").unwrap(), 0);
    assert_eq!(
        core.check_media(project, "pets", &mut go).unwrap().files,
        PETS
    );
}

#[test]
fn an_import_that_still_runs_is_not_among_the_stopped_ones() {
    let lab = Lab::new("media-running");
    let mut asked = 0;
    lab.core
        .import_media(
            &lab.project,
            &lab.scratch.path("photos"),
            &pets(),
            &mut |progress| {
                if progress.stage == Stage::Copying {
                    asked += 1;
                    assert!(lab.data(".pets.journal").exists());
                    let list = lab.core.media_datasets(&lab.project).unwrap();
                    assert!(list.unfinished.is_empty(), "{list:?}");
                    assert!(list.datasets.is_empty(), "{list:?}");
                    let removed = lab.core.remove_media_leftovers(&lab.project, "pets");
                    assert_eq!(code(removed), "EL-DATA-010");
                    // Nobody is told that it was stopped.
                    let removed = lab.core.remove_media(&lab.project, "pets");
                    assert_eq!(code(removed), "EL-DATA-041");
                }
                ControlFlow::Continue(())
            },
        )
        .unwrap();
    assert!(asked > 0);
    let checked = lab.core.check_media(&lab.project, "pets", &mut go);
    assert_eq!(checked.unwrap().files, PETS);
}

#[test]
fn a_broken_media_manifest_is_listed_with_its_reason() {
    let lab = Lab::new("media-broken");
    lab.import(&pets()).unwrap();
    let file = lab.data("pets.json");
    let text = fs::read_to_string(&file).unwrap();
    let broken = text.replace("\"schema_version\": 1", "\"schema_version\": 99");
    assert_ne!(broken, text);
    fs::write(&file, broken).unwrap();
    // A broken manifest of text is none of the media datasets.
    fs::write(lab.data("words.json"), b"{").unwrap();
    let list = lab.core.media_datasets(&lab.project).unwrap();
    assert_eq!(list.datasets.len(), 1, "{list:?}");
    let error = list.datasets[0].manifest.as_ref().unwrap_err();
    assert_eq!(error.code(), "EL-DATA-031");
}

#[test]
fn a_recipe_that_names_a_media_dataset_is_refused_as_such() {
    let lab = Lab::new("media-recipe");
    let (core, project) = (&lab.core, &lab.project);
    lab.import(&pets()).unwrap();
    let mut recipe = core.load_recipe(project, "recipes/default.json").unwrap();
    recipe.data = "data/pets.json".to_owned();
    fs::write(
        lab.scratch.path("lab/recipes/pets.json"),
        recipe.to_json().unwrap(),
    )
    .unwrap();

    let refusals = [
        ("check", core.check(project, &recipe).err()),
        (
            "run",
            core.start_run(project, &recipe, RunOptions::default())
                .err(),
        ),
        (
            "group",
            core.create_seed_group(project, "recipes/pets.json", &[1, 2])
                .err(),
        ),
    ];
    for (what, error) in refusals {
        let error = error.unwrap_or_else(|| panic!("{what}: not refused"));
        assert_eq!(error.code(), "EL-DATA-029", "{what}: {error}");
        assert!(error.to_string().contains("\"pets\""), "{what}: {error}");
    }
    assert!(core.runs(project).unwrap().is_empty());
}

#[test]
fn the_limits_of_the_profile_and_the_depth_asked_for_bound_an_import() {
    let lab = Lab::new("media-limits");
    // Only the files directly in the folder.
    let flat = lab
        .import(&MediaImportChoice {
            depth: Some(0),
            ..pets()
        })
        .unwrap();
    assert_eq!(flat.files, 1);
    let deep: Vec<&str> = flat
        .skipped
        .iter()
        .filter(|file| file.reason.code() == "EL-DATA-206")
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(deep, ["cats", "dogs"]);

    // A hundred pictures are no problem for the learning profile; one entry more than it
    // allows is, and the count says so before.
    let most = SafetyProfile::Learning.max_media_entries();
    let many = lab.scratch.path("many");
    fs::create_dir_all(&many).unwrap();
    let write = |numbers: std::ops::RangeInclusive<usize>| {
        for number in numbers {
            fs::write(many.join(format!("{number}.png")), png(1, 1)).unwrap();
        }
    };
    let choice = |name: &str| MediaImportChoice {
        name: name.to_owned(),
        labels: MediaLabels::None,
        depth: None,
    };
    write(1..=100);
    let hundred = lab
        .core
        .import_media(&lab.project, &many, &choice("hundred"), &mut go)
        .unwrap();
    assert_eq!(hundred.files, 100);
    write(101..=most + 1);
    let counted = |project: &Project| {
        lab.core
            .inspect_media(project, &many, None, &mut go)
            .unwrap()
    };
    let entries = most as u64 + 1;
    let expected = |most: SafetyProfile| MediaFolderState {
        files: entries,
        entries,
        complete: true,
        most: Some(most.max_media_entries() as u64),
    };
    assert_eq!(counted(&lab.project), expected(SafetyProfile::Learning));
    let refused = lab
        .core
        .import_media(&lab.project, &many, &choice("many"), &mut go);
    assert_eq!(code(refused), "EL-DATA-038");
    // Under the standard profile the same folder is taken in, and it can still be removed
    // under the learning profile.
    let folder = lab.scratch.path("lab");
    let project = lab
        .core
        .trust_project(&folder, SafetyProfile::Standard)
        .unwrap();
    assert_eq!(counted(&project), expected(SafetyProfile::Standard));
    lab.core
        .import_media(&project, &many, &choice("many"), &mut go)
        .unwrap();
    let project = lab
        .core
        .trust_project(&folder, SafetyProfile::Learning)
        .unwrap();
    let removed = lab.core.remove_media(&project, "many").unwrap();
    // Every picture and the manifest.
    assert_eq!(removed, entries + 1);
}

/// The project of `lab` in the free profile: its file asks for it and the user allows it.
fn in_the_free_profile(lab: &Lab) -> Project {
    let folder = lab.scratch.path("lab");
    let path = folder.join("easylabs.toml");
    let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
    file.safety_profile = RequestedProfile::new(SafetyProfile::Free);
    fs::write(&path, file.to_toml().unwrap()).unwrap();
    let project = lab
        .core
        .trust_project(&folder, SafetyProfile::Free)
        .unwrap();
    assert_eq!(project.effective.profile(), Some(SafetyProfile::Free));
    project
}

#[test]
fn a_dataset_larger_than_a_stricter_profile_allows_is_named_so_and_can_be_checked_and_removed() {
    let lab = Lab::new("media-beyond");
    // One file more than the standard profile reads, and a label only the free one takes.
    let most = SafetyProfile::Standard.max_media_entries();
    let many = lab.scratch.path("many");
    fs::create_dir_all(&many).unwrap();
    let picture = png(1, 1);
    for number in 0..=most {
        fs::write(many.join(format!("{number}.png")), &picture).unwrap();
    }
    let label = "a".repeat(140);
    let labeled = lab.scratch.path("labeled").join(&label);
    fs::create_dir_all(&labeled).unwrap();
    fs::write(labeled.join("one.png"), &picture).unwrap();

    let free = in_the_free_profile(&lab);
    for (source, name, labels) in [
        ("many", "many", MediaLabels::None),
        ("labeled", "labeled", MediaLabels::FirstFolder),
    ] {
        let choice = MediaImportChoice {
            name: name.to_owned(),
            labels,
            depth: None,
        };
        let source = lab.scratch.path(source);
        lab.core
            .import_media(&free, &source, &choice, &mut go)
            .unwrap();
    }

    let project = lab
        .core
        .trust_project(&lab.scratch.path("lab"), SafetyProfile::Standard)
        .unwrap();
    let list = lab.core.media_datasets(&project).unwrap();
    let names: Vec<&str> = list.datasets.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["labeled", "many"]);
    let labeled = list.datasets[0].manifest.as_ref().unwrap();
    assert_eq!(labeled.files[0].label.as_ref(), Some(&label));
    // The refusal says how much there is and how much is allowed, and not that anything is
    // wrong with the dataset.
    let files = most as u64 + 1;
    let refused = list.datasets[1].manifest.as_ref().unwrap_err();
    assert_eq!(refused.code(), "EL-DATA-042", "{refused}");
    let message = refused.to_string();
    assert!(message.contains(&files.to_string()), "{message}");
    assert!(message.contains(&most.to_string()), "{message}");
    let unusable = lab.core.unusable_datasets(&project).unwrap();
    assert!(unusable.damaged.is_empty(), "{unusable:?}");

    for name in ["labeled", "many"] {
        let checked = lab.core.check_media(&project, name, &mut go).unwrap();
        let described = lab.core.describe_media(&project, name, &mut go).unwrap();
        assert_eq!(described.files, checked.files);
        let removed = lab.core.remove_media(&project, name).unwrap();
        // Every picture and the manifest.
        assert_eq!(removed, checked.files + 1);
    }
    let list = lab.core.media_datasets(&project).unwrap();
    assert!(list.datasets.is_empty(), "{list:?}");
}

#[test]
fn a_project_open_for_reading_only_is_checked_but_not_changed() {
    let lab = Lab::new("media-read-only");
    lab.import(&pets()).unwrap();
    stop_import(&lab.scratch.path("lab"), "other");
    // Another user of the machine, who has not allowed this folder.
    let core = Core::new(config(&lab.scratch.path("others"), no_worker()));
    let project = core.open_project(&lab.scratch.path("lab")).unwrap();
    assert_eq!(core.media_datasets(&project).unwrap().datasets.len(), 1);
    core.check_media(&project, "pets", &mut go).unwrap();
    core.describe_media(&project, "pets", &mut go).unwrap();

    let photos = lab.scratch.path("photos");
    let choice = MediaImportChoice {
        name: "more".to_owned(),
        ..pets()
    };
    let refusals = [
        core.inspect_media(&project, &photos, None, &mut go).err(),
        core.import_media(&project, &photos, &choice, &mut go).err(),
        core.remove_media(&project, "pets").err(),
        core.remove_media_leftovers(&project, "other").err(),
    ];
    for failure in refusals {
        assert_eq!(
            failure,
            Some(DatasetFailure::Core(CoreError::Trust(TrustError::ReadOnly)))
        );
    }
    assert!(lab.data("pets.json").is_file() && lab.data(".other.journal").is_file());
}

/// Fails if `message` names the folder `root` of the test, which lies in a folder of the
/// user.
fn assert_names_no_folder(message: &str, root: &Path) {
    let root = root.file_name().unwrap().to_string_lossy();
    assert!(!message.contains(&*root), "{message}");
}

#[test]
fn a_refused_folder_is_named_by_its_last_part_only() {
    let lab = Lab::new("media-names");
    let missing = lab.scratch.path("private/no-photos");
    let empty = lab.scratch.path("private/empty");
    fs::create_dir_all(&empty).unwrap();
    for (source, last, expected) in [
        (&missing, "no-photos", "EL-DATA-010"),
        (&empty, "empty", "EL-DATA-036"),
    ] {
        let failure = lab
            .core
            .import_media(&lab.project, source, &pets(), &mut go)
            .unwrap_err();
        assert_eq!(failure.code(), expected, "{failure}");
        let message = failure.to_string();
        assert!(message.contains(last), "{message}");
        assert!(!message.contains("private"), "{message}");
        assert_names_no_folder(&message, &lab.scratch.root);
        // The command line passes it on as an error of the core, with the same code.
        assert_eq!(CoreError::from(failure).code(), expected);
    }
}
