//! Removing a dataset of text from a project: its files go, what it was made from stays, and
//! the person is told what uses it. What runs do with it needs a worker and is tested in
//! `fake_worker/dataset_removal.rs`.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{Core, DatasetFailure, DatasetUse, Project};
use easylabs_ir::{DatasetManifest, JsonFile as _, Recipe};
use std::{fs, ops::ControlFlow, path::PathBuf};

const STORY: &str = "one\ntwo\nthree\nfour\n";

struct Lab {
    scratch: Scratch,
    core: Core,
    project: Project,
}

impl Lab {
    /// A project from `template` and a text file `story.txt` beside it.
    fn new(name: &str, template: &str) -> Self {
        let scratch = Scratch::new(name);
        let core = Core::new(config(&scratch.path("settings"), no_worker()));
        let project = core
            .create_project(&scratch.path("lab"), "lab", template)
            .unwrap();
        fs::write(scratch.path("story.txt"), STORY).unwrap();
        Self {
            scratch,
            core,
            project,
        }
    }

    fn import(&self, name: &str) {
        self.core
            .import_dataset(
                &self.project,
                &self.scratch.path("story.txt"),
                name,
                None,
                &mut |_| ControlFlow::Continue(()),
            )
            .unwrap();
    }

    fn data(&self, name: &str) -> PathBuf {
        self.scratch.path("lab/data").join(name)
    }

    /// Writes the recipe `name`, a copy of the one of the template that names `data`.
    fn recipe(&mut self, name: &str, data: &str) {
        let recipe = self
            .core
            .load_recipe(&self.project, "recipes/default.json")
            .unwrap();
        let recipe = Recipe {
            data: data.to_owned(),
            ..recipe
        };
        let file = self.scratch.path("lab/recipes").join(name);
        fs::write(file, recipe.to_json().unwrap()).unwrap();
        self.project = self.core.open_project(&self.project.folder).unwrap();
    }

    fn uses(&self, name: &str) -> DatasetUse {
        self.core
            .dataset_use(&self.project, name, &|| false)
            .unwrap()
    }

