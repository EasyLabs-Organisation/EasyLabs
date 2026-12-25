//! Temporary files a write could not remove, and removing them later.
//!
//! Every write goes through a temporary file next to its target (see
//! [`TEMPORARY_SUFFIX`]). Once the target has its name, or once the write failed, the
//! temporary name is removed. That can fail, for example while a virus scanner holds the
//! file open for longer than the retry time. Such a temporary file is never passed over in
//! silence: a finished write names it in [`Written::left_over`], a failed one in
//! [`WriteError::left_over`](crate::WriteError::left_over), each with the reason, and
//! [`remove_left_over`] removes it later.

use crate::{
    RetryLimits, TEMPORARY_SUFFIX,
    came_to::{Holds, holds},
    disk::{self, Disk, REAL, identity_of_open, nothing_has_the_name},
    file_names::shown_name,
    retry::retry,
};
use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fmt,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// A temporary file that a write could not remove.
///
/// It is the second name of the new file, when the write gave the target its name with a
/// hard link, or a copy of what was to be written, when the write failed;
/// [`remove_left_over`] removes it.
///
/// There is one exception, [`LeftOver::is_only_name`]: another program replaced the target
/// right after it got its name, and this file is the only name of what was written. It got
/// a name of its own, the temporary name and `.kept`, and [`remove_left_over`] leaves it
/// alone. Only a person decides about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOver {
    /// The full path of the temporary file.
    pub path: String,
    /// The name of the temporary file messages use: its file name, or its path inside the
    /// project when the write knew the project. Never the folders of the machine.
    pub shown: String,
    /// Why it could not be removed, as the operating system reported it.
    pub reason: String,
    /// The kind of error the operating system reported.
    pub kind: ErrorKind,
    /// The error number of the operating system, if it gave one.
    pub os_code: Option<i32>,
}

impl LeftOver {
    /// The temporary file `temporary` that could not be removed because of `error`.
    pub(crate) fn new(temporary: &Path, error: &io::Error) -> Self {
        Self {
            path: temporary.display().to_string(),
            shown: shown_name(temporary),
            reason: error.to_string(),
            kind: error.kind(),
            os_code: error.raw_os_error(),
        }
    }

    /// The file `path` that is the only name of what a write wrote. If it could not get the
    /// name [`kept_name`] and still has its temporary name, [`remove_left_over`] in this
    /// program leaves it alone all the same; another program knows nothing of it.
    pub(crate) fn only_name(path: &Path) -> Self {
        if let Some(name) = path.file_name()
            && !is_kept(name)
        {
            ONLY_NAMES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(name.to_os_string());
        }
        Self::new(path, &io::Error::other(ONLY_NAME))
    }

    /// Whether the file is the only name of what was written: another program replaced the
    /// target right after it got its name. A caller must not remove such a file; it is to
    /// be shown to the person, who can compare it with the target.
    pub fn is_only_name(&self) -> bool {
        Path::new(&self.path)
            .file_name()
            .is_some_and(|name| is_kept(name) || is_marked_only_name(name))
    }

    /// This left-over file with its messages naming it beside the target that messages name
    /// `target_shown`: in the folder of that path, for example the folder inside the
    /// project. `path` stays as it is.
    pub fn beside(mut self, target_shown: &str) -> Self {
        let name = shown_name(Path::new(&self.path));
        self.shown = match target_shown.rsplit_once('/') {
            Some((folder, _)) => format!("{folder}/{name}"),
            None => name,
        };
        self
    }
}

impl fmt::Display for LeftOver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the temporary file \"{}\" could not be removed: {}",
            self.shown, self.reason
        )
    }
}

/// The end of the name of a file that is the only name of what a write wrote, after its
/// temporary name.
const KEPT_SUFFIX: &str = ".kept";

/// Why a file stays that is the only name of what was written.
const ONLY_NAME: &str = "another program replaced the target meanwhile; this file is the only \
                         name of what was written";

/// The file names of files that are the only name of what a write of this program wrote and
/// still have their temporary name.
static ONLY_NAMES: Mutex<BTreeSet<OsString>> = Mutex::new(BTreeSet::new());

/// The name the temporary file `temporary` gets when it is the only name of what was
/// written, so that no clean-up, also not one of a later start, takes it for a left-over.
pub(crate) fn kept_name(temporary: &Path) -> PathBuf {
    let mut name = temporary
        .file_name()
        .map(OsStr::to_os_string)
        .unwrap_or_default();
    name.push(KEPT_SUFFIX);
    temporary.with_file_name(name)
}

/// Whether `name` is one [`kept_name`] gives.
fn is_kept(name: &OsStr) -> bool {
    name.as_encoded_bytes()
        .strip_suffix(KEPT_SUFFIX.as_bytes())
        .is_some_and(|temporary| temporary.ends_with(TEMPORARY_SUFFIX.as_bytes()))
}

