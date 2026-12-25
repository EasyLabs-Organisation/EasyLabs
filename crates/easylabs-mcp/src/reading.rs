//! Reading stored proposals back: one by one, as a person accepts one, and as a listing
//! in pages.

use crate::{
    access::AccessError,
    error::shorten,
    failure::ProposalError,
    project::Project,
    proposal::{
        ListedProposal, Proposal, ProposalListing, ProposalOrigin, ProposalStatus, Record, invalid,
        is_id, proposal_named,
    },
    settings::Settings,
    store::{MOST_FOLDER_ENTRIES, file_of, hold_folder},
};
use easylabs_ir::parse;
use std::{collections::BTreeSet, fs};

/// Reads and checks the proposal `id`.
pub fn read_proposal(
    project: &Project,
    settings: &Settings,
    id: &str,
) -> Result<Proposal, ProposalError> {
    if !is_id(id) {
        return Err(ProposalError::NotFound { id: shorten(id) });
    }
    read_from(project, settings, id, &file_of(settings, id))
}

/// Reads and checks the proposal `id` from the file at `file`, a path inside the project.
pub(crate) fn read_from(
    project: &Project,
    settings: &Settings,
    id: &str,
    file: &str,
) -> Result<Proposal, ProposalError> {
    let limit = u64::try_from(settings.limits.max_proposal_bytes).unwrap_or(u64::MAX);
    let bytes = match project.read_at_most(file, limit) {
        Ok(bytes) => bytes,
        Err(AccessError::NotFound { .. }) => {
            return Err(ProposalError::NotFound { id: id.to_owned() });
        }
        Err(error) => return Err(error.into()),
    };
    let value = parse(&bytes)?;
    let record: Record =
        serde_json::from_value(value).map_err(|error| invalid(error.to_string()))?;
    let proposal = Proposal::from_record(record, settings)?;
    if proposal.id() != id {
        return Err(invalid("the id does not match the file name"));
    }
    if proposal.canonical() != bytes.as_slice() {
        return Err(invalid("the file is not in the canonical form"));
    }
    Ok(proposal)
}

/// Reads the proposal `id` once more as a person accepts it, and hands it out only if it
/// is the proposal the person was shown and it still fits the project.
///
/// `sha256` is the [`Proposal::sha256`] of the proposal that was shown. Refused are a
/// proposal whose file has changed since ([`ProposalError::Changed`]) and one whose files
/// have changed since it was made ([`ProposalError::Stale`]). The change of the returned
/// proposal is, byte for byte, the change that was shown.
pub fn confirm_proposal(
    project: &Project,
    settings: &Settings,
    id: &str,
    sha256: &str,
) -> Result<Proposal, ProposalError> {
    let proposal = read_proposal(project, settings, id)?;
    if proposal.sha256() != sha256 {
        return Err(ProposalError::Changed { id: id.to_owned() });
    }
    match proposal_status(project, &proposal)? {
        ProposalStatus::Current => Ok(proposal),
        ProposalStatus::Stale { changed } => Err(ProposalError::Stale {
            path: changed
                .first()
                .map(|path| shorten(path))
                .unwrap_or_default(),
        }),
    }
}

/// Lists one page of the proposals in the proposal folder, ordered by id: at most
/// [`crate::Limits::max_proposals_listed`] proposals whose id comes after `after` (from the
/// first with `None`). The `next` of the listing is the `after` of the next page.
///
/// `recorded` are the ids of the proposals the audit log of the program knows
/// ([`crate::recorded_proposals`]). The folder travels with the project, so a proposal that
/// is not among them is listed as [`ProposalOrigin::NotRecorded`]: it may be of whoever made
/// the project. With an empty set, every proposal is.
///
/// A missing folder holds no proposals. Entries that are no proposal files (another name,
/// a folder, a link) are left out, and so is a proposal whose acceptance was interrupted
/// ([`crate::interrupted_acceptances`]); a proposal file that breaks a rule is listed with its
/// error. The listing looks at no more than [`crate::Limits::max_stored_proposals`]
/// proposals, and at no more than [`MOST_FOLDER_ENTRIES`] entries of any kind; if the folder
/// holds more, the listing is not `complete`.
pub fn list_proposals(
    project: &Project,
    settings: &Settings,
    recorded: &BTreeSet<String>,
    after: Option<&str>,
) -> Result<ProposalListing, ProposalError> {
    if after.is_some_and(|after| !is_id(after)) {
        return Err(invalid("the cursor is not the id of a proposal"));
    }
    let folder_error = |error: std::io::Error| ProposalError::Folder {
        detail: error.to_string(),
    };
    let mut listing = ProposalListing {
        entries: Vec::new(),
        more: false,
        next: None,
        complete: true,
    };
    // The folder is held while it is listed.
    let Some(folder) = hold_folder(project, &settings.proposal_folder)? else {
        return Ok(listing);
    };
    let entries = fs::read_dir(folder.path()).map_err(folder_error)?;
    let limit = settings.limits.max_proposals_listed;
    // The smallest ids after the cursor, one more than a page holds, to know whether more
    // follow.
    let mut ids = BTreeSet::new();
    let mut proposals = 0;
    for (seen, entry) in entries.enumerate() {
        if seen >= MOST_FOLDER_ENTRIES {
            listing.complete = false;
            break;
        }
        let entry = entry.map_err(folder_error)?;
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(proposal_named).filter(|_| is_file) else {
            continue;
        };
        if proposals == settings.limits.max_stored_proposals {
            listing.complete = false;
            break;
        }
        proposals += 1;
        if after.is_some_and(|after| id <= after) {
            continue;
        }
        ids.insert(id.to_owned());
        if ids.len() > limit.saturating_add(1) {
            ids.pop_last();
        }
    }
    listing.more = ids.len() > limit;
    listing.entries = ids
        .into_iter()
        .take(limit)
        .map(|id| ListedProposal {
            proposal: read_proposal(project, settings, &id),
            origin: ProposalOrigin::of(&id, recorded),
            id,
        })
        .collect();
    if listing.more {
        listing.next = listing.entries.last().map(|entry| entry.id.clone());
    }
    Ok(listing)
}

/// Whether every file `proposal` refers to is still in the state it refers to. A file the
/// proposal expects to be missing counts as changed when its path reaches an entry under
/// another name, such as a short 8.3 name or another spelling of the case.
pub fn proposal_status(
    project: &Project,
    proposal: &Proposal,
) -> Result<ProposalStatus, ProposalError> {
    let mut changed = Vec::new();
    for file in proposal.base() {
        let current = project.fingerprint(&file.path)?;
        // A file that is missing under its own name but is reached under another one
        // (a short name, another case, a link) would be written there: it counts as changed.
        let elsewhere = current.is_none() && project.is_taken(&file.path);
        if current != file.sha256 || elsewhere {
            changed.push(file.path.clone());
        }
    }
    Ok(if changed.is_empty() {
        ProposalStatus::Current
    } else {
        ProposalStatus::Stale { changed }
    })
}
