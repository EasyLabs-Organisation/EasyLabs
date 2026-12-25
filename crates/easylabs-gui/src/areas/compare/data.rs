//! Loading the chosen runs in the background: their details from the core, their loss
//! curves, the graphs they were computed from and, where all of it is there, the checked
//! record `easylabs-compare` compares.

use super::curve::{CurveReader, RawCurve};
use super::source::RunGraphs;
use easylabs_compare::{CompareError, CompareLimits, RunRecord};
use easylabs_ir::{Event, EventLog, Graph, Recipe, RunManifest, RunStatus};
use easylabs_workbench::{Core, CoreFailure, ProjectInfo, RunId, RunLog, TaskContext, WbError};

/// The bounds of the area. They keep very long runs and large selections from costing a
/// frame or the memory of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// The most runs that can be chosen at once.
    pub max_selected: usize,
    /// The most losses of one run that are kept; a longer log is cut and says so.
    pub max_curve_points: usize,
    /// The most points of one run that are drawn (the M4 thinning keeps every peak).
    pub display_points: usize,
    /// The bounds of the comparison itself.
    pub compare: CompareLimits,
}

impl Bounds {
    /// 16 runs at once, a million losses per run, 2,000 points drawn per run, and the
    /// node limit of the project for graphs.
    pub fn standard(project: &ProjectInfo) -> Self {
        Self {
            max_selected: 16,
            max_curve_points: 1_000_000,
            display_points: 2_000,
            compare: CompareLimits {
                max_log_bytes: 512 * 1024 * 1024,
                max_events: 2_000_000,
                max_graph_nodes: project.limits.graph.max_nodes,
                max_runs: 16,
                max_variants: 16,
            },
        }
    }
}

/// Where the graph of a run came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphSource {
    /// The copy the core keeps beside the run.
    Run,
    /// The graph file of the project, which still has the fingerprint the run pins.
    ProjectFile,
}

/// The graph a run was computed from, as far as it could be had.
#[derive(Debug, Clone, PartialEq)]
pub enum RunGraph {
    /// Found, with the fingerprint the run pins.
    Found {
        /// The graph.
        graph: Graph,
        /// Where it came from.
        source: GraphSource,
    },
    /// Not available: there is no copy of the graph beside the run, and the graph file of
    /// the project is not the one the run was computed from (`changed`) or could not be
    /// read.
    NotAvailable {
        /// Whether the graph file of the project was read and has changed since the run.
        changed: bool,
    },
    /// The source of run graphs gave a graph whose fingerprint is not the one the run pins.
    Mismatch,
    /// The source of run graphs failed.
    Failed(CoreFailure),
}

impl RunGraph {
    /// The graph, if it was found.
    pub fn graph(&self) -> Option<&Graph> {
        match self {
            Self::Found { graph, .. } => Some(graph),
            _ => None,
        }
    }
}

/// One chosen run, loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedRun {
    /// The run.
    pub id: RunId,
    /// What its log says.
    pub status: RunStatus,
    /// Its manifest.
    pub manifest: RunManifest,
    /// Its recipe.
    pub recipe: Recipe,
    /// Its losses.
    pub curve: RawCurve,
    /// The graph it was computed from.
    pub graph: RunGraph,
    /// The record for the comparison: `None` without a graph, an error if the files of the
    /// run do not hold together.
    pub record: Option<Result<RunRecord, CompareError>>,
}

/// What loading one run gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The run.
    pub id: RunId,
    /// The run, or why it could not be loaded.
    pub result: Result<LoadedRun, CoreFailure>,
}

/// Loads `runs` of `project`, one after the other, reporting progress to `task` and
/// stopping when it is cancelled.
pub fn load(
    core: &dyn Core,
    graphs: &dyn RunGraphs,
    project: &ProjectInfo,
    runs: &[RunId],
    bounds: &Bounds,
    task: &TaskContext,
) -> Result<Vec<Loaded>, CoreFailure> {
    let total = runs.len() as u64;
    let mut loaded = Vec::with_capacity(runs.len());
    for (done, run) in runs.iter().enumerate() {
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        task.report(done as u64, Some(total), None);
        let result = load_one(core, graphs, project, run, bounds, task)?;
        loaded.push(Loaded {
            id: run.clone(),
            result,
        });
    }
    task.report(total, Some(total), None);
    Ok(loaded)
}

/// What the events of a run gave as they streamed by.
#[derive(Debug, PartialEq)]
struct ReadEvents {
    /// What the log says.
    log: RunLog,
    /// The losses.
    curve: RawCurve,
    /// The number of events.
    found: usize,
    /// The events, if they were asked for and are not more than the bound.
    events: Vec<Event>,
}

/// Reads the events `read` passes on into a curve of at most `max_points` losses. With
/// `keep`, the events themselves are kept too, but never more than `maximum`: once there are
/// more, none is kept.
fn read_events(
    read: impl FnOnce(&mut dyn FnMut(&Event)) -> Result<RunLog, CoreFailure>,
    max_points: usize,
    keep: bool,
    maximum: usize,
) -> Result<ReadEvents, CoreFailure> {
    let mut curve = CurveReader::new(max_points);
    let mut events = Vec::new();
    let mut found = 0_usize;
    let log = read(&mut |event| {
        curve.take(event);
        found += 1;
        if keep && found <= maximum {
            events.push(event.clone());
        } else if !events.is_empty() {
            events = Vec::new();
        }
    })?;
    Ok(ReadEvents {
        log,
        curve: curve.finish(),
        found,
        events,
    })
}

