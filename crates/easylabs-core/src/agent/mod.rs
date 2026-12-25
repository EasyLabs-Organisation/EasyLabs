//! Agents: programs, such as an assistant, that read a project and propose changes to it over
//! the server of `easylabs-mcp`. They never execute anything, and a person decides on every
//! change.
//!
//! # What an agent may see
//!
//! Nothing, until the person has done two things on this computer: approved the project, as
//! for its runs, and opened it to agents ([`Core::open_to_agents`]). Then an agent reads
//! descriptions and figures: the graphs, the recipes, the blocks, the state of the runs, their
//! losses and how two of them differ. Whatever else there is, the person releases for this
//! project one kind at a time ([`AgentRelease`]). Closing the project, or taking a release
//! back, holds from the next call of an agent on, also in a session that goes on. No tool
//! hands out files with a name that starts with a dot, variables of the environment or
//! secrets, and there is no release for them.
//!
//! # What an agent may change
//!
//! Nothing. It proposes the new content of a graph file or a recipe file. The proposal is
//! kept as a file in the folder [`PROPOSALS_FOLDER`] of the project until the person accepts
//! or rejects it ([`Core::accept_agent_proposal`], [`Core::reject_agent_proposal`]).
//!
//! # What is kept
//!
//! The decisions and what the agents did are kept in the settings folder of the user
//! (`store`), so that a project from elsewhere can neither open itself nor claim that a
//! proposal in it was made by an agent of this person ([`AgentSender`]).
//!
//! Nothing here opens a connection: the server reads the input and writes the output it is
//! given, which are those of the process an agent program starts ([`Core::serve_agent`]).

mod change;
mod compared;
mod entry;
mod error;
mod proposals;
mod store;
mod tools;

pub use entry::agent_client_entry;
pub use error::AgentError;
pub use proposals::{
    AcceptedProposal, AgentFileState, AgentProposal, AgentSender, BrokenOffChange,
    PROPOSALS_FOLDER, ProposedChange,
};
pub use store::{AgentCall, AgentCallEnd};
// How a session is bounded in time, and how it ended.
pub use easylabs_mcp::{Deadlines as AgentTimes, SessionEnd as AgentSessionEnd};

use crate::{Core, CoreError, Project, clock::Moment, project_write::json_bytes};
use easylabs_ir::{Limits, MAX_JSON_BYTES, TrustError};
use easylabs_mcp::{
    AuditEntry, CommandRegistry, Disclosure, Limits as SessionLimits, Overdue, Server,
    ServerIdentity, Settings, TransportError,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};
use store::AgentStore;
use tools::{AgentTool, Tool};

/// The most proposals the folder of a project holds, over every session.
const MOST_PROPOSALS: usize = 200;

/// The most bytes the proposals of a project may take together.
const MOST_PROPOSAL_BYTES: u64 = 50_000_000;

/// How long a look at the proposals waits for the record of one that was stored just now.
const RECORD_WAIT: Duration = Duration::from_secs(1);

/// The pause between two looks at that record.
const RECORD_PAUSE: Duration = Duration::from_millis(50);

/// The largest answer: a graph file as large as one may be, twice (as text and as data), with
/// the escapes of the text.
const MAX_ANSWER_BYTES: usize = 5 * MAX_JSON_BYTES;

/// What the greeting tells an agent about the way it works here.
const INSTRUCTIONS: &str = "You read one EasyLabs project and propose changes to it. You run \
nothing and change nothing yourself: a person looks at every proposal and accepts or rejects \
it. Start with describe_project. Before you propose a change of a file, read it and pass its \
sha256 as expected_sha256; if the file was changed since, read it again. Propose the whole new \
content of the file, one file at a time, and say in one sentence what changes and why.";

/// A kind of content of a project a person can release to agents, beyond descriptions and
/// figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRelease {
    /// The lines of the event logs of the runs, with the messages of failures.
    RunLogs,
    /// Entries of the datasets: rows and texts.
    DatasetSamples,
}

impl AgentRelease {
    /// Every kind there is.
    pub const ALL: [Self; 2] = [Self::RunLogs, Self::DatasetSamples];

    fn disclosure(self) -> Disclosure {
        match self {
            Self::RunLogs => Disclosure::LogText,
            Self::DatasetSamples => Disclosure::DatasetSamples,
        }
    }
}

/// A session with an agent that ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentSession {
    /// How it ended.
    pub end: AgentSessionEnd,
    /// How many calls of the agent could not be recorded in the settings folder. A proposal
    /// stored by one of them has an unknown sender. Usually 0.
    pub unrecorded: usize,
}

