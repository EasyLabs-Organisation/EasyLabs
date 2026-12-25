//! The lock that says who uses the folder of the program: every window and every command line
//! holds it together with the others for as long as it runs, and whoever changes the files
//! holds it alone.
//!
//! The one rule of an update: **only who holds the lock alone changes a file of the program or
//! decides which version counts.** The system ends a lock with the program that holds it, so
//! a program that died holds up nobody.
//!
//! That protects only a program that holds a lock, so one that may not write into the folder holds
//! one, too: somebody else may, and an update would exchange the files under it otherwise. Reading
//! the lock file is enough for that. Where nobody who may write has begun yet there is none, and
//! such a program locks the list of the package instead, which is in every folder an update can
//! change. So whoever wants to be alone asks for both.
//!
//! The list serves for one more moment. No program can go from holding the lock with others to
//! holding it alone in one step: it has to let go of it first. Meanwhile it locks the list, so that
//! two programs that want to be alone at once never overlook each other.
//!
//! On a Mac there is no lock file, because nothing may be put into the program there (`bundle.rs`).
//! The lock is always on the list then, and another file of the program serves for that one moment.

use crate::{InstallError, folder::Installation, package::LIST_FILE};
use easylabs_ir::{HeldLock, OwnFile};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// The name of the lock file in the folder of the update. It holds nothing.
pub(crate) const LOCK_FILE: &str = "use.lock";

/// The file in the program of a Mac that serves for a moment where elsewhere the list does.
const SECOND_FILE_OF_A_MAC: &str = "Contents/Info.plist";

/// The pause between two looks at a lock another program holds.
pub(crate) const PAUSE: Duration = Duration::from_millis(50);

/// Says that a program of EasyLabs runs from its folder, for as long as this value lives.
#[derive(Debug)]
pub struct InUse {
    lock: HeldLock,
    alone: bool,
    /// The list of the package, on which a program holds a lock that finds no lock file, or that
    /// has to let go of that one for a moment. On a Mac it is another file.
    list: PathBuf,
    hindrance: Option<InstallError>,
    /// On a Mac: where the lock belongs that is held.
    place: Option<PathBuf>,
    /// On a Mac: the lock of the other program, if there are two and this one holds both alone.
    other: Option<HeldLock>,
}

/// What asking for the lock came to.
pub(crate) enum Asked {
    /// Nobody else runs.
    Alone(InUse),
    /// It is held together with others, and none of them changes a file.
    Together(InUse),
    /// Another program holds the lock alone.
    Busy,
}

/// Opens the lock file of `installation` and makes it if there is none.
pub(crate) fn open(installation: &Installation) -> io::Result<File> {
    open_to_stay(
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false),
        &installation.own_file(LOCK_FILE),
    )
}

/// Asks once for the lock on `file`, the lock file of `installation`.
///
/// # Errors
///
/// The drive has no locks.
pub(crate) fn ask(installation: &Installation, file: File) -> io::Result<Asked> {
    let held = |file, alone| InUse {
        lock: HeldLock::of(file),
        alone,
        list: installation.folder().join(LIST_FILE),
        hindrance: None,
        place: None,
        other: None,
    };
    match file.try_lock() {
        Ok(()) => return Ok(Asked::Alone(held(file, true))),
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(error)) => return Err(error),
    }
    match file.try_lock_shared() {
        Ok(()) => Ok(Asked::Together(held(file, false))),
        Err(TryLockError::WouldBlock) => Ok(Asked::Busy),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// The same for a program that cannot open the lock file as [`open`] does, because of
/// `hindrance`: it never holds the folder alone, and others still see that it runs.
///
/// # Errors
///
/// `hindrance`, if there is nothing it could lock.
pub(crate) fn ask_to_read(
    installation: &Installation,
    hindrance: InstallError,
) -> Result<Asked, InstallError> {
    let list = installation.folder().join(LIST_FILE);
    let to_read = |path: &Path| open_to_stay(OpenOptions::new().read(true), path);
    let opened = to_read(&installation.own_file(LOCK_FILE)).or_else(|_| to_read(&list));
    let Ok(file) = opened else {
        return Err(hindrance);
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(Asked::Together(InUse {
            lock: HeldLock::of(file),
            alone: false,
            list,
            hindrance: Some(hindrance),
            place: None,
            other: None,
        })),
        Err(TryLockError::WouldBlock) => Ok(Asked::Busy),
        Err(TryLockError::Error(_)) => Err(hindrance),
    }
}

/// Asks once for the lock of a program of a Mac, which is on the list of its files. Whom `hindrance`
/// keeps from putting another program in its place never holds it alone.
///
/// # Errors
///
/// `hindrance`, if there is nothing it could lock. Without one, that the list cannot be read or the
/// drive has no locks.
pub(crate) fn ask_on_list(
    installation: &Installation,
    hindrance: Option<InstallError>,
) -> Result<Asked, InstallError> {
    let refused = |error: io::Error| match &hindrance {
        Some(why) => why.clone(),
        None => InstallError::drive_cannot(error),
    };
    let place = installation.list_place();
    let file = open_to_stay(OpenOptions::new().read(true), &place).map_err(refused)?;
    let alone = hindrance.is_none()
        && match file.try_lock() {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(error)) => return Err(refused(error)),
        };
    if !alone {
        match file.try_lock_shared() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(Asked::Busy),
            Err(TryLockError::Error(error)) => return Err(refused(error)),
        }
    }
    let lock = HeldLock::of(file);
    // The program went to another place after its list was opened: another lock counts here now.
    if !is_at(&lock, &place) {
        return Ok(Asked::Busy);
    }
    let other = match alone.then(|| installation.hold_other()).transpose() {
        Ok(other) => other.flatten(),
        Err(InstallError::InUse) => return Ok(Asked::Busy),
        Err(error) => return Err(error),
    };
    let in_use = InUse {
        lock,
        alone,
        list: installation.folder().join(SECOND_FILE_OF_A_MAC),
        hindrance,
        place: Some(place),
        other,
    };
    Ok(if alone {
        Asked::Alone(in_use)
    } else {
        Asked::Together(in_use)
    })
}

