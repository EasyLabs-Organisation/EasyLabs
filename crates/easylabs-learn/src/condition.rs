//! The conditions of tasks, and the narrow view of the app they are evaluated against.

use easylabs_ir::{BlockId, Graph};
use serde::{Deserialize, Serialize};

/// What the app tells a lesson about its state. The window implements it; the tests of this
/// crate use a stand-in.
///
/// Every method answers from what the app already knows. None of them may block, and
/// `None` means "cannot tell right now", for example because no project is open.
pub trait AppState {
    /// The graph that is open in the area Design.
    fn current_graph(&self) -> Option<&Graph>;
    /// Whether the last check of the current graph passed, whoever started it (the user or
    /// the program by itself): `Some(true)` if it passed, `Some(false)` if it found a
    /// problem, `None` if the graph has not been checked since its last change. No
    /// condition counts it: a task counts only [`AppState::checks_asked`].
    fn graph_check(&self) -> Option<bool>;
    /// The checks of the graph the user asked for, never those the program starts by
    /// itself; `None` if no graph is open.
    fn checks_asked(&self) -> Option<AskedChecks>;
    /// How many runs of the open project have finished.
    fn finished_runs(&self) -> Option<u64>;
    /// The ids of the commands that ran most recently, oldest first. How far back the list
    /// reaches is the app's choice; for [`Condition::evaluate_since`] it must reach back to
    /// the opening of the step, or a command run since may not count.
    fn recent_commands(&self) -> Vec<String>;
}

/// The checks of the graph the user asked for, as [`AppState::checks_asked`] tells them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct AskedChecks {
    /// How many of them have ended since the window opened; it never goes down.
    pub ended: u64,
    /// Whether the last of them passed, if it checked the graph as it is now: `None` once
    /// the graph changed after it, or before the first one ended.
    pub last: Option<bool>,
}

/// A condition a task checks. It is data, not a script: a closed list of things the program
/// can tell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    /// The open graph has at least `at_least` nodes that run `block`.
    GraphHasBlock {
        /// The block, such as `std.linear`.
        block: BlockId,
        /// The smallest number of such nodes, at least 1.
        at_least: u32,
    },
    /// The last check of the open graph that the user asked for passed (`passes = true`) or
    /// found a problem (`passes = false`). A check the program starts by itself never
    /// counts.
    GraphCheck {
        /// Which outcome is asked for.
        passes: bool,
    },
    /// At least `at_least` runs of the open project have finished.
    RunsFinished {
        /// The smallest number of finished runs, at least 1.
        at_least: u64,
    },
    /// The command `command` is among the commands that ran most recently.
    CommandRan {
        /// The id of the command in the command registry.
        command: String,
    },
}

/// What the app showed when a task step was opened, so that the task counts only what is
/// done afterwards ([`Condition::evaluate_since`]).
///
/// The recent commands are recorded at once. The count of finished runs, the graph and the
/// count of the checks the user asked for may not be known yet then (no project open, not
/// counted yet); each is recorded the first time [`Opened::catch_up`] sees it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Opened {
    commands: Vec<String>,
    runs: Option<u64>,
    graph: Option<Graph>,
    checks: Option<u64>,
}

impl Opened {
    /// Records the state of `app` at the moment a task step is opened.
    pub fn take(app: &dyn AppState) -> Self {
        let mut opened = Self {
            commands: app.recent_commands(),
            runs: None,
            graph: None,
            checks: None,
        };
        opened.catch_up(app);
        opened
    }

    /// Records what was not known when the step was opened and is known now.
    pub fn catch_up(&mut self, app: &dyn AppState) {
        if self.runs.is_none() {
            self.runs = app.finished_runs();
        }
        if self.graph.is_none()
            && let Some(graph) = app.current_graph()
        {
            self.graph = Some(graph.clone());
        }
        if self.checks.is_none() {
            self.checks = app.checks_asked().map(|asked| asked.ended);
        }
    }

    /// Another project is open: its runs, its graph and the checks of it are recorded anew
    /// when they are known, so that those of the project before count for nothing.
    pub fn project_changed(&mut self) {
        self.runs = None;
        self.graph = None;
        self.checks = None;
    }
}

/// How often `command` is in `commands`.
fn count_of(commands: &[String], command: &str) -> usize {
    commands.iter().filter(|ran| *ran == command).count()
}

