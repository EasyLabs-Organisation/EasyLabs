//! The folder a package of EasyLabs was unpacked to: which files in it are ours, whether
//! another version can take their place, and what updates leave there.
//!
//! An update keeps its own files in the folder `easylabs-update` beside the programs. Every
//! other file that no list of ours names belongs to the person and is never touched.
//!
//! On a Mac the program is one folder that is replaced as a whole. What is different there stands
//! in `bundle.rs`.

use crate::{
    InstallError, Machine, PackageFile, PackageList, System, Version, bundle,
    crash_points::reached,
    lock::{LOCK_FILE, PAUSE},
    package::{UPDATE_FOLDER, key},
};
use easylabs_caps::{is_of_administrator, is_of_another_account, may_write};
use easylabs_ir::{
    OwnFile, PathError, RetryLimits, VerifiedFile, VerifyError, WriteError, WriteOptions,
    command_to_take_back, is_missing, link_verified, move_over, nothing_at, remove_own,
    resolve_in_project, verify_file, write_atomic,
};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// Where a new version is unpacked to.
pub(crate) const NEW: &str = "new";
/// Where each file of the old version has its second name.
pub(crate) const OLD: &str = "old";

/// The second name of the window on which an exchange is tried out, beside the programs.
const TRIAL_FILE: &str = "easylabs-update-trial.tmp";
/// The empty file that takes its place, in the folder of the update.
const TRIAL_CONTENT: &str = "trial.tmp";

/// The longest path below the folder of the program, those of the update included.
const MAX_PATH_BYTES: usize = 400;

/// The space an update needs: the package, what comes out of it, and some more. The size when
/// unpacked is not known before; the programs shrink to about a third in the package.
const SPACE_FACTOR: u64 = 4;
const SPACE_RESERVE: u64 = 64 << 20;

/// How many folders for changed files of one version there may be.
pub(crate) const MAX_CHANGED_FOLDERS: u32 = 99;

/// The folder EasyLabs runs from. On a Mac it is the program `EasyLabs.app` itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    folder: PathBuf,
    system: System,
}

