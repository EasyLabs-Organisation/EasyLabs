//! What comes before every command in a folder a package of EasyLabs was unpacked to: the
//! folder has to hold one whole version, and no update may replace it while the command runs.
//!
//! What a power cut left of an update is put right here. If the program is another version
//! after that, the command is handed on to the one that is there now, with everything it reads
//! and writes. A command of a version somebody built begins as ever.

use crate::{explain, settings};
use easylabs_core::clean_text;
use easylabs_update::{Begun, CURRENT_VERSION, InUse, InstallError, Installation, Version};
use std::{
    ffi::OsString,
    path::Path,
    process::{Command, ExitCode},
    time::Duration,
};

/// How long a command waits for an update that is being made.
const PATIENCE: Duration = Duration::from_secs(10);

/// Begins the command `arguments`: returns what keeps an update away for as long as it lives,
/// also one by somebody with more rights, or nothing where no update can be made.
///
/// # Errors
///
/// The command must not go on here: the code to end with, after everything was said.
pub fn begin(arguments: &[OsString]) -> Result<Option<InUse>, ExitCode> {
    let (Some(installation), Ok(current)) = (Installation::here(), Version::parse(CURRENT_VERSION))
    else {
        return Ok(None);
    };
    let begun = installation.begin(&current, PATIENCE).map_err(|error| {
        let message = clean_text(&error.to_string(), false, 4_096);
        eprintln!("error {}: {message}", error.code());
        say(&error);
        ExitCode::from(1)
    })?;
    let (Begun::Go { interrupted, .. } | Begun::Again { interrupted }) = &begun;
    if *interrupted {
        say(&InstallError::Interrupted);
    }
    match begun {
        // Why no update can be made is the business of the window.
        Begun::Go { in_use, .. } => Ok(in_use.ok()),
        Begun::Again { .. } => Err(hand_on(&installation.command_line(), arguments)),
    }
}

/// Explains `error` in the language of the person.
fn say(error: &InstallError) {
    let settings = settings::place().unwrap_or_default();
    if let Some(explanation) = explain::of_update(error, &settings) {
        eprintln!("{explanation}");
    }
}

/// Runs the command `arguments` with `program`, which reads and writes in the place of this
/// one, and returns how it ended.
fn hand_on(program: &Path, arguments: &[OsString]) -> ExitCode {
    match Command::new(program).args(arguments).status() {
        Ok(status) => {
            let code = status.code().and_then(|code| u8::try_from(code).ok());
            ExitCode::from(code.unwrap_or(1))
        }
        Err(error) => {
            eprintln!("easylabs: the version that is there now does not start: {error}");
            ExitCode::from(1)
        }
    }
}
