//! Agents, programs that read a project and propose changes to it: what they may see, their
//! proposals, and what they asked for.

use super::{CoreFailure, SourceLine};
use std::collections::BTreeSet;

/// A kind of content of a project the user can release to agents. An agent of an open project
/// reads descriptions and figures; these are more than that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AgentRelease {
    /// The lines of the event logs of the runs, with the messages of failures.
    RunLogs,
    /// Entries of the datasets: rows and texts.
    DatasetSamples,
}

impl AgentRelease {
    /// Every kind there is.
    pub const ALL: [Self; 2] = [Self::RunLogs, Self::DatasetSamples];
}

/// Who made a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSender {
    /// An agent of the user, over the server of EasyLabs.
    Agent {
        /// What the program of the agent calls itself, which nothing proves.
        client: Option<String>,
    },
    /// Nobody known here: the proposal came with the folder, or its record is lost.
    Unknown,
}

/// Whether the file of a proposal is still the one the agent read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentFileState {
    /// The file is as the agent read it.
    AsRead,
    /// There is no such file yet, and the proposal makes it.
    New,
    /// The file was changed, made or removed since. The proposal cannot be accepted.
    ChangedSince,
}

/// What a proposal would change.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentChange {
    /// What names exactly this proposal: accepting it is bound to it.
    pub sha256: String,
    /// When it was made, in UTC, such as `2026-12-19T15:30:12Z`. If the sender is unknown, it
    /// is what the file says.
    pub made: String,
    /// What the agent says about it. Nothing holds the agent to it.
    pub summary: String,
    /// The file it would write, relative to the project folder and written with `/`.
    pub file: String,
    /// Whether that file is still the one the agent read.
    pub state: AgentFileState,
    /// Every line of the file as it is now and as it would be, a removed line before the
    /// added one that replaces it.
    pub lines: Vec<SourceLine>,
}

/// A proposal that waits for a decision.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentProposal {
    /// Its id.
    pub id: String,
    /// Who made it.
    pub sender: AgentSender,
    /// What it would change, or why it cannot be carried out; then it can only be rejected.
    pub change: Result<AgentChange, CoreFailure>,
}

/// The change of an accepted proposal that was broken off by the end of the program.
#[derive(Debug, Clone, PartialEq)]
pub struct BrokenOffChange {
    /// The id of the proposal.
    pub id: String,
    /// What names exactly this proposal, or why it cannot be read; then it cannot be undone.
    pub sha256: Result<String, CoreFailure>,
    /// The files that hold what the proposal wrote, relative to the project folder.
    pub written: Vec<String>,
}

/// One request of an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCall {
    /// When, in UTC.
    pub time: String,
    /// What the program of the agent calls itself, which nothing proves.
    pub client: Option<String>,
    /// The tool it asked for, if there is such a one.
    pub tool: Option<String>,
    /// The code of its refusal; none if it was answered.
    pub refused: Option<String>,
}

/// Everything the user needs to decide about the agents of a project.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AgentsInfo {
    /// What agents may see beyond descriptions and figures; none while the project is not
    /// open to them.
    pub released: Option<BTreeSet<AgentRelease>>,
    /// The proposals that wait, also when the project is closed again.
    pub proposals: Vec<AgentProposal>,
    /// Whether there are more than these.
    pub more: bool,
    /// The changes that were broken off.
    pub broken_off: Vec<BrokenOffChange>,
    /// The last requests of agents, oldest first.
    pub calls: Vec<AgentCall>,
    /// What the user enters in the program their agent runs in, so that it starts the server
    /// for this project; none if the program that serves agents is not here.
    pub entry: Option<String>,
}
