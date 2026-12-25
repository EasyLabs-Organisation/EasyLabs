//! The commands for repeats with several seeds and for evaluating a run: `run --seeds`,
//! `resume-group`, `groups`, `group` and `evaluate`.

use crate::{
    args::Invocation,
    commands::{options, project, shown, tell_left_over, typed_project, warn_about_ids},
    show,
};
use easylabs_compare::{
    CompareLimits, LeftOutReason, SeedNoInterval, SeedOutcome, SeedRun, SeedRunState, SeedSummary,
    student_t_critical, summarize_seeds,
};
use easylabs_core::{
    Core, CoreError, EvaluateOptions, EvaluationReport, GroupEnd, GroupProgress, GroupRunOptions,
    MAX_SEEDS_PER_GROUP, PairsReport, RunState, SeedGroup, parse_seeds,
};
use easylabs_ir::Event;
use std::time::Duration;

/// The split a group and an evaluation are measured on when none is named.
const DEFAULT_SPLIT: &str = "validation";
/// The confidence of the interval of a group.
const CONFIDENCE: f64 = 0.95;
/// The code of the core for a dataset without the split asked for.
const UNKNOWN_SPLIT: &str = "EL-CORE-121";
/// The code of the core for a group that needs the confirmation of the free profile.
const NEEDS_CONFIRMATION: &str = "EL-CORE-109";

/// Why several seeds, for people who meet them for the first time.
const WHY_SEEDS: &str = "Each run of a group starts from other random weights and sees the \
data in another order, because its seed differs. A single run cannot tell whether its result \
belongs to the recipe or to the luck of its seed; the runs of a group show both.";

/// What `mean ± x` says.
const PLUS_MINUS: &str = "\"mean ± x\" means: judged from how much these runs differ, the \
mean this recipe would reach over all possible seeds lies between mean - x and mean + x, with \
95 % confidence (a t interval). More runs make it narrower. It says nothing about other data \
or other recipes.";

/// `value` with four significant digits, written without an exponent where that is short.
fn number(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return format!("{value}");
    }
    let magnitude = value.abs().log10().floor();
    if !(-6.0..=9.0).contains(&magnitude) {
        return format!("{value:.3e}");
    }
    let decimals = (3.0 - magnitude).clamp(0.0, 12.0) as usize;
    format!("{value:.decimals$}")
}

/// The time limit of `invocation`, given in minutes.
fn time_limit(invocation: &Invocation) -> Option<Duration> {
    invocation
        .count("time-limit")
        .map(|minutes| Duration::from_secs(minutes.saturating_mul(60)))
}

/// `run --seeds`: makes a group of the recipe with the seeds and computes it.
pub fn start_group(
    core: &Core,
    invocation: &Invocation,
    recipe: &str,
    seeds: &str,
) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let seeds = parse_seeds(seeds)?;
    let group = core.create_seed_group(&project, recipe, &seeds)?;
    println!(
        "made the group {} of {} with the seeds {}",
        shown(&group.group_id),
        shown(recipe),
        seeds
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    );
    group.left_over.iter().for_each(tell_left_over);
    if let Ok(recipe) = core.load_recipe(&project, recipe) {
        warn_about_ids(core, &project, &recipe);
    }
    println!("{WHY_SEEDS}");
    compute(core, invocation, &group.group_id)
}

/// `resume-group`: continues a group where it stopped.
pub fn resume_group(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    compute(core, invocation, invocation.text("group", ""))
}