/// Loads one run. The outer error is a cancel; the inner one a failure of this run alone.
///
/// The events of its log stream by: the curve keeps the losses it may keep, and the events
/// themselves are kept only while the comparison needs them, at most as many as it accepts.
fn load_one(
    core: &dyn Core,
    graphs: &dyn RunGraphs,
    project: &ProjectInfo,
    run: &RunId,
    bounds: &Bounds,
    task: &TaskContext,
) -> Result<Result<LoadedRun, CoreFailure>, CoreFailure> {
    let detail = match core.run_detail_for(project, run, task) {
        Ok(detail) => detail,
        Err(failure) if failure.is_cancelled() => return Err(failure),
        Err(failure) => return Ok(Err(failure)),
    };
    let graph = graph_of(core, graphs, project, run, &detail.manifest, &detail.recipe);
    let maximum = bounds.compare.max_events;
    let compared = graph.graph().is_some();
    let read = read_events(
        |visit| core.run_events(project, run, task, visit),
        bounds.max_curve_points,
        compared,
        maximum,
    );
    let ReadEvents {
        log: read,
        curve,
        found,
        events,
    } = match read {
        Ok(read) => read,
        Err(failure) if failure.is_cancelled() => return Err(failure),
        Err(failure) => return Ok(Err(failure)),
    };
    let log = EventLog {
        events,
        torn_tail: read.torn_tail,
    };
    let record = graph.graph().map(|graph| {
        if found > maximum {
            return Err(CompareError::TooManyEvents { found, maximum });
        }
        RunRecord::new(
            detail.manifest.clone(),
            detail.recipe.clone(),
            graph.clone(),
            &log,
            &project.limits,
            &bounds.compare,
        )
    });
    Ok(Ok(LoadedRun {
        id: run.clone(),
        status: read.status,
        manifest: detail.manifest,
        recipe: detail.recipe,
        curve,
        graph,
        record,
    }))
}

/// The graph `run` was computed from: from the source of run graphs, else from the graph
/// file of the project if it still has the fingerprint the run pins.
fn graph_of(
    core: &dyn Core,
    graphs: &dyn RunGraphs,
    project: &ProjectInfo,
    run: &RunId,
    manifest: &RunManifest,
    recipe: &Recipe,
) -> RunGraph {
    let pinned = |graph: &Graph| {
        graph
            .fingerprint()
            .is_ok_and(|found| found == manifest.graph_sha256)
    };
    match graphs.run_graph(project, run) {
        Ok(Some(graph)) if pinned(&graph) => {
            return RunGraph::Found {
                graph,
                source: GraphSource::Run,
            };
        }
        Ok(Some(_)) => return RunGraph::Mismatch,
        Err(failure) => return RunGraph::Failed(failure),
        Ok(None) => {}
    }
    match core.load_graph(project, &recipe.graph) {
        Ok(graph) if pinned(&graph) => RunGraph::Found {
            graph,
            source: GraphSource::ProjectFile,
        },
        Ok(_) => RunGraph::NotAvailable { changed: true },
        Err(_) => RunGraph::NotAvailable { changed: false },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(step: u64) -> Event {
        Event::Step {
            step,
            loss: 1.0,
            learning_rate: 0.1,
        }
    }

    fn log(events: u64) -> RunLog {
        RunLog {
            status: RunStatus::Incomplete,
            segments: 0,
            events,
            last_step: Some(events),
            last_loss: Some(1.0),
            checkpoint_step: None,
            torn_tail: false,
        }
    }

    /// What a read passes every event to.
    type Visit<'a> = dyn FnMut(&Event) + 'a;

    /// Passes `count` steps on and ends as `end` says.
    fn passing(
        count: u64,
        end: Result<RunLog, CoreFailure>,
    ) -> impl FnOnce(&mut Visit<'_>) -> Result<RunLog, CoreFailure> {
        move |visit| {
            for number in 1..=count {
                visit(&step(number));
            }
            end
        }
    }

    #[test]
    fn a_cancelled_read_gives_nothing() {
        let cancelled = CoreFailure::from(WbError::Cancelled);
        let read = read_events(passing(5, Err(cancelled.clone())), 10, true, 10);
        assert_eq!(read, Err(cancelled));
    }

    #[test]
    fn events_are_kept_only_when_asked_for_and_never_more_than_the_bound() {
        let kept = |count: u64, keep: bool| {
            let read = read_events(passing(count, Ok(log(count))), 100, keep, 10).unwrap();
            assert_eq!(read.found as u64, count);
            assert_eq!(read.curve.points.len() as u64, count, "the curve is whole");
            read.events.len()
        };
        assert_eq!(kept(10, true), 10);
        assert_eq!(kept(11, true), 0);
        assert_eq!(kept(50, true), 0);
        assert_eq!(kept(10, false), 0);
    }
}
