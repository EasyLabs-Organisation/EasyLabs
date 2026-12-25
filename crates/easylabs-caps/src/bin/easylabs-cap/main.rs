//! `easylabs-cap` runs a program under a resource cap.
//!
//! It caps itself first and starts the program afterwards, so the program is under the cap
//! from its first instruction on. See `--help` for the command line.

mod arguments;

use arguments::{Invocation, Request, USAGE};
use easylabs_caps::{CapError, cap_current_process};
use std::io::Write;
use std::process::Command;

/// Exit status when the command line or the cap was refused.
const EXIT_REFUSED: i32 = 125;
/// Exit status when the program could not be started.
const EXIT_NOT_STARTED: i32 = 126;

/// Why a program was not run. Each kind has a stable code.
#[derive(Debug, thiserror::Error)]
enum LaunchError {
    /// The cap could not be put in place.
    #[error("the resource cap was refused: {0}")]
    Cap(#[from] CapError),
    /// The program could not be started under the cap.
    #[error("the program \"{program}\" could not be started: {detail}")]
    Start { program: String, detail: String },
}

impl LaunchError {
    /// The stable code of this kind of error.
    fn code(&self) -> &'static str {
        match self {
            Self::Cap(error) => error.code(),
            Self::Start { .. } => "EL-CAPS-107",
        }
    }

    /// The exit status that reports this error.
    fn exit_status(&self) -> i32 {
        match self {
            Self::Cap(_) => EXIT_REFUSED,
            Self::Start { .. } => EXIT_NOT_STARTED,
        }
    }
}

fn main() {
    let status = match arguments::parse(std::env::args_os().skip(1)) {
        Ok(Request::Help) => print_line(USAGE),
        Ok(Request::Version) => print_line(concat!("easylabs-cap ", env!("CARGO_PKG_VERSION"))),
        Ok(Request::Run(invocation)) => match launch(&invocation) {
            Ok(status) => status,
            Err(error) => {
                report(&format!("{error} [{}]", error.code()));
                error.exit_status()
            }
        },
        Err(error) => {
            report(&format!("{error} [{}]\n\n{USAGE}", error.code()));
            EXIT_REFUSED
        }
    };
    // The cap ends with this process and takes every process that is still under it along.
    std::process::exit(status);
}

/// Caps this process, runs the program and returns its exit status.
fn launch(invocation: &Invocation) -> Result<i32, LaunchError> {
    cap_current_process(invocation.limits)?;
    let status = Command::new(&invocation.program)
        .args(&invocation.arguments)
        .status()
        .map_err(|error| LaunchError::Start {
            program: invocation.program.to_string_lossy().into_owned(),
            detail: error.to_string(),
        })?;
    // A program that ended without an exit status was ended from outside.
    Ok(status.code().unwrap_or(EXIT_REFUSED))
}

/// Writes `text` to the standard output and returns the exit status for success.
fn print_line(text: &str) -> i32 {
    // A closed output is no reason to fail: there is nobody left to tell.
    let _ = writeln!(std::io::stdout(), "{text}");
    0
}

/// Writes a message of this program to the standard error output.
fn report(message: &str) {
    // As in `print_line`, a closed output is ignored.
    let _ = writeln!(std::io::stderr(), "easylabs-cap: {message}");
}
