//! Groups of runs that differ only in their seed.

use crate::{JobTicket, RunSummary};
use std::fmt;

/// The name of a group of runs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SeedGroupId(String);

impl SeedGroupId {
    /// The group called `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SeedGroupId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A group of runs that differ only in their seed.
#[derive(Debug, Clone, PartialEq)]
pub struct SeedGroupInfo {
    /// The group.
    pub group: SeedGroupId,
    /// The graph file its recipe trains.
    pub graph: String,
    /// The steps of each run.
    pub steps: u64,
    /// The seeds with their runs, in the order the group was made with.
    pub members: Vec<SeedMember>,
}

/// One seed of a group.
#[derive(Debug, Clone, PartialEq)]
pub struct SeedMember {
    /// The seed.
    pub seed: u64,
    /// The run made for it; none while it has not been started.
    pub run: Option<RunSummary>,
    /// Whether that run is finished, as the core proves it.
    pub finished: bool,
}

impl SeedGroupInfo {
    /// How many of its runs are finished.
    pub fn finished_runs(&self) -> usize {
        self.members.iter().filter(|member| member.finished).count()
    }

    /// Whether every run is finished, so that there is nothing to continue.
    pub fn is_finished(&self) -> bool {
        self.finished_runs() == self.members.len()
    }
}

/// The next run of a group, started or continued.
#[derive(Debug)]
pub struct SeedGroupRun {
    /// The seed it computes.
    pub seed: u64,
    /// Its job, as [`Core::start_run`](crate::Core::start_run) gives one.
    pub ticket: JobTicket,
}