/// Whether a write of this program marked the temporary file named `name` as the only name
/// of what it wrote.
fn is_marked_only_name(name: &OsStr) -> bool {
    ONLY_NAMES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(name)
}

/// What a finished write did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The number of bytes of the file that was written.
    pub bytes: u64,
    /// The temporary file of the write, if it could not be removed once the target had its
    /// name. The target is complete all the same; the temporary file is its second name
    /// and goes with [`remove_left_over`], unless [`LeftOver::is_only_name`] says that
    /// another program replaced the target meanwhile. Usually `None`; always `None` for a
    /// write that replaced the target (`overwrite`), which renames the temporary file.
    pub left_over: Option<LeftOver>,
}

/// What [`remove_left_over`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cleanup {
    /// The names of the temporary files that were removed.
    pub removed: Vec<String>,
    /// The names of the temporary files of writes that are still running, in this or
    /// another program, which were left alone.
    pub in_use: Vec<String>,
    /// The temporary files that could not be removed, each with the reason.
    pub failed: Vec<LeftOver>,
}

/// Why [`remove_left_over`] could not look for temporary files. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CleanupError {
    /// The target names no file, or its folder could not be read. The message names the
    /// target by its file name, never with its folders.
    #[error("looking for temporary files of \"{shown}\" failed: {detail}")]
    Folder {
        /// The full path of the target.
        path: String,
        /// The name of the target the message uses.
        shown: String,
        /// What went wrong.
        detail: String,
        /// The kind of error.
        kind: ErrorKind,
        /// The error number of the operating system, if it gave one.
        os_code: Option<i32>,
    },
}

impl CleanupError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Folder { .. } => "EL-IR-224",
        }
    }

    /// The kind of error.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Folder { kind, .. } => *kind,
        }
    }

    fn new(path: &Path, error: &io::Error) -> Self {
        Self::Folder {
            path: path.display().to_string(),
            shown: shown_name(path),
            detail: error.to_string(),
            kind: error.kind(),
            os_code: error.raw_os_error(),
        }
    }
}

/// Removes the temporary files that writes of the file `path` left behind, and says what
/// it removed and what not.
///
/// It touches only what EasyLabs itself creates there: regular files in the folder of
/// `path` whose name is exactly that of a temporary file of `path`, a dot, the file name of
/// `path`, a dot, a number, a dot, a number and [`TEMPORARY_SUFFIX`]. `path` itself, links,
/// folders, the temporary files of other targets and every other file stay. The temporary
/// file of a write that is still running is left alone and listed in
/// [`Cleanup::in_use`]: in this program always, in another one while that write still
/// holds the file open, which it does until the file is complete. In the moment after that,
/// before the file gets its final name, a write of another program can lose its temporary
/// file to this call. That write then fails and says so, and the target stays whole.
///
/// A temporary file that cannot be removed is listed with the reason in
/// [`Cleanup::failed`], and so is one this program knows to be the only name of what was
/// written ([`LeftOver::is_only_name`]); a step another program holds up is tried again for
/// the time of `retry`. Only a folder that cannot be read is an error.
pub fn remove_left_over(path: &Path, retry_limits: &RetryLimits) -> Result<Cleanup, CleanupError> {
    let Some(target) = path.file_name() else {
        let error = io::Error::new(ErrorKind::InvalidInput, "it does not name a file");
        return Err(CleanupError::new(path, &error));
    };
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let entries = fs::read_dir(folder).map_err(|error| CleanupError::new(path, &error))?;
    let mut candidates = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| CleanupError::new(path, &error))?;
        let name = entry.file_name();
        if is_temporary_of(&name, target) {
            candidates.push(name);
        }
    }
    candidates.sort();
    let mut cleanup = Cleanup::default();
    for name in candidates {
        let temporary = folder.join(&name);
        // Only a regular file: a link, also one to a file, and a folder stay.
        if !fs::symlink_metadata(&temporary).is_ok_and(|found| found.file_type().is_file()) {
            continue;
        }
        let shown = shown_name(&temporary);
        if in_flight(&name) {
            cleanup.in_use.push(shown);
            continue;
        }
        if is_marked_only_name(&name) {
            cleanup.failed.push(LeftOver::only_name(&temporary));
            continue;
        }
        // Held until the name is gone, so that a write that created the file a moment ago
        // and has not locked it yet cannot lock it now, and takes another name.
        let Some(held) = hold(&temporary) else {
            cleanup.in_use.push(shown);
            continue;
        };
        match remove(&temporary, held.as_ref(), retry_limits) {
            Ok(Removal::Removed) => cleanup.removed.push(shown),
            // Its write gave it its name or removed it in the meantime.
            Ok(Removal::Gone) => {}
            Err(error) => cleanup.failed.push(LeftOver::new(&temporary, &error)),
        }
    }
    Ok(cleanup)
}

