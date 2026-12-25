//! Storing proposals in two steps; [`crate::read_proposal`] and its kin read them back.
//!
//! [`prepare`] reads the files a draft refers to and builds the proposal and its file, but
//! writes nothing. Only when the answer to the client is known to fit does the server call
//! [`commit`], which writes the file. A commit that fails leaves nothing behind: no
//! proposal file and no folder it created. So a proposal is on disk exactly when the
//! server reports it as stored.

use crate::{
    accept::{LOCK_WAIT, lock},
    access::{AccessError, Held},
    arguments::is_hidden,
    error::shorten,
    failure::ProposalError,
    fault::{self, Step},
    journal::{id_of, is_accepting},
    project::Project,
    proposal::{
        BaseFile, PROPOSAL_FORMAT, Proposal, ProposalDraft, Record, expected_id, invalid,
        is_sha256, proposal_named,
    },
    reading::read_proposal,
    settings::{Disclosure, Settings},
};
use easylabs_ir::{
    LeftOver, PathError, TEMPORARY_SUFFIX, WriteError, WriteOptions, WriteStage,
    check_relative_path, write_atomic,
};
use serde_json::{Map, Value, json};
use std::{fs, path::PathBuf};

/// The most entries of the proposal folder one look at it goes through. The folder is one of
/// the project, so other programs may keep files of their own there; they are passed over,
/// up to this many.
pub const MOST_FOLDER_ENTRIES: usize = 100_000;

/// A proposal that is ready to be stored: checked, with the bytes of its file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Prepared {
    /// The proposal.
    pub(crate) proposal: Proposal,
    /// The bytes of its file.
    bytes: Vec<u8>,
}

/// The path of the file of the proposal `id`.
pub(crate) fn file_of(settings: &Settings, id: &str) -> String {
    format!("{}/{id}.json", settings.proposal_folder)
}

/// Builds the proposal of `draft`, made by the command `tool` at the time `created_at`.
/// It reads the files the draft refers to and writes nothing.
pub(crate) fn prepare(
    project: &Project,
    settings: &Settings,
    created_at: String,
    tool: &str,
    draft: ProposalDraft,
) -> Result<Prepared, ProposalError> {
    let limit = settings.limits.max_proposal_targets;
    if draft.targets.is_empty() || draft.targets.len() > limit {
        return Err(invalid(format!(
            "it refers to {} files, it has to refer to 1 to {limit}",
            draft.targets.len()
        )));
    }
    let mut base = Vec::with_capacity(draft.targets.len());
    for target in draft.targets {
        check_relative_path(&target.path, settings.limits.max_path_bytes)?;
        if is_hidden(&target.path) && !settings.is_released(Disclosure::HiddenPaths) {
            return Err(invalid(format!(
                "\"{}\" is a hidden file or folder, which is not released",
                shorten(&target.path)
            )));
        }
        if target
            .expected_sha256
            .as_deref()
            .is_some_and(|sha| !is_sha256(sha))
        {
            return Err(invalid(
                "an expected SHA-256 is not 64 lower-case hex digits",
            ));
        }
        fault::hit(Step::Fingerprint).map_err(|error| PathError::Io {
            path: shorten(&target.path),
            detail: error.to_string(),
        })?;
        let current = project.fingerprint(&target.path)?;
        if target.expected_sha256.is_some() && target.expected_sha256 != current {
            return Err(ProposalError::Stale {
                path: shorten(&target.path),
            });
        }
        base.push(BaseFile {
            path: target.path,
            sha256: current,
        });
    }
    let mut record = Record {
        format: PROPOSAL_FORMAT,
        id: String::new(),
        created_at,
        tool: tool.to_owned(),
        summary: draft.summary,
        base,
        change: draft.change,
    };
    record.id = expected_id(&record)?;
    let proposal = Proposal::from_record(record, settings)?;
    let bytes = proposal.canonical().to_vec();
    if bytes.len() > settings.limits.max_proposal_bytes {
        return Err(ProposalError::TooLarge {
            found: bytes.len(),
            limit: settings.limits.max_proposal_bytes,
        });
    }
    Ok(Prepared { proposal, bytes })
}

