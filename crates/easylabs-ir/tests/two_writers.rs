//! Two programs that replace one file at the same time, measured: how often and for how
//! long the name is gone for a reader, how often a writer is refused, and what the name
//! holds at the end. Four ways of replacing are compared, to tell what the write path adds
//! from what the system does.
//!
//! `EASYLABS_TEST_ROUNDS` repeats the measurement, `EASYLABS_TEST_BYTES` sets the size
//! of the file.

#![cfg(all(windows, feature = "faults"))]

mod common;

use common::Scratch;
use easylabs_caps::names::rename_open;
use easylabs_ir::{RetryLimits, WriteOptions, write_atomic_retrying};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const REPLACE: WriteOptions = WriteOptions { overwrite: true };

fn number(name: &str, usual: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(usual)
}

/// Runs `step` again for up to five seconds while the system refuses it for a moment.
fn patient(mut step: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let started = Instant::now();
    loop {
        match step() {
            Err(error)
                if matches!(error.raw_os_error(), Some(5 | 32))
                    && started.elapsed() < Duration::from_secs(5) =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

/// What a child process does, chosen by its environment; nothing in a normal run.
#[test]
fn child_process() {
    let Ok(role) = std::env::var("EASYLABS_TEST_ROLE") else {
        return;
    };
    let target = std::env::var_os("EASYLABS_TEST_TARGET").unwrap();
    let target = Path::new(&target);
    let until = Instant::now()
        + Duration::from_millis(u64::try_from(number("EASYLABS_TEST_MS", 1_000)).unwrap());
    let size = number("EASYLABS_TEST_BYTES", 200_000);
    let part = target.with_extension(format!("{}.part", std::process::id()));
    let (mut round, mut failed, mut longest) = (0_u32, 0_u32, Duration::ZERO);
    let mut kinds = BTreeMap::<String, u32>::new();
    while Instant::now() < until {
        round += 1;
        let bytes = vec![b'a' + u8::try_from(round % 26).unwrap(); size];
        let started = Instant::now();
        let done = match role.as_str() {
            // The write path of EasyLabs.
            "easylabs" => write_atomic_retrying(target, &bytes, REPLACE, &RetryLimits::default())
                .map(|_| ())
                .map_err(|error| error.to_string()),
            // The rename of the standard library.
            "standard" => fs::write(&part, &bytes)
                .and_then(|()| patient(|| fs::rename(&part, target)))
                .map_err(|error| error.to_string()),
            // The rename of the write path through a handle that shares deleting.
            "sharing" => fs::write(&part, &bytes)
                .and_then(|()| {
                    patient(|| {
                        let file = OpenOptions::new()
                            // DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE
                            .access_mode(0x0011_0080)
                            .share_mode(0x7)
                            .open(&part)?;
                        rename_open(&file, target, true)
                    })
                })
                .map_err(|error| error.to_string()),
            other => panic!("no role {other}"),
        };
        longest = longest.max(started.elapsed());
        if let Err(error) = done {
            failed += 1;
            *kinds.entry(error).or_default() += 1;
        }
    }
    println!("CHILD {role}: {round} rounds, {failed} failed, longest {longest:?}, {kinds:?}");
}

fn child(role: &str, target: &Path, milliseconds: u64) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_process", "--nocapture"])
        .env("EASYLABS_TEST_ROLE", role)
        .env("EASYLABS_TEST_TARGET", target)
        .env("EASYLABS_TEST_MS", milliseconds.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// What a reader saw while some programs replaced one file.
#[derive(Debug, Default)]
struct Seen {
    whole: u32,
    torn: u32,
    /// Each time in a row in which the name was gone or refused: how it was refused and
    /// for how long, from the first refusal to the next answer of another kind.
    spells: Vec<(String, Duration)>,
    at_the_end: String,
    said: Vec<String>,
}

fn watch(role: &str, writers: usize) -> Seen {
    let size = number("EASYLABS_TEST_BYTES", 200_000);
    let scratch = Scratch::new("two-writers-watch");
    let target = scratch.join("recipe.json");
    fs::write(&target, vec![b'a'; size]).unwrap();
    let running: Vec<Child> = (0..writers).map(|_| child(role, &target, 5_000)).collect();
    let mut seen = Seen::default();
    let mut spell: Option<(String, Instant)> = None;
    let until = Instant::now() + Duration::from_secs(6);
    while Instant::now() < until {
        let refused = match fs::read(&target) {
            Ok(bytes) if bytes.len() == size && bytes.iter().all(|byte| *byte == bytes[0]) => {
                seen.whole += 1;
                None
            }
            Ok(_) => {
                seen.torn += 1;
                None
            }
            Err(error) => Some(format!("{:?} {:?}", error.kind(), error.raw_os_error())),
        };
        if spell.as_ref().map(|(kind, _)| kind) != refused.as_ref() {
            if let Some((kind, since)) = spell.take() {
                seen.spells.push((kind, since.elapsed()));
            }
            spell = refused.map(|kind| (kind, Instant::now()));
        }
    }
    if let Some((kind, since)) = spell {
        seen.spells
            .push((format!("{kind}, to the end"), since.elapsed()));
    }
    for child in running {
        let output = child.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        seen.said.push(
            text.lines()
                .find(|line| line.contains("CHILD "))
                .unwrap_or("nothing")
                .to_owned(),
        );
    }
    seen.at_the_end = match fs::read(&target) {
        Ok(bytes) => format!("{} bytes", bytes.len()),
        Err(error) => error.to_string(),
    };
    seen
}

/// Repeats [`watch`] and returns how often the name was gone, with the durations printed.
fn measure(role: &str, writers: usize) -> (usize, u32, bool) {
    let (mut gone, mut torn, mut there) = (0, 0, true);
    for round in 1..=number("EASYLABS_TEST_ROUNDS", 1) {
        let seen = watch(role, writers);
        gone += seen
            .spells
            .iter()
            .filter(|(kind, _)| kind.starts_with("NotFound"))
            .count();
        torn += seen.torn;
        there &= seen.at_the_end.ends_with(" bytes");
        println!(
            "MEASURED {role} x{writers} round {round}: {} whole, {} torn, spells {:?}, at the \
             end {}, {:?}",
            seen.whole, seen.torn, seen.spells, seen.at_the_end, seen.said
        );
    }
    println!("SUM {role} x{writers}: the name was gone {gone} times");
    (gone, torn, there)
}

#[test]
fn a_reader_always_finds_the_file_while_one_program_replaces_it() {
    assert_eq!(measure("easylabs", 1), (0, 0, true));
}

#[test]
fn a_reader_always_finds_the_file_while_two_programs_replace_it() {
    assert_eq!(measure("easylabs", 2), (0, 0, true));
}

/// For comparison only: what the rename of the standard library does.
#[test]
fn measured_with_the_rename_of_the_standard_library() {
    for writers in [1, 2] {
        let _ = measure("standard", writers);
    }
}

/// For comparison only: the same system call through a handle that shares deleting.
#[test]
fn measured_with_a_handle_that_shares_deleting() {
    for writers in [1, 2] {
        let _ = measure("sharing", writers);
    }
}
