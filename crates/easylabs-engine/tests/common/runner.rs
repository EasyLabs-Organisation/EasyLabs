//! A small runner for test programs whose checks need something from outside the
//! repository, such as the files of a published model or a graphics card. A check that
//! cannot run is reported as skipped, never as passed; the last lines say that the run
//! proves nothing about it. A variable can demand that every check runs.

use std::{
    env,
    panic::{AssertUnwindSafe, catch_unwind},
    process::ExitCode,
};

/// What one check ended with, if it did not fail.
pub enum Outcome {
    /// The check ran and held.
    Passed,
    /// The check could not run; the text says why.
    Skipped(String),
}

/// A check with its name.
pub type Check<'n> = (&'n str, fn() -> Outcome);

/// Set to `1`, it makes a run of the files of published models fail when a check of them
/// was skipped. The same variable is read by the tests of the tokenizer.
pub const HF_REQUIRE: &str = "EASYLABS_HF_REQUIRE";

/// Set to `1`, it makes a run of the graphics card tests fail when a check was skipped.
pub const GPU_REQUIRE: &str = "EASYLABS_GPU_REQUIRE";

/// The counts of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    /// Checks that ran and held.
    pub passed: usize,
    /// Checks that panicked.
    pub failed: usize,
    /// Checks that could not run.
    pub skipped: usize,
    /// Checks left out by a filter.
    pub filtered: usize,
}

impl Tally {
    /// Whether the run succeeds: nothing failed, and when every check is required to run,
    /// nothing was skipped and at least one check ran: a filter that selects none proves
    /// nothing.
    pub fn succeeds(&self, required: bool) -> bool {
        self.failed == 0 && !(required && (self.skipped > 0 || self.ran() == 0))
    }

    /// The checks that were selected and run, whatever they ended with.
    fn ran(&self) -> usize {
        self.passed + self.failed + self.skipped
    }
}

/// The filters among the arguments of the test program: every argument that is neither an
/// option nor the value of an option that takes one.
pub fn filters_from_arguments() -> Vec<String> {
    let mut filters = Vec::new();
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        if matches!(
            argument.as_str(),
            "--skip" | "--test-threads" | "--format" | "--color" | "--logfile" | "-Z"
        ) {
            arguments.next();
        } else if !argument.starts_with('-') {
            filters.push(argument);
        }
    }
    filters
}

/// Runs the checks one after the other, keeping only those whose name contains one of the
/// `filters` if there are any; prints one line per check and the counts, and returns the
/// counts. A panic is a failure. `require` names the variable that demands every check to
/// run, `required` says whether it is set.
pub fn tally(checks: &[Check], filters: &[String], require: &str, required: bool) -> Tally {
    let mut tally = Tally {
        passed: 0,
        failed: 0,
        skipped: 0,
        filtered: 0,
    };
    let selected: Vec<&Check> = checks
        .iter()
        .filter(|(name, _)| {
            filters.is_empty() || filters.iter().any(|filter| name.contains(filter.as_str()))
        })
        .collect();
    tally.filtered = checks.len() - selected.len();
    println!("\nrunning {} checks", selected.len());
    for (name, check) in selected {
        match catch_unwind(AssertUnwindSafe(check)) {
            Ok(Outcome::Passed) => {
                tally.passed += 1;
                println!("check {name} ... ok");
            }
            Ok(Outcome::Skipped(reason)) => {
                tally.skipped += 1;
                println!("check {name} ... skipped: {reason}");
            }
            Err(_) => {
                tally.failed += 1;
                println!("check {name} ... FAILED");
            }
        }
    }
    println!(
        "\nresult: {} passed; {} failed; {} skipped; {} filtered out",
        tally.passed, tally.failed, tally.skipped, tally.filtered
    );
    if tally.skipped > 0 {
        println!(
            "NOT CHECKED: {} of {} checks did not run; this run proves nothing about them.",
            tally.skipped,
            tally.ran()
        );
        if required {
            println!("{require}=1 demands that every check runs: the run fails.");
        } else {
            println!("With {require}=1 a run with skipped checks fails.");
        }
    }
    if tally.ran() == 0 {
        println!("NOT CHECKED: no check was selected; this run proves nothing.");
        if required {
            println!("{require}=1 demands that the checks run: the run fails.");
        }
    }
    tally
}

/// Whether the variable `require` demands that every check runs.
pub fn is_required(require: &str) -> bool {
    env::var(require).is_ok_and(|value| value == "1")
}

/// Runs the checks the arguments select, as [`tally`] does, and turns the counts into the
/// exit code of the test program: 1 if a check failed, or if one was skipped or none was
/// selected while `require` is set to `1`.
pub fn run(checks: &[Check], require: &str) -> ExitCode {
    let required = is_required(require);
    if tally(checks, &filters_from_arguments(), require, required).succeeds(required) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
