//! Accepting a proposal: the one way a proposal changes the project, bound to the
//! confirmation of exactly this proposal by a person, and carried out at most once.
//!
//! Every acceptance and every storing of a proposal takes the lock of the proposal folder:
//! a lock of the operating system on the file `<proposal folder>/.lock`, in this process or
//! in another. The system releases it when the file is closed, also when a process ends
//! without cleaning up. The file is removed after each use as far as nobody else has it
//! open. While the lock is held, the proposal folder is held open too, so on Windows it
//! cannot be renamed or swapped for a link meanwhile. Whoever needs the lock waits for
//! [`LOCK_WAIT`] at most: its holder may hang, or be a program that is no part of EasyLabs.

use crate::{
    access::{Held, is_link},
    error::shorten,
    failure::ProposalError,
    journal::{Journal, Undone, Written, current, put},
    project::Project,
    proposal::Proposal,
    reading::confirm_proposal,
    settings::Settings,
    store::hold_folder,
};
use easylabs_ir::{LeftOver, RetryLimits, fingerprint};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// The name of the lock file in the proposal folder. It starts with a dot, so it is no
/// proposal file and no listing shows it.
pub(crate) const LOCK: &str = ".lock";

/// How long an acceptance or the storing of a proposal waits for the lock. Its holder
/// needs a fraction of a second, so several of them in a row are waited for.
pub(crate) const LOCK_WAIT: Duration = Duration::from_secs(10);

/// The pause between two tries to take the lock.
const LOCK_POLL: Duration = Duration::from_millis(5);

/// The lock of the proposal folder, held until it is dropped.
#[derive(Debug)]
pub(crate) struct Lock {
    file: Option<File>,
    path: PathBuf,
}

impl Drop for Lock {
    /// Releases the lock and removes the lock file.
    ///
    /// On Windows a file that is open cannot be removed. So the lock goes first, and the file
    /// stays if someone else has it open. Elsewhere the file goes first, while the lock still
    /// holds: whoever has the file open then notices that it has no name any more and takes the
    /// lock anew. The other way round, they could take the lock in between and see the name; the
    /// file would lose it a moment later, and a third one would make and lock a new file at the
    /// same time.
    fn drop(&mut self) {
        if cfg!(windows) {
            drop(self.file.take());
            let _ = fs::remove_file(&self.path);
        } else {
            let _ = fs::remove_file(&self.path);
            drop(self.file.take());
        }
    }
}

/// Whether `error` can pass by itself: on Windows "access denied" (5), a sharing violation
/// (32) and a lock violation (33), as when another one is just removing the lock file.
pub(crate) fn passes(error: &io::Error) -> bool {
    #[cfg(windows)]
    {
        error
            .raw_os_error()
            .is_some_and(|code| matches!(code, 5 | 32 | 33))
    }
    #[cfg(not(windows))]
    {
        error.kind() == io::ErrorKind::Interrupted
    }
}

