//! The command line of EasyLabs.
//!
//! Its commands, arguments and help texts come from the command registry of the core
//! (`easylabs_core::command_specs`). Every computation runs in the worker program
//! `easylabs-worker`, which is looked for in the environment variable `EASYLABS_WORKER`
//! and then next to this program. The decisions of the user (which project folders may
//! run) are kept in the folder named by `EASYLABS_HOME`, else in `%LOCALAPPDATA%\EasyLabs`
//! on Windows, `$HOME/Library/Application Support/EasyLabs` on macOS and
//! `$XDG_DATA_HOME/EasyLabs` or `$HOME/.local/share/EasyLabs` elsewhere: the folder of the
//! window. The decisions of earlier versions are taken over once ([`settings`]).
//!
//! Exit codes: 0 done, 1 refused or failed, 2 the command line is not readable.
//!
//! In a folder a package of EasyLabs was unpacked to, no update replaces the program while a
//! command runs, and no command runs while an update is being made ([`update`]).
//!
//! The command `mcp` writes the messages of its protocol to the standard output and nothing
//! else, whatever happens; everything it has to say itself goes to the error output.

#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

// First, so that its macros hold in every module below.
#[macro_use]
mod output;

mod agents;
mod args;
mod blocks;
mod commands;
mod data;
mod explain;
mod groups;
mod machines;
mod media;
mod old_project;
mod run_removal;
mod settings;
mod show;
mod try_out;
mod update;

use args::{Invocation, Request, Value, parse};
use easylabs_core::{
    Core, CoreConfig, CoreError, KnownFolders, WorkerProgram, WorkerTimes, clean_text,
    command_specs, own_program,
};
use easylabs_ir::Hardware;
use std::{
    env,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

/// How long the command line waits for a worker at each point before the core ends it.
/// A worker may be silent for the time of one step, of one batch of an evaluation or of one
/// token of an answer, of reading its data or of loading a checkpoint; the times are generous
/// for a slow machine and still end a worker that hangs.
const TIMES: WorkerTimes = WorkerTimes {
    greeting: Duration::from_secs(120),
    answer: Duration::from_secs(600),
    silence: Duration::from_secs(900),
    cancel: Duration::from_secs(60),
    exit: Duration::from_secs(30),
};

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let specs = command_specs();
    let invocation = match parse(&specs, &arguments) {
        Ok(Request::Help(text)) => {
            print!("{text}");
            return done();
        }
        Ok(Request::Run(invocation)) => invocation,
        Err(error) => {
            eprintln!("easylabs: {}", clean_text(&error.0, false, 4_096));
            return ExitCode::from(2);
        }
    };
    // Held until the command has ended.
    let _in_use = match update::begin(&arguments) {
        Ok(in_use) => in_use,
        Err(code) => return code,
    };
    let (config, names) = match config() {
        Ok(config) => config,
        Err(message) => {
            eprintln!("easylabs: {}", clean_text(&message, false, 4_096));
            return ExitCode::from(1);
        }
    };
    // The core names these folders before it cleans and shortens a message, so that a cut
    // never leaves part of one standing.
    let folders = every_folder(&config, &names, &invocation);
    let core = Core::naming(config, folders.clone());
    match commands::run(&core, &invocation) {
        Ok(()) => done(),
        Err(error) => {
            report(&error, &folders);
            if let Some(behind) = explain::behind(&error, &core.config().settings) {
                eprintln!("{behind}");
            }
            if let Some(command) = media::clean_command(&invocation, &error) {
                eprintln!("remove what is left of it with: {command}");
            }
            ExitCode::from(1)
        }
    }
}

/// The end of a command that did all it was asked. Whoever sent the output to a file has to learn
/// that part of it is missing there.
fn done() -> ExitCode {
    if !output::is_incomplete() {
        return ExitCode::SUCCESS;
    }
    eprintln!(
        "easylabs: the command is done, but part of what it said could not be written; is the disk \
         full?"
    );
    ExitCode::from(1)
}

/// The most bytes of the message of an error the command line writes: the core passes on
/// at most 8192 bytes, and the names of folders may grow by what the user typed.
const MAX_REPORT_BYTES: usize = 16_384;

/// Writes `error` to the error output, with its code and node and with `folders` named.
fn report(error: &CoreError, folders: &KnownFolders) {
    let node = error
        .node()
        .map(|node| format!(" (node \"{}\")", clean_text(node.as_str(), false, 128)))
        .unwrap_or_default();
    let message = match error {
        CoreError::Worker(failure) => failure.message.clone(),
        other => other.to_string(),
    };
    eprintln!(
        "error {}{node}: {}",
        clean_text(error.code(), false, 64),
        clean_text(
            &commands::without_prefix(&folders.name(&message)),
            true,
            MAX_REPORT_BYTES
        )
    );
}

/// `text` with every folder of `names` named as the user knows it.
fn named(text: &str, names: &[(PathBuf, String)]) -> String {
    known_folders(names).name(text)
}

