//! The proposals of agents as a person decides on them: what each would change, who made it
//! and when, accepting, rejecting, and undoing a change that was broken off.
//!
//! Every way to change the project goes through `easylabs-mcp`: a proposal is accepted at
//! most once, only as exactly the one that was shown, and only while its file is in the state
//! the agent read. A file that was changed since is never replaced.

use super::{AgentError, change::Change, server_settings, store::Record};
use crate::{Core, CoreError, Failure, Project, own_blocks::block_limits, text::shown};
use easylabs_blocks::{SourceDiff, diff_lines};
use easylabs_ir::{LeftOver, Limits, resolve_in_project};
use easylabs_mcp::{
    Acceptance, AccessError, InterruptedAcceptance, InterruptedState, ListedProposal, Proposal,
    ProposalError, ProposalOrigin, ProposalStatus, Settings, accept_proposal,
    interrupted_acceptances, list_proposals, proposal_status, read_proposal, reject_proposal,
    undo_interrupted,
};
use std::{collections::BTreeSet, fs, time::Duration};

/// The folder of a project that holds the proposals of agents.
pub const PROPOSALS_FOLDER: &str = "proposals";

/// Who made a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSender {
    /// An agent of this person, over the server of this program.
    Agent {
        /// What the program of the agent calls itself. It is a claim of that program.
        client: Option<String>,
    },
    /// Nobody this program knows of: the proposal came with the project folder, or the
    /// record of it is lost.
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
pub struct ProposedChange {
    /// What identifies exactly this proposal ([`Core::accept_agent_proposal`]).
    pub sha256: String,
    /// When it was made, in UTC. If the sender is unknown, it is what the file says.
    pub made: String,
    /// What the agent says about it, cleaned and shortened. Nothing holds it to the change.
    pub summary: String,
    /// The file it would write, relative to the project.
    pub file: String,
    /// Whether that file is still the one the agent read.
    pub state: AgentFileState,
    /// The file as it is now against the file as it would be.
    pub difference: SourceDiff,
}

/// A proposal that waits for a decision.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentProposal {
    /// Its id.
    pub id: String,
    /// Who made it.
    pub sender: AgentSender,
    /// What it would change, or why it cannot be read or carried out. Such a one can only be
    /// removed.
    pub change: Result<ProposedChange, Failure>,
}

/// A change of an accepted proposal that was broken off by the end of the program or of the
/// power: its file may hold what the proposal wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokenOffChange {
    /// The id of the proposal.
    pub id: String,
    /// What identifies the proposal ([`Core::undo_agent_change`]), or why it cannot be read;
    /// then nothing can be undone.
    pub sha256: Result<String, Failure>,
    /// The files that hold what the proposal wrote, relative to the project.
    pub written: Vec<String>,
}

/// An accepted proposal that was carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedProposal {
    /// The file it wrote, relative to the project.
    pub file: String,
    /// The temporary files of the write that could not be removed. Usually empty.
    pub left_over: Vec<LeftOver>,
}

/// The proposal folder of a project, open for the program.
struct Opened {
    settings: Settings,
    limits: Limits,
    folder: easylabs_mcp::Project,
}

impl Core {
    /// The proposal folder of `project`, which the user has to have approved: accepting and
    /// rejecting change files of it.
    fn proposals_of(&self, project: &Project) -> Result<Opened, CoreError> {
        let (project, limits) = self.writable(project)?;
        let settings = server_settings(&project.limits, &BTreeSet::new());
        let folder =
            easylabs_mcp::Project::open(&project.folder, &settings).map_err(AgentError::from)?;
        Ok(Opened {
            settings,
            limits,
            folder,
        })
    }

    /// The proposals of `project`, the ones with an unknown sender last, otherwise in the
    /// order they were made, and whether the folder holds more than were looked at.
    pub(super) fn waiting_proposals(
        &self,
        project: &Project,
        record: &Record,
    ) -> Result<(Vec<AgentProposal>, bool), CoreError> {
        let opened = self.proposals_of(project)?;
        let recorded: BTreeSet<String> = record
            .proposals
            .iter()
            .map(|stored| stored.id.clone())
            .collect();
        let listing = list_proposals(&opened.folder, &opened.settings, &recorded, None)?;
        let mut proposals: Vec<AgentProposal> = listing
            .entries
            .into_iter()
            .map(|listed| self.shown_proposal(project, listed, record, &opened))
            .collect();
        proposals.sort_by_cached_key(|proposal| {
            let made = proposal
                .change
                .as_ref()
                .ok()
                .map(|change| change.made.clone());
            (proposal.sender == AgentSender::Unknown, made)
        });
        Ok((proposals, listing.more || !listing.complete))
    }

