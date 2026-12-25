//! Agents and what they propose, in [`FakeCore`].

use super::{
    FakeCore,
    state::{FakeProject, FakeState, not_found, trust_failure},
};
use crate::{
    AgentCall, AgentChange, AgentFileState, AgentProposal, AgentRelease, AgentsInfo,
    BrokenOffChange, CoreFailure, CoreMethod, ProjectInfo, TaskContext,
};
use easylabs_ir::{Graph, TrustError};
use std::{collections::BTreeSet, path::Path};

/// What the agents of a project of the fake core did.
#[derive(Debug, Default)]
pub(super) struct FakeAgents {
    released: Option<BTreeSet<AgentRelease>>,
    waiting: Vec<Waiting>,
    broken_off: Vec<(BrokenOffChange, Waiting)>,
    calls: Vec<AgentCall>,
    /// Whether the program that serves agents is missing.
    no_program: bool,
}

/// A proposal, and the graph its file holds once it is accepted.
#[derive(Debug, Clone)]
struct Waiting {
    proposal: AgentProposal,
    graph: Option<Graph>,
}

impl FakeAgents {
    /// Says of every proposal for `file` that the file was changed since.
    pub(super) fn file_changed(&mut self, file: &str) {
        for waiting in &mut self.waiting {
            if let Ok(change) = &mut waiting.proposal.change
                && change.file == file
            {
                change.state = AgentFileState::ChangedSince;
            }
        }
    }

    fn position(&self, id: &str) -> Result<usize, CoreFailure> {
        self.waiting
            .iter()
            .position(|waiting| waiting.proposal.id == id)
            .ok_or_else(|| CoreFailure::other("EL-MCP-404", format!("no proposal \"{id}\"")))
    }
}

/// The failure for a proposal that is not the one the user was shown.
fn changed(id: &str) -> CoreFailure {
    CoreFailure::other(
        "EL-MCP-406",
        format!("the proposal \"{id}\" is not the one that was shown"),
    )
}

/// The project of `info`, if the user allowed it, as every decision about agents needs it.
fn allowed<'s>(
    state: &'s mut FakeState,
    info: &ProjectInfo,
) -> Result<&'s mut FakeProject, CoreFailure> {
    let project = state.project_mut(&info.folder)?;
    match project.profile.profile() {
        Some(_) => Ok(project),
        None => Err(trust_failure(TrustError::ReadOnly)),
    }
}

impl FakeCore {
    /// The entry for the program of an agent the fake core gives.
    pub const AGENT_ENTRY: &str = "{\"mcpServers\": {\"easylabs\": {}}}";

    /// Lets the proposal `proposal` wait in the project in `folder`, as an agent that made it
    /// would; accepting it puts `graph` at its file. One with the same id is replaced. False
    /// if there is no such project.
    pub fn add_agent_proposal(
        &self,
        folder: &Path,
        proposal: AgentProposal,
        graph: Option<Graph>,
    ) -> bool {
        let mut state = self.lock();
        let Ok(project) = state.project_mut(folder) else {
            return false;
        };
        let agents = &mut project.agents;
        agents
            .waiting
            .retain(|waiting| waiting.proposal.id != proposal.id);
        agents.waiting.push(Waiting { proposal, graph });
        true
    }

    /// Lets the change of the proposal `proposal`, whose files are `written`, be broken off in
    /// the project in `folder`; undoing it lets the proposal wait again. False if there is no
    /// such project.
    pub fn break_off_agent_change(
        &self,
        folder: &Path,
        proposal: AgentProposal,
        written: &[&str],
    ) -> bool {
        let mut state = self.lock();
        let Ok(project) = state.project_mut(folder) else {
            return false;
        };
        let broken = BrokenOffChange {
            id: proposal.id.clone(),
            sha256: proposal.change.clone().map(|change| change.sha256),
            written: written.iter().map(|&file| file.to_owned()).collect(),
        };
        let waiting = Waiting {
            proposal,
            graph: None,
        };
        project.agents.broken_off.push((broken, waiting));
        true
    }

    /// Notes `call` as the last request of an agent in the project in `folder`. False if there
    /// is no such project.
    pub fn add_agent_call(&self, folder: &Path, call: AgentCall) -> bool {
        match self.lock().project_mut(folder) {
            Ok(project) => {
                project.agents.calls.push(call);
                true
            }
            Err(_) => false,
        }
    }

    /// Lets the program that serves agents be missing beside the one of the window, as far as
    /// the project in `folder` is asked about. False if there is no such project.
    pub fn without_agent_program(&self, folder: &Path) -> bool {
        match self.lock().project_mut(folder) {
            Ok(project) => {
                project.agents.no_program = true;
                true
            }
            Err(_) => false,
        }
    }