/// Computes the runs of the group `group_id` and says how the call ended.
fn compute(core: &Core, invocation: &Invocation, group_id: &str) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let typed = typed_project(invocation);
    let options = GroupRunOptions {
        run: options(invocation),
        time_limit: time_limit(invocation),
    };
    let group = shown(group_id);
    let resume_hint = format!("easylabs resume-group --project {typed} --group {group}");
    let mut steps = 0;
    let end = core.run_seed_group(
        &project,
        group_id,
        &options,
        &mut |progress| match progress {
            GroupProgress::Run {
                seed,
                run_id,
                steps: planned,
            } => {
                steps = *planned;
                println!("seed {seed}: run {}", shown(run_id));
            }
            GroupProgress::Event { event, .. } => match event {
                Event::Started { step, device, .. } if *step > 0 => {
                    println!("  continues from step {step} on {}", shown(device));
                }
                Event::Started { device, .. } => println!("  started on {}", shown(device)),
                Event::Step { step, loss, .. } => println!("  step {step}/{steps}  loss {loss:.6}"),
                Event::Finished { step, loss } => {
                    println!("  finished after {step} steps, loss {loss:.6}");
                }
                Event::Cancelled { step } => println!("  paused after {step} steps"),
                Event::Failed { step, code, .. } => {
                    println!("  failed after {step} steps ({})", shown(code));
                }
                Event::Parameters { .. }
                | Event::Measures { .. }
                | Event::Checkpoint { .. }
                | Event::File { .. } => {}
            },
            GroupProgress::LeftOver { left, .. } => tell_left_over(left),
        },
    );
    match end {
        Ok(GroupEnd::Finished) => {
            println!(
                "every run of the group {group} is finished; see the result with: easylabs \
                 group --project {typed} --group {group}"
            );
            Ok(())
        }
        Ok(GroupEnd::Stopped { run_id }) => {
            println!(
                "the group {group} stopped at the run {}; continue with: {resume_hint}",
                shown(&run_id)
            );
            Ok(())
        }
        Ok(GroupEnd::TimeLimit { runs }) => {
            println!(
                "the time limit passed after {runs} runs of this call; continue with: \
                 {resume_hint}"
            );
            Ok(())
        }
        Ok(GroupEnd::Failed { failure, .. }) => {
            println!("the group can be continued once the cause is removed: {resume_hint}");
            Err(CoreError::Worker(failure))
        }
        Err(error) if error.code() == NEEDS_CONFIRMATION => {
            println!("to confirm the free profile for the runs of this call: add --confirm-free");
            Err(error)
        }
        Err(error) => Err(error),
    }
}

/// `groups`: lists the groups of a project.
pub fn groups(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let names = core.seed_groups(&project)?;
    if names.is_empty() {
        println!(
            "the project has no groups yet; make one with: easylabs run --project {} --seeds 1,2,3",
            typed_project(invocation)
        );
    }
    for name in names {
        match core.seed_group(&project, &name) {
            Ok(group) => {
                let finished = group
                    .members
                    .iter()
                    .filter(|member| {
                        member
                            .run
                            .as_ref()
                            .is_some_and(|run| run.state == RunState::Finished)
                    })
                    .count();
                println!(
                    "{}  {}  {finished} of {} runs finished",
                    shown(&name),
                    shown(&group.recipe_file),
                    group.members.len()
                );
            }
            Err(error) => println!(
                "{}  not usable, {}: {}",
                shown(&name),
                shown(error.code()),
                shown(&error.to_string())
            ),
        }
    }
    Ok(())
}

/// The evaluation options of `invocation`, for the last checkpoint.
fn evaluation_options(invocation: &Invocation) -> EvaluateOptions {
    EvaluateOptions {
        step: invocation.count("step"),
        dataset: invocation
            .values
            .contains_key("data")
            .then(|| invocation.text("data", "").to_owned()),
        split: invocation.text("split", DEFAULT_SPLIT).to_owned(),
    }
}

/// Where an evaluation took its data from, for a line.
fn data_of(report: &EvaluationReport) -> String {
    format!(
        "the split \"{}\" of {}",
        shown(&report.split),
        shown(&report.dataset_file)
    )
}

/// The warning for an evaluation on data the model learned from.
const TRAINED_ON: &str = "warning: this is the data the run was trained on, or a run it goes on \
from, so the loss shows how well the model remembers it, not how well it does on data it has not \
seen; evaluate on a split the model never learned from, such as validation";

/// The warning for an evaluation on data the model may have learned from.
const OTHER_DATA: &str = "note: the run, or one it goes on from, learned from data that is no part \
of this dataset; if this dataset was made from that data, the model knows it already, and the loss \
comes out too good";

/// The warning for an evaluation of a run built on one whose data nobody knows any more.
const START_UNKNOWN: &str = "note: a run this one goes on from is no longer in the project or \
cannot be read, so nobody knows what it learned from; if it knew this split already, the loss comes \
out too good";

/// What limits the loss of `report` if the model knows the data, or may know it.
fn known_data(report: &EvaluationReport) -> Option<&'static str> {
    if report.trained_on {
        Some(TRAINED_ON)
    } else if report.other_data {
        Some(OTHER_DATA)
    } else {
        report.start_unknown.then_some(START_UNKNOWN)
    }
}