/// How many nodes of `graph` run `block`.
fn nodes_of(graph: &Graph, block: &BlockId) -> u64 {
    let found = graph
        .nodes
        .iter()
        .filter(|node| node.block == *block)
        .count();
    u64::try_from(found).unwrap_or(u64::MAX)
}

/// What the evaluation of a condition found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConditionStatus {
    /// The condition holds.
    Met,
    /// The condition does not hold yet.
    NotMet,
    /// The app cannot tell right now, for example because no graph is open.
    Unknown,
}

impl ConditionStatus {
    fn from_bool(holds: bool) -> Self {
        if holds { Self::Met } else { Self::NotMet }
    }
}

impl Condition {
    /// Evaluates the condition against the state of the app.
    pub fn evaluate(&self, app: &dyn AppState) -> ConditionStatus {
        match self {
            Self::GraphHasBlock { block, at_least } => match app.current_graph() {
                None => ConditionStatus::Unknown,
                Some(graph) => {
                    let found = graph
                        .nodes
                        .iter()
                        .filter(|node| node.block == *block)
                        .count();
                    ConditionStatus::from_bool(
                        u64::try_from(found).unwrap_or(u64::MAX) >= u64::from(*at_least),
                    )
                }
            },
            Self::GraphCheck { passes } => match app.checks_asked() {
                None => ConditionStatus::Unknown,
                Some(asked) => ConditionStatus::from_bool(asked.last == Some(*passes)),
            },
            Self::RunsFinished { at_least } => match app.finished_runs() {
                None => ConditionStatus::Unknown,
                Some(finished) => ConditionStatus::from_bool(finished >= *at_least),
            },
            Self::CommandRan { command } => {
                ConditionStatus::from_bool(app.recent_commands().iter().any(|ran| ran == command))
            }
        }
    }

    /// Evaluates the condition counting only what happened since its task step was opened,
    /// as `opened` recorded it. What was done before does not count:
    ///
    /// - [`Condition::CommandRan`]: the command ran after the opening (it is more often in
    ///   the recent commands than then);
    /// - [`Condition::RunsFinished`]: enough runs have finished, and at least one of them
    ///   finished after the opening;
    /// - [`Condition::GraphHasBlock`]: the graph has enough such nodes, and more than when
    ///   the step was opened;
    /// - [`Condition::GraphCheck`]: the user asked for a check after the opening, and the
    ///   last check the user asked for gave the outcome asked for on the graph as it is now.
    ///   A check the program starts by itself never counts, whatever it finds.
    ///
    /// A fact that was not known when the step was opened is recorded by
    /// [`Opened::catch_up`] when it first is; until then the answer is
    /// [`ConditionStatus::Unknown`].
    pub fn evaluate_since(&self, app: &dyn AppState, opened: &Opened) -> ConditionStatus {
        match self {
            Self::CommandRan { command } => {
                let now = count_of(&app.recent_commands(), command);
                let then = count_of(&opened.commands, command);
                ConditionStatus::from_bool(now > then)
            }
            Self::RunsFinished { at_least } => match (app.finished_runs(), opened.runs) {
                (Some(now), Some(then)) => {
                    ConditionStatus::from_bool(now >= *at_least && now > then)
                }
                _ => ConditionStatus::Unknown,
            },
            Self::GraphHasBlock { block, at_least } => {
                match (app.current_graph(), opened.graph.as_ref()) {
                    (Some(now), Some(then)) => {
                        let found = nodes_of(now, block);
                        ConditionStatus::from_bool(
                            found >= u64::from(*at_least) && found > nodes_of(then, block),
                        )
                    }
                    _ => ConditionStatus::Unknown,
                }
            }
            Self::GraphCheck { passes } => match (app.checks_asked(), opened.checks) {
                (Some(now), Some(then)) => {
                    ConditionStatus::from_bool(now.ended > then && now.last == Some(*passes))
                }
                _ => ConditionStatus::Unknown,
            },
        }
    }

    /// Why the condition is not usable, or `None`: a count of 0 holds always.
    pub(crate) fn fault(&self) -> Option<&'static str> {
        match self {
            Self::GraphHasBlock { at_least: 0, .. } | Self::RunsFinished { at_least: 0 } => {
                Some("a count of 0 is always reached; use at least 1")
            }
            _ => None,
        }
    }
}
