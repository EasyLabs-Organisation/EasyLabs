//! What the window shows of a failure: never a folder of the machine (and so never the name
//! of its user), and never a character that hides or turns text around.

mod common;

use common::{Scratch, TIMES, follow, live, new_project};
use easylabs_core::{CoreConfig, WorkerProgram};
use easylabs_ir::{BlockId, Hardware, Language, SafetyProfile};
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, CoreFailure, JobEnd, NewProject, TaskContext};
use std::{fs, path::Path};

/// Characters that hide text or turn its direction around.
fn hidden(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
        )
}

/// Every way the folder `scratch` may be written, and the user folder and name of this
/// machine; none of it may stand in a message.
fn machine_names(scratch: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let mut add = |text: String| {
        let text = text.trim_end_matches(['\\', '/']).to_lowercase();
        if text.len() >= 3 {
            names.push(text.replace('\\', "/"));
            names.push(text.replace('/', "\\"));
        }
    };
    add(scratch.display().to_string());
    if let Ok(resolved) = fs::canonicalize(scratch) {
        add(resolved.display().to_string());
    }
    for variable in ["USERPROFILE", "HOME"] {
        if let Some(folder) = std::env::var_os(variable) {
            let folder = Path::new(&folder).to_path_buf();
            add(folder.display().to_string());
            if let Some(user) = folder.file_name() {
                add(user.to_string_lossy().into_owned());
            }
        }
    }
    names
}

fn assert_shown(what: &str, failure: &CoreFailure, scratch: &Path) {
    let message = failure.message.to_lowercase().replace('\\', "/");
    for name in machine_names(scratch) {
        let name = name.replace('\\', "/");
        assert!(
            !message.contains(&name),
            "{what}: the message names a folder of the machine ({name}): {}",
            failure.message
        );
    }
    assert!(
        !failure.message.chars().any(hidden),
        "{what}: the message holds a hidden character: {:?}",
        failure.message
    );
}

#[test]
fn no_failure_the_window_gets_names_a_folder_of_the_machine_or_hides_characters() {
    let scratch = Scratch::new("messages");
    let root = scratch.path("");
    let home = scratch.path("home");
    let core = live(&home);
    let project = new_project(&core, &scratch.path("lab"));

    // The settings are damaged.
    let damaged = scratch.path("damaged-home");
    fs::create_dir_all(&damaged).unwrap();
    fs::write(damaged.join("trust.json"), b"{").unwrap();
    let failure = live(&damaged).open_project(&project.folder).unwrap_err();
    assert_eq!(failure.code, "EL-CORE-018");
    assert_shown("damaged settings", &failure, &root);

    // A folder that is not a project, given as written in other letters and through `..`.
    let plain = scratch.path("NotAProject");
    fs::create_dir_all(&plain).unwrap();
    let written = scratch.path("lab").join("..").join("notaproject");
    let failure = core.open_project(&written).unwrap_err();
    assert_eq!(failure.code, "EL-CORE-002");
    assert_shown("not a project", &failure, &root);

    // The worker program cannot be started: for a short order and for a run.
    let missing = live_with_worker(
        &home,
        &scratch.path("secret-dir").join("missing-worker.exe"),
    );
    let failure = missing.devices(&TaskContext::detached()).unwrap_err();
    assert_eq!(failure.code, "EL-CORE-009");
    assert_shown("devices without a worker", &failure, &root);
    let opened = missing.core().open_project(&project.folder).unwrap();
    let recipe = missing
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    let ticket = missing.start_run(&project, &recipe, false).unwrap();
    match follow(&ticket.feed, |_| {}).1 {
        JobEnd::Failed(failure) => {
            assert_eq!(failure.code, "EL-CORE-009");
            assert_shown("run without a worker", &failure, &root);
        }
        other => panic!("{other:?}"),
    }

    // Names from files and folders that turn text around.
    let turned = scratch.path("dir\u{202e}x");
    fs::create_dir_all(&turned).unwrap();
    fs::write(turned.join("notes.txt"), b"mine").unwrap();
    let failure = core
        .create_project(
            &NewProject {
                template: "tiny-bytes".to_owned(),
                folder: turned,
                name: "lab".to_owned(),
                profile: SafetyProfile::Learning,
                language: Language::En,
            },
            &TaskContext::detached(),
        )
        .unwrap_err();
    assert_shown("a folder that is not empty", &failure, &root);
    let block = project.folder.join("blocks");
    fs::create_dir_all(&block).unwrap();
    fs::write(
        block.join("double.toml"),
        "schema_version = 1\nid = \"double\"\nkind = \"layer\"\ntitle = \"Double\"\n\
         summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
    )
    .unwrap();
    let variant = core
        .create_variant(&project, &BlockId::new("double"))
        .unwrap();
    let graph = fs::read_to_string(project.folder.join("graphs/main.json"))
        .unwrap()
        .replace("std.gelu", variant.block.as_str());
    fs::write(project.folder.join("graphs/evil\u{202e}nosj.json"), graph).unwrap();
    let failure = core.discard_variant(&project, &variant.block).unwrap_err();
    assert_shown("a graph named to turn text around", &failure, &root);
}

fn live_with_worker(home: &Path, worker: &Path) -> LiveCore {
    LiveCore::new(CoreConfig {
        settings: home.to_path_buf(),
        hardware: Hardware { memory_mib: 8_192 },
        worker: WorkerProgram::new(worker),
        times: TIMES,
    })
}
