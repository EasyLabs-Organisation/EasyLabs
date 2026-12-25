//! The commands for pictures, sounds and videos, from the outside: the program `easylabs`
//! with files the test puts together. None of these commands starts a worker.

#[path = "../../easylabs-core/tests/common/media_files.rs"]
mod media_files;

use media_files::{PETS, stop_import, write_large_manifest, write_pets};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// A folder of its own for one test, removed again when the test ends in any way.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    /// A new folder with the project `lab` and the folder `photos`.
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("easylabs-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let scratch = Self { root };
        write_pets(&scratch.path("photos"));
        ok(&scratch, &["new", "--folder", "lab", "--name", "lab"]);
        scratch
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Runs `easylabs` with `arguments` in the folder of the test.
fn easylabs(scratch: &Scratch, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_easylabs"))
        .current_dir(&scratch.root)
        .env("EASYLABS_HOME", scratch.path("home"))
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// Runs `easylabs` and expects it to succeed; returns what it wrote.
fn ok(scratch: &Scratch, arguments: &[&str]) -> String {
    let output = easylabs(scratch, arguments);
    assert!(
        output.status.success(),
        "{arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Runs `easylabs`, expects it to refuse with `code` and returns the message.
fn refused(scratch: &Scratch, arguments: &[&str], code: &str) -> String {
    let output = easylabs(scratch, arguments);
    let message = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{arguments:?}: {message}");
    assert!(
        message.contains(&format!("error {code}:")),
        "{arguments:?}: {message}"
    );
    message
}

fn is_file(folder: &Path, name: &str) -> bool {
    folder.join(name).is_file()
}

#[test]
fn a_folder_is_imported_listed_checked_described_and_removed() {
    let scratch = Scratch::new("media-walk");
    let import = [
        "media-import",
        "--project",
        "lab",
        "--folder",
        "photos",
        "--name",
        "pets",
    ];
    let named = |command: &str| ok(&scratch, &[command, "--project", "lab", "--name", "pets"]);
    let text = ok(&scratch, &["media", "--project", "lab"]);
    assert!(text.contains("has no datasets of pictures"), "{text}");

    let text = ok(&scratch, &import);
    assert!(text.contains(&format!("took {PETS} files")), "{text}");
    assert!(text.contains("without a label"), "{text}");
    assert!(text.contains("in no subfolder: 1 file\n"), "{text}");
    assert!(text.contains("notes.txt"), "{text}");
    assert!(text.contains("EL-DATA-211"), "{text}");
    assert!(text.contains("not possible yet"), "{text}");
    let lab = scratch.path("lab");
    assert!(is_file(&lab, "data/pets.json") && is_file(&lab, "data/pets/000001.png"));
    // A dataset is never replaced.
    refused(&scratch, &import, "EL-DATA-013");

    let text = ok(&scratch, &["media", "--project", "lab"]);
    assert!(text.contains(&format!("pets  {PETS} files")), "{text}");
    let text = named("media-check");
    assert!(text.contains(&format!("pets: {PETS} files")), "{text}");
    let text = named("media-describe");
    for line in ["pictures: 2", "sounds: 2", "cats: 2", "8 to 32 wide"] {
        assert!(text.contains(line), "{line}: {text}");
    }

    let text = named("media-remove");
    assert!(text.contains(&format!("({} files)", PETS + 1)), "{text}");
    assert!(!lab.join("data/pets").exists());
    assert!(is_file(&scratch.path("photos"), "cats/a.png"));
    let text = named("media-remove");
    assert!(text.contains("nothing was removed"), "{text}");
}

#[test]
fn labels_and_depth_are_chosen_and_a_wrong_value_is_refused() {
    let scratch = Scratch::new("media-choice");
    let import = |more: &[&'static str]| {
        let mut arguments = vec![
            "media-import",
            "--project",
            "lab",
            "--folder",
            "photos",
            "--name",
            "flat",
        ];
        arguments.extend(more);
        arguments
    };
    let message = refused(&scratch, &import(&["--labels", "names"]), "EL-CORE-022");
    assert!(message.contains("folders or none"), "{message}");
    let text = ok(&scratch, &import(&["--labels", "none", "--depth", "0"]));
    assert!(text.contains("took 1 file with"), "{text}");
    assert!(!text.contains("without a label"), "{text}");
    assert!(text.contains("EL-DATA-206"), "{text}");
}

#[test]
fn a_dataset_larger_than_the_profile_allows_is_named_with_what_still_works() {
    let scratch = Scratch::new("media-beyond");
    // The standard profile reads 4,096 files.
    write_large_manifest(&scratch.path("lab"), "many", 4_097);
    let text = ok(&scratch, &["media", "--project", "lab"]);
    for part in [
        "many  larger than the safety profile allows, EL-DATA-042",
        "4097 files",
        "4096 files",
        "easylabs media-check --project lab --name many",
        "easylabs media-remove --project lab --name many",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    let remove = ["media-remove", "--project", "lab", "--name", "many"];
    let text = ok(&scratch, &remove);
    assert!(text.contains("(1 file)"), "{text}");
}

#[test]
fn a_stopped_import_is_named_with_the_command_that_removes_it() {
    let scratch = Scratch::new("media-clean");
    stop_import(&scratch.path("lab"), "pets");
    let text = ok(&scratch, &["media", "--project", "lab"]);
    assert!(
        text.contains("easylabs media-clean --project lab --name pets"),
        "{text}"
    );
    let clean = ["media-clean", "--project", "lab", "--name", "pets"];
    let text = ok(&scratch, &clean);
    assert!(text.contains("(1 file)"), "{text}");
    let text = ok(&scratch, &clean);
    assert!(text.contains("nothing is left"), "{text}");
}

#[test]
fn a_recipe_with_a_media_dataset_is_refused_with_the_reason() {
    let scratch = Scratch::new("media-recipe");
    ok(
        &scratch,
        &[
            "media-import",
            "--project",
            "lab",
            "--folder",
            "photos",
            "--name",
            "pets",
        ],
    );
    let recipe = fs::read_to_string(scratch.path("lab/recipes/default.json")).unwrap();
    let changed = recipe.replace("data/tiny.json", "data/pets.json");
    assert_ne!(changed, recipe);
    fs::write(scratch.path("lab/recipes/default.json"), changed).unwrap();
    for command in ["check", "run"] {
        let message = refused(&scratch, &[command, "--project", "lab"], "EL-DATA-029");
        assert!(message.contains("\"pets\""), "{message}");
    }
}