/// Everything a person needs to decide about the agents of a project.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentOverview {
    /// What agents may see beyond descriptions and figures; `None` while the project is not
    /// open to them.
    pub released: Option<BTreeSet<AgentRelease>>,
    /// The proposals that wait for a decision, also when the project is closed again.
    pub proposals: Vec<AgentProposal>,
    /// Whether the proposal folder holds more than these.
    pub more: bool,
    /// The changes of accepted proposals that were broken off by the end of the program.
    pub broken_off: Vec<BrokenOffChange>,
    /// The last calls of agents, oldest first.
    pub calls: Vec<AgentCall>,
}

impl Core {
    fn agent_store(&self) -> AgentStore {
        AgentStore::new(&self.config().settings)
    }

    /// What agents may see of `project` beyond descriptions and figures; `None` if the project
    /// is not open to them, which is what holds until the person opens it.
    pub fn agent_releases(
        &self,
        project: &Project,
    ) -> Result<Option<BTreeSet<AgentRelease>>, CoreError> {
        self.agent_store()
            .released(&project.folder)
            .map_err(self.within(project))
    }

    /// Opens `project` to agents, who may read descriptions and figures and what `released`
    /// names, and propose changes. What was released before and is not in `released` is taken
    /// back. Only a request of the person calls this, and only for a project they approved.
    pub fn open_to_agents(
        &self,
        project: &Project,
        released: &BTreeSet<AgentRelease>,
    ) -> Result<(), CoreError> {
        self.writable(project)
            .and_then(|(project, _)| {
                self.agent_store()
                    .set_released(&project.folder, Some(released.clone()))
            })
            .map_err(self.within(project))
    }

    /// Changes what agents may see of `project` to `released`, like
    /// [`open_to_agents`](Self::open_to_agents), for a person who decides from what a window
    /// shows: `shown`, or `None` for a project that is not open to agents. If something else
    /// holds by now, nothing is changed ([`AgentError::AccessChanged`]), so that a window that
    /// is out of date never opens a project that was closed.
    pub fn change_agent_releases(
        &self,
        project: &Project,
        shown: Option<&BTreeSet<AgentRelease>>,
        released: &BTreeSet<AgentRelease>,
    ) -> Result<(), CoreError> {
        self.writable(project)
            .and_then(|(project, _)| {
                self.agent_store()
                    .change_released(&project.folder, shown, released.clone())
            })
            .map_err(self.within(project))
    }

    /// Closes `project` to agents. It holds from their next call on. Proposals that wait stay,
    /// for the person to decide on.
    pub fn close_to_agents(&self, project: &Project) -> Result<(), CoreError> {
        self.agent_store()
            .set_released(&project.folder, None)
            .map_err(self.within(project))
    }

    /// Closes `folder` (a canonical path), where a new project is made, to agents: what the
    /// person allowed for an earlier project in the same place says nothing about this one.
    pub(crate) fn close_new_project(&self, folder: &Path) -> Result<(), CoreError> {
        self.agent_store().close(folder)
    }

    /// What a person needs to decide about the agents of `project`: what is released, the
    /// proposals that wait and what each would change, and what agents asked for. Only for a
    /// project the person approved, since deciding changes its files.
    pub fn agent_overview(&self, project: &Project) -> Result<AgentOverview, CoreError> {
        let look = || -> Result<AgentOverview, CoreError> {
            let store = self.agent_store();
            let mut record = store.record(&project.folder)?;
            let (mut proposals, mut more) = self.waiting_proposals(project, &record)?;
            // The server stores a proposal first and records it a moment later. A look in between
            // would say that it came from elsewhere, so it waits for the record.
            let asked = Instant::now();
            while proposals::stored_just_now(project, &proposals) && asked.elapsed() < RECORD_WAIT {
                thread::sleep(RECORD_PAUSE);
                let now = store.record(&project.folder)?;
                if now != record {
                    record = now;
                    (proposals, more) = self.waiting_proposals(project, &record)?;
                }
            }
            Ok(AgentOverview {
                released: store.released(&project.folder)?,
                proposals,
                more,
                broken_off: self.broken_off_changes(project)?,
                calls: record.calls,
            })
        };
        look().map_err(self.within(project))
    }

    /// Serves one agent for the project in `folder` until its input ends: reads requests from
    /// `input` and writes the answers, and nothing else, to `output`.
    ///
    /// Waiting for a request, handling it and writing its answer each have a deadline
    /// (`times`). When one passes, `on_overdue` is called from another thread, while this call
    /// may still be blocked; it ends the process, since nothing else ends a blocked read.
    ///
    /// # Errors
    ///
    /// Before anything is read or written: the project is not approved ([`TrustError`]) or not
    /// open to agents ([`AgentError::Closed`]), or the server cannot be set up. Later: the
    /// input or the output broke, or a deadline passed.
    pub fn serve_agent(
        &self,
        folder: &Path,
        input: impl BufRead,
        output: impl Write,
        times: AgentTimes,
        on_overdue: impl FnOnce(CoreError) + Send,
    ) -> Result<AgentSession, CoreError> {
        let mut server = self.agent_server(folder).map_err(self.as_given(folder))?;
        let end = server
            .serve_within(input, output, times, |overdue: Overdue| {
                let error = TransportError::Overdue {
                    step: overdue.step,
                    limit: overdue.limit,
                    after: None,
                };
                on_overdue(AgentError::from(error).into());
            })
            .map_err(|error| self.shown_error(AgentError::from(error).into()))?;
        // What the settings folder took is not in the server any more.
        Ok(AgentSession {
            end,
            unrecorded: server.audit().len(),
        })
    }

