//! What an acceptance keeps on disk while it runs, so that its change can be undone also
//! when the program or the computer stops in the middle of it.
//!
//! All of it lies in the proposal folder, next to the proposals, under names that start with
//! a dot: no listing shows it, and no tool reaches it, whatever is released
//! ([`Project`]), since it may hold content of a closed area.
//!
//! - `.<id>.accepting` is the proposal. It is moved there from `<id>.json` before its change
//!   begins, so that it cannot be accepted a second time, and stays until the change is over.
//! - `.<id>.undo-<n>` belongs to the file with the number `n` among those the proposal
//!   refers to. It is written each time before the change writes this file. It holds the
//!   SHA-256 of what the change writes, one per line (the last one, after the one before it
//!   if there is one: the program can stop between keeping a write and making it), an empty
//!   line, and then what the file held before the change.
//! - `.<id>.done` is the proposal again, moved there from `.<id>.accepting` once the change
//!   is complete. This move ends the acceptance; what is left is only to be removed.
//!
//! The proposal folder travels with the project, so what is found in it may be of anyone.
//! Nothing is therefore put back by itself: [`interrupted_acceptances`] reports, and
//! [`undo_interrupted`] needs a person to confirm the proposal, which names the state every
//! file goes back to by its SHA-256.

use crate::{
    accept::{LOCK_WAIT, lock, passes},
    access::{AccessError, Held},
    error::shorten,
    failure::ProposalError,
    fault::{self, Step},
    project::Project,
    proposal::{BaseFile, Proposal, is_id, is_sha256},
    reading::{read_from, read_proposal},
    settings::Settings,
    store::{MOST_FOLDER_ENTRIES, file_of, hold_folder, inside, left_inside},
};
use easylabs_ir::{
    LeftOver, PathError, ReadError, RetryLimits, TEMPORARY_SUFFIX, WriteOptions, WriteStage,
    fingerprint, rename_file, write_atomic,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    time::Instant,
};

/// The last part of the name of a proposal whose change runs.
const ACCEPTING: &str = "accepting";
/// The last part of the name of a proposal whose change is complete.
const DONE: &str = "done";
/// How the last part of the name of what a file held begins; its number follows.
const UNDO: &str = "undo-";

/// How many writes of a file are kept by their SHA-256.
const KEPT_WRITES: usize = 2;

/// How long the lines before what a file held may be: two SHA-256 and the empty line.
const MAX_HEAD_BYTES: u64 = 2 * 65 + 1;

/// A file a change writes, with all it takes to undo that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    /// Its number among the files the proposal refers to.
    number: usize,
    /// The file, inside the project.
    path: String,
    /// What it held before the change, or `None` if it did not exist.
    before: Option<Vec<u8>>,
    /// The SHA-256 of what the change wrote or was about to write, the last one last, at
    /// most [`KEPT_WRITES`] of them.
    after: Vec<String>,
}

impl Written {
    /// The file `path` with the number `number`, which holds `before`.
    pub(crate) fn new(number: usize, path: &str, before: Option<Vec<u8>>) -> Self {
        Self {
            number,
            path: path.to_owned(),
            before,
            after: Vec::new(),
        }
    }

    /// The file, inside the project.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// The SHA-256 of what the change wrote last.
    pub(crate) fn last(&self) -> Option<&str> {
        self.after.last().map(String::as_str)
    }

    /// Notes that the change is about to write `bytes`.
    pub(crate) fn note(&mut self, bytes: &[u8]) {
        if self.after.len() == KEPT_WRITES {
            self.after.remove(0);
        }
        self.after.push(fingerprint(bytes));
    }

    /// The bytes of the file that keeps it.
    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for sha256 in &self.after {
            bytes.extend_from_slice(sha256.as_bytes());
            bytes.push(b'\n');
        }
        bytes.push(b'\n');
        bytes.extend_from_slice(self.before.as_deref().unwrap_or_default());
        bytes
    }

    /// Reads back what [`Written::to_bytes`] wrote for the file `base` of the proposal, or
    /// `None` if `bytes` is anything else. What the file held has to be the state the
    /// proposal refers to.
    fn from_bytes(number: usize, base: &BaseFile, bytes: &[u8]) -> Option<Self> {
        let mut after = Vec::new();
        let mut rest = bytes;
        loop {
            let end = rest.iter().position(|byte| *byte == b'\n')?;
            let line = std::str::from_utf8(&rest[..end]).ok()?;
            rest = &rest[end + 1..];
            if line.is_empty() {
                break;
            }
            if after.len() == KEPT_WRITES || !is_sha256(line) {
                return None;
            }
            after.push(line.to_owned());
        }
        let before = match &base.sha256 {
            Some(sha256) if fingerprint(rest) == *sha256 => Some(rest.to_vec()),
            None if rest.is_empty() => None,
            _ => return None,
        };
        (!after.is_empty()).then(|| Self {
            number,
            path: base.path.clone(),
            before,
            after,
        })
    }
}