impl Installation {
    /// The folder this program runs from; `None` on a system EasyLabs cannot replace itself
    /// on. It says nothing about whether a package was unpacked there.
    pub fn here() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        let system = System::here()?;
        if system.is_bundle() {
            return Some(Self::new(&bundle::around(&program)?, system));
        }
        Some(Self::new(program.parent()?, system))
    }

    /// The folder `folder` with the programs of `system`.
    pub fn new(folder: &Path, system: System) -> Self {
        Self {
            folder: folder.to_path_buf(),
            system,
        }
    }

    /// The folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The system its programs are for.
    pub fn system(&self) -> &System {
        &self.system
    }

    /// The program with the window.
    pub fn window(&self) -> PathBuf {
        self.folder.join(self.system.window())
    }

    /// The command line.
    pub fn command_line(&self) -> PathBuf {
        self.folder.join(self.system.command_line())
    }

    /// The list of its files; `None` if no package was unpacked there.
    ///
    /// # Errors
    ///
    /// Those of [`PackageList::of_folder`].
    pub fn list(&self) -> Result<Option<PackageList>, InstallError> {
        PackageList::at(&self.list_place())
    }

    /// Where that list lies.
    pub(crate) fn list_place(&self) -> PathBuf {
        self.folder.join(self.system.list_file())
    }

    /// The list of its files, which has to be there and for its system.
    pub(crate) fn ours(&self) -> Result<PackageList, InstallError> {
        self.list()?
            .filter(|list| list.system() == self.system.name())
            .ok_or(InstallError::SelfBuilt)
    }

    /// The folder the update keeps its own files in.
    pub(crate) fn own_folder(&self) -> PathBuf {
        if self.system.is_bundle() {
            bundle::beside(&self.folder)
        } else {
            self.folder.join(UPDATE_FOLDER)
        }
    }

    /// The file or folder `name` of the update.
    pub(crate) fn own_file(&self, name: &str) -> PathBuf {
        self.own_folder().join(name)
    }

    /// The folder of the update as an error names it, without the folders of the person.
    pub(crate) fn own_name(&self) -> String {
        let folder = self.own_folder();
        let name = folder.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    /// Why the folder of the update cannot be used, after the system said `error`. Where the person
    /// may write to the folder of the program itself and that one belongs to the administrator,
    /// moving EasyLabs elsewhere would not help, but one command does.
    pub(crate) fn kept_out_by(&self, error: io::Error) -> InstallError {
        let is_refused = error.kind() == ErrorKind::PermissionDenied;
        if !is_refused || may_write(&self.folder).is_err() {
            return InstallError::not_writable(error);
        }
        let own = self.own_folder();
        let is_shared = [own.clone(), self.own_file(LOCK_FILE)]
            .iter()
            .any(|place| is_of_another_account(place) && !is_of_administrator(place));
        let command = command_to_take_back(&own, &[LOCK_FILE], &|name| std::env::var_os(name));
        self.owned_by_others(error, is_shared, command)
    }

    /// [`Installation::kept_out_by`], once it is known whether somebody else shares this EasyLabs,
    /// and with the `command` that would give the folder to this account. Nobody is told to take it
    /// away from the other one.
    fn owned_by_others(
        &self,
        error: io::Error,
        is_shared: bool,
        command: Option<String>,
    ) -> InstallError {
        let folder = self.own_name();
        if is_shared {
            let why = format!("the folder \"{folder}\" belongs to another account: {error}");
            return InstallError::not_writable(why);
        }
        match command {
            Some(command) => InstallError::OtherAccount { folder, command },
            None => InstallError::not_writable(error),
        }
    }

    /// The package of a new version while it is loaded and opened.
    pub(crate) fn package_file(&self) -> PathBuf {
        self.own_file(&format!("package.{}", self.system.package().ending()))
    }

    /// The folder a new version is unpacked to.
    pub(crate) fn new_folder(&self) -> PathBuf {
        if self.system.is_bundle() {
            self.other()
        } else {
            self.own_file(NEW)
        }
    }

    /// Makes the folder of the update if there is none. A link is not followed.
    pub(crate) fn make_own_folder(&self) -> io::Result<()> {
        if self.system.is_bundle() {
            return self.make_folder_beside();
        }
        let folder = resolve_in_project(&self.folder, UPDATE_FOLDER, MAX_PATH_BYTES)
            .map_err(io::Error::other)?;
        match fs::create_dir(&folder) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
            _ => Ok(()),
        }
    }

    /// The place of the file `path` of a version. Nothing on the way to it is a link.
    pub(crate) fn place(&self, path: &str) -> Result<PathBuf, InstallError> {
        resolve_in_project(&self.folder, path, MAX_PATH_BYTES).map_err(|error| match error {
            PathError::Link { path } => InstallError::InTheWay { path },
            error => InstallError::disk(error),
        })
    }

    /// The place of the file `path` of a version in the folder `part` of the update.
    pub(crate) fn second_place(&self, part: &str, path: &str) -> Result<PathBuf, InstallError> {
        self.place(&format!("{UPDATE_FOLDER}/{part}/{path}"))
    }

    /// Whether another version with a package of `package_bytes` bytes can take the place of
    /// `current` here. What Windows and the drive have to be able to do for that is tried out
    /// on a second name of the window; its first name stays as it is.
    pub(crate) fn check(
        &self,
        current: &Version,
        package_bytes: u64,
        machine: &dyn Machine,
    ) -> Result<(), InstallError> {
        let list = self.ours()?;
        if list.version() != current {
            return Err(InstallError::Mixed {
                version: list.version().clone(),
            });
        }
        if self.system.is_bundle() {
            self.close_left_image(machine);
            self.try_out_beside()?;
            return self.has_space(package_bytes, bundle::SPACE_FACTOR, machine);
        }
        // Elsewhere only the rights to the folder count.
        if cfg!(windows) {
            self.nothing_is_read_only(&list)?;
        }
        let tried = self.try_out();
        let cleared = remove(&self.place(TRIAL_FILE)?);
        tried?;
        cleared.map_err(InstallError::not_writable)?;
        self.has_space(package_bytes, SPACE_FACTOR, machine)
    }

    /// Whether `factor` times the bytes of the package `package_bytes` are free, and some more.
    fn has_space(
        &self,
        package_bytes: u64,
        factor: u64,
        machine: &dyn Machine,
    ) -> Result<(), InstallError> {
        let needed = package_bytes
            .saturating_mul(factor)
            .saturating_add(SPACE_RESERVE);
        let free = machine
            .free_bytes(&self.folder)
            .map_err(InstallError::disk)?;
        if free < needed {
            return Err(InstallError::NoSpace {
                needed_mib: needed.div_ceil(1 << 20),
                free_mib: free >> 20,
            });
        }
        Ok(())
    }

    /// Whether no file of `list` is marked as read-only. The mark belongs to the file: Windows
    /// neither replaces nor removes any of its names then, also not the one it is tried out on.
    fn nothing_is_read_only(&self, list: &PackageList) -> Result<(), InstallError> {
        for file in list.files() {
            let found = fs::symlink_metadata(self.place(&file.path)?);
            if found.is_ok_and(|found| found.permissions().readonly()) {
                return Err(InstallError::held(&file.path, "it is marked as read-only"));
            }
        }
        Ok(())
    }

    /// Gives the window a second name beside its first one and puts an empty file in the
    /// place of that second name, as an exchange does with the first one.
    fn try_out(&self) -> Result<(), InstallError> {
        let trial = self.place(TRIAL_FILE)?;
        remove(&trial).map_err(InstallError::not_writable)?;
        let window = as_it_is(&self.place(self.system.window())?).map_err(InstallError::disk)?;
        reached("trying out a second name");
        link_verified(&window, &trial).map_err(|error| match error {
            WriteError::Io {
                kind: ErrorKind::PermissionDenied,
                ..
            } => InstallError::not_writable(error),
            error => InstallError::drive_cannot(error),
        })?;
        // Open as it is, the file could not lose a name.
        drop(window);
        let empty = self.own_file(TRIAL_CONTENT);
        write_atomic(&empty, b"", WriteOptions { overwrite: true })
            .map_err(InstallError::not_writable)?;
        reached("trying out an exchange");
        let replaced = move_over(&empty, &trial, &RetryLimits::default());
        replaced.map_err(|error| {
            let _ = remove(&empty);
            InstallError::drive_cannot(error)
        })
    }

    /// Whether the files of `list` can take their places: what is there is a file of `ours`, a
    /// folder on the way, the very same as in `list`, or nothing.
    pub(crate) fn nothing_in_the_way(
        &self,
        ours: &PackageList,
        list: &PackageList,
    ) -> Result<(), InstallError> {
        let in_the_way = |path: &str| {
            Err(InstallError::InTheWay {
                path: path.to_owned(),
            })
        };
        let mut keys = BTreeSet::new();
        for file in ours.files() {
            let place = self.place(&file.path)?;
            if fs::symlink_metadata(&place).is_ok_and(|found| !found.is_file()) {
                return in_the_way(&file.path);
            }
            keys.insert(key(&file.path));
        }
        for file in list.files() {
            let place = self.place(&file.path)?;
            for part in folders_of(&file.path).chain([file.path.as_str()]) {
                if keys.contains(&key(part)) {
                    continue;
                }
                // Below what is not there is nothing either.
                let Ok(found) = fs::symlink_metadata(self.folder.join(part)) else {
                    break;
                };
                let is_fine = if part == file.path {
                    holds(&place, file).unwrap_or(false)
                } else {
                    found.is_dir()
                };
                if !is_fine {
                    return in_the_way(part);
                }
            }
        }
        Ok(())
    }

    /// Removes everything an update has left: the old version once the new one counts, or a
    /// new one that never did. A file of the old version the person had changed is theirs and
    /// goes to a folder of its own beside the program. The file of a program that is just
    /// ending cannot go yet: it is given `patience`.
    ///
    /// Only for who holds the lock alone, and never while an exchange is not over.
    ///
    /// # Errors
    ///
    /// The last thing that could not go. A later start tries again.
    pub(crate) fn tidy(&self, patience: Duration) -> Result<(), InstallError> {
        let started = Instant::now();
        loop {
            match self.tidy_once() {
                Err(_) if started.elapsed() < patience => thread::sleep(PAUSE),
                done => return done,
            }
        }
    }

    fn tidy_once(&self) -> Result<(), InstallError> {
        if self.system.is_bundle() {
            return self.tidy_beside();
        }
        self.keep_changed_files()?;
        clear(&self.place(UPDATE_FOLDER)?).map_err(InstallError::disk)?;
        reached("tidying up");
        remove(&self.place(TRIAL_FILE)?).map_err(InstallError::disk)
    }

    /// Sets the files of the old version aside that were changed since it was unpacked.
    fn keep_changed_files(&self) -> Result<(), InstallError> {
        let before = PackageList::of_folder(&self.own_file(OLD));
        let (Ok(Some(before)), Ok(Some(now))) = (before, self.list()) else {
            return Ok(());
        };
        // The same version: the files were never exchanged, or are back.
        if before.version() == now.version() {
            return Ok(());
        }
        for file in before.files() {
            let kept = self.second_place(OLD, &file.path)?;
            let there = is_missing(&kept) || same_file(&kept, &self.place(&file.path)?);
            if !there && !holds(&kept, file).map_err(InstallError::disk)? {
                self.set_aside(&kept, &file.path, &before.version().to_string())?;
            }
        }
        Ok(())
    }

    /// Gives the file `from`, which the person changed and which was `path` in the version
    /// `version`, a name in the folder `changed-<version>` beside the program, so that it stays
    /// when `from` goes. Nothing is replaced there: what has the name already stays, and the
    /// folder gets a number.
    pub(crate) fn set_aside(
        &self,
        from: &Path,
        path: &str,
        version: &str,
    ) -> Result<(), InstallError> {
        for number in 1..=MAX_CHANGED_FOLDERS {
            let folder = match number {
                1 => format!("changed-{version}"),
                _ => format!("changed-{version}-{number}"),
            };
            let place = self.place(&format!("{folder}/{path}"))?;
            if same_file(from, &place) {
                return Ok(());
            }
            if is_missing(&place) {
                make_folder_of(&place).map_err(InstallError::disk)?;
                let changed = as_it_is(from).map_err(InstallError::disk)?;
                reached("setting a changed file aside");
                return link_verified(&changed, &place).map_err(InstallError::disk);
            }
        }
        Err(InstallError::disk(
            "there are too many folders of changed files",
        ))
    }
}

