//! Standing in for the file system in the tests of crates that write through this crate.
//!
//! Only with the feature `faults`, which a crate turns on for its tests alone. A test puts
//! other calls in the place of the hard link, the rename, the removal and the flush of an
//! existing file that every write of this crate makes, and of the step in which two folders
//! exchange their names, for the thread it runs on, to play a file system without hard links,
//! a temporary file another program holds, or another writer that takes a name at the worst
//! moment. Other threads and every build without the feature use the real calls.

use crate::{
    disk::{Disk, Found, Identity, Pin, REAL, Removal, Temporary, check_name, removal_checked},
    folder_name::exchange_names,
};
use std::{cell::RefCell, fs, io, path::Path, rc::Rc};

/// A call that gives the file `from` the name `to`.
pub type Naming = Box<dyn Fn(&Path, &Path) -> io::Result<()>>;

/// A call that removes the name `path`.
pub type Removing = Box<dyn Fn(&Path) -> io::Result<()>>;

/// A call that flushes the content of the file `path` to the disk.
pub type Flushing = Box<dyn Fn(&Path) -> io::Result<()>>;

/// The calls a write makes to give names, to remove them and to flush a file it moves.
pub struct FileSystem {
    /// Gives the file `from` the second name `to`, failing if `to` is taken:
    /// [`fs::hard_link`].
    pub link: Naming,
    /// Gives the file `from` the name `to`, replacing a file of that name: [`fs::rename`].
    pub rename: Naming,
    /// Gives the file `from` the name `to` unless anything has that name, in one step: on
    /// Windows the rename of an open file without replacing; elsewhere it fails with
    /// [`io::ErrorKind::Unsupported`]. A write uses it where linking says the file system
    /// has no hard links.
    pub rename_free: Naming,
    /// Removes the name `path`: [`fs::remove_file`].
    pub remove: Removing,
    /// Flushes the content of the existing file `path` to the disk before
    /// [`rename_file`](crate::rename_file) or
    /// [`publish_temporary_file`](crate::publish_temporary_file) give it its name: opens it
    /// and calls [`flush_file`](crate::flush_file).
    pub sync_file: Flushing,
    /// Gives two folders each other's name in one step, for
    /// [`exchange_folders`](crate::exchange_folders); [`io::ErrorKind::Unsupported`] where
    /// the system has no such step.
    pub exchange: Naming,
}

impl Default for FileSystem {
    /// The real calls.
    fn default() -> Self {
        Self {
            link: Box::new(|from, to| fs::hard_link(from, to)),
            rename: Box::new(|from, to| fs::rename(from, to)),
            rename_free: Box::new(|from, to| REAL.rename_free(from, None, to)),
            remove: Box::new(|path| fs::remove_file(path)),
            sync_file: Box::new(|path| REAL.sync_file(path)),
            exchange: Box::new(exchange_names),
        }
    }
}

impl FileSystem {
    /// A file system without hard links: linking fails as it does on FAT. A new file gets
    /// its name by a rename that refuses a taken name where the system has one (Windows).
    pub fn without_hard_links() -> Self {
        Self {
            link: Box::new(|_, _| Err(io::ErrorKind::Unsupported.into())),
            ..Self::default()
        }
    }

    /// A file system without hard links and without a rename that refuses a taken name, as
    /// FAT under Linux: a new file claims its name with an empty file first.
    pub fn claiming_names() -> Self {
        Self {
            rename_free: Box::new(|_, _| Err(io::ErrorKind::Unsupported.into())),
            ..Self::without_hard_links()
        }
    }

    /// A file system on which the temporary files of a write cannot be removed, as while a
    /// virus scanner holds them: removing a name that ends in
    /// [`TEMPORARY_SUFFIX`](crate::TEMPORARY_SUFFIX) fails with `reason`; every other
    /// call is real.
    pub fn keeping_temporary_files(reason: &'static str) -> Self {
        Self {
            remove: Box::new(move |path| {
                let temporary = path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with(crate::TEMPORARY_SUFFIX));
                if temporary {
                    Err(io::Error::new(io::ErrorKind::PermissionDenied, reason))
                } else {
                    fs::remove_file(path)
                }
            }),
            ..Self::default()
        }
    }
}

/// The file system a test chose, as the writes of this crate use it: its calls where it
/// has them, the real ones for every other step.
///
/// The condition of a step, which file it may act on, is checked first and the call of the
/// test made after, so that the call can play another program that acts in between; the
/// real file system makes both one step where the system allows it.
pub(crate) struct Chosen<'a>(pub(crate) &'a FileSystem);

impl Disk for Chosen<'_> {
    fn create_temporary(&self, path: &Path) -> io::Result<Box<dyn Temporary + '_>> {
        REAL.create_temporary(path)
    }

    fn claim(&self, path: &Path) -> io::Result<Option<Identity>> {
        REAL.claim(path)
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        (self.0.sync_file)(path)
    }

    fn link(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        check_name(from, source)?;
        (self.0.link)(from, to)
    }

    fn rename_free(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        check_name(from, source)?;
        (self.0.rename_free)(from, to)
    }

    fn rename(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        check_name(from, source)?;
        (self.0.rename)(from, to)
    }

    fn remove(&self, path: &Path, file: Identity, keep: Option<&Path>) -> io::Result<Removal> {
        removal_checked(path, file, keep, || (self.0.remove)(path))
    }

    fn look(&self, path: &Path) -> io::Result<Found> {
        REAL.look(path)
    }

    fn is_folder(&self, path: &Path) -> bool {
        REAL.is_folder(path)
    }

    fn identity(&self, path: &Path) -> io::Result<Identity> {
        REAL.identity(path)
    }

    fn pin(&self, path: &Path, file: Identity) -> Pin {
        REAL.pin(path, file)
    }

    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        REAL.sync_folder(path)
    }
}

thread_local! {
    /// The file system the writes of this thread use, if a test chose one.
    static CURRENT: RefCell<Option<Rc<FileSystem>>> = const { RefCell::new(None) };
}

/// Runs `run` with the writes of this thread making the calls of `file_system`, and the
/// real calls again afterwards, also when `run` panics.
pub fn on_this_thread<R>(file_system: FileSystem, run: impl FnOnce() -> R) -> R {
    /// Puts back the file system that was there before.
    struct Restore(Option<Rc<FileSystem>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let before = self.0.take();
            CURRENT.with(|current| *current.borrow_mut() = before);
        }
    }
    let before = CURRENT.with(|current| current.borrow_mut().replace(Rc::new(file_system)));
    let _restore = Restore(before);
    run()
}

/// The file system a test chose for this thread, if any.
pub(crate) fn current() -> Option<Rc<FileSystem>> {
    CURRENT.with(|current| current.borrow().clone())
}