/// What the client is told about a stored proposal: the words of the server, and what comes
/// from the project or from the command (see [`crate::PROJECT_DATA`]). It holds nothing of
/// the time, so a proposal that was stored before gets the same receipt.
pub(crate) fn receipt(proposal: &Proposal) -> (Map<String, Value>, Map<String, Value>) {
    let mut said = Map::new();
    said.insert("proposal".to_owned(), json!(proposal.id()));
    said.insert(
        "status".to_owned(),
        json!("stored for a person to review; nothing in the project has changed"),
    );
    let mut data = Map::new();
    data.insert("summary".to_owned(), json!(proposal.summary()));
    data.insert("base".to_owned(), json!(proposal.base()));
    (said, data)
}

/// Writes the file of `prepared`. The same proposal stored before counts as stored.
///
/// A proposal that would take the proposal folder past
/// [`crate::Limits::max_stored_proposals`] proposals or
/// [`crate::Limits::max_stored_proposal_bytes`] bytes is refused
/// ([`ProposalError::Full`]). Files of other programs in the folder do not count. The room is counted and the file written under the lock of
/// the proposal folder (see [`crate::accept_proposal`]), so two servers storing at the same
/// time, in one process or in two, never take the folder past its limits together; one that
/// cannot get the lock in time stores nothing ([`ProposalError::Busy`]). If it
/// fails, nothing of it is left: the folders it created for the proposal folder are removed
/// again, as far as they are still empty.
/// Returns the temporary file of the write that could not be removed, also with an error.
pub(crate) fn commit(
    project: &Project,
    settings: &Settings,
    prepared: &Prepared,
) -> Result<Option<LeftOver>, Unstored> {
    let mut created = Vec::new();
    let result = create_folder(project, settings, &mut created)
        .map_err(Unstored::from)
        .and_then(|()| {
            let folder = hold_folder(project, &settings.proposal_folder)?.ok_or_else(|| {
                ProposalError::Folder {
                    detail: "it is missing".to_owned(),
                }
            })?;
            let _lock = lock(&folder, LOCK_WAIT)?;
            if let Err(full) = check_budget(project, settings, prepared) {
                // The same proposal, stored before, takes no more room.
                return match read_proposal(project, settings, prepared.proposal.id()) {
                    Ok(stored) if stored.canonical() == prepared.bytes.as_slice() => Ok(None),
                    _ => Err(full.into()),
                };
            }
            write_file(project, settings, prepared)
        });
    if result.is_err() {
        for folder in created.iter().rev() {
            // Only an empty folder is removed; a folder that something else has filled
            // meanwhile is no trace of this proposal.
            let _ = fs::remove_dir(folder);
        }
    }
    result
}

/// Why a proposal was not stored, and the temporary file of its write if it stays: a write
/// can fail after its temporary file could not be removed, and so can reading the proposal
/// that had the name already.
#[derive(Debug)]
pub(crate) struct Unstored {
    /// Why the proposal was not stored.
    pub(crate) error: Box<ProposalError>,
    /// The temporary file of the write, named by its path inside the project.
    pub(crate) left_over: Option<Box<LeftOver>>,
}

impl From<ProposalError> for Unstored {
    fn from(error: ProposalError) -> Self {
        let left_over = error.left_over().cloned().map(Box::new);
        Self {
            error: Box::new(error),
            left_over,
        }
    }
}