/// Removes what is in `own`, the folder of the update, all but the lock file.
pub(crate) fn clear(own: &Path) -> io::Result<()> {
    for entry in fs::read_dir(own)? {
        let entry = entry?;
        if entry.file_name() == LOCK_FILE {
            continue;
        }
        reached("tidying up");
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            remove(&entry.path())?;
        }
    }
    Ok(())
}

/// The folders on the way to the file `path`, written with `/`, the outer ones first.
pub(crate) fn folders_of(path: &str) -> impl DoubleEndedIterator<Item = &str> {
    path.match_indices('/').map(move |(end, _)| &path[..end])
}

/// Makes the folder the file `path` lies in.
pub(crate) fn make_folder_of(path: &Path) -> io::Result<()> {
    path.parent().map_or(Ok(()), fs::create_dir_all)
}

/// Opens the file `path` as what it is now, with its size and its checksum, so that nobody can
/// change it while it is open (see [`verify_file`]).
pub(crate) fn as_it_is(path: &Path) -> Result<VerifiedFile, VerifyError> {
    // Read once to learn the checksum. No file has the one that is nothing but zeros.
    match verify_file(path, &"0".repeat(64), None, u64::MAX) {
        Err(VerifyError::ChecksumMismatch { found, .. }) => {
            verify_file(path, &found, None, u64::MAX)
        }
        other => other,
    }
}

