//! Runs with fake workers that hang, lie, crash or behave: the core has to stay in charge.
//!
//! This test program is its own worker: started with `--fake-worker <mode>` it acts as one
//! (see `fake_worker/worker.rs`), otherwise it runs the scenarios of
//! `fake_worker/scenarios.rs`. It has its own `main` and therefore a small runner of its own
//! that reports like the standard one; the name of a scenario as the first argument runs only
//! the scenarios whose names contain it.
//!
//! Several scenarios run at the same time: as many as `RUST_TEST_THREADS` says, otherwise as
//! many as the computer has processors. Each has a project, settings, runs and workers of its
//! own, and a thread of its own, so none sees another. The scenarios in [`ALONE`] depend on how
//! long something takes; they run one after the other once all the others are done, with
//! nothing beside them.
//!
//! No scenario may run without end: each one has [`SCENARIO_LIMIT`], more while others run
//! beside it ([`limit_of`]), and a scenario that passes its limit stops the whole test program
//! with a failure. The fake workers of the program run under the cap of their core and end
//! with it.

#[path = "common/by_agent.rs"]
mod by_agent;
mod common;
#[path = "fake_worker/crash.rs"]
mod crash;
#[path = "common/run_cases.rs"]
mod run_cases;
#[path = "fake_worker/scenarios.rs"]
mod scenarios;
#[path = "fake_worker/worker.rs"]
mod worker;