/// What has become of a file since a change that was broken off began to write it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptedState {
    /// It is as it was before the change.
    AsBefore,
    /// It holds what the change wrote; undoing the change puts it back.
    Changed,
    /// It holds something else: someone changed it after the change, and undoing the change
    /// leaves it as it is.
    ChangedSince,
}

/// A file a change that was broken off had begun to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterruptedFile {
    /// The file, inside the project and written with `/`.
    pub path: String,
    /// What has become of it, or why that cannot be told; undoing the change then leaves it
    /// as it is.
    pub state: Result<InterruptedState, ProposalError>,
}

/// An acceptance that did not come to its end, because the program or the computer stopped,
/// or because a file could not be put back after its change had failed.
#[derive(Debug, Clone, PartialEq)]
pub struct InterruptedAcceptance {
    /// The id of the proposal.
    pub id: String,
    /// The proposal, or why it cannot be read. Without it nothing can be put back.
    pub proposal: Result<Proposal, ProposalError>,
    /// The files its change had begun to write, in the order of the proposal; a file it
    /// refers to and that is not named here was not written.
    pub files: Vec<InterruptedFile>,
}

/// What became of undoing a change, each part on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undone {
    /// Whether the files the change wrote are as they were before it: `Ok` if every one of
    /// them is, otherwise [`ProposalError::NotRestored`] with the files that are not.
    pub files: Result<(), ProposalError>,
    /// Whether the proposal is back in its folder, so that it can be accepted again: `Ok`,
    /// or [`ProposalError::NotPutBack`].
    pub proposal: Result<(), ProposalError>,
    /// The temporary files that could not be removed on the way, named by their path inside
    /// the project. Usually none.
    pub left_over: Vec<LeftOver>,
}

/// What the file at `path` holds now, seen by the program, or `None` if it is missing
/// under its own name. A file that is missing under its own name but is reached under
/// another one (a short name, another case, a link) counts as changed.
pub(crate) fn current(project: &Project, path: &str) -> Result<Option<Vec<u8>>, ProposalError> {
    match project.read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(AccessError::NotFound { .. }) if !project.is_taken(path) => Ok(None),
        Err(AccessError::NotFound { .. }) => Err(ProposalError::Stale {
            path: shorten(path),
        }),
        Err(error) => Err(error.into()),
    }
}

/// Writes `bytes` to the file at `path` in one step, through its folder, which is held
/// while it is written; `None` removes the file. An existing file is replaced only with
/// `replace`.
pub(crate) fn put(
    project: &Project,
    path: &str,
    bytes: Option<&[u8]>,
    replace: bool,
) -> Result<Option<LeftOver>, ProposalError> {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let held = if parent.is_empty() {
        None
    } else {
        let held = project.hold(parent)?;
        if !held.is_dir() {
            return Err(AccessError::NotAFolder {
                path: shorten(parent),
            }
            .into());
        }
        Some(held)
    };
    let target = held.as_ref().map_or(project.root(), Held::path).join(name);
    match bytes {
        Some(bytes) => write_atomic(&target, bytes, WriteOptions { overwrite: replace })
            .map(|written| left_inside(written.left_over.map(Box::new), path).map(|left| *left))
            .map_err(|error| inside(error, path).into()),
        None => fs::remove_file(&target).map(|()| None).map_err(|error| {
            PathError::Io {
                path: shorten(path),
                detail: error.to_string(),
            }
            .into()
        }),
    }
}

/// What has become of `file` since the change began to write it.
fn state_of(project: &Project, file: &Written) -> Result<InterruptedState, ProposalError> {
    let now = match current(project, &file.path) {
        Ok(now) => now,
        Err(ProposalError::Stale { .. }) => return Ok(InterruptedState::ChangedSince),
        Err(error) => return Err(error),
    };
    if now == file.before {
        return Ok(InterruptedState::AsBefore);
    }
    let of_the_change = now
        .as_deref()
        .map(fingerprint)
        .is_some_and(|sha256| file.after.contains(&sha256));
    Ok(if of_the_change {
        InterruptedState::Changed
    } else {
        InterruptedState::ChangedSince
    })
}

