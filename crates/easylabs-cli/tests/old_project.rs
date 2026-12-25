//! The command that takes a project of the earlier application over, from the outside: the
//! program `easylabs`. It starts no worker.

use easylabs_core::old_files::{
    LegacyLimits, MigrationOptions, MigrationState, REPORT_FILE, Stage, migrate_watched,
    migration_state,
};
use easylabs_ir::{Hardware, SafetyProfile};
use std::{
    collections::BTreeMap,
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// A folder of its own for one test with every sample of the earlier application in `old`,
/// removed again when the test ends in any way.
struct Scratch {
    root: PathBuf,
    before: BTreeMap<PathBuf, Vec<u8>>,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("easylabs-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut scratch = Self {
            root,
            before: BTreeMap::new(),
        };
        let samples =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-legacy-import/tests/data");
        for (file, bytes) in files_of(&samples) {
            scratch.write(&Path::new("old").join(file), &bytes);
        }
        scratch.remember();
        scratch
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// Writes a file and the folders it lies in.
    fn write(&self, relative: &Path, bytes: &[u8]) {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// Notes what the old folder holds now.
    fn remember(&mut self) {
        self.before = files_of(&self.path("old"));
    }

    /// Checks that the old folder is, byte for byte, what it was.
    fn assert_old_is_untouched(&self) {
        let now = files_of(&self.path("old"));
        assert!(now == self.before, "the old folder changed");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Every file under `folder`, by path, with its content.
fn files_of(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let inside = path.strip_prefix(folder).unwrap().to_owned();
                files.insert(inside, fs::read(&path).unwrap());
            }
        }
    }
    files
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

/// The arguments that take the folder `from` over into the folder `to`, and `more`.
fn take<'a>(from: &'a str, to: &'a str, more: &[&'a str]) -> Vec<&'a str> {
    let mut arguments = vec!["import-legacy", "--from", from, "--to", to];
    arguments.extend(more);
    arguments
}