/// The folders of `names`, each named as the user knows it.
fn known_folders(names: &[(PathBuf, String)]) -> KnownFolders {
    and_folders(KnownFolders::default(), names)
}

/// `folders` and those of `names`; of two for the same folder, the first of `names` wins.
fn and_folders(folders: KnownFolders, names: &[(PathBuf, String)]) -> KnownFolders {
    names
        .iter()
        .rev()
        .fold(folders, |folders, (folder, shown)| {
            folders.with(folder, shown)
        })
}

/// Every folder of the machine a message must not name, as the window has them
/// ([`KnownFolders::of_machine`]), named in the words of the command line where it has some:
/// the folders of `names`, and the settings folder by where it lies. A whole path the user
/// typed is shown as it was typed.
fn every_folder(
    config: &CoreConfig,
    names: &[(PathBuf, String)],
    invocation: &Invocation,
) -> KnownFolders {
    // A program given by a relative path is named as it was typed.
    let program = Some(config.worker.program.as_path()).filter(|program| program.is_absolute());
    let machine = KnownFolders::of_machine(&config.settings, program.unwrap_or(Path::new("")));
    let settings = known_folders(names).name(&config.settings.display().to_string());
    let folders = and_folders(machine, names).with(&config.settings, &settings);
    let typed = invocation.values.values().filter_map(|value| match value {
        Value::Path(path) if path.is_absolute() => Some(path),
        _ => None,
    });
    typed.fold(folders, |folders, path| {
        folders.with(path, &path.display().to_string())
    })
}

/// The settings of the core from the environment, and the folders the user did not name
/// with how messages name them: the folders of the settings as [`settings::names`] says,
/// the folder of this program by its role.
fn config() -> Result<(CoreConfig, Vec<(PathBuf, String)>), String> {
    let mut names = settings::names();
    let settings = settings::folder(&names)?;
    let worker = match env::var_os("EASYLABS_WORKER") {
        Some(program) => PathBuf::from(program),
        None => {
            let own = own_program()
                .map_err(|error| format!("the folder of this program is not known: {error}"))?;
            if let Some(folder) = own.parent() {
                names.push((folder.to_owned(), "<the folder of easylabs>".to_owned()));
            }
            own.with_file_name(format!("easylabs-worker{}", env::consts::EXE_SUFFIX))
        }
    };
    let memory_mib = easylabs_caps::machine_memory_mib().map_err(|error| {
        format!(
            "the memory of this machine could not be read: {error} ({})",
            error.code()
        )
    })?;
    let config = CoreConfig {
        settings,
        hardware: Hardware { memory_mib },
        worker: WorkerProgram::new(worker),
        times: TIMES,
    };
    Ok((config, names))
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_core::TEMP_FOLDER;
    use std::collections::BTreeMap;

    /// `folder` and `names` below it, as a message writes them.
    fn below(folder: &Path, names: &[&str]) -> String {
        let whole = names
            .iter()
            .fold(folder.to_owned(), |path, name| path.join(name));
        whole.display().to_string()
    }

    #[test]
    fn the_folders_of_the_machine_are_named_and_a_typed_path_stays() {
        let temporary = env::temp_dir();
        let typed = temporary.join("easylabs-typed").join("lab");
        let settings = temporary.join("easylabs-names").join("EasyLabs");
        let config = CoreConfig {
            settings: settings.clone(),
            hardware: Hardware { memory_mib: 8_192 },
            worker: WorkerProgram::new("tools/easylabs-worker"),
            times: TIMES,
        };
        let above = settings.parent().unwrap().to_owned();
        let names = [(above, "%LOCALAPPDATA%".to_owned())];
        let invocation = Invocation {
            command: "runs".to_owned(),
            values: BTreeMap::from([("project".to_owned(), Value::Path(typed.clone()))]),
        };
        let folders = every_folder(&config, &names, &invocation);

        let other = below(&temporary, &["driver", "cache.bin"]);
        let named = folders.name(&format!("reading {other} failed"));
        assert!(named.contains(TEMP_FOLDER), "{named}");
        assert!(!folders.reveals(&named), "{named}");
        for variable in ["HOME", "USERPROFILE"] {
            let Some(home) = env::var_os(variable).filter(|home| !home.is_empty()) else {
                continue;
            };
            let home = Path::new(&home);
            let named = folders.name(&below(home, &["notes", "diary.txt"]));
            assert!(!named.contains(&home.display().to_string()), "{named}");
        }
        // In the words of the command line where it has some, and as typed otherwise.
        let trust = folders.name(&below(&settings, &["trust.json"]));
        assert!(trust.starts_with("%LOCALAPPDATA%"), "{trust}");
        let inside = below(&typed, &["graphs", "main.json"]);
        assert_eq!(folders.name(&inside), inside);
        assert_eq!(
            folders.name("tools/easylabs-worker"),
            "tools/easylabs-worker"
        );
    }
}