    /// `listed` as a person decides on it.
    fn shown_proposal(
        &self,
        project: &Project,
        listed: ListedProposal,
        record: &Record,
        opened: &Opened,
    ) -> AgentProposal {
        let stored = record
            .proposals
            .iter()
            .find(|stored| stored.id == listed.id)
            .filter(|_| listed.origin == ProposalOrigin::Recorded);
        let named = |error: CoreError| Failure::from(&self.within(project)(error));
        let change = listed
            .proposal
            .map_err(CoreError::from)
            .and_then(|proposal| proposed(&proposal, opened))
            .map(|change| ProposedChange {
                // Only the time in the record of this program is known to be true.
                made: stored.map_or(change.made, |stored| stored.time.clone()),
                ..change
            })
            .map_err(named);
        AgentProposal {
            id: listed.id,
            sender: stored.map_or(AgentSender::Unknown, |stored| AgentSender::Agent {
                client: stored.client.clone(),
            }),
            change,
        }
    }

    /// Accepts the proposal `id` of `project`: writes its file as it proposes. `sha256` is the
    /// [`ProposedChange::sha256`] of the proposal the person was shown.
    ///
    /// Refused, with nothing changed, are a proposal that is not the one that was shown, and
    /// one whose file is no longer as the agent read it: what was saved meanwhile is never
    /// replaced. A proposal is accepted at most once.
    pub fn accept_agent_proposal(
        &self,
        project: &Project,
        id: &str,
        sha256: &str,
    ) -> Result<AcceptedProposal, CoreError> {
        self.accept_in(project, id, sha256)
            .map_err(self.within(project))
    }

    fn accept_in(
        &self,
        project: &Project,
        id: &str,
        sha256: &str,
    ) -> Result<AcceptedProposal, CoreError> {
        let opened = self.proposals_of(project)?;
        let limits = &opened.limits;
        let accepted = accept_proposal(
            &opened.folder,
            &opened.settings,
            id,
            sha256,
            |proposal, writes| -> Result<AcceptedProposal, CoreError> {
                let change = Change::of(proposal, limits)?;
                let left = writes.write(&change.file, &change.bytes)?;
                Ok(AcceptedProposal {
                    file: change.file,
                    left_over: left.into_iter().collect(),
                })
            },
        )?;
        match accepted {
            Acceptance::Applied(done) => Ok(done),
            Acceptance::Failed(failure) => {
                let after = [failure.files, failure.proposal]
                    .into_iter()
                    .filter_map(Result::err)
                    .collect();
                let reason = format!("{} ({})", failure.error, failure.error.code());
                let error = AgentError::ChangeFailed { reason, after };
                Err(CoreError::Agent(error).leaving(failure.left_over))
            }
        }
    }

    /// Rejects the proposal `id` of `project`: removes it, and changes nothing else. `sha256`
    /// is the [`ProposedChange::sha256`] of the proposal the person was shown, or `None` for
    /// one that was shown as one that cannot be read or carried out.
    pub fn reject_agent_proposal(
        &self,
        project: &Project,
        id: &str,
        sha256: Option<&str>,
    ) -> Result<(), CoreError> {
        let reject = || -> Result<(), CoreError> {
            let opened = self.proposals_of(project)?;
            // One that can be read but not carried out was shown without its checksum. It goes
            // as what it is now, as long as it still cannot be carried out.
            let unusable = || {
                let proposal = read_proposal(&opened.folder, &opened.settings, id).ok()?;
                let refused = proposed(&proposal, &opened).is_err();
                refused.then(|| proposal.sha256().to_owned())
            };
            let shown = sha256.map(str::to_owned).or_else(unusable);
            reject_proposal(&opened.folder, &opened.settings, id, shown.as_deref())?;
            Ok(())
        };
        reject().map_err(self.within(project))
    }

    /// The changes of `project` that were broken off.
    pub(super) fn broken_off_changes(
        &self,
        project: &Project,
    ) -> Result<Vec<BrokenOffChange>, CoreError> {
        let opened = self.proposals_of(project)?;
        Ok(interrupted_acceptances(&opened.folder, &opened.settings)?
            .into_iter()
            .map(|found| self.broken_off(project, found))
            .collect())
    }

    /// How many changes of `project` were broken off half way, so that a file may hold part of
    /// what an agent proposed. It does not matter whether agents may see the project now. None
    /// in a folder the person did not approve, whatever lies in it.
    ///
    /// A change that is being made right now is waited for, so this is asked when a project
    /// opens, and not again and again.
    pub fn broken_off_agent_changes(&self, project: &Project) -> Result<usize, CoreError> {
        if project.effective.profile().is_none() {
            return Ok(0);
        }
        self.broken_off_changes(project)
            .map(|changes| changes.len())
            .map_err(self.within(project))
    }