#[test]
fn without_yes_the_command_shows_what_becomes_of_every_file_and_writes_nothing() {
    let scratch = Scratch::new("old-overview");
    let text = ok(&scratch, &take("old", "new one", &[]));
    let count = scratch.before.len();
    assert!(text.contains(&format!("old holds {count} files")), "{text}");
    for file in scratch.before.keys() {
        let shown = file.to_str().unwrap().replace('\\', "/");
        assert!(text.contains(&format!("  {shown}")), "{shown}: {text}");
    }
    for part in [
        "taken over with losses: ",
        "where possible, a summary stay: ",
        "not from the earlier application; a copy stays: ",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(
        text.contains(&format!("copied unchanged: {count} files")),
        "{text}"
    );
    assert!(text.contains("nothing is written yet"), "{text}");
    // The command that goes on is ready to be typed.
    let next = "easylabs import-legacy --from old --to \"new one\" --yes";
    assert!(text.contains(next), "{text}");
    assert!(!scratch.path("new one").exists());
    scratch.assert_old_is_untouched();
}

#[test]
fn every_sample_is_taken_over_into_a_project_that_runs_only_after_it_is_allowed() {
    let scratch = Scratch::new("old-all");
    let arguments = take("old", "new", &["--name", "Alt", "--yes"]);
    let text = ok(&scratch, &arguments);
    assert!(
        text.contains("took the project over as \"Alt\" in new"),
        "{text}"
    );
    // Every old file is named with what was made of it, and what is lost with its field.
    for file in scratch.before.keys() {
        let shown = file.to_str().unwrap().replace('\\', "/");
        assert!(text.contains(&format!("\n{shown}: ")), "{shown}: {text}");
    }
    assert!(text.contains("graphs/"), "{text}");
    assert!(text.contains("\n  lost: "), "{text}");
    assert!(text.contains(REPORT_FILE), "{text}");
    assert!(text.contains("Before you pass this project on"), "{text}");
    assert!(scratch.path("new").join(REPORT_FILE).is_file());
    scratch.assert_old_is_untouched();

    // It may come from someone else: nothing of it runs until the user allows it.
    assert!(text.contains("easylabs trust --project new"), "{text}");
    let recipes = files_of(&scratch.path("new/recipes"));
    let recipe = Path::new("recipes").join(recipes.keys().next().unwrap());
    let recipe = recipe.to_str().unwrap().replace('\\', "/");
    let run = ["run", "--project", "new", "--recipe", &recipe];
    refused(&scratch, &run, "EL-IR-321");
    let text = ok(&scratch, &["trust", "--project", "new"]);
    assert!(text.contains("runs in new are allowed"), "{text}");
}

#[test]
fn a_text_that_names_this_computer_is_listed_with_its_file_and_field() {
    let mut scratch = Scratch::new("old-places");
    let letters = scratch.path("old/letters").display().to_string();
    let letters = letters.replace('\\', "/");
    let sample = scratch.path("old/classic/Qwen_Beispielprojekt.json");
    let graph = fs::read_to_string(sample).unwrap();
    let named = format!("\"config\":{{\"source\":\"{letters}\",");
    let graph = graph.replacen("\"config\":{", &named, 1);
    scratch.write(Path::new("old/places.json"), graph.as_bytes());
    scratch.remember();
    let text = ok(&scratch, &take("old", "new", &["--yes"]));
    assert!(
        text.contains("texts in the new files that name this computer"),
        "{text}"
    );
    assert!(
        text.contains("graphs/places.json: nodes[0].params.source = <"),
        "{text}"
    );
    // The list names the field; it does not repeat the folder.
    let root = scratch.root.display().to_string();
    assert!(!text.contains(&root), "{text}");
    assert!(!text.contains(&letters), "{text}");
    // The new file keeps the text as it was.
    let made = fs::read_to_string(scratch.path("new/graphs/places.json")).unwrap();
    assert!(made.contains(&letters), "{made}");
    scratch.assert_old_is_untouched();
}

#[test]
fn a_take_over_that_was_stopped_goes_on_with_the_same_command() {
    let scratch = Scratch::new("old-stopped");
    let new = scratch.path("new");
    fs::create_dir(&new).unwrap();
    let options = MigrationOptions {
        name: "Alt".to_owned(),
        logical_processors: Some(4),
    };
    let hardware = Hardware { memory_mib: 16_384 };
    let limits = LegacyLimits::from_limits(&SafetyProfile::Standard.limits(&hardware));
    let old = scratch.path("old");
    let stopped = migrate_watched(&old, &new, &options, &limits, &mut |progress| {
        if progress.stage == Stage::Convert {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    assert_eq!(stopped.unwrap_err().code(), "EL-LEGACY-016");
    let half = files_of(&new);

    // What was started is no project, and it is not the old one either.
    refused(&scratch, &["runs", "--project", "new"], "EL-CORE-002");
    refused(&scratch, &take("new", "other", &["--yes"]), "EL-CORE-174");
    let text = ok(&scratch, &take("old", "new", &[]));
    assert!(text.contains("a take-over that was stopped"), "{text}");
    assert!(files_of(&new) == half, "only looking changes nothing");

    ok(&scratch, &take("old", "new", &["--name", "Alt", "--yes"]));
    assert_eq!(migration_state(&new), Ok(MigrationState::Complete));
    ok(&scratch, &take("old", "whole", &["--name", "Alt", "--yes"]));
    let (gone_on, whole) = (files_of(&new), files_of(&scratch.path("whole")));
    let differ: Vec<&PathBuf> = gone_on
        .keys()
        .chain(whole.keys())
        .filter(|file| gone_on.get(*file) != whole.get(*file))
        .collect();
    assert!(
        differ.is_empty(),
        "not as in a project made without a stop: {differ:?}"
    );
    scratch.assert_old_is_untouched();
}

#[test]
fn a_folder_that_cannot_be_the_old_or_the_new_one_is_refused() {
    let scratch = Scratch::new("old-refused");
    scratch.write(Path::new("taken/letter.txt"), b"mine");
    let taken = take("old", "taken", &["--yes"]);
    refused(&scratch, &taken, "EL-CORE-003");
    assert_eq!(files_of(&scratch.path("taken")).len(), 1);
    // The new folder lies neither in the old one nor around it.
    let inside = take("old", "old/new", &["--yes"]);
    refused(&scratch, &inside, "EL-LEGACY-010");
    refused(&scratch, &take("old", ".", &["--yes"]), "EL-LEGACY-010");

    let nothing = take("taken", "new", &["--yes"]);
    let message = refused(&scratch, &nothing, "EL-CORE-171");
    assert!(message.contains("\"taken\""), "{message}");
    ok(&scratch, &["new", "--folder", "lab", "--name", "lab"]);
    refused(&scratch, &take("lab", "new", &["--yes"]), "EL-CORE-173");
    assert!(!scratch.path("new").exists());
    // Without the two folders the command line is not readable.
    let output = easylabs(&scratch, &["import-legacy", "--from", "old"]);
    assert_eq!(output.status.code(), Some(2));
    scratch.assert_old_is_untouched();
}

/// A file past the bound of a copy stays in the old folder, whatever its format is. The overview
/// says so once and does not also count it among the files of which a copy stays.
#[test]
fn a_file_too_large_to_copy_is_not_also_listed_as_copied() {
    let scratch = Scratch::new("old-too-large");
    let large = fs::File::create(scratch.path("old/large.bin")).unwrap();
    large.set_len(64 * 1024 * 1024 + 1).unwrap();
    drop(large);
    let text = ok(&scratch, &take("old", "new", &[]));
    let stays = "stays in the old folder, larger than a copy may be: large.bin";
    assert!(text.contains(stays), "{text}");
    assert!(!text.contains("\n  large.bin"), "{text}");
    assert!(text.contains("\nkeep the old folder: "), "{text}");

    // Without such a file nothing says that the old folder is still needed.
    fs::remove_file(scratch.path("old/large.bin")).unwrap();
    let text = ok(&scratch, &take("old", "new", &[]));
    assert!(!text.contains("keep the old folder"), "{text}");
}