/// Opens the lock file at `path`, creating it, without following a link.
fn open_lock(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_SHARE_READ | FILE_SHARE_WRITE`: while it is open, it cannot be removed,
        /// so everyone locks the same file.
        const SHARE: u32 = 0x1 | 0x2;
        /// `FILE_FLAG_OPEN_REPARSE_POINT`: a link is opened itself, not followed.
        const FLAGS: u32 = 0x0020_0000;
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(SHARE)
            .custom_flags(FLAGS)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        loop {
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(path)
            {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                opened => return opened,
            }
            let opened = fs::symlink_metadata(path).and_then(|found| {
                if !found.file_type().is_file() {
                    return Err(io::Error::other("it is not a plain file"));
                }
                OpenOptions::new().read(true).write(true).open(path)
            });
            match opened {
                // Whoever had the lock has just ended and removed the file: it is made anew.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                opened => return opened,
            }
        }
    }
}

/// Whether the open lock `opened` is still the file at `path`.
fn still_named(path: &Path, opened: &fs::Metadata) -> bool {
    let Ok(named) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        !is_link(&named) && named.dev() == opened.dev() && named.ino() == opened.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = opened;
        !is_link(&named)
    }
}

/// Takes the lock of the proposal folder `folder`, which is held, waiting up to `wait` for
/// another holder to finish ([`ProposalError::Busy`]). How long an error that passes by
/// itself is tried again comes from [`RetryLimits::default`].
pub(crate) fn lock(folder: &Held, wait: Duration) -> Result<Lock, ProposalError> {
    let failed = |error: io::Error| ProposalError::Folder {
        detail: format!("its lock cannot be taken: {error}"),
    };
    let path = folder.path().join(LOCK);
    let limits = RetryLimits::default();
    let asked = Instant::now();
    loop {
        let start = Instant::now();
        let mut pause = limits.first_pause;
        let file = loop {
            match open_lock(&path) {
                Err(error) if passes(&error) && start.elapsed() + pause < limits.total => {
                    std::thread::sleep(pause);
                    pause = (pause * 2).min(limits.longest_pause);
                }
                opened => break opened.map_err(failed)?,
            }
        };
        let opened = file.metadata().map_err(failed)?;
        if !opened.is_file() || is_link(&opened) {
            return Err(failed(io::Error::other("it is not a plain file")));
        }
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(error)) => return Err(failed(error)),
                Err(TryLockError::WouldBlock) if asked.elapsed() < wait => {
                    std::thread::sleep(LOCK_POLL);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(ProposalError::Busy {
                        seconds: wait.as_secs(),
                    });
                }
            }
        }
        if still_named(&path, &opened) {
            return Ok(Lock {
                file: Some(file),
                path,
            });
        }
    }
}

/// What became of an accepted proposal whose change was carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acceptance<T, E> {
    /// The change was made, and the proposal was taken from its folder: it cannot be
    /// accepted again.
    Applied(T),
    /// The change failed, with every failure on the way.
    Failed(Box<Failure<E>>),
}

/// A change of an accepted proposal that failed. Every failure on the way is reported here,
/// and none replaces another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure<E> {
    /// Why the change failed: the error of `apply`, or the first write it was refused
    /// ([`ProposalWrites::write`]).
    pub error: E,
    /// Whether the files the change wrote are as they were before: `Ok` if every one of
    /// them was put back (or none was written), otherwise [`ProposalError::NotRestored`]
    /// with the files that were not.
    pub files: Result<(), ProposalError>,
    /// Whether the proposal is back in its folder, so that the person can accept it again:
    /// `Ok`, or [`ProposalError::NotPutBack`].
    pub proposal: Result<(), ProposalError>,
    /// The temporary files that writes of the acceptance could not remove, named by their
    /// path inside the project: of the writes of the change, of putting its files back and
    /// of putting the proposal back. Usually none; [`easylabs_ir::remove_left_over`] removes
    /// them later.
    pub left_over: Vec<LeftOver>,
}

/// The writes the change of an accepted proposal may make: the files the proposal refers
/// to, each only while it is in the state the proposal refers to, and nothing else.
///
/// The program writes the files of a change through [`ProposalWrites::write`], so that the
/// state a person confirmed still holds when each file is written, and so that a change
/// that fails can be undone. What each file held is kept on disk before it is written, for
/// a change that is broken off by the end of the program
/// ([`crate::interrupted_acceptances`]).
#[derive(Debug)]
pub struct ProposalWrites<'a> {
    journal: Journal<'a>,
    proposal: &'a Proposal,
    /// The files the change wrote or was about to write.
    written: Vec<Written>,
    refused: Option<ProposalError>,
    left_over: Vec<LeftOver>,
    /// Whether the acceptance has come to an end, with its change complete or undone.
    ended: bool,
}

impl Drop for ProposalWrites<'_> {
    /// Undoes a change that ends in a panic, like one that fails. Nobody is left to report
    /// to; what cannot be undone is found with [`crate::interrupted_acceptances`].
    fn drop(&mut self) {
        if !self.ended {
            let _ = self.undo();
        }
    }
}

impl ProposalWrites<'_> {
    /// Replaces the file `path` with `bytes`, or creates it if the proposal refers to it as
    /// missing.
    ///
    /// Refused, without writing, are a path the proposal does not refer to
    /// ([`ProposalError::NotATarget`]) and a file that is not in the state the proposal
    /// refers to right before it would be written, or no longer holds what this change
    /// wrote to it ([`ProposalError::Stale`]): a file someone saved after the proposal was
    /// confirmed is never replaced. The file is written in one step through its folder,
    /// which is held while it is written; a missing folder is not created.
    ///
    /// Returns the temporary file of the write if it could not be removed, named by its path
    /// inside the project; the program reports it with the outcome of the change. Usually
    /// `None`. If the acceptance fails, it is in [`Failure::left_over`] as well.
    ///
    /// A refusal is remembered: the acceptance then counts as failed even if the change
    /// goes on and reports success, and what it wrote is put back.
    ///
    /// # Errors
    ///
    /// [`ProposalError::NotATarget`], [`ProposalError::Stale`], and the faults of reading
    /// and writing the file, and of keeping what it held in the proposal folder; the file is
    /// then not written.
    pub fn write(&mut self, path: &str, bytes: &[u8]) -> Result<Option<LeftOver>, ProposalError> {
        let written = self.replace(path, bytes);
        self.keep_left_over(&written);
        if let Err(error) = &written
            && self.refused.is_none()
        {
            self.refused = Some(error.clone());
        }
        written
    }

    fn replace(&mut self, path: &str, bytes: &[u8]) -> Result<Option<LeftOver>, ProposalError> {
        let base = self.proposal.base();
        let Some(number) = base.iter().position(|file| file.path == path) else {
            return Err(ProposalError::NotATarget {
                path: shorten(path),
            });
        };
        let project = self.journal.project();
        let now = current(project, path)?;
        let there = now.is_some();
        let sha256 = now.as_deref().map(fingerprint);
        let earlier = self.written.iter().position(|file| file.path() == path);
        let expected = match earlier {
            Some(index) => self.written[index].last(),
            None => base[number].sha256.as_deref(),
        };
        if sha256.as_deref() != expected {
            return Err(ProposalError::Stale {
                path: shorten(path),
            });
        }
        let index = earlier.unwrap_or_else(|| {
            self.written.push(Written::new(number, path, now));
            self.written.len() - 1
        });
        // What the file held is on the disk before the change writes it, so that the change
        // can be undone whatever happens to this program.
        self.written[index].note(bytes);
        let kept = self.journal.keep(&self.written[index])?;
        self.left_over.extend(kept);
        put(project, path, Some(bytes), there)
    }

    /// Remembers the temporary file that a write could not remove, also one a failed write
    /// names in its error.
    fn keep_left_over(&mut self, written: &Result<Option<LeftOver>, ProposalError>) {
        let left = match written {
            Ok(left) => left.as_ref(),
            Err(error) => error.left_over(),
        };
        self.left_over.extend(left.cloned());
    }

    /// Ends the acceptance: the change is complete and stays.
    fn conclude(&mut self) -> Result<(), ProposalError> {
        self.journal.conclude(self.proposal.base().len())?;
        self.ended = true;
        Ok(())
    }

    /// Ends the acceptance by undoing the change: every file it wrote goes back, the last
    /// one first, if it still holds what the change wrote, and then the proposal. Returns,
    /// with the result, every temporary file the acceptance could not remove.
    fn undo(&mut self) -> Undone {
        self.ended = true;
        let mut undone = self.journal.undo(self.proposal, &self.written, Vec::new());
        let mut left_over = std::mem::take(&mut self.left_over);
        left_over.append(&mut undone.left_over);
        Undone {
            left_over,
            ..undone
        }
    }
}

/// Accepts the proposal `id`, which a person was shown with the [`Proposal::sha256`]
/// `sha256` and confirmed, and has the program carry it out through `apply`: the one way a
/// proposal changes the project, and at most once.
///
/// Under the lock of the proposal folder, which every acceptance and every storing of a
/// proposal takes, in this process or in another:
///
/// 1. the proposal is read again and checked as by [`confirm_proposal`]: its file still has
///    the SHA-256 that was shown ([`ProposalError::Changed`]), and every file it refers to
///    is in the state it refers to ([`ProposalError::Stale`]);
/// 2. its file is moved aside, so that it cannot be accepted a second time (a second try
///    finds no proposal, [`ProposalError::NotFound`]);
/// 3. `apply` is called with the checked proposal and the [`ProposalWrites`] through which
///    it writes the files of the change: only the files the proposal refers to, each only
///    while it is still in the state that was confirmed, and each only once what it held is
///    kept in the proposal folder;
/// 4. the proposal and what was kept are removed.
///
/// If `apply` fails, or one of its writes was refused, or the end cannot be recorded, the
/// change is undone: every file it wrote is put back as it was, unless someone changed it
/// since, and the proposal file is written back, so that the person can try again. The
/// result reports each of these on its own ([`Failure`]): what failed, whether the files are
/// back, and whether the proposal is back.
///
/// If `apply` panics, the change is undone the same way before the panic goes on. If the
/// program or the computer stops before the end, the files stay as they are then; the next
/// time the project is opened, [`crate::interrupted_acceptances`] finds the acceptance, and
/// [`crate::undo_interrupted`] undoes its change once the person has agreed.
///
/// An error of this function means that `apply` was not called and nothing was changed.
/// Of two proposals for the same file, the first one accepted changes it, and the second
/// is then stale and refused. The lock excludes other acceptances, not changes the program
/// makes elsewhere; the check right before each write keeps a file saved meanwhile from
/// being replaced, but the program should make the changes of a proposal only through
/// `apply` and its writes.
///
/// `project` is the view of the program ([`Project::open`]), not of a tool.
///
/// # Errors
///
/// [`ProposalError::NotFound`] for an id that is not a proposal or was accepted already,
/// [`ProposalError::Changed`], [`ProposalError::Stale`], [`ProposalError::Busy`] if another
/// acceptance or storing keeps the folder for too long, the faults of reading the proposal
/// and of the folder ([`ProposalError::Folder`]).
pub fn accept_proposal<T, E: From<ProposalError>>(
    project: &Project,
    settings: &Settings,
    id: &str,
    sha256: &str,
    apply: impl FnOnce(&Proposal, &mut ProposalWrites<'_>) -> Result<T, E>,
) -> Result<Acceptance<T, E>, ProposalError> {
    // Checks the form of the id before any file is looked at.
    let Some(folder) = hold_folder(project, &settings.proposal_folder)? else {
        return Err(confirm_proposal(project, settings, id, sha256)
            .err()
            .unwrap_or_else(|| ProposalError::NotFound { id: id.to_owned() }));
    };
    // Held until the change has come to an end, also by a panic: `writes` is dropped first.
    let _lock = lock(&folder, LOCK_WAIT)?;
    let proposal = confirm_proposal(project, settings, id, sha256)?;
    let journal = Journal::new(project, settings, &folder, proposal.id());
    journal.begin(proposal.base().len())?;
    let mut writes = ProposalWrites {
        journal,
        proposal: &proposal,
        written: Vec::new(),
        refused: None,
        left_over: Vec::new(),
        ended: false,
    };
    let applied = apply(&proposal, &mut writes);
    let error = match (applied, writes.refused.take()) {
        (Ok(value), None) => match writes.conclude() {
            Ok(()) => return Ok(Acceptance::Applied(value)),
            Err(error) => E::from(error),
        },
        (Ok(_), Some(refused)) => E::from(refused),
        (Err(error), _) => error,
    };
    let undone = writes.undo();
    Ok(Acceptance::Failed(Box::new(Failure {
        error,
        files: undone.files,
        proposal: undone.proposal,
        left_over: undone.left_over,
    })))
}

#[cfg(test)]
mod tests {
    use super::lock;
    use crate::{
        Project, ProposalError,
        session_tests::{folder, settings},
    };
    use std::{
        fs,
        time::{Duration, Instant},
    };

    /// A holder that never ends must not keep the next one waiting without end, and one
    /// that ends in time is waited for.
    #[test]
    fn a_lock_that_is_not_given_up_is_waited_for_only_so_long() {
        let root = folder("lock_wait");
        fs::create_dir(root.join("proposals")).expect("the folder is created");
        let project = Project::open(&root, &settings()).expect("the project opens");
        let held = project.hold("proposals").expect("the folder is there");
        let wait = Duration::from_millis(200);
        let first = lock(&held, wait).expect("nobody holds the lock");

        let start = Instant::now();
        let second = lock(&held, wait).map(drop);
        assert!(start.elapsed() >= wait, "it gave up too early");
        assert_eq!(second, Err(ProposalError::Busy { seconds: 0 }));

        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| lock(&held, Duration::from_secs(60)).map(drop));
            std::thread::sleep(wait);
            drop(first);
            let taken = waiting.join().expect("the thread ends");
            assert_eq!(taken, Ok(()));
        });
    }

    /// Whoever has the lock removes its file at the end, also just when the next one looks for
    /// it. All get the lock all the same, and never two of them together. (On Windows a file that
    /// somebody has open cannot be removed.)
    #[cfg(not(windows))]
    #[test]
    fn many_at_once_get_the_lock_one_after_the_other() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let root = folder("lock_many");
        fs::create_dir(root.join("proposals")).expect("the folder is created");
        let project = Project::open(&root, &settings()).expect("the project opens");
        let held = project.hold("proposals").expect("the folder is there");
        let wait = Duration::from_secs(60);
        let taken = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..500 {
                        let own = lock(&held, wait).expect("the lock is given up");
                        let another = taken.swap(true, Ordering::SeqCst);
                        assert!(!another, "two have the lock");
                        taken.store(false, Ordering::SeqCst);
                        drop(own);
                    }
                });
            }
        });
    }
}