/// Whether the name `place` leads to `file`. Where the system cannot tell files apart, nothing says
/// that it does not.
fn is_at(file: &File, place: &Path) -> bool {
    match (OwnFile::of_open(file), OwnFile::of_name(place)) {
        (Ok(open), Ok(named)) => open == named,
        _ => true,
    }
}

/// Opens the file `path` with `options`. On Windows nobody can remove it or put another one in
/// its place as long as it is open: a lock on a file without its name would protect nothing.
fn open_to_stay(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ and FILE_SHARE_WRITE, without FILE_SHARE_DELETE.
        options.share_mode(0x1 | 0x2);
    }
    options.open(path)
}

impl InUse {
    /// Whether no other program of EasyLabs runs from the folder, and none can start.
    pub fn is_alone(&self) -> bool {
        self.alone
    }

    /// Why EasyLabs cannot replace itself here, if this program may only read the folder. It
    /// keeps an update of another program away all the same.
    pub fn hindrance(&self) -> Option<&InstallError> {
        self.hindrance.as_ref()
    }

    /// Whether another program holds a lock on the list of the package.
    pub(crate) fn list_is_locked(&self) -> bool {
        File::open(&self.list).is_ok_and(|list| {
            matches!(HeldLock::of(list).try_lock(), Err(TryLockError::WouldBlock))
        })
    }

    /// Locks the list of the package together with others: this program runs, also while it does
    /// not hold the lock file. `None` if that cannot be said right now, which stops nobody.
    fn still_here(&self) -> Option<HeldLock> {
        let list = open_to_stay(OpenOptions::new().read(true), &self.list).ok()?;
        list.try_lock_shared().ok()?;
        Some(HeldLock::of(list))
    }

    /// Holds the lock alone from now on, so that no other program of EasyLabs runs or starts.
    /// Another one is given `patience` to end.
    ///
    /// # Errors
    ///
    /// [`InstallError::InUse`] if another one still runs; then the lock is held together with
    /// it as before. [`InstallError::BeingReplaced`] if another one took it alone meanwhile. And
    /// the [`InUse::hindrance`], if there is one.
    pub fn alone(&mut self, patience: Duration) -> Result<(), InstallError> {
        if let Some(why) = &self.hindrance {
            return Err(why.clone());
        }
        let started = Instant::now();
        while !self.alone {
            // A lock cannot be exchanged in one step on every system: it is let go first. A
            // program that begins or ends in between is waited for like any other.
            let here = self.still_here();
            let _ = self.lock.unlock();
            if self.lock.try_lock().is_ok() {
                // Nobody else gets it from here on. The own lock on the list would look like that
                // of another program.
                drop(here);
                self.alone = !self.list_is_locked();
                if self.alone {
                    break;
                }
            }
            self.shared()?;
            if started.elapsed() >= patience {
                return Err(InstallError::InUse);
            }
            thread::sleep(PAUSE);
        }
        Ok(())
    }

    /// Holds the lock together with others again.
    ///
    /// # Errors
    ///
    /// [`InstallError::BeingReplaced`] if another program took it alone in that very moment
    /// and keeps it.
    pub fn shared(&mut self) -> Result<(), InstallError> {
        let _here = self.still_here();
        // Two programs exchanged their places since, and their locks went along.
        if let (Some(other), Some(place)) = (self.other.take(), &self.place)
            && !is_at(&self.lock, place)
        {
            self.lock = other;
        }
        let _ = self.lock.unlock();
        self.alone = false;
        let started = Instant::now();
        while self.lock.try_lock_shared().is_err() {
            // A program that begins holds it alone for a moment to tidy up.
            if started.elapsed() >= Duration::from_secs(2) {
                return Err(InstallError::BeingReplaced);
            }
            thread::sleep(PAUSE);
        }
        Ok(())
    }
}