/// How a model judges preference pairs, for a line.
fn judged(pairs: &PairsReport) -> String {
    format!(
        "prefers the preferred answer in {:.2} % of the pairs, mean margin {:.6}",
        pairs.chosen_share * 100.0,
        pairs.mean_margin
    )
}

/// `evaluate`: the loss of a checkpoint of a run on a split.
pub fn evaluate(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let run_id = invocation.text("run", "");
    let report = core.evaluate_run(&project, run_id, &evaluation_options(invocation))?;
    println!(
        "run {}, checkpoint after step {}, on {}:",
        shown(&report.run_id),
        report.step,
        data_of(&report)
    );
    if let Some(pairs) = &report.pairs {
        println!("  {}", judged(pairs));
        println!(
            "  loss {:.6} on {} positions of the preferred answers, over {} pairs",
            report.loss, report.positions, report.sequences
        );
        if let Some(warning) = known_data(&report) {
            println!("{warning}");
        }
        return Ok(());
    }
    println!(
        "  loss {:.6} over {} sequences of {} positions ({} batches)",
        report.loss, report.sequences, report.sequence_length, report.batches
    );
    if let Some(accuracy) = report.accuracy() {
        println!(
            "  best guess right at {:.2} % of {} positions",
            accuracy * 100.0,
            report.positions
        );
    }
    if let Some(warning) = known_data(&report) {
        println!("{warning}");
    }
    Ok(())
}

/// The state of a run of a group that is not counted, as the summary knows it.
fn seed_state(state: RunState) -> SeedRunState {
    match state {
        RunState::Running => SeedRunState::Running,
        RunState::Interrupted => SeedRunState::Interrupted,
        RunState::Cancelled => SeedRunState::Cancelled,
        RunState::Failed => SeedRunState::Failed,
        // A finished run is measured; it is only passed here if its measurement is missing.
        RunState::Finished | RunState::Damaged => SeedRunState::Damaged,
    }
}

fn seed_state_name(state: SeedRunState) -> &'static str {
    match state {
        SeedRunState::NotStarted => "not started",
        SeedRunState::Running => "running",
        SeedRunState::Interrupted => "interrupted",
        SeedRunState::Cancelled => "paused",
        SeedRunState::Failed => "failed",
        SeedRunState::Damaged => "damaged",
    }
}

/// `group`: each run of a group, and the loss of its finished runs on held-out data.
pub fn group(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let group = core.seed_group(&project, invocation.text("group", ""))?;
    let options = evaluation_options(invocation);
    println!(
        "group {} of {}: {} seeds, {} steps each",
        shown(&group.group_id),
        shown(&group.recipe_file),
        group.members.len(),
        group.steps
    );
    let measured = measure(core, &project, &group, &options)?;
    let limits = CompareLimits {
        max_log_bytes: 0,
        max_events: 0,
        max_graph_nodes: 0,
        max_runs: MAX_SEEDS_PER_GROUP,
        max_variants: 1,
    };
    let summary = summarize_seeds(&measured.runs, CONFIDENCE, &limits).map_err(|error| {
        CoreError::Invalid {
            what: "the summary of the group".to_owned(),
            reason: format!("{error} ({})", error.code()),
        }
    })?;
    let data = measured
        .data
        .unwrap_or_else(|| format!("the split \"{}\"", shown(&options.split)));
    print_summary(&summary, &data);
    if let Some(warning) = measured.warning {
        println!("{warning}");
    }
    Ok(())
}

/// What `group` measured.
struct MeasuredGroup {
    /// The value of each run, or why it has none.
    runs: Vec<SeedRun>,
    /// Where the data came from; `None` if no run was measured.
    data: Option<String>,
    /// What limits the losses, if a model knows the data already.
    warning: Option<&'static str>,
}