    /// The names of the datasets the project can use.
    fn listed(&self) -> Vec<String> {
        let mut datasets = self.core.datasets(&self.project).unwrap();
        datasets.retain(|dataset| dataset.manifest.is_ok());
        datasets.into_iter().map(|dataset| dataset.name).collect()
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, DatasetFailure>) -> String {
    match result {
        Ok(done) => panic!("it was not refused: {done:?}"),
        Err(failure) => failure.code().to_owned(),
    }
}

#[test]
fn a_dataset_goes_with_its_files_and_the_file_it_was_taken_from_stays() {
    let lab = Lab::new("removal-files", "tiny-bytes");
    let before = lab.listed();
    lab.import("story");
    assert_eq!(lab.uses("story"), DatasetUse::default());
    let removal = lab.core.remove_dataset(&lab.project, "story").unwrap();
    assert_eq!(removal.files, 2);
    assert_eq!(removal.used, DatasetUse::default());
    assert!(!lab.data("story").exists());
    assert!(!lab.data("story.json").exists());
    assert_eq!(lab.listed(), before);
    assert_eq!(
        fs::read_to_string(lab.scratch.path("story.txt")).unwrap(),
        STORY
    );
    // Nothing is left to remove, and the name is free for another file.
    let again = lab.core.remove_dataset(&lab.project, "story").unwrap();
    assert_eq!(again.files, 0);
    lab.import("story");
}

#[test]
fn the_recipes_that_name_a_dataset_are_told_and_stay() {
    let mut lab = Lab::new("removal-recipes", "tiny-bytes");
    lab.import("story");
    lab.recipe("mine.json", "data/story.json");
    lab.recipe("theirs.json", "data/Story.json");
    lab.recipe("other.json", "data/story_parts.json");
    // One nobody can read says nothing, and keeps nobody from removing the dataset.
    fs::write(lab.scratch.path("lab/recipes/broken.json"), b"{").unwrap();
    lab.project = lab.core.open_project(&lab.project.folder).unwrap();
    let uses = lab.uses("story");
    assert_eq!(uses.recipes, ["recipes/mine.json", "recipes/theirs.json"]);
    assert_eq!(
        DatasetUse {
            recipes: Vec::new(),
            ..uses.clone()
        },
        DatasetUse::default()
    );
    let removal = lab.core.remove_dataset(&lab.project, "story").unwrap();
    assert_eq!(removal.used, uses);
    assert!(lab.scratch.path("lab/recipes/mine.json").is_file());
}

#[test]
fn the_files_a_template_keeps_elsewhere_are_named_and_stay() {
    let lab = Lab::new("removal-kept", "char-lm");
    let name = lab.listed().remove(0);
    let uses = lab.uses(&name);
    assert_eq!(uses.kept, ["data/train.jsonl", "data/validation.jsonl"]);
    assert_eq!(uses.recipes, ["recipes/default.json"]);
    let removal = lab.core.remove_dataset(&lab.project, &name).unwrap();
    assert_eq!((removal.files, removal.used), (1, uses));
    assert!(lab.data("train.jsonl").is_file() && lab.data("validation.jsonl").is_file());
    assert!(lab.listed().is_empty());
}

#[test]
fn a_dataset_larger_than_the_profile_allows_now_can_be_removed() {
    let lab = Lab::new("removal-large", "tiny-bytes");
    lab.import("story");
    // As it was taken in under a freer profile; the file itself is gone.
    let file = lab.data("story.json");
    let mut manifest = DatasetManifest::from_json(&fs::read(&file).unwrap()).unwrap();
    manifest.splits[0].bytes = 1 << 50;
    assert!(manifest.check(&lab.project.limits).is_err());
    fs::write(&file, manifest.to_json().unwrap()).unwrap();
    fs::remove_file(lab.data("story/train.txt")).unwrap();
    assert_eq!(lab.uses("story"), DatasetUse::default());
    let removal = lab.core.remove_dataset(&lab.project, "story").unwrap();
    assert_eq!(removal.files, 1);
    assert!(!lab.data("story").exists());
}

#[test]
fn a_dataset_whose_description_is_damaged_goes_when_that_is_asked_for() {
    let mut lab = Lab::new("removal-damaged", "tiny-bytes");
    lab.import("story");
    lab.recipe("mine.json", "data/story.json");
    fs::write(lab.data("story.json"), b"{\"schema_version\": 1").unwrap();
    // What uses it can be told all the same.
    let uses = lab.uses("story");
    assert_eq!(uses.recipes, ["recipes/mine.json"]);
    assert!(uses.kept.is_empty(), "{uses:?}");
    // The usual removal says why it cannot check the files, and leaves them.
    let refused = code(lab.core.remove_dataset(&lab.project, "story"));
    assert!(refused.starts_with("EL-IR-"), "{refused}");
    assert!(lab.data("story/train.txt").is_file());

    let removed = lab.core.remove_dataset_or_damaged(&lab.project, "story");
    let removal = removed.unwrap();
    assert_eq!((removal.files, removal.used), (2, uses));
    assert!(!lab.data("story").exists() && !lab.data("story.json").exists());
    let unusable = lab.core.unusable_datasets(&lab.project).unwrap();
    assert!(unusable.damaged.is_empty(), "{unusable:?}");
    lab.import("story");
}

#[test]
fn what_changed_or_is_no_dataset_of_text_is_refused_and_stays() {
    let lab = Lab::new("removal-refused", "tiny-bytes");
    lab.import("story");
    fs::write(lab.data("story/train.txt"), b"my own work\n").unwrap();
    fs::create_dir(lab.data("my_notes")).unwrap();
    fs::write(lab.data(".stopped.journal"), b"").unwrap();
    for (name, expected) in [
        ("story", "EL-DATA-025"),
        ("my_notes", "EL-DATA-026"),
        ("stopped", "EL-DATA-019"),
        ("STORY", "EL-DATA-027"),
        ("a/b", "EL-DATA-002"),
    ] {
        let removed = lab.core.remove_dataset(&lab.project, name);
        assert_eq!(code(removed), expected, "{name}");
    }
    assert!(lab.data("story.json").is_file() && lab.data("story/train.txt").is_file());
    assert!(lab.data("my_notes").is_dir());
}

#[test]
fn looking_for_what_uses_a_dataset_can_be_cancelled() {
    let lab = Lab::new("removal-cancelled", "tiny-bytes");
    let looked = lab.core.dataset_use(&lab.project, "tiny", &|| true);
    assert_eq!(code(looked), "EL-DATA-003");
}

#[test]
fn a_folder_open_for_reading_only_keeps_its_datasets() {
    let lab = Lab::new("removal-reading", "tiny-bytes");
    lab.import("story");
    // The same folder as one from elsewhere: another user, who approved nothing.
    let other = Core::new(config(&lab.scratch.path("other settings"), no_worker()));
    let project = other.open_project(&lab.project.folder).unwrap();
    assert!(project.effective.profile().is_none());
    assert_eq!(
        other.dataset_use(&project, "story", &|| false).unwrap(),
        DatasetUse::default()
    );
    let removed = other.remove_dataset(&project, "story");
    assert_eq!(code(removed), "EL-IR-321");
    assert!(lab.data("story/train.txt").is_file());
}