use std::{
    num::NonZeroUsize,
    process::ExitCode,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

/// The longest time one scenario may take while nothing runs beside it, workers and waiting
/// included.
const SCENARIO_LIMIT: Duration = Duration::from_secs(240);

/// How many times [`SCENARIO_LIMIT`] a scenario gets at most.
const MOST_LIMITS: usize = 4;

/// The scenarios that run with nothing beside them, by name. A scenario belongs here if it
/// passes or fails by the clock on a slow computer: it measures how long the core takes, gives
/// a worker little time, lets something happen before something else is over, or needs so much
/// of the memory or the disk that others would get in its way.
const ALONE: &[&str] = &[
    "the_messages_of_a_job_are_read_with_every_timeout_without_a_panic",
    "a_worker_that_never_greets_is_ended_after_the_timeout",
    "a_worker_that_ignores_the_cancel_is_ended_after_the_grace",
    "dropping_the_core_ends_every_worker",
    "a_run_stopped_on_another_machine_goes_on_here",
    "dropping_the_core_lets_go_of_a_run_on_another_machine",
    "an_evaluation_goes_on_while_its_worker_reports",
    "an_evaluation_whose_worker_falls_silent_or_lies_is_ended",
    "the_cap_limits_the_memory_of_the_worker",
    "a_worker_that_falls_silent_while_it_trains_is_ended_with_its_children",
    "a_worker_that_does_not_read_its_order_cannot_block_the_core",
    "no_message_of_a_worker_passes_the_budget_or_a_control_character",
    "a_caller_that_does_not_read_holds_a_bounded_backlog_and_loses_no_event",
    "a_cancel_does_not_wait_for_the_check_of_a_large_checkpoint",
    "a_cancel_while_the_last_checkpoint_is_checked_loses_nothing_and_is_no_failure",
    "a_cancel_is_not_queued_behind_a_flood_of_lines",
    "a_cancel_asked_for_again_keeps_the_checkpoint_of_the_stop",
    "a_run_with_more_checkpoints_than_a_folder_may_list_is_finished",
    "a_run_looked_at_while_it_computes_is_running_and_never_damaged",
    "two_answers_at_a_time_are_each_cancelled_in_the_middle",
];

/// A scenario: its name and what it does.
type Scenario = (&'static str, fn());

/// How a scenario went.
struct Outcome {
    name: &'static str,
    passed: bool,
    took: Duration,
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(position) = arguments
        .iter()
        .position(|argument| argument == "--fake-worker")
    {
        let mode = arguments.get(position + 1).map_or("", String::as_str);
        let rest = arguments.get(position + 2..).unwrap_or_default();
        return worker::act(mode, rest);
    }
    if let Some(position) = arguments
        .iter()
        .position(|argument| argument == "--crash-core")
    {
        return crash::core(arguments.get(position + 1..).unwrap_or_default());
    }
    if let Some(position) = arguments
        .iter()
        .position(|argument| argument == "--crash-removal")
    {
        return crash::removal(arguments.get(position + 1..).unwrap_or_default());
    }
    if let Some(position) = arguments
        .iter()
        .position(|argument| argument == "--crash-spare")
    {
        return crash::spare(arguments.get(position + 1..).unwrap_or_default());
    }
    let filter = arguments
        .iter()
        .find(|argument| !argument.starts_with('-'))
        .cloned()
        .unwrap_or_default();
    // A scenario with a new name would otherwise run beside others unnoticed.
    for name in ALONE {
        assert!(
            scenarios::ALL.iter().any(|(known, _)| known == name),
            "no scenario has the name {name}, which is to run alone"
        );
    }
    let chosen: Vec<Scenario> = scenarios::ALL
        .iter()
        .filter(|(name, _)| name.contains(filter.as_str()))
        .copied()
        .collect();
    let (alone, together): (Vec<Scenario>, Vec<Scenario>) = chosen
        .iter()
        .copied()
        .partition(|(name, _)| ALONE.contains(name));
    println!("\nrunning {} tests", chosen.len());
    let started = Instant::now();
    let mut outcomes = run_all(&together, at_once());
    outcomes.extend(run_all(&alone, 1));
    report(&chosen, outcomes, started.elapsed())
}

/// How many scenarios run at the same time: as many as `RUST_TEST_THREADS` says, as in every
/// other test program, otherwise as many as the computer has processors.
fn at_once() -> usize {
    match std::env::var("RUST_TEST_THREADS") {
        Ok(said) => said
            .parse::<NonZeroUsize>()
            .unwrap_or_else(|_| panic!("RUST_TEST_THREADS is \"{said}\", not a number above 0"))
            .get(),
        Err(_) => thread::available_parallelism().map_or(1, NonZeroUsize::get),
    }
}

/// The longest time a scenario may take with `at_once` of them at the same time: each gets the
/// computer for a share of the time only. The limit ends a scenario that hangs, so it does not
/// grow without end with the number of processors.
fn limit_of(at_once: usize) -> Duration {
    let times = u32::try_from(at_once.clamp(1, MOST_LIMITS)).unwrap_or(1);
    SCENARIO_LIMIT.saturating_mul(times)
}

/// Runs `scenarios`, `at_once` at the same time, and returns how they went, in the order they
/// ended.
fn run_all(scenarios: &[Scenario], at_once: usize) -> Vec<Outcome> {
    let at_once = at_once.min(scenarios.len());
    let limit = limit_of(at_once);
    let next = AtomicUsize::new(0);
    let outcomes = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..at_once {
            scope.spawn(|| {
                while let Some(scenario) = scenarios.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let outcome = run(*scenario, limit);
                    outcomes
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(outcome);
                }
            });
        }
    });
    outcomes
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Runs `scenario` on a thread of its own, which has its name, and prints how it went. A
/// scenario that does not end within `limit` stops the test program.
fn run((name, scenario): Scenario, limit: Duration) -> Outcome {
    let started = Instant::now();
    let (running, ended) = mpsc::channel::<()>();
    let thread = thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            // Dropped when the scenario ends, also by a panic.
            let _running = running;
            scenario();
        })
        .unwrap();
    if ended.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
        println!(
            "test {name} ... FAILED: it did not end within {} s; the test program stops",
            limit.as_secs()
        );
        std::process::exit(101);
    }
    let passed = thread.join().is_ok();
    println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
    Outcome {
        name,
        passed,
        took: started.elapsed(),
    }
}

/// Prints which of the `chosen` scenarios took longest, which failed and how many passed, and
/// returns how the test program ends.
fn report(chosen: &[Scenario], mut outcomes: Vec<Outcome>, took: Duration) -> ExitCode {
    let failed: Vec<&str> = chosen
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| {
            outcomes
                .iter()
                .any(|outcome| outcome.name == *name && !outcome.passed)
        })
        .collect();
    outcomes.sort_by_key(|outcome| std::cmp::Reverse(outcome.took));
    println!("\nslowest:");
    for outcome in outcomes.iter().take(10) {
        println!("    {:.1} s {}", outcome.took.as_secs_f64(), outcome.name);
    }
    if !failed.is_empty() {
        println!("\nfailures:");
        for name in &failed {
            println!("    {name}");
        }
    }
    println!(
        "\ntest result: {}. {} passed; {} failed; 0 ignored; 0 measured; {} filtered out; finished in {:.2}s\n",
        if failed.is_empty() { "ok" } else { "FAILED" },
        chosen.len() - failed.len(),
        failed.len(),
        scenarios::ALL.len() - chosen.len(),
        took.as_secs_f64()
    );
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