/// Puts `file` back as it was before the change, if it holds what the change wrote.
/// Refuses a file someone changed since ([`ProposalError::Stale`]).
fn put_file_back(project: &Project, file: &Written) -> Result<Option<LeftOver>, ProposalError> {
    match state_of(project, file)? {
        InterruptedState::AsBefore => Ok(None),
        InterruptedState::Changed => put(project, &file.path, file.before.as_deref(), true),
        InterruptedState::ChangedSince => Err(ProposalError::Stale {
            path: shorten(&file.path),
        }),
    }
}

/// The files one acceptance keeps in the proposal folder, which its owner holds open and
/// has locked.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Journal<'a> {
    project: &'a Project,
    settings: &'a Settings,
    folder: &'a Held,
    id: &'a str,
}

impl<'a> Journal<'a> {
    /// The files of the acceptance of the proposal `id` in `folder`, the proposal folder.
    pub(crate) fn new(
        project: &'a Project,
        settings: &'a Settings,
        folder: &'a Held,
        id: &'a str,
    ) -> Self {
        Self {
            project,
            settings,
            folder,
            id,
        }
    }

    /// The project the change writes in.
    pub(crate) fn project(&self) -> &'a Project {
        self.project
    }

    /// The name of the file of this acceptance that ends in `part`.
    fn name(&self, part: &str) -> String {
        format!(".{}.{part}", self.id)
    }

    /// The name of the file that keeps the file `number` of the proposal.
    fn undo_name(&self, number: usize) -> String {
        self.name(&format!("{UNDO}{number}"))
    }

    /// Where the file `name` of the proposal folder is.
    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// The path of the file `name` of the proposal folder inside the project.
    fn relative(&self, name: &str) -> String {
        format!("{}/{name}", self.settings.proposal_folder)
    }

    /// Gives the proposal, a file of the proposal folder named `from`, the name `to`.
    ///
    /// A move that was made but could not be flushed counts as made: should the power fail
    /// right then and the old name come back, the acceptance is found interrupted.
    fn rename(&self, from: &str, to: &str) -> Result<(), ProposalError> {
        let moved = rename_file(
            &self.path(from),
            &self.path(to),
            WriteOptions { overwrite: true },
            &RetryLimits::default(),
        );
        match moved {
            Err(error) if error.stage() != WriteStage::Unclear => Err(ProposalError::Folder {
                detail: format!(
                    "the proposal could not be moved in it: {}",
                    inside(error, &self.relative(to))
                ),
            }),
            _ => Ok(()),
        }
    }

    /// Takes the proposal, which refers to `files` files, from its place, so that it cannot
    /// be accepted again. Its files are in the state it refers to, so what an earlier
    /// acceptance of the same proposal may have kept of them is of no more use.
    pub(crate) fn begin(&self, files: usize) -> Result<(), ProposalError> {
        self.clear(files);
        fault::hit(Step::Take).map_err(folder_error)?;
        self.rename(&format!("{}.json", self.id), &self.name(ACCEPTING))
    }

    /// Keeps `file` before the change writes it. Returns the temporary file of this if it
    /// could not be removed.
    pub(crate) fn keep(&self, file: &Written) -> Result<Option<LeftOver>, ProposalError> {
        let name = self.undo_name(file.number);
        let relative = self.relative(&name);
        fault::hit(Step::Keep).map_err(|error| PathError::Io {
            path: shorten(&relative),
            detail: error.to_string(),
        })?;
        let options = WriteOptions { overwrite: true };
        write_atomic(&self.path(&name), &file.to_bytes(), options)
            .map(|written| {
                left_inside(written.left_over.map(Box::new), &relative).map(|left| *left)
            })
            .map_err(|error| inside(error, &relative).into())
    }

    /// What was kept of the file `base`, the file `number` of the proposal, if anything.
    /// What was not written by [`Journal::keep`] for this proposal is a
    /// [`ProposalError::Folder`].
    fn kept(&self, number: usize, base: &BaseFile) -> Result<Option<Written>, ProposalError> {
        let relative = self.relative(&self.undo_name(number));
        let broken = || ProposalError::Folder {
            detail: format!("\"{}\" in it is broken", shorten(&relative)),
        };
        let limit = self.project.max_file_bytes().saturating_add(MAX_HEAD_BYTES);
        match self.project.read_at_most(&relative, limit) {
            Ok(bytes) => Written::from_bytes(number, base, &bytes)
                .map(Some)
                .ok_or_else(broken),
            Err(AccessError::NotFound { .. }) => Ok(None),
            Err(AccessError::Read(ReadError::TooLarge { .. })) => Err(broken()),
            Err(error) => Err(error.into()),
        }
    }

    /// Ends the acceptance of a proposal that refers to `files` files: its change is
    /// complete and stays. If this fails, the acceptance has not ended.
    pub(crate) fn conclude(&self, files: usize) -> Result<(), ProposalError> {
        fault::hit(Step::Conclude).map_err(folder_error)?;
        self.rename(&self.name(ACCEPTING), &self.name(DONE))?;
        self.clear(files);
        Ok(())
    }

    /// Removes what was kept of the file `number`.
    fn forget(&self, number: usize) {
        remove(&self.path(&self.undo_name(number)));
    }

    /// Removes what an acceptance that has ended may have left, the mark of its end last.
    /// Whatever cannot be removed now goes with [`interrupted_acceptances`].
    fn clear(&self, files: usize) {
        for number in 0..files {
            self.forget(number);
        }
        remove(&self.path(&self.name(DONE)));
    }

    /// Undoes the change of `proposal`: puts back every file of `written`, the last one
    /// first, unless someone changed it since, and then the proposal. `lost` are files that
    /// are known not to come back.
    pub(crate) fn undo(
        &self,
        proposal: &Proposal,
        written: &[Written],
        lost: Vec<String>,
    ) -> Undone {
        let mut left_over = Vec::new();
        let mut paths = Vec::new();
        for file in written.iter().rev() {
            match put_file_back(self.project, file) {
                Ok(left) => {
                    left_over.extend(left);
                    self.forget(file.number);
                }
                Err(error) => {
                    left_over.extend(error.left_over().cloned());
                    paths.push(shorten(&file.path));
                    // A newer state of someone else stays for good. Every other reason may
                    // pass, so what the file held is kept.
                    if matches!(error, ProposalError::Stale { .. }) {
                        self.forget(file.number);
                    }
                }
            }
        }
        paths.extend(lost.into_iter().rev());
        paths.reverse();
        let files = if paths.is_empty() {
            Ok(())
        } else {
            Err(ProposalError::NotRestored { paths })
        };
        Undone {
            files,
            proposal: self.put_back(proposal, &mut left_over),
            left_over,
        }
    }

    /// Puts `proposal` back in its place, so that the person can accept it again, and notes
    /// the temporary file of this in `left_over` if it could not be removed.
    fn put_back(
        &self,
        proposal: &Proposal,
        left_over: &mut Vec<LeftOver>,
    ) -> Result<(), ProposalError> {
        let relative = file_of(self.settings, self.id);
        let written = fault::hit(Step::PutBack)
            .map_err(|error| PathError::Io {
                path: shorten(&relative),
                detail: error.to_string(),
            })
            .and_then(|()| {
                let path = self.path(&format!("{}.json", self.id));
                write_atomic(
                    &path,
                    proposal.canonical(),
                    WriteOptions { overwrite: false },
                )
                .map_err(|error| inside(error, &relative))
            });
        match written {
            Ok(written) => {
                let left = left_inside(written.left_over.map(Box::new), &relative);
                left_over.extend(left.map(|left| *left));
            }
            Err(error) => {
                let error = ProposalError::from(error);
                left_over.extend(error.left_over().cloned());
                // The same proposal may be there already: an agent made it again since, or
                // it was put back before.
                if read_proposal(self.project, self.settings, self.id).is_err() {
                    return Err(ProposalError::NotPutBack {
                        id: self.id.to_owned(),
                        detail: error.to_string(),
                    });
                }
            }
        }
        remove(&self.path(&self.name(ACCEPTING)));
        Ok(())
    }

    /// The files the change of `proposal` had begun to write, and what has become of them.
    fn files(&self, proposal: &Proposal) -> Vec<InterruptedFile> {
        let mut files = Vec::new();
        for (number, base) in proposal.base().iter().enumerate() {
            let state = match self.kept(number, base) {
                Ok(None) => continue,
                Ok(Some(file)) => state_of(self.project, &file),
                Err(error) => Err(error),
            };
            files.push(InterruptedFile {
                path: base.path.clone(),
                state,
            });
        }
        files
    }

    /// What the files `names` of this acceptance tell, or `None` if it has ended and they
    /// are only left to be removed.
    fn look(&self, names: &BTreeSet<String>) -> Option<InterruptedAcceptance> {
        let accepting = self.name(ACCEPTING);
        let taken = names.contains(&accepting);
        let proposal = if taken {
            read_from(
                self.project,
                self.settings,
                self.id,
                &self.relative(&accepting),
            )
        } else if names.contains(&self.name(DONE)) {
            return None;
        } else {
            match read_proposal(self.project, self.settings, self.id) {
                Err(ProposalError::NotFound { .. }) => return None,
                read => read,
            }
        };
        let files = proposal
            .as_ref()
            .map_or_else(|_| Vec::new(), |proposal| self.files(proposal));
        // With the proposal in its place, only a file that is not as before is left to tell.
        let as_before = files
            .iter()
            .all(|file| file.state == Ok(InterruptedState::AsBefore));
        if !taken && proposal.is_ok() && as_before {
            return None;
        }
        Some(InterruptedAcceptance {
            id: self.id.to_owned(),
            proposal,
            files,
        })
    }
}