/// The file names of the temporary files of writes that run in this program now. A file
/// name is enough: each holds the number of this process and a number no other temporary
/// file of this process has.
static IN_FLIGHT: Mutex<BTreeSet<OsString>> = Mutex::new(BTreeSet::new());

/// Marks the temporary file of a running write as in use for as long as it lives, so that
/// [`remove_left_over`] in this program leaves it alone.
pub(crate) struct InFlight(Option<OsString>);

impl InFlight {
    /// Marks `temporary` as in use.
    pub(crate) fn mark(temporary: &Path) -> Self {
        let name = temporary.file_name().map(OsStr::to_os_string);
        if let Some(name) = &name {
            IN_FLIGHT
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(name.clone());
        }
        Self(name)
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        if let Some(name) = &self.0 {
            IN_FLIGHT
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(name);
        }
    }
}

/// Whether `name` is the file name of a temporary file of a write running in this program.
fn in_flight(name: &OsStr) -> bool {
    IN_FLIGHT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(name)
}

/// Whether `candidate` is the name of a temporary file of the target named `target`:
/// `.<target>.<digits>.<digits><TEMPORARY_SUFFIX>`, with ASCII digits only.
pub fn is_temporary_of(candidate: &OsStr, target: &OsStr) -> bool {
    let candidate = candidate.as_encoded_bytes();
    let Some(rest) = candidate
        .strip_prefix(b".")
        .and_then(|rest| rest.strip_prefix(target.as_encoded_bytes()))
        .and_then(|rest| rest.strip_prefix(b"."))
        .and_then(|rest| rest.strip_suffix(TEMPORARY_SUFFIX.as_bytes()))
    else {
        return false;
    };
    let mut numbers = rest.split(|byte| *byte == b'.');
    let number = |part: Option<&[u8]>| {
        part.is_some_and(|digits| !digits.is_empty() && digits.iter().all(u8::is_ascii_digit))
    };
    number(numbers.next()) && number(numbers.next()) && numbers.next().is_none()
}

/// Locks the file at `path` for its removal, or `None` if another handle holds a lock on
/// it: the lock a running write keeps on its temporary file until the file is complete.
///
/// The returned value holds the lock while it lives. A file that cannot be opened or
/// locked for another reason, such as a file system without locks, counts as free and
/// is held by nothing; removing it then says what is wrong.
fn hold(path: &Path) -> Option<Option<File>> {
    // On NFS, Linux gives an exclusive lock only through a file open for writing.
    #[cfg(unix)]
    let opened = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .or_else(|_| File::open(path));
    #[cfg(not(unix))]
    let opened = File::open(path);
    let Ok(file) = opened else {
        return Some(None);
    };
    match file.try_lock() {
        Ok(()) => Some(Some(file)),
        Err(fs::TryLockError::WouldBlock) => None,
        Err(fs::TryLockError::Error(_)) => Some(None),
    }
}

/// What became of a temporary file [`remove_left_over`] removed.
#[derive(Debug, PartialEq, Eq)]
enum Removal {
    /// It was removed.
    Removed,
    /// It was gone already, or another file has the name by now, which stays.
    Gone,
}

