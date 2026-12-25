//! The details of a run do not grow with its run: the window asks for them (for instance
//! to learn the steps a continued run plans), and they hold what the log says, never its
//! events. The test measures the peak memory of its own process with the system, so it
//! is its own test program and runs only on Windows and Linux, where a program or a file of
//! the system names the peak. macOS says it to nobody but a program that calls it directly;
//! what is measured does not depend on the system.

#![cfg(any(windows, target_os = "linux"))]

mod common;

use common::{Scratch, follow, live, new_project};
use easylabs_core::{PROJECT_FILE, RunOptions};
use easylabs_ir::{
    Event, JsonFile, ProjectFile, Recipe, RequestedProfile, RunManifest, SafetyProfile, TomlFile,
};
use easylabs_workbench::{Core, JobEnd};
use std::{
    fs,
    io::{BufWriter, Write},
};

/// The steps of the long log: far more events than the details of a run may hold.
const STEPS: u64 = 300_000;
/// How much more memory than before the details may take at their peak: a small part of
/// what the events of the long log would need held in memory.
const MORE: u64 = 16 << 20;

/// The most memory this process held at once so far, as the system counts it.
#[cfg(target_os = "linux")]
fn peak_memory() -> u64 {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let kib: Option<u64> = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:")?.strip_suffix("kB"))
        .and_then(|number| number.trim().parse().ok());
    1024 * kib.unwrap_or_else(|| panic!("no peak memory: {status}"))
}

/// The most memory this process held at once so far, as the system counts it.
#[cfg(windows)]
fn peak_memory() -> u64 {
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id()),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("no peak memory: {output:?}"))
}

#[test]
fn the_details_of_a_run_with_a_long_log_take_no_more_memory_than_a_short_one() {
    let scratch = Scratch::new("detail-memory");
    let core = live(&scratch.path("home"));
    let folder = scratch.path("lab");
    new_project(&core, &folder);
    let path = folder.join(PROJECT_FILE);
    let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
    file.safety_profile = RequestedProfile::new(SafetyProfile::Standard);
    fs::write(&path, file.to_toml().unwrap()).unwrap();
    let project = core
        .trust_project(&folder, SafetyProfile::Standard)
        .unwrap();
    let opened = core.core().open_project(&project.folder).unwrap();
    let recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    let options = RunOptions {
        stop_after: Some(1),
        ..RunOptions::default()
    };
    let ticket = core.start_run_with(&project, &recipe, options).unwrap();
    assert_eq!(follow(&ticket.feed, |_| {}).1, JobEnd::Cancelled);

    // The run is made long by hand: its recipe plans many steps, its record pins that
    // recipe, and its log records every step of one segment without a checkpoint.
    let run = folder.join("runs").join(ticket.run.as_str());
    let mut long = Recipe::from_json(&fs::read(run.join("recipe.json")).unwrap()).unwrap();
    long.steps = STEPS;
    fs::write(run.join("recipe.json"), long.to_json().unwrap()).unwrap();
    let mut manifest =
        RunManifest::from_json(&fs::read(run.join("manifest.json")).unwrap()).unwrap();
    manifest.recipe_sha256 = long.fingerprint().unwrap();
    fs::write(run.join("manifest.json"), manifest.to_json().unwrap()).unwrap();
    let first = fs::read_to_string(run.join("events.jsonl")).unwrap();
    let Ok(Event::Started { schema_version, .. }) = Event::from_line(first.lines().next().unwrap())
    else {
        panic!("the log begins with its start");
    };
    let mut log = BufWriter::new(fs::File::create(run.join("events.jsonl")).unwrap());
    let start = Event::Started {
        schema_version,
        run_id: ticket.run.as_str().to_owned(),
        step: 0,
        device: manifest.device.clone(),
        inputs_sha256: Some(manifest.record_fingerprint().unwrap()),
    };
    log.write_all(start.to_line().unwrap().as_bytes()).unwrap();
    for step in 1..=STEPS {
        let event = Event::Step {
            step,
            loss: 1.0 / step as f64,
            learning_rate: 0.01,
        };
        log.write_all(event.to_line().unwrap().as_bytes()).unwrap();
    }
    log.into_inner().unwrap().sync_all().unwrap();
    fs::remove_dir_all(run.join("checkpoints")).unwrap();

    let before = peak_memory();
    let detail = core.run_detail(&project, &ticket.run).unwrap();
    let after = peak_memory();
    assert_eq!(detail.recipe.steps, STEPS);
    assert!(
        after.saturating_sub(before) < MORE,
        "the details took {} bytes more at their peak",
        after.saturating_sub(before)
    );
}