    pub(super) fn answer_agents(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<AgentsInfo, CoreFailure> {
        self.enter(CoreMethod::Agents, Some(task))?;
        let mut state = self.lock();
        let agents = &allowed(&mut state, project)?.agents;
        Ok(AgentsInfo {
            released: agents.released.clone(),
            proposals: agents
                .waiting
                .iter()
                .map(|waiting| waiting.proposal.clone())
                .collect(),
            more: false,
            broken_off: agents
                .broken_off
                .iter()
                .map(|(broken, _)| broken.clone())
                .collect(),
            calls: agents.calls.clone(),
            entry: (!agents.no_program).then(|| Self::AGENT_ENTRY.to_owned()),
        })
    }

    pub(super) fn answer_waiting_agent_proposals(
        &self,
        project: &ProjectInfo,
    ) -> Result<Option<usize>, CoreFailure> {
        self.enter(CoreMethod::WaitingAgentProposals, None)?;
        let state = self.lock();
        let known = state.project(&project.folder)?;
        let open = known.profile.profile().is_some() && known.agents.released.is_some();
        Ok(open.then_some(known.agents.waiting.len() + known.agents.broken_off.len()))
    }

    pub(super) fn answer_broken_off_agent_changes(
        &self,
        project: &ProjectInfo,
    ) -> Result<usize, CoreFailure> {
        self.enter(CoreMethod::BrokenOffAgentChanges, None)?;
        let state = self.lock();
        let known = state.project(&project.folder)?;
        let allowed = known.profile.profile().is_some();
        Ok(if allowed {
            known.agents.broken_off.len()
        } else {
            0
        })
    }

    pub(super) fn answer_open_to_agents(
        &self,
        project: &ProjectInfo,
        shown: Option<&BTreeSet<AgentRelease>>,
        released: &BTreeSet<AgentRelease>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::OpenToAgents, Some(task))?;
        let mut state = self.lock();
        let agents = &mut allowed(&mut state, project)?.agents;
        let now = agents.released.as_ref();
        if now != shown && now != Some(released) {
            return Err(CoreFailure::other(
                "EL-CORE-164",
                "what agents may see of this project was changed meanwhile",
            ));
        }
        agents.released = Some(released.clone());
        Ok(())
    }

    pub(super) fn answer_close_to_agents(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::CloseToAgents, Some(task))?;
        let mut state = self.lock();
        state.project_mut(&project.folder)?.agents.released = None;
        Ok(())
    }

    pub(super) fn answer_accept_agent_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<String, CoreFailure> {
        self.enter(CoreMethod::AcceptAgentProposal, Some(task))?;
        let mut state = self.lock();
        let known = allowed(&mut state, project)?;
        let at = known.agents.position(id)?;
        let Waiting { proposal, graph } = known.agents.waiting[at].clone();
        let AgentChange {
            sha256: made,
            file,
            state,
            ..
        } = proposal.change?;
        if made != sha256 {
            return Err(changed(id));
        }
        if state == AgentFileState::ChangedSince {
            return Err(CoreFailure::other(
                "EL-MCP-402",
                format!("the file \"{file}\" was changed since"),
            ));
        }
        known.agents.waiting.remove(at);
        known.agents.file_changed(&file);
        if let Some(graph) = graph {
            known.put_graph(&file, graph);
        }
        Ok(file)
    }

    pub(super) fn answer_reject_agent_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: Option<&str>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::RejectAgentProposal, Some(task))?;
        let mut state = self.lock();
        let agents = &mut allowed(&mut state, project)?.agents;
        let at = agents.position(id)?;
        let made = agents.waiting[at].proposal.change.as_ref().ok();
        if made.map(|change| change.sha256.as_str()) != sha256 {
            return Err(changed(id));
        }
        agents.waiting.remove(at);
        Ok(())
    }

    pub(super) fn answer_undo_agent_change(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::UndoAgentChange, Some(task))?;
        let mut state = self.lock();
        let agents = &mut allowed(&mut state, project)?.agents;
        let at = agents
            .broken_off
            .iter()
            .position(|(broken, _)| broken.id == id)
            .ok_or_else(|| not_found("change", id))?;
        if agents.broken_off[at].0.sha256.as_deref() != Ok(sha256) {
            return Err(changed(id));
        }
        let (_, waiting) = agents.broken_off.remove(at);
        agents.waiting.push(waiting);
        Ok(())
    }
}
