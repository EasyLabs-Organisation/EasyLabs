//! Locks that keep two managers of the same root, in one process or in two, from changing
//! the same entry or the catalog at the same time, and from changing an entry that is in
//! use.
//!
//! A lock is a lock of the operating system on a file in `<root>/locks/`: `<id>.entry` for
//! changing an entry, `<id>.use` for using it, and `catalog.lock` for the stored catalog.
//! It is released when the [`Held`] is dropped, and by the system when the process ends
//! without cleaning up, so a crash never leaves an entry locked or in use. A second handle of the
//! same process does not get a lock another handle holds, so two values of
//! [`Components`](crate::Components) in one process exclude each other the same way two
//! processes do. The lock files themselves stay; they are empty.
//!
//! | mode        | `<id>.entry` | `<id>.use` |
//! |-------------|--------------|------------|
//! | `Exclusive` | exclusive    | exclusive  |
//! | `Shared`    | shared       | –          |
//! | `Use`       | –            | shared     |
//! | `Staging`   | exclusive    | –          |
//!
//! A change of an entry first takes `<id>.entry`, then `<id>.use`. If the second is held,
//! only users can hold it, since every change takes the first one before: the entry is in
//! use. Every lock also holds the folders of the root where they are (see `pin.rs`).

use crate::{Layout, pin};
use easylabs_ir::HeldLock;
use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
};

/// How an entry is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Installing, updating, repairing or removing the entry, or finishing a change of it:
    /// nobody else may hold it in any way, and it must not be in use.
    Exclusive,
    /// Relying on the entry, as an install relies on its dependencies: others may rely on
    /// it or use it too, but nobody may change it.
    Shared,
    /// Using the files of the entry: others may use it or rely on it too, but nobody may
    /// change it.
    Use,
    /// Working in what belongs to the entry outside its folder (a staging folder, the
    /// downloads of the library), which no user reads: nobody may change the entry
    /// meanwhile, but it may be in use.
    Staging,
}

/// Why a lock was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holder {
    /// The entry is being installed, updated, repaired or removed, or an install relies on
    /// it.
    Changing,
    /// The entry is in use.
    InUse,
}

/// A held lock. Dropping it releases the lock.
#[derive(Debug)]
pub(crate) struct Held {
    _files: Vec<HeldLock>,
    _pins: pin::Pins,
}

/// The lock file of the entry `id`, whose id has been checked.
pub(crate) fn entry_lock_path(layout: &Layout, id: &str) -> PathBuf {
    layout.locks().join(format!("{id}.entry"))
}

/// The lock file of the use of the entry `id`, whose id has been checked.
fn use_lock_path(layout: &Layout, id: &str) -> PathBuf {
    layout.locks().join(format!("{id}.use"))
}

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

/// Takes the lock of `path`, shared or not; `None` if it is held in a way that excludes it.
fn try_file(path: &Path, shared: bool) -> io::Result<Option<HeldLock>> {
    let file = open(path)?;
    let taken = if shared {
        file.try_lock_shared()
    } else {
        file.try_lock()
    };
    match taken {
        Ok(()) => Ok(Some(HeldLock::of(file))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Takes the lock of the entry `id` (a checked id) in `mode`, or tells who holds it.
pub(crate) fn try_entry(layout: &Layout, id: &str, mode: Mode) -> io::Result<Result<Held, Holder>> {
    let pins = pin::store(layout)?;
    let entry = entry_lock_path(layout, id);
    let used = use_lock_path(layout, id);
    let steps: &[(&Path, bool, Holder)] = match mode {
        Mode::Exclusive => &[
            (&entry, false, Holder::Changing),
            (&used, false, Holder::InUse),
        ],
        Mode::Shared => &[(&entry, true, Holder::Changing)],
        Mode::Use => &[(&used, true, Holder::Changing)],
        Mode::Staging => &[(&entry, false, Holder::Changing)],
    };
    let mut files = Vec::new();
    for (path, shared, holder) in steps {
        match try_file(path, *shared)? {
            Some(file) => files.push(file),
            None => return Ok(Err(*holder)),
        }
    }
    Ok(Ok(Held {
        _files: files,
        _pins: pins,
    }))
}

/// Takes the lock of the stored catalog, waiting for another holder to finish. It is held
/// only while a new catalog is compared and stored.
pub(crate) fn catalog(layout: &Layout) -> io::Result<Held> {
    let pins = pin::store(layout)?;
    let file = open(&layout.locks().join("catalog.lock"))?;
    file.lock()?;
    Ok(Held {
        _files: vec![HeldLock::of(file)],
        _pins: pins,
    })
}

#[cfg(test)]
mod tests {
    use super::{Mode, try_entry};
    use crate::Layout;
    use std::fs::{self, File};

    /// Outside Windows a program that another thread is starting has a copy of every open lock
    /// for a moment. The next open then has to find the entry free all the same, or it passes
    /// over a change that was interrupted.
    #[test]
    fn an_entry_is_free_as_soon_as_its_lock_is_dropped() {
        let root =
            std::env::temp_dir().join(format!("easylabs-components-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");
        let layout = Layout::resolve(&root).expect("layout");
        for folder in layout.fixed_folders() {
            fs::create_dir_all(folder).expect("folder");
        }
        let held = try_entry(&layout, "model", Mode::Exclusive)
            .expect("lock")
            .expect("free");
        let copies: Vec<File> = held
            ._files
            .iter()
            .map(|file| file.try_clone().expect("copy"))
            .collect();
        drop(held);
        let again = try_entry(&layout, "model", Mode::Exclusive).expect("lock");
        let free = again.is_ok();
        drop((copies, again));
        let _ = fs::remove_dir_all(&root);
        assert!(free, "the entry counts as held although nobody holds it");
    }
}
