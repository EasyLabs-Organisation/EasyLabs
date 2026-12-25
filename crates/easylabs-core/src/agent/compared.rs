//! What two runs show beside each other, and the loss of one, through `easylabs-compare`.

use super::tools::told_of_run;
use crate::{Core, Project};
use easylabs_compare::{
    CompareError, CompareLimits, CompareOptions, CurveOptions, DiffOptions, ReportOptions,
    RunRecord, Smoothing, compare_runs, diff_runs,
};
use easylabs_ir::{Event, EventLog};
use easylabs_mcp::ToolError;
use serde_json::{Value, json};

/// The most points of a loss an answer holds; the peaks are kept.
const MOST_POINTS: usize = 200;
/// The most events of one run that are read into memory.
const MOST_EVENTS: usize = 1_000_000;
/// The most differences the answer lists; the rest is counted.
const MOST_DIFFERENCES: usize = 50;
/// What stands in place of the message of a failure, which is a line of the log.
const LEFT_OUT: &str = "(the message is in the log of the run)";

/// `error` as an agent is told it.
fn failed(error: &CompareError) -> ToolError {
    ToolError::Failed {
        message: format!("{error} ({})", error.code()),
    }
}

/// The bounds a comparison of two runs of `project` keeps.
fn bounds(project: &Project) -> CompareLimits {
    CompareLimits {
        max_log_bytes: project.limits.files.max_streamed_bytes,
        max_events: MOST_EVENTS,
        max_graph_nodes: project.limits.graph.max_nodes,
        max_runs: 2,
        max_variants: 2,
    }
}

/// `event` without the message of a failure, so that no report made from it can repeat it.
fn without_message(event: &Event) -> Event {
    match event {
        Event::Failed { step, code, .. } => Event::Failed {
            step: *step,
            code: code.clone(),
            message: LEFT_OUT.to_owned(),
        },
        other => other.clone(),
    }
}

/// The run `run` of `project` as `easylabs-compare` knows it; `None` if the run keeps no copy
/// of its graph, which a run of an early version may lack.
fn record(core: &Core, project: &Project, run: &str) -> Result<Option<RunRecord>, ToolError> {
    let detail = core.run_detail(project, run).map_err(told_of_run)?;
    let Some(graph) = core.run_graph(project, run).map_err(told_of_run)? else {
        return Ok(None);
    };
    let mut events = Vec::new();
    let read = core
        .run_events(project, run, &mut |event| {
            // One more than is allowed is enough to be refused as too many.
            if events.len() <= MOST_EVENTS {
                events.push(without_message(event));
            }
        })
        .map_err(told_of_run)?;
    let log = EventLog {
        events,
        torn_tail: read.torn_tail,
    };
    RunRecord::new(
        detail.manifest,
        detail.recipe,
        graph,
        &log,
        &project.limits,
        &bounds(project),
    )
    .map(Some)
    .map_err(|error| failed(&error))
}

/// The loss of the run `run` over its steps as pairs of step and loss, thinned to
/// [`MOST_POINTS`]; null if its files do not tell it.
pub(super) fn losses(core: &Core, project: &Project, run: &str) -> Value {
    let options = CurveOptions {
        smoothing: Smoothing::None,
        max_points: Some(MOST_POINTS),
    };
    let points = record(core, project, run)
        .ok()
        .flatten()
        .and_then(|record| record.curve_points(&options).ok());
    points.map_or(Value::Null, |points| {
        points
            .iter()
            .map(|point| json!([point.step, point.value]))
            .collect()
    })
}

/// What differs between the runs `run` and `other`, and what their losses show.
pub(super) fn compare(
    core: &Core,
    project: &Project,
    run: &str,
    other: &str,
) -> Result<Value, ToolError> {
    let of = |run: &str| {
        record(core, project, run)?.ok_or_else(|| ToolError::Failed {
            message: format!("the run \"{run}\" keeps no copy of its graph to compare"),
        })
    };
    let (first, second) = (of(run)?, of(other)?);
    let bounds = bounds(project);
    let shown = ReportOptions {
        max_listed_differences: MOST_DIFFERENCES,
        ..ReportOptions::standard()
    };
    let differences = diff_runs(
        &first,
        &second,
        &DiffOptions { ignore_seed: false },
        &bounds,
    )
    .map_err(|error| failed(&error))?
    .describe(&shown);
    let comparison = compare_runs(vec![first, second], &CompareOptions::standard(), &bounds)
        .map_err(|error| failed(&error))?;
    Ok(json!({
        "differences": differences,
        "report": comparison.to_markdown(&shown),
    }))
}