/// The value of each run of `group`: the loss of its last checkpoint on the data of
/// `options` for a finished run, and why there is none for the others.
fn measure(
    core: &Core,
    project: &easylabs_core::Project,
    group: &SeedGroup,
    options: &EvaluateOptions,
) -> Result<MeasuredGroup, CoreError> {
    let mut runs = Vec::new();
    let mut data = None;
    let mut warning = None;
    for member in &group.members {
        let seed = member.seed;
        let Some(run) = &member.run else {
            println!("  seed {seed}: not started");
            runs.push(SeedRun {
                seed,
                run_id: String::new(),
                outcome: SeedOutcome::NotFinished {
                    state: SeedRunState::NotStarted,
                },
            });
            continue;
        };
        let name = shown(&run.run_id);
        let outcome = if run.state == RunState::Finished {
            match core.evaluate_run(project, &run.run_id, options) {
                Ok(report) => {
                    let accuracy = report.accuracy().map_or_else(String::new, |accuracy| {
                        format!(", best guess right at {:.2} %", accuracy * 100.0)
                    });
                    let accuracy = match &report.pairs {
                        Some(pairs) => format!(", {}", judged(pairs)),
                        None => accuracy,
                    };
                    println!(
                        "  seed {seed}: run {name}, finished, loss {:.6}{accuracy}",
                        report.loss
                    );
                    warning = warning.or_else(|| known_data(&report));
                    data.get_or_insert_with(|| data_of(&report));
                    SeedOutcome::Measured { value: report.loss }
                }
                Err(error) if error.code() == UNKNOWN_SPLIT => return Err(error),
                Err(error) => {
                    println!(
                        "  seed {seed}: run {name}, finished, but not measured: {} {}",
                        shown(error.code()),
                        shown(&error.to_string())
                    );
                    SeedOutcome::NotMeasured {
                        code: error.code().to_owned(),
                    }
                }
            }
        } else {
            println!("  seed {seed}: run {name}, {}", show::state_name(run.state));
            SeedOutcome::NotFinished {
                state: seed_state(run.state),
            }
        };
        runs.push(SeedRun {
            seed,
            run_id: run.run_id.clone(),
            outcome,
        });
    }
    Ok(MeasuredGroup {
        runs,
        data,
        warning,
    })
}

/// Writes what `summary` says about the held-out loss of a group on `data`.
fn print_summary(summary: &SeedSummary, data: &str) {
    let counted = summary.counted.len();
    println!("loss on {data}: {counted} of {} runs counted", summary.runs);
    if let Some(mean) = summary.mean {
        match (summary.interval, summary.half_width()) {
            (Some(_), Some(half)) => {
                let degrees = counted - 1;
                let t = student_t_critical(CONFIDENCE, degrees as f64).unwrap_or(f64::NAN);
                println!(
                    "  mean {} ± {} (95 % interval of the mean: t = {} with {degrees} degrees \
                     of freedom)",
                    number(mean),
                    number(half),
                    number(t)
                );
            }
            _ => println!("  mean {}", number(mean)),
        }
    }
    if let Some(spread) = summary.std_dev {
        println!(
            "  spread between the runs (sample standard deviation): {}",
            number(spread)
        );
    }
    if let (Some(low), Some(high)) = (summary.min, summary.max) {
        println!("  lowest {}, highest {}", number(low), number(high));
    }
    match summary.no_interval {
        Some(SeedNoInterval::NoRuns) => {
            println!("  no run is finished and measured yet, so there is nothing to summarize");
        }
        Some(SeedNoInterval::SingleRun) => println!(
            "  one run has no spread: start more seeds to see how much of the result is luck"
        ),
        Some(SeedNoInterval::TooFewRuns { counted, needed }) => println!(
            "  no interval: {counted} runs say very little about the spread; it takes at least \
             {needed}"
        ),
        Some(SeedNoInterval::NoSpread) => println!(
            "  no interval: every run gave exactly the same value, so in these runs the seed \
             changed nothing and the spread cannot be judged"
        ),
        None => println!("  {PLUS_MINUS}"),
    }
    for run in &summary.left_out {
        let name = if run.run_id.is_empty() {
            String::new()
        } else {
            format!(" (run {})", shown(&run.run_id))
        };
        let reason = match &run.reason {
            LeftOutReason::NotFinished { state } => seed_state_name(*state).to_owned(),
            LeftOutReason::NotMeasured { code } => format!("not measured ({})", shown(code)),
            LeftOutReason::NotFinite { value } => {
                format!("its loss is {}, not a finite number", shown(value))
            }
        };
        println!("  not counted: seed {}{name}: {reason}", run.seed);
    }
    if !summary.is_complete() {
        println!(
            "  the numbers above are of the counted runs only; finish the group to count every run"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn numbers_keep_four_significant_digits() {
        assert_eq!(number(2.811_393), "2.811");
        assert_eq!(number(0.012_345_6), "0.01235");
        assert_eq!(number(123.456), "123.5");
        assert_eq!(number(12_345.6), "12346");
        assert_eq!(number(0.0), "0");
        assert_eq!(number(1.5e-9), "1.500e-9");
    }
}
