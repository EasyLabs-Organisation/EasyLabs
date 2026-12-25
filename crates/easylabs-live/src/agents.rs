//! Agents and the user who decides on what they propose.

use crate::{LiveCore, convert::source_lines, unless_cancelled};
use easylabs_core::{
    AgentCallEnd, AgentFileState as CoreFileState, AgentProposal as CoreProposal,
    AgentRelease as CoreRelease, AgentSender as CoreSender, CoreError, Failure, Project,
    ProposedChange, agent_client_entry, own_program,
};
use easylabs_workbench::{
    AgentCall, AgentChange, AgentFileState, AgentProposal, AgentRelease, AgentSender, AgentsInfo,
    BrokenOffChange, CoreFailure, ProjectInfo, TaskContext, WbError,
};
use std::{
    collections::BTreeSet,
    env,
    path::{Path, PathBuf},
};

/// The program of the command line, which serves agents, if it lies next to this one.
fn serving_program() -> Option<PathBuf> {
    let program = own_program()
        .ok()?
        .with_file_name(format!("easylabs{}", env::consts::EXE_SUFFIX));
    program.is_file().then_some(program)
}

fn release(kind: CoreRelease) -> AgentRelease {
    match kind {
        CoreRelease::RunLogs => AgentRelease::RunLogs,
        CoreRelease::DatasetSamples => AgentRelease::DatasetSamples,
    }
}

fn core_release(kind: AgentRelease) -> CoreRelease {
    match kind {
        AgentRelease::RunLogs => CoreRelease::RunLogs,
        AgentRelease::DatasetSamples => CoreRelease::DatasetSamples,
    }
}

impl LiveCore {
    /// The project, opened for a call that looks at its agents or decides about them.
    fn for_agents(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Project, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        Ok(opened)
    }

    pub(crate) fn agents_of(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<AgentsInfo, CoreFailure> {
        let opened = self.for_agents(project, task)?;
        let overview = self
            .core()
            .agent_overview(&opened)
            .map_err(|error| unless_cancelled(task, self.fail(&error, &opened.folder)))?;
        Ok(AgentsInfo {
            released: overview
                .released
                .map(|kinds| kinds.into_iter().map(release).collect()),
            proposals: overview
                .proposals
                .into_iter()
                .map(|proposal| self.proposal(proposal, &opened.folder))
                .collect(),
            more: overview.more,
            broken_off: overview
                .broken_off
                .into_iter()
                .map(|broken| BrokenOffChange {
                    id: broken.id,
                    sha256: broken
                        .sha256
                        .map_err(|failure| self.noted(&failure, &opened.folder)),
                    written: broken.written,
                })
                .collect(),
            calls: overview
                .calls
                .into_iter()
                .map(|call| AgentCall {
                    time: call.time,
                    client: call.client,
                    tool: call.tool,
                    refused: match call.end {
                        AgentCallEnd::Answered => None,
                        AgentCallEnd::Refused(code) => Some(code),
                    },
                })
                .collect(),
            entry: serving_program().map(|program| agent_client_entry(&program, &opened.folder)),
        })
    }

    fn proposal(&self, proposal: CoreProposal, folder: &Path) -> AgentProposal {
        AgentProposal {
            id: proposal.id,
            sender: match proposal.sender {
                CoreSender::Agent { client } => AgentSender::Agent { client },
                CoreSender::Unknown => AgentSender::Unknown,
            },
            change: proposal
                .change
                .map(change)
                .map_err(|failure| self.noted(&failure, folder)),
        }
    }

    /// `failure`, which the core noted about one proposal, as the window sees it.
    fn noted(&self, failure: &Failure, folder: &Path) -> CoreFailure {
        CoreFailure::other(
            failure.code.as_str(),
            self.inside(folder).text(&failure.message),
        )
    }

    pub(crate) fn waiting_proposals(
        &self,
        project: &ProjectInfo,
    ) -> Result<Option<usize>, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let fail = |error: CoreError| self.fail(&error, &opened.folder);
        // A folder the user did not allow has nothing to decide on, whatever lies in it.
        if opened.effective.profile().is_none()
            || self.core().agent_releases(&opened).map_err(fail)?.is_none()
        {
            return Ok(None);
        }
        self.core()
            .waiting_agent_proposals(&opened)
            .map(Some)
            .map_err(fail)
    }

    pub(crate) fn broken_off_changes(&self, project: &ProjectInfo) -> Result<usize, CoreFailure> {
        let opened = self.open(&project.folder)?;
        self.core()
            .broken_off_agent_changes(&opened)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    pub(crate) fn let_agents_in(
        &self,
        project: &ProjectInfo,
        shown: Option<&BTreeSet<AgentRelease>>,
        released: &BTreeSet<AgentRelease>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        let opened = self.for_agents(project, task)?;
        let of = |kinds: &BTreeSet<AgentRelease>| -> BTreeSet<CoreRelease> {
            kinds.iter().copied().map(core_release).collect()
        };
        self.core()
            .change_agent_releases(&opened, shown.map(of).as_ref(), &of(released))
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    pub(crate) fn keep_agents_out(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        let opened = self.for_agents(project, task)?;
        self.core()
            .close_to_agents(&opened)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    pub(crate) fn accept_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<String, CoreFailure> {
        let opened = self.for_agents(project, task)?;
        let shown = self.inside(&opened.folder);
        let accepted = self
            .core()
            .accept_agent_proposal(&opened, id, sha256)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        self.left.note(&accepted.left_over, &shown);
        Ok(accepted.file)
    }

    pub(crate) fn reject_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: Option<&str>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        let opened = self.for_agents(project, task)?;
        self.core()
            .reject_agent_proposal(&opened, id, sha256)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    pub(crate) fn undo_change(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        let opened = self.for_agents(project, task)?;
        let left = self
            .core()
            .undo_agent_change(&opened, id, sha256)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        self.left.note(&left, &self.inside(&opened.folder));
        Ok(())
    }
}

fn change(change: ProposedChange) -> AgentChange {
    AgentChange {
        sha256: change.sha256,
        made: change.made,
        summary: change.summary,
        file: change.file,
        state: match change.state {
            CoreFileState::AsRead => AgentFileState::AsRead,
            CoreFileState::New => AgentFileState::New,
            CoreFileState::ChangedSince => AgentFileState::ChangedSince,
        },
        lines: source_lines(change.difference),
    }
}
