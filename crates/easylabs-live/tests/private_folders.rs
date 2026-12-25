//! No failure the window gets names a private folder of the machine: not when the name of
//! the folder holds characters that cleaning changes, and not when the message is cut
//! inside the folder. The folders of the machine are named before a message is cleaned or
//! shortened.

mod common;

use common::{Scratch, TIMES, follow, live, new_project};
use easylabs_core::{CoreConfig, WorkerProgram};
use easylabs_ir::{Hardware, Language, SafetyProfile};
use easylabs_live::LiveCore;
use easylabs_workbench::{
    Core, CoreFailure, JobEnd, MediaChoice, MediaLabels, NewProject, TaskContext,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The longest path, in bytes, that the system of this computer takes.
const LONGEST_PATH: usize = if cfg!(windows) {
    32_767
} else if cfg!(target_os = "macos") {
    1_023
} else {
    4_095
};

/// What a password in the name of a private folder looks like.
const MARKER: &str = "PASSWORT-7f3a";

/// The core passes on at most this many bytes of a message; a message with two texts gives
/// each about half of it.
const MAX_SHOWN: usize = 8_192;

/// The name of a private folder: the marker, then marks that turn text around or hide it.
fn private_name() -> String {
    format!("{MARKER}\u{202e}\u{61c}\u{2060}x")
}

/// A folder inside `root` whose whole path has `length` bytes and ends in the private
/// folder: parts of at most 200 bytes, as file systems take them.
fn private_folder(root: &Path, length: usize) -> PathBuf {
    let last = private_name();
    let mut folder = root.to_path_buf();
    let fixed = root.as_os_str().len() + 1 + last.len();
    let mut left = length.saturating_sub(fixed);
    while left > 0 {
        let part = left.saturating_sub(1).clamp(1, 200);
        folder.push("a".repeat(part));
        left = left.saturating_sub(part + 1);
    }
    folder.join(last)
}

/// The lengths of a folder for which the cut of a text of about `MAX_SHOWN / 2` bytes falls
/// before, inside and after the private folder at its end.
fn around_the_cut() -> impl Iterator<Item = usize> {
    let cut = MAX_SHOWN / 2;
    (cut - 64..=cut + 2 * private_name().len() + 64).step_by(3)
}

/// Fails if `failure` names the private folder.
fn assert_private(what: &str, failure: &CoreFailure) {
    for text in [&failure.message, &failure.code] {
        assert!(
            !text.to_uppercase().contains("PASSWORT"),
            "{what}: the failure names a private folder: {:?}",
            failure.message
        );
    }
}

fn with_worker(home: &Path, worker: &Path) -> LiveCore {
    LiveCore::new(CoreConfig {
        settings: home.to_path_buf(),
        hardware: Hardware { memory_mib: 8_192 },
        worker: WorkerProgram::new(worker),
        times: TIMES,
    })
}

#[test]
fn the_folder_of_a_missing_worker_is_never_named_wherever_the_message_is_cut() {
    let scratch = Scratch::new("private-worker");
    let home = scratch.path("home");
    let root = scratch.path("");
    let mut checked = 0;
    for length in [40].into_iter().chain(around_the_cut()) {
        // The folder need not exist: the worker is missing. Its name holds a control
        // character as well, which no folder that exists can.
        let folder = private_folder(&root, length);
        let program = folder.join("missing\u{7}worker.exe");
        let failure = with_worker(&home, &program)
            .devices(&TaskContext::detached())
            .unwrap_err();
        assert_eq!(failure.code, "EL-CORE-009", "{}", failure.message);
        assert_private(&format!("devices, folder of {length} bytes"), &failure);
        checked += 1;
    }
    assert!(checked > 40);
}

#[test]
fn a_run_without_its_worker_never_names_the_folder_of_the_worker() {
    let scratch = Scratch::new("private-run");
    let home = scratch.path("home");
    let project = new_project(&live(&home), &scratch.path("lab"));
    let root = scratch.path("");
    let cut = MAX_SHOWN / 2;
    for length in [40, cut - 8, cut + 4, cut + 16] {
        let program = private_folder(&root, length).join("missing-worker.exe");
        let missing = with_worker(&home, &program);
        let opened = missing.core().open_project(&project.folder).unwrap();
        let recipe = missing
            .core()
            .load_recipe(&opened, "recipes/default.json")
            .unwrap();
        let ticket = missing.start_run(&project, &recipe, false).unwrap();
        match follow(&ticket.feed, |_| {}).1 {
            JobEnd::Failed(failure) => {
                assert_eq!(failure.code, "EL-CORE-009", "{}", failure.message);
                assert_private(&format!("run, folder of {length} bytes"), &failure);
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn damaged_settings_in_a_private_folder_are_never_named_wherever_the_message_is_cut() {
    let scratch = Scratch::new("private-settings");
    let project = new_project(&live(&scratch.path("home")), &scratch.path("lab"));
    let root = scratch.path("settings");
    let mut checked = 0;
    // Where only some of the lengths are possible, they stand closer together.
    let step = if cfg!(windows) { 4 } else { 1 };
    for length in [60].into_iter().chain(around_the_cut().step_by(step)) {
        let settings = private_folder(&root, length);
        let file = settings.join("trust.json");
        if file.as_os_str().len() > LONGEST_PATH {
            continue;
        }
        fs::create_dir_all(&settings).unwrap();
        fs::write(file, b"{").unwrap();
        let failure = live(&settings).open_project(&project.folder).unwrap_err();
        assert_eq!(failure.code, "EL-CORE-018", "{}", failure.message);
        assert_private(&format!("settings, folder of {length} bytes"), &failure);
        fs::remove_dir_all(&root).unwrap();
        checked += 1;
    }
    // No path on a Mac is long enough for a cut.
    let least = if cfg!(target_os = "macos") { 1 } else { 11 };
    assert!(checked >= least, "{checked}");
}

/// A folder the user chose is named by its last part, also when the folders above it have
/// names that cleaning changes. (One so long that the message is cut is named as far as it
/// is shown, with the folders of the machine in it named by what they are.)
#[test]
fn a_chosen_folder_inside_a_private_folder_is_named_by_its_last_part() {
    let scratch = Scratch::new("private-chosen");
    let core = live(&scratch.path("home"));
    for length in [60, 400, 2_000] {
        let chosen = private_folder(&scratch.path("chosen"), length).join("lab");
        if chosen.join("easylabs.toml").as_os_str().len() > LONGEST_PATH {
            continue;
        }
        fs::create_dir_all(&chosen).unwrap();
        fs::write(chosen.join("notes.txt"), b"mine").unwrap();
        let failure = core
            .create_project(
                &NewProject {
                    template: "tiny-bytes".to_owned(),
                    folder: chosen.clone(),
                    name: "lab".to_owned(),
                    profile: SafetyProfile::Learning,
                    language: Language::En,
                },
                &TaskContext::detached(),
            )
            .unwrap_err();
        assert_private(&format!("not empty, folder of {length} bytes"), &failure);
        let failure = core.open_project(&chosen).unwrap_err();
        assert_eq!(failure.code, "EL-CORE-002", "{}", failure.message);
        assert_private(
            &format!("not a project, folder of {length} bytes"),
            &failure,
        );
        fs::remove_dir_all(scratch.path("chosen")).unwrap();
    }
}

/// A folder of pictures the user chose is named by its last part, not by the folders above it,
/// and what is taken in from it names none of them either.
#[test]
fn a_folder_of_media_inside_a_private_folder_is_named_by_its_last_part() {
    let scratch = Scratch::new("private-media");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let task = TaskContext::detached();
    let choice = MediaChoice {
        name: "pets".to_owned(),
        labels: MediaLabels::FirstFolder,
        depth: None,
    };
    for length in [60, 400] {
        let private = private_folder(&scratch.path("chosen"), length);
        let empty = private.join("empty");
        fs::create_dir_all(&empty).unwrap();
        for (folder, code) in [
            (private.join("missing"), "EL-DATA-010"),
            (empty, "EL-DATA-036"),
        ] {
            let failure = core
                .import_media(&project, &folder, &choice, &task)
                .unwrap_err();
            assert_eq!(failure.code, code, "{}", failure.message);
            assert_private(&format!("media, folder of {length} bytes"), &failure);
        }
        fs::remove_dir_all(scratch.path("chosen")).unwrap();
    }
}
