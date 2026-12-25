//! Rejecting a proposal: a person says no, and its file is removed. Nothing else of the
//! project is touched.

use crate::{
    accept::{LOCK_WAIT, lock},
    error::shorten,
    failure::ProposalError,
    journal::try_remove,
    project::Project,
    proposal::is_id,
    reading::read_proposal,
    settings::Settings,
    store::hold_folder,
};

/// Removes the proposal `id` from the proposal folder, because a person rejected it.
///
/// `shown` is the [`Proposal::sha256`](crate::Proposal::sha256) of the proposal the person
/// was shown, or `None` if the listing showed a file that is no valid proposal
/// ([`ListedProposal::proposal`](crate::ListedProposal::proposal)). A file that is not what
/// was shown stays: what a person has not seen is not thrown away.
///
/// It takes the lock of the proposal folder, as [`accept_proposal`](crate::accept_proposal)
/// does, so a proposal is never accepted and rejected at once.
///
/// `project` is the view of the program ([`Project::open`]), not of a tool.
///
/// # Errors
///
/// An error of this function means that nothing was removed: [`ProposalError::NotFound`] for
/// an id that is no proposal or was decided already, [`ProposalError::Changed`],
/// [`ProposalError::Busy`], and the faults of the folder ([`ProposalError::Folder`]).
pub fn reject_proposal(
    project: &Project,
    settings: &Settings,
    id: &str,
    shown: Option<&str>,
) -> Result<(), ProposalError> {
    let not_found = || ProposalError::NotFound { id: shorten(id) };
    if !is_id(id) {
        return Err(not_found());
    }
    let folder = hold_folder(project, &settings.proposal_folder)?.ok_or_else(not_found)?;
    let _lock = lock(&folder, LOCK_WAIT)?;
    match (read_proposal(project, settings, id), shown) {
        (Err(error @ ProposalError::NotFound { .. }), _) => return Err(error),
        (Ok(proposal), Some(sha256)) if proposal.sha256() == sha256 => {}
        (Err(_), None) => {}
        _ => return Err(ProposalError::Changed { id: id.to_owned() }),
    }
    try_remove(&folder.path().join(format!("{id}.json"))).map_err(|error| ProposalError::Folder {
        detail: format!("the proposal could not be removed: {error}"),
    })
}