/// Whether the file `path` is there and holds what `file` says.
///
/// # Errors
///
/// It is a file, and cannot be read right now: nobody can say what it holds.
pub(crate) fn holds(path: &Path, file: &PackageFile) -> Result<bool, VerifyError> {
    match verify_file(path, &file.sha256, Some(file.bytes), file.bytes) {
        Ok(_) => Ok(true),
        Err(error @ VerifyError::Io { .. }) if path.is_file() => Err(error),
        Err(_) => Ok(false),
    }
}

/// Whether both are names of one file.
pub(crate) fn same_file(one: &Path, other: &Path) -> bool {
    match (OwnFile::of_name(one), OwnFile::of_name(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => false,
    }
}

/// Removes the file `path` if it is there.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match OwnFile::of_name(path) {
        Ok(own) => remove_own(path, own, &RetryLimits::default()).map(|_| ()),
        Err(error) if nothing_at(path, &error) => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::folders_of;
    use crate::{Installation, System};
    use std::{
        io::{self, ErrorKind},
        path::Path,
    };

    /// Two people may share one EasyLabs, and the folder of the update belongs to whoever began
    /// first. The command is only for what `sudo` left to the administrator.
    #[test]
    fn nobody_is_told_to_take_the_folder_of_the_update_from_somebody_else() {
        let installation = Installation::new(Path::new("EasyLabs"), System::LINUX);
        let said = |is_shared| {
            let error = io::Error::from(ErrorKind::PermissionDenied);
            installation.owned_by_others(error, is_shared, Some("sudo".to_owned()))
        };
        let of_the_administrator = said(false);
        assert_eq!(of_the_administrator.code(), "EL-UPDATE-057");
        let of_somebody_else = said(true);
        assert_eq!(of_somebody_else.code(), "EL-UPDATE-051");
        let text = of_somebody_else.to_string();
        let why = "the folder \"easylabs-update\" belongs to another account: ";
        assert!(text.contains(why) && !text.contains("sudo"), "{text}");
    }

    #[test]
    fn the_folders_of_a_path_come_from_the_outside_in() {
        let of = |path| folders_of(path).collect::<Vec<_>>();
        assert_eq!(of("a/b/c.txt"), ["a", "a/b"]);
        assert!(of("c.txt").is_empty());
        assert_eq!(folders_of("a/b/c.txt").next_back(), Some("a/b"));
    }
}
