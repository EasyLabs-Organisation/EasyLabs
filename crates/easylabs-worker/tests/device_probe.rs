//! Work on the processor never looks for a graphics card: a driver that hangs or fails
//! must not touch a run that does not use it.
//!
//! The program starts itself as the worker of a core (with the argument `--worker` and the
//! file it reports to). After the order, the worker writes there whether its process asked
//! for a graphics card. The worker runs the code of the real one, `easylabs_worker::run`.

mod common;

use common::{Scratch, TEST_LIMIT, Watchdog, config, finish};
use easylabs_core::{Core, CoreConfig, JobEnd, RunOptions, WorkerProgram};
use easylabs_engine::BurnEngine;
use easylabs_ir::Event;
use std::{ffi::OsString, fs, path::Path, process::ExitCode};

/// What the worker writes when its process asked for a graphics card.
const ASKED: &str = "asked for a graphics card";
/// What the worker writes when it did not.
const NOT_ASKED: &str = "did not ask for a graphics card";

fn main() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let [flag, report] = arguments.as_slice()
        && flag == "--worker"
    {
        let outcome = easylabs_worker::run(std::io::stdin(), std::io::stdout().lock());
        let asked = if BurnEngine::gpu_asked() {
            ASKED
        } else {
            NOT_ASKED
        };
        fs::write(report, asked).unwrap();
        return ExitCode::from(outcome.exit_code());
    }
    a_run_and_a_check_on_the_processor_never_ask_for_a_graphics_card();
    println!("test a_run_and_a_check_on_the_processor_never_ask_for_a_graphics_card ... ok");
    ExitCode::SUCCESS
}

/// A core whose worker is this program, reporting to `report`.
fn core(settings: &Path, report: &Path) -> Core {
    Core::new(CoreConfig {
        worker: WorkerProgram {
            program: std::env::current_exe().unwrap(),
            arguments: vec!["--worker".into(), report.as_os_str().to_owned()],
        },
        ..config(settings, 16_384)
    })
}

fn a_run_and_a_check_on_the_processor_never_ask_for_a_graphics_card() {
    let _watchdog = Watchdog::arm("device_probe", TEST_LIMIT);
    let scratch = Scratch::new("probe");
    let settings = scratch.path("settings");

    let report = scratch.path("run.txt");
    let lab = core(&settings, &report);
    let project = lab
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    let recipe = lab.load_recipe(&project, "recipes/default.json").unwrap();
    let options = RunOptions {
        stop_after: Some(1),
        ..RunOptions::default()
    };
    let job = lab.start_run(&project, &recipe, options).unwrap();
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    // The name of the processor as a device is the one the engine lists.
    assert!(
        matches!(&events[0], Event::Started { device, .. } if device == "CPU (Burn Flex)"),
        "{events:?}"
    );
    assert_eq!(fs::read_to_string(&report).unwrap(), NOT_ASKED, "a run");

    let report = scratch.path("check.txt");
    let checker = core(&settings, &report);
    let checked = checker.check(&project, &recipe).unwrap();
    assert_eq!(checked.device.as_deref(), Some("CPU (Burn Flex)"));
    assert_eq!(fs::read_to_string(&report).unwrap(), NOT_ASKED, "a check");
}