    fn broken_off(&self, project: &Project, found: InterruptedAcceptance) -> BrokenOffChange {
        let written = found
            .files
            .into_iter()
            .filter(|file| !matches!(file.state, Ok(InterruptedState::AsBefore)))
            .map(|file| file.path)
            .collect();
        BrokenOffChange {
            id: found.id,
            sha256: found
                .proposal
                .map(|proposal| proposal.sha256().to_owned())
                .map_err(|error| Failure::from(&self.within(project)(error.into()))),
            written,
        }
    }

    /// Undoes the change of the proposal `id` that was broken off: its file goes back to what
    /// it was, unless someone changed it since, and the proposal waits for a decision again.
    /// `sha256` is what [`BrokenOffChange::sha256`] gave. Returns the temporary files that
    /// could not be removed.
    pub fn undo_agent_change(
        &self,
        project: &Project,
        id: &str,
        sha256: &str,
    ) -> Result<Vec<LeftOver>, CoreError> {
        let undo = || -> Result<Vec<LeftOver>, CoreError> {
            let opened = self.proposals_of(project)?;
            let undone = undo_interrupted(&opened.folder, &opened.settings, id, sha256)?;
            match undone.files.and(undone.proposal) {
                Ok(()) => Ok(undone.left_over),
                Err(error) => Err(CoreError::from(error).leaving(undone.left_over)),
            }
        };
        undo().map_err(self.within(project))
    }

    /// How many proposals wait in `project`, for a decision or, after a change that was broken
    /// off, to be undone: the files of its proposal folder that are named like one. None of
    /// them is read, so a window can ask often.
    pub fn waiting_agent_proposals(&self, project: &Project) -> Result<usize, CoreError> {
        count_waiting(project).map_err(self.within(project))
    }
}

/// Whether one of `proposals` has no known sender and was written so recently that the program
/// of its agent may not have recorded it yet.
pub(super) fn stored_just_now(project: &Project, proposals: &[AgentProposal]) -> bool {
    const RECENT: Duration = Duration::from_secs(10);
    let max_path = project.limits.graph.max_text_bytes;
    proposals
        .iter()
        .filter(|proposal| proposal.sender == AgentSender::Unknown)
        .any(|proposal| {
            let file = format!("{PROPOSALS_FOLDER}/{}.json", proposal.id);
            resolve_in_project(&project.folder, &file, max_path)
                .ok()
                .and_then(|path| {
                    fs::symlink_metadata(path)
                        .ok()?
                        .modified()
                        .ok()?
                        .elapsed()
                        .ok()
                })
                .is_some_and(|age| age < RECENT)
        })
}

/// See [`Core::waiting_agent_proposals`].
fn count_waiting(project: &Project) -> Result<usize, CoreError> {
    let max_path = project.limits.graph.max_text_bytes;
    let folder = resolve_in_project(&project.folder, PROPOSALS_FOLDER, max_path)?;
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(0),
        Err(error) => return Err(CoreError::io("reading the folder", &folder, &error)),
    };
    // `.<id>.accepting` is a proposal whose change was broken off, or runs right now.
    let is_proposal = |name: &str| {
        name.strip_suffix(".json")
            .or_else(|| name.strip_prefix('.')?.strip_suffix(".accepting"))
            .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
    };
    // Only proposals count towards the most that are counted, so other files hide none.
    Ok(entries
        .take(easylabs_mcp::MOST_FOLDER_ENTRIES)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_str().is_some_and(is_proposal))
        .take(super::MOST_PROPOSALS)
        .count())
}

/// What `proposal` would change now.
fn proposed(proposal: &Proposal, opened: &Opened) -> Result<ProposedChange, CoreError> {
    let change = Change::of(proposal, &opened.limits)?;
    let new_file = proposal.base().iter().all(|file| file.sha256.is_none());
    let state = match proposal_status(&opened.folder, proposal)? {
        ProposalStatus::Stale { .. } => AgentFileState::ChangedSince,
        ProposalStatus::Current if new_file => AgentFileState::New,
        ProposalStatus::Current => AgentFileState::AsRead,
    };
    let now = match opened.folder.read(&change.file) {
        Ok(bytes) => bytes,
        Err(AccessError::NotFound { .. }) => Vec::new(),
        Err(error) => return Err(ProposalError::from(error).into()),
    };
    // Both sides in the one form such a file is written in, so that only what differs in
    // meaning is shown; a file that does not have the form is shown as it is.
    let written = change.target.written(&change.file, &now, &opened.limits);
    let now = written.unwrap_or(now);
    Ok(ProposedChange {
        sha256: proposal.sha256().to_owned(),
        made: shown(proposal.created_at()),
        summary: shown(proposal.summary()),
        difference: diff_lines(
            &String::from_utf8_lossy(&now),
            &String::from_utf8_lossy(&change.bytes),
            block_limits(&opened.limits).max_diff_work,
        ),
        state,
        file: change.file,
    })
}