/// The folder at `relative`, held open, or `None` if there is none.
pub(crate) fn hold_folder(
    project: &Project,
    relative: &str,
) -> Result<Option<Held>, ProposalError> {
    match project.hold(relative) {
        Ok(held) if held.is_dir() => Ok(Some(held)),
        Ok(_) => Err(ProposalError::Folder {
            detail: format!("\"{}\" is not a folder", shorten(relative)),
        }),
        Err(AccessError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// What a scan of the proposal folder found.
struct Usage {
    /// The proposals counted, those whose acceptance runs or was interrupted among them.
    proposals: usize,
    /// The bytes of their files and of the files the server and acceptances keep beside them.
    bytes: u64,
}

/// Counts the proposals in the proposal folder and the bytes of the files this crate writes
/// there. Other files are passed over. It counts no more than one proposal past
/// [`crate::Limits::max_stored_proposals`]. A missing folder holds nothing, and one of more
/// than [`MOST_FOLDER_ENTRIES`] entries, of which no count is known, is full.
fn usage(project: &Project, settings: &Settings) -> Result<Usage, ProposalError> {
    let folder_error = |error: std::io::Error| ProposalError::Folder {
        detail: error.to_string(),
    };
    fault::hit(Step::Budget).map_err(folder_error)?;
    let mut usage = Usage {
        proposals: 0,
        bytes: 0,
    };
    let Some(folder) = hold_folder(project, &settings.proposal_folder)? else {
        return Ok(usage);
    };
    let entries = fs::read_dir(folder.path()).map_err(folder_error)?;
    for (seen, entry) in entries.enumerate() {
        if usage.proposals > settings.limits.max_stored_proposals {
            break;
        }
        if seen >= MOST_FOLDER_ENTRIES {
            return Err(ProposalError::Full {
                detail: format!("it holds more than {MOST_FOLDER_ENTRIES} files of any kind"),
            });
        }
        let entry = entry.map_err(folder_error)?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let is_proposal = proposal_named(name).is_some() || is_accepting(name);
        let temporary = name.starts_with('.') && name.ends_with(TEMPORARY_SUFFIX);
        if !is_proposal && !temporary && id_of(name).is_none() {
            continue;
        }
        // The entry itself, not what a link points to.
        let metadata = entry.metadata().map_err(folder_error)?;
        if metadata.is_file() {
            usage.proposals += usize::from(is_proposal);
            usage.bytes = usage.bytes.saturating_add(metadata.len());
        }
    }
    Ok(usage)
}

/// Whether the proposal folder has room for `prepared`.
fn check_budget(
    project: &Project,
    settings: &Settings,
    prepared: &Prepared,
) -> Result<(), ProposalError> {
    let limits = &settings.limits;
    let usage = usage(project, settings)?;
    if usage.proposals >= limits.max_stored_proposals {
        return Err(ProposalError::Full {
            detail: format!("it may hold {} proposals", limits.max_stored_proposals),
        });
    }
    let added = u64::try_from(prepared.bytes.len()).unwrap_or(u64::MAX);
    if usage.bytes.saturating_add(added) > limits.max_stored_proposal_bytes {
        return Err(ProposalError::Full {
            detail: format!(
                "its files may hold {} bytes together",
                limits.max_stored_proposal_bytes
            ),
        });
    }
    Ok(())
}

/// Creates the missing parts of the proposal folder, one by one, each inside its held
/// parent, and notes each in `created`, outermost first.
fn create_folder(
    project: &Project,
    settings: &Settings,
    created: &mut Vec<PathBuf>,
) -> Result<(), ProposalError> {
    let folder_error = |error: std::io::Error| ProposalError::Folder {
        detail: error.to_string(),
    };
    let mut walked = String::new();
    for part in settings.proposal_folder.split('/') {
        let parent = if walked.is_empty() {
            None
        } else {
            let held = hold_folder(project, &walked)?;
            Some(held.ok_or_else(|| folder_error(std::io::ErrorKind::NotFound.into()))?)
        };
        if !walked.is_empty() {
            walked.push('/');
        }
        walked.push_str(part);
        if hold_folder(project, &walked)?.is_some() {
            continue;
        }
        let path = parent
            .as_ref()
            .map_or(project.root(), Held::path)
            .join(part);
        match fs::create_dir(&path) {
            Ok(()) => created.push(path),
            // Another server made it at the same moment; it is checked as held next time.
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if hold_folder(project, &walked)?.is_none() {
                    return Err(folder_error(error));
                }
                continue;
            }
            Err(error) => return Err(folder_error(error)),
        }
        fault::hit(Step::Folder).map_err(folder_error)?;
    }
    Ok(())
}

/// The error `error` of writing the file at `relative`, a path inside the project, as it is
/// reported: it names the file inside the project, never where the project is, and so does
/// the temporary file the write could not remove.
pub(crate) fn inside(error: WriteError, relative: &str) -> PathError {
    let shown = shorten(relative);
    PathError::Write(match error {
        WriteError::Exists {
            stage, left_over, ..
        } => WriteError::Exists {
            path: shown.clone(),
            stage,
            shown,
            left_over: left_inside(left_over, relative),
        },
        WriteError::Io {
            operation,
            detail,
            kind,
            os_code,
            stage,
            attempts,
            left_over,
            ..
        } => WriteError::Io {
            path: shown.clone(),
            operation,
            detail,
            kind,
            os_code,
            stage,
            attempts,
            shown,
            left_over: left_inside(left_over, relative),
        },
        WriteError::NoFileName { .. } => WriteError::Io {
            path: shown.clone(),
            operation: "naming the file",
            detail: "no file name".to_owned(),
            kind: std::io::ErrorKind::InvalidInput,
            os_code: None,
            stage: WriteStage::NothingWritten,
            attempts: 1,
            shown,
            left_over: None,
        },
    })
}

/// The temporary file `left` that a write of the file at `relative`, a path inside the
/// project, could not remove, named beside that file inside the project only.
pub(crate) fn left_inside(left: Option<Box<LeftOver>>, relative: &str) -> Option<Box<LeftOver>> {
    left.map(|left| {
        let left = left.beside(&shorten(relative));
        Box::new(LeftOver {
            path: left.shown.clone(),
            ..left
        })
    })
}

/// Writes the file of `prepared` into the proposal folder, which exists and is held while
/// the file is written. Returns the temporary file of the write if it could not be
/// removed, also when the proposal was there already or the write reported a failure
/// after the proposal was stored.
fn write_file(
    project: &Project,
    settings: &Settings,
    prepared: &Prepared,
) -> Result<Option<LeftOver>, Unstored> {
    let file = file_of(settings, prepared.proposal.id());
    let failed = |operation: &'static str,
                  detail: String,
                  kind: std::io::ErrorKind,
                  os_code: Option<i32>,
                  stage: WriteStage,
                  attempts: u32| {
        PathError::Write(WriteError::Io {
            path: shorten(&file),
            operation,
            detail,
            kind,
            os_code,
            stage,
            attempts,
            shown: shorten(&file),
            left_over: None,
        })
    };
    let forced = |stage: WriteStage| {
        move |error: std::io::Error| {
            failed(
                "writing the proposal",
                error.to_string(),
                error.kind(),
                error.raw_os_error(),
                stage,
                1,
            )
        }
    };
    let folder =
        hold_folder(project, &settings.proposal_folder)?.ok_or_else(|| ProposalError::Folder {
            detail: "it is missing".to_owned(),
        })?;
    let target = folder
        .path()
        .join(format!("{}.json", prepared.proposal.id()));
    let written = fault::hit(Step::Write)
        .map_err(forced(WriteStage::NothingWritten))
        .and_then(|()| {
            write_atomic(&target, &prepared.bytes, WriteOptions { overwrite: false })
                .map(|written| left_inside(written.left_over.map(Box::new), &file))
                .map_err(|error| inside(error, &file))
        })
        .and_then(|left_over| {
            fault::hit(Step::AfterWrite)
                .map(|()| left_over)
                .map_err(forced(WriteStage::Unclear))
        });
    drop(folder);
    match written {
        Ok(left_over) => Ok(left_over.map(|left| *left)),
        // A file with this id is there. If it is a valid proposal, it is this one: the id
        // follows from everything but the time, which stays the time it was first made.
        Err(PathError::Write(WriteError::Exists { left_over, .. })) => {
            match read_proposal(project, settings, prepared.proposal.id()) {
                Ok(_) => Ok(left_over.map(|left| *left)),
                Err(error) => Err(Unstored {
                    error: Box::new(error),
                    left_over,
                }),
            }
        }
        // A write that reports an error after the file got its name (flushing the folder
        // can fail last) has stored the proposal all the same.
        Err(error) => {
            let length = u64::try_from(prepared.bytes.len()).unwrap_or(u64::MAX);
            match project.read_at_most(&file, length) {
                Ok(bytes) if bytes == prepared.bytes => Ok(match &error {
                    PathError::Write(write) => write.left_over().cloned(),
                    _ => None,
                }),
                _ => Err(ProposalError::from(error).into()),
            }
        }
    }
}