/// Removes the file at `path`, if there is one. What another program holds for a moment is
/// tried again for the time of [`RetryLimits::default`]; what stays after that is removed
/// by the next call of [`interrupted_acceptances`].
fn remove(path: &Path) {
    // A folder of that name is not of this crate, and no try would remove it.
    if fs::symlink_metadata(path).is_ok_and(|found| found.is_file()) {
        let _ = try_remove(path);
    }
}

/// Removes the file at `path`. What another program holds for a moment is tried again for the
/// time of [`RetryLimits::default`].
pub(crate) fn try_remove(path: &Path) -> io::Result<()> {
    let limits = RetryLimits::default();
    let start = Instant::now();
    let mut pause = limits.first_pause;
    while let Err(error) = fs::remove_file(path) {
        if !passes(&error) || start.elapsed() + pause >= limits.total {
            return Err(error);
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(limits.longest_pause);
    }
    Ok(())
}

/// The error `error` of an operation on the proposal folder.
fn folder_error(error: io::Error) -> ProposalError {
    ProposalError::Folder {
        detail: error.to_string(),
    }
}

/// The id in `name` if it is the name of a file an acceptance keeps, or of the temporary
/// file of one.
pub(crate) fn id_of(name: &str) -> Option<&str> {
    let rest = name.strip_prefix('.')?;
    // The temporary file of `<name>` is `.<name>.<process>.<number>.tmp`.
    let (id, part) = match rest.strip_prefix('.') {
        Some(rest) => {
            let (id, rest) = rest.strip_suffix(TEMPORARY_SUFFIX)?.split_once('.')?;
            (id, rest.split_once('.')?.0)
        }
        None => rest.split_once('.')?,
    };
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let known = part == ACCEPTING || part == DONE || part.strip_prefix(UNDO).is_some_and(is_number);
    (known && is_id(id)).then_some(id)
}

/// Whether `name` is that of a proposal whose acceptance runs or was interrupted.
pub(crate) fn is_accepting(name: &str) -> bool {
    name.strip_prefix('.')
        .and_then(|rest| rest.strip_suffix(ACCEPTING)?.strip_suffix('.'))
        .is_some_and(is_id)
}

/// The names of the files acceptances keep in `folder`, the proposal folder, by the id of
/// their proposal. It takes no more of them than the folder may hold proposals, with what one
/// acceptance adds, and passes other files over.
fn kept_files(
    settings: &Settings,
    folder: &Held,
) -> Result<BTreeMap<String, BTreeSet<String>>, ProposalError> {
    let limits = &settings.limits;
    // The proposal itself takes the place of its own file; one more is the mark of the end.
    let most = limits
        .max_stored_proposals
        .saturating_add(limits.max_proposal_targets)
        .saturating_add(1);
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut kept = 0;
    for entry in fs::read_dir(folder.path())
        .map_err(folder_error)?
        .take(MOST_FOLDER_ENTRIES)
    {
        let name = entry.map_err(folder_error)?.file_name();
        let Some((name, id)) = name.to_str().and_then(|name| Some((name, id_of(name)?))) else {
            continue;
        };
        found
            .entry(id.to_owned())
            .or_default()
            .insert(name.to_owned());
        kept += 1;
        if kept == most {
            break;
        }
    }
    Ok(found)
}

/// The acceptances that did not come to their end ([`InterruptedAcceptance`]), ordered by
/// the id of their proposal, at most [`crate::Limits::max_proposals_listed`].
///
/// The program calls it when it opens a project and shows the person what it finds: some
/// files may hold one half of a change. It changes no file of the project and puts nothing
/// back, since the proposal folder may have come with a project from elsewhere; that is for
/// the person to decide ([`undo_interrupted`]). What acceptances that have ended left in the
/// proposal folder is removed on the way.
///
/// A proposal whose acceptance is interrupted is not in the listing of
/// [`crate::list_proposals`].
///
/// # Errors
///
/// [`ProposalError::Busy`] if an acceptance runs for too long meanwhile, and the faults of
/// the folder ([`ProposalError::Folder`]).
pub fn interrupted_acceptances(
    project: &Project,
    settings: &Settings,
) -> Result<Vec<InterruptedAcceptance>, ProposalError> {
    let mut interrupted = Vec::new();
    let Some(folder) = hold_folder(project, &settings.proposal_folder)? else {
        return Ok(interrupted);
    };
    // As a rule there is nothing, and then no lock file is made either.
    if kept_files(settings, &folder)?.is_empty() {
        return Ok(interrupted);
    }
    // An acceptance that runs keeps the same files. Under the lock none runs.
    let _lock = lock(&folder, LOCK_WAIT)?;
    for (id, names) in kept_files(settings, &folder)? {
        if interrupted.len() == settings.limits.max_proposals_listed {
            break;
        }
        let journal = Journal::new(project, settings, &folder, &id);
        match journal.look(&names) {
            Some(found) => interrupted.push(found),
            None => {
                // Tried once: what is held now goes with the next call.
                for name in &names {
                    let _ = fs::remove_file(journal.path(name));
                }
            }
        }
    }
    Ok(interrupted)
}

/// Undoes the change of an acceptance that was interrupted: puts every file the change
/// wrote back as it was, unless someone changed it since, and the proposal back into its
/// folder, so that the person can accept it again.
///
/// `sha256` is the [`Proposal::sha256`] of the proposal the person was shown with the
/// interrupted acceptance ([`interrupted_acceptances`]). It binds what happens: a file goes
/// back only to exactly the state this proposal refers to.
///
/// What cannot be undone is reported in [`Undone`] and stays as it is. A file that could
/// not be read or written is tried again with another call; one that someone changed since
/// is not offered again.
///
/// # Errors
///
/// An error of this function means that nothing was changed: [`ProposalError::NotFound`] if
/// no acceptance of this proposal is interrupted, [`ProposalError::Changed`] if it is not
/// the proposal that was shown, [`ProposalError::Busy`], and the faults of reading the
/// proposal and of the folder.
pub fn undo_interrupted(
    project: &Project,
    settings: &Settings,
    id: &str,
    sha256: &str,
) -> Result<Undone, ProposalError> {
    let not_found = || ProposalError::NotFound { id: shorten(id) };
    if !is_id(id) {
        return Err(not_found());
    }
    let folder = hold_folder(project, &settings.proposal_folder)?.ok_or_else(not_found)?;
    let _lock = lock(&folder, LOCK_WAIT)?;
    let names = kept_files(settings, &folder)?
        .remove(id)
        .ok_or_else(not_found)?;
    let journal = Journal::new(project, settings, &folder, id);
    let proposal = journal.look(&names).ok_or_else(not_found)?.proposal?;
    if proposal.sha256() != sha256 {
        return Err(ProposalError::Changed { id: id.to_owned() });
    }
    let mut written = Vec::new();
    let mut lost = Vec::new();
    for (number, base) in proposal.base().iter().enumerate() {
        match journal.kept(number, base) {
            Ok(file) => written.extend(file),
            Err(error) => {
                lost.push(shorten(&base.path));
                // What is broken is of no use later either.
                if matches!(error, ProposalError::Folder { .. }) {
                    journal.forget(number);
                }
            }
        }
    }
    Ok(journal.undo(&proposal, &written, lost))
}
