//! The commands of the worker program on another machine: `easylabs-worker remote ...`.
//!
//! EasyLabs on the computer of the user sends the files of a run to the machine and calls the
//! worker program there, over connections that may break at any moment:
//!
//! - `remote start --job <file> --events <file> --run-dir <folder>` starts the run and ends;
//! - `remote follow --events <file> --from <byte> --heartbeat-ms <n> --resources-ms <n>` prints
//!   what the run reported from a byte of its event file on, until the run is over;
//! - `remote cancel --run-dir <folder>` asks the run to stop, or keeps it from ever starting.
//!
//! The run itself is a fourth command, `remote run`, which only `remote start` calls: a process
//! that belongs to no connection. It starts the worker proper under the cap of the run and
//! writes its events to the event file ([`easylabs_core::compute_segment`]).
//!
//! Everything the commands know of each other is in the folder of the run (`state`). Every line
//! meant for EasyLabs begins with `@easylabs/1 `; the crate `easylabs-remote` describes the
//! lines and reads them. A refusal is the line `error <code> <message>`, and the exit code is
//! then 1.

mod follow;
mod resources;
mod start;
mod state;

use crate::{codes, failure::failure};
use easylabs_core::{Failure, clean_text};
use std::{
    ffi::OsString,
    io::{self, Write},
    path::Path,
    time::Duration,
};

/// What every line for EasyLabs begins with: the name and the version of the format.
const PREFIX: &str = "@easylabs/1 ";
/// The longest message of an `error` line, in bytes.
const MAX_MESSAGE_BYTES: usize = 1_000;

/// Runs `easylabs-worker remote` with `arguments`, the words after `remote`, and returns the
/// exit code of the program.
pub fn run(arguments: &[OsString], output: &mut dyn Write) -> u8 {
    let mut frames = Frames(output);
    match command(arguments, &mut frames) {
        Ok(()) => 0,
        Err(refusal) => {
            let message = clean_text(&refusal.message, false, MAX_MESSAGE_BYTES);
            // Nobody listens any more: the exit code still tells.
            let _ = frames.send(&format!("error {} {message}", refusal.code));
            1
        }
    }
}

fn command(arguments: &[OsString], frames: &mut Frames<'_>) -> Result<(), Failure> {
    let words: Option<Vec<&str>> = arguments.iter().map(|word| word.to_str()).collect();
    let words = words.ok_or_else(|| usage("an argument is not UTF-8"))?;
    let (name, rest) = words
        .split_first()
        .ok_or_else(|| usage("a command is missing after \"remote\""))?;
    match *name {
        "start" => {
            let [job, events, folder] = options(rest, ["--job", "--events", "--run-dir"])?;
            start::start(Path::new(job), Path::new(events), Path::new(folder), frames)
        }
        "run" => {
            let [job, events, folder] = options(rest, ["--job", "--events", "--run-dir"])?;
            start::run(Path::new(job), Path::new(events), Path::new(folder))
        }
        "follow" => {
            let names = ["--events", "--from", "--heartbeat-ms", "--resources-ms"];
            let [events, from, heartbeat, resources] = options(rest, names)?;
            let rhythm = follow::Rhythm {
                heartbeat: millis("--heartbeat-ms", heartbeat)?,
                resources: millis("--resources-ms", resources)?,
            };
            let from = number("--from", from)?;
            follow::follow(Path::new(events), from, rhythm, frames)
        }
        "cancel" => {
            let [folder] = options(rest, ["--run-dir"])?;
            start::cancel(Path::new(folder), frames)
        }
        _ => Err(usage(
            "the command after \"remote\" has to be start, follow or cancel",
        )),
    }
}

/// The values of the options `names`, each of which has to be there once, and nothing else.
fn options<'a, const COUNT: usize>(
    words: &[&'a str],
    names: [&str; COUNT],
) -> Result<[&'a str; COUNT], Failure> {
    let mut values = [None; COUNT];
    for pair in words.chunks(2) {
        let [name, value] = *pair else {
            return Err(usage("an option has no value"));
        };
        let place = names
            .iter()
            .position(|known| *known == name)
            .and_then(|place| values.get_mut(place))
            .ok_or_else(|| usage("an option is unknown"))?;
        if place.replace(value).is_some() {
            return Err(usage("an option is there twice"));
        }
    }
    let mut found = [""; COUNT];
    for ((place, value), name) in found.iter_mut().zip(values).zip(names) {
        *place = value.ok_or_else(|| usage(&format!("the option {name} is missing")))?;
    }
    Ok(found)
}

fn number(name: &str, value: &str) -> Result<u64, Failure> {
    value
        .parse()
        .map_err(|_| usage(&format!("the value of {name} is no whole number")))
}

/// A time in milliseconds, at least one.
fn millis(name: &str, value: &str) -> Result<Duration, Failure> {
    number(name, value).map(|millis| Duration::from_millis(millis.max(1)))
}

fn usage(what: &str) -> Failure {
    failure(codes::REMOTE_ARGUMENTS, what)
}

/// The failure of a step on a file of the run. It names the step and what the system said, not
/// where on the machine the file lies.
fn file_failure(step: &str, error: &io::Error) -> Failure {
    failure(codes::IO, format!("{step} failed: {}", error.kind()))
}

/// The lines for EasyLabs.
struct Frames<'a>(&'a mut dyn Write);

impl Frames<'_> {
    /// Writes one line at once. An error means that nobody reads any more.
    fn send(&mut self, frame: &str) -> io::Result<()> {
        writeln!(self.0, "{PREFIX}{frame}")?;
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::run;
    use crate::codes;
    use std::ffi::OsString;

    fn answer(words: &[&str]) -> (u8, String) {
        let words: Vec<OsString> = words.iter().map(OsString::from).collect();
        let mut output = Vec::new();
        let code = run(&words, &mut output);
        (code, String::from_utf8(output).unwrap())
    }

    #[test]
    fn a_call_that_is_not_understood_is_refused_in_one_line() {
        let calls: [&[&str]; 8] = [
            &[],
            &["stop"],
            &["cancel"],
            &["cancel", "--run-dir"],
            &["cancel", "--run-dir", "/a", "--run-dir", "/b"],
            &["cancel", "--run-dir", "/a", "--force", "yes"],
            &["start", "--job", "/a", "--events", "/b"],
            &[
                "follow",
                "--events",
                "/a",
                "--from",
                "start",
                "--heartbeat-ms",
                "1",
                "--resources-ms",
                "1",
            ],
        ];
        for words in calls {
            let (code, output) = answer(words);
            assert_eq!(code, 1, "{words:?}");
            let expected = format!("@easylabs/1 error {} ", codes::REMOTE_ARGUMENTS);
            assert!(output.starts_with(&expected), "{words:?}: {output}");
            assert_eq!(output.lines().count(), 1, "{words:?}: {output}");
        }
    }
}