    /// The server for an agent of the project in `folder`.
    fn agent_server(&self, folder: &Path) -> Result<Server<AgentTool<'_>>, CoreError> {
        let project = self.agents_project(folder)?;
        let released = self.released_to_agents(&project)?;
        let mut registry = CommandRegistry::new();
        for tool in Tool::ALL {
            let handler = AgentTool {
                core: self,
                folder: project.folder.clone(),
                tool,
            };
            registry
                .register(tool.spec(), handler)
                .map_err(|error| CoreError::Invalid {
                    what: "the list of the tools for agents".to_owned(),
                    reason: error.to_string(),
                })?;
        }
        let settings = server_settings(&project.limits, &released);
        let clock = Box::new(|| Moment::now().iso());
        let mut server =
            Server::new(registry, &project.folder, settings, clock).map_err(AgentError::from)?;
        let store = self.agent_store();
        server.keep_audit_with(move |client: Option<&str>, entries: &[AuditEntry]| {
            store.keep(&project.folder, client, entries).is_ok()
        });
        Ok(server)
    }

    /// The project in `folder`, if the person approved it: an agent sees nothing of a folder
    /// that is open for reading only.
    fn agents_project(&self, folder: &Path) -> Result<Project, CoreError> {
        let project = self.open_project(folder)?;
        if project.effective.profile().is_none() {
            return Err(TrustError::ReadOnly.into());
        }
        Ok(project)
    }

    /// What agents may see of `project`, or [`AgentError::Closed`] if it is not open to them.
    fn released_to_agents(&self, project: &Project) -> Result<BTreeSet<AgentRelease>, CoreError> {
        self.agent_releases(project)?
            .ok_or_else(|| AgentError::Closed.into())
    }
}

/// The settings of a server, and of the program that looks at what a server stored, for a
/// project that is read with `limits` and of which `released` is released.
fn server_settings(limits: &Limits, released: &BTreeSet<AgentRelease>) -> Settings {
    let area = |folder: &str, kind: AgentRelease| (folder.to_owned(), kind.disclosure());
    Settings {
        identity: ServerIdentity {
            name: "easylabs".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            title: Some("EasyLabs".to_owned()),
        },
        limits: SessionLimits {
            max_line_bytes: MAX_JSON_BYTES,
            max_depth: 32,
            max_id_bytes: 256,
            max_messages: 100_000,
            max_tool_calls: 20_000,
            max_response_bytes: MAX_ANSWER_BYTES,
            max_path_bytes: limits.graph.max_text_bytes.clamp(1, 4_096),
            max_text_bytes: MAX_JSON_BYTES,
            max_file_bytes: json_bytes(limits).max(1),
            max_proposal_bytes: MAX_JSON_BYTES,
            max_proposal_targets: 1,
            max_proposals_listed: MOST_PROPOSALS,
            max_stored_proposals: MOST_PROPOSALS,
            max_stored_proposal_bytes: MOST_PROPOSAL_BYTES,
            max_audit_entries: 1_000,
            max_folder_entries: limits.files.max_entries.clamp(1, 4_096),
        },
        released: released.iter().map(|kind| kind.disclosure()).collect(),
        areas: BTreeMap::from([
            area("data", AgentRelease::DatasetSamples),
            area(crate::RUNS_FOLDER, AgentRelease::RunLogs),
        ]),
        proposal_folder: PROPOSALS_FOLDER.to_owned(),
        instructions: Some(INSTRUCTIONS.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::{Hardware, SafetyProfile};

    #[test]
    fn the_settings_of_a_server_hold_in_every_profile() {
        let hardware = Hardware { memory_mib: 8_192 };
        for profile in [
            SafetyProfile::Learning,
            SafetyProfile::Standard,
            SafetyProfile::Free,
        ] {
            let nothing = server_settings(&profile.limits(&hardware), &BTreeSet::new());
            assert_eq!(nothing.check(), Ok(()), "{profile:?}");
            assert!(nothing.released.is_empty());
        }
    }

    #[test]
    fn a_release_opens_exactly_its_kind() {
        let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 8_192 });
        for kind in AgentRelease::ALL {
            let settings = server_settings(&limits, &BTreeSet::from([kind]));
            assert_eq!(settings.released, BTreeSet::from([kind.disclosure()]));
        }
    }
}