/// Removes `temporary` for [`remove_left_over`], trying again while another program holds
/// it. Each try removes the name only while it is the file `held`, the one that was locked,
/// or without a lock the one that has the name now. Where the system cannot tell files
/// apart, the exact form of the name is all there is to go by.
fn remove(
    temporary: &Path,
    held: Option<&File>,
    retry_limits: &RetryLimits,
) -> io::Result<Removal> {
    let file = held.map_or_else(|| REAL.identity(temporary), identity_of_open);
    let removed = match file {
        Ok(file) => {
            let tried = retry(retry_limits, || REAL.remove(temporary, file, None));
            match tried.result {
                Err(error) if nothing_has_the_name(&error) => return Ok(Removal::Gone),
                // A removal can take effect and report an error.
                Err(_) if holds(&REAL, temporary, file) == Holds::No => {
                    return Ok(Removal::Removed);
                }
                result => result.map(|removal| removal == disk::Removal::Removed),
            }
        }
        Err(error) if nothing_has_the_name(&error) => return Ok(Removal::Gone),
        Err(_) => retry(retry_limits, || fs::remove_file(temporary))
            .result
            .map(|()| true),
    };
    match removed {
        Ok(true) => Ok(Removal::Removed),
        Ok(false) => Ok(Removal::Gone),
        Err(error) if nothing_has_the_name(&error) => Ok(Removal::Gone),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LeftOver, Removal, hold, is_kept, is_temporary_of, kept_name, remove, remove_left_over,
    };
    use crate::RetryLimits;
    use std::{
        ffi::OsStr,
        fs::{self, File, OpenOptions, TryLockError},
        path::{Path, PathBuf},
    };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_being_removed_stays_locked_until_its_name_is_gone() {
        let scratch =
            Scratch(std::env::temp_dir().join(format!("easylabs-ir-hold-{}", std::process::id())));
        fs::create_dir_all(&scratch.0).unwrap();
        let path = scratch.0.join(".a.json.1.2.tmp");
        File::create(&path).unwrap();
        // While a removal holds the file, a write that has just created it cannot lock it.
        let held = hold(&path).unwrap();
        assert!(held.is_some());
        let writer = OpenOptions::new().write(true).open(&path).unwrap();
        assert!(matches!(writer.try_lock(), Err(TryLockError::WouldBlock)));
        drop(held);
        // A file a write has locked is in use and not held.
        writer.try_lock().unwrap();
        assert!(hold(&path).is_none());
    }

    #[test]
    fn a_file_that_took_the_name_after_the_lock_is_not_removed() {
        let scratch = Scratch(
            std::env::temp_dir().join(format!("easylabs-ir-hold-theirs-{}", std::process::id())),
        );
        fs::create_dir_all(&scratch.0).unwrap();
        let path = scratch.0.join(".a.json.1.2.tmp");
        fs::write(&path, b"left").unwrap();
        let held = hold(&path).unwrap();
        assert!(held.is_some());
        // Another program puts a file of its own under the name.
        let theirs = scratch.0.join("theirs");
        fs::write(&theirs, b"theirs").unwrap();
        fs::rename(&theirs, &path).unwrap();
        let removed = remove(&path, held.as_ref(), &RetryLimits::NONE).unwrap();
        assert_eq!(removed, Removal::Gone);
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
    }

    #[test]
    fn the_only_name_of_what_was_written_is_no_temporary_file_to_clear_away() {
        let temporary = Path::new("folder").join(".recipe.json.42.7.tmp");
        let kept = kept_name(&temporary);
        assert_eq!(kept, Path::new("folder").join(".recipe.json.42.7.tmp.kept"));
        let (name, target) = (kept.file_name().unwrap(), OsStr::new("recipe.json"));
        assert!(is_kept(name) && !is_temporary_of(name, target));
        assert!(!is_kept(temporary.file_name().unwrap()));
        assert!(LeftOver::only_name(&kept).is_only_name());
        // One that could not get that name is left alone in this program all the same.
        let scratch =
            Scratch(std::env::temp_dir().join(format!("easylabs-ir-only-{}", std::process::id())));
        fs::create_dir_all(&scratch.0).unwrap();
        let path = scratch.0.join(".only.json.42.7.tmp");
        fs::write(&path, b"ours").unwrap();
        assert!(LeftOver::only_name(&path).is_only_name());
        let cleanup = remove_left_over(&scratch.0.join("only.json"), &RetryLimits::NONE).unwrap();
        assert!(cleanup.removed.is_empty(), "{cleanup:?}");
        assert!(cleanup.failed[0].is_only_name(), "{cleanup:?}");
        assert_eq!(fs::read(&path).unwrap(), b"ours");
    }

    #[test]
    fn only_the_exact_names_of_temporary_files_of_the_target_count() {
        let of = |name: &str, target: &str| is_temporary_of(OsStr::new(name), OsStr::new(target));
        for name in [".a.1.2.tmp", ".a.0.0.tmp", ".a.123456.7890123.tmp"] {
            assert!(of(name, "a"), "{name}");
        }
        assert!(of(".a.1.2.3.4.tmp", "a.1.2"));
        assert!(of(".recipe.json.42.7.tmp", "recipe.json"));
        for name in [
            "a.1.2.tmp",
            ".a.1.tmp",
            ".a.1.2.3.tmp",
            ".a..2.tmp",
            ".a.1..tmp",
            ".a.x.2.tmp",
            ".a.1.2.tmp.bak",
            ".a.1.2.TMP",
            ".a.1.2",
            ".ab.1.2.tmp",
            ".b.1.2.tmp",
            ".a.1.2tmp",
            ".a.\u{0661}.2.tmp",
            ".a.+1.2.tmp",
            ".a.-1.2.tmp",
            ".a.tmp",
            ".a.",
            "",
        ] {
            assert!(!of(name, "a"), "{name}");
        }
        // A temporary file of `a.1.2` is no temporary file of `a`, and the reverse.
        assert!(!of(".a.1.2.3.4.tmp", "a"));
        assert!(!of(".a.1.2.tmp", "a.1"));
    }
}
