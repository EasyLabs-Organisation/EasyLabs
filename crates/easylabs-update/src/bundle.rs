//! The program of a Mac: one folder, `EasyLabs.app`, with one signature over everything in it.
//!
//! Such a signature is whole or broken. With files of two versions in that folder macOS would call
//! the program damaged, so a new version takes the place of the old one as a whole, in one step of
//! the system ([`exchange_folders`]): whoever looks finds one of the two, never a mixture and never
//! nothing. What surrounds that step is the same as on the other systems (`swap.rs`): the journal is
//! there before it, the new version counts once its window is open, and otherwise the two exchange
//! their places once more.
//!
//! macOS can let a program change itself and keep it from changing another one, and each version is
//! another program to it. So the old one takes itself away once the new one counts
//! ([`Installation::remove_itself`]), and a new one that cannot bring the old one back goes on if it is
//! whole ([`Installation::goes_on_whole`]).
//!
//! Nothing may be written into the program either, or its signature would not fit any more. The
//! update keeps its own files in a hidden folder beside it, which is there only while it is needed.
//!
//! Nor is there room for a lock file (`lock.rs`). Each program locks the list of its own files
//! instead, which everybody can read who can start it. In an exchange these locks go along with
//! their programs. So whoever exchanges the two holds the locks of both
//! ([`Installation::hold_other`]), and whoever gets a lock looks whether it still is that of the
//! program in this place.

use crate::{
    InstallError, Installation, Machine, PackageList, System,
    crash_points::reached,
    folder::{MAX_CHANGED_FOLDERS, NEW, clear, holds},
    package::place_of,
    swap::Settled,
};
use easylabs_caps::may_write;
use easylabs_ir::{
    HeldLock, RetryLimits, WriteError, exchange_folders, is_missing, nothing_at, rename_folder,
};
use std::{
    cmp::Ordering,
    ffi::{OsStr, OsString},
    fs::{self, File, FileType, TryLockError},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// The name of the program in its disk image, and in the folder of the update. The one a person has
/// may be called whatever they like.
pub(crate) const PROGRAM: &str = "EasyLabs.app";

/// Where the programs lie in it.
const PROGRAMS: &str = "Contents/MacOS";

/// The folder in the path of a program macOS runs from a place of its own ("App Translocation"):
/// one that came from the internet and that nobody has moved since.
const MOVED_BY_THE_SYSTEM: &str = "AppTranslocation";

/// Two empty folders in the folder of the update, on which an exchange is tried out.
const TRIAL: [&str; 2] = ["trial-one", "trial-two"];

/// The space an update needs, counted in packages: the package itself and what comes out of it. A
/// program shrinks to about a fifth in a disk image.
pub(crate) const SPACE_FACTOR: u64 = 7;

/// The most files and folders a program is looked through for. One of ours has far fewer.
const MAX_ENTRIES: usize = 10_000;

/// The program that `program`, one of the programs in it, belongs to; for a program that belongs to
/// none the folder it lies in. A link that leads to it is followed: that is how a person calls the
/// command line from everywhere.
pub(crate) fn around(program: &Path) -> Option<PathBuf> {
    let program = fs::canonicalize(program).ok()?;
    let folder = program.parent()?;
    let around = if folder.ends_with(PROGRAMS) {
        folder.ancestors().nth(2)?
    } else {
        folder
    };
    Some(around.to_path_buf())
}

/// The folder of the update for the program `app`, beside it. The dot hides it.
pub(crate) fn beside(app: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(app.file_name().unwrap_or(OsStr::new(PROGRAM)));
    name.push("-update");
    app.with_file_name(name)
}

/// Everything in the folder `root` and in the folders below it, by its path from there, written
/// with `/`. No link is followed. `None` if there is more than `most` of it.
fn everything_in(root: &Path, most: usize) -> io::Result<Option<Vec<(String, FileType)>>> {
    let mut found = Vec::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(place_of(root, &folder))? {
            let entry = entry?;
            if found.len() == most {
                return Ok(None);
            }
            let path = format!("{folder}{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(format!("{path}/"));
            }
            found.push((path, kind));
        }
    }
    Ok(Some(found))
}

/// Everything in the program `app` as [`everything_in`] says it.
///
/// # Errors
///
/// [`InstallError::Damaged`] for a folder that holds far more than any program of ours, and
/// [`InstallError::Disk`].
pub(crate) fn parts_of(app: &Path) -> Result<Vec<(String, FileType)>, InstallError> {
    everything_in(app, MAX_ENTRIES)
        .map_err(InstallError::disk)?
        .ok_or_else(|| InstallError::damaged("it holds too many files"))
}

/// Whether the file `path` is a note the system leaves in a folder somebody looks into.
fn is_note_of_the_system(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name == ".DS_Store" || name.starts_with("._")
}

/// Whether the person changed a file of the program `app` with the files `list`, or put something of
/// their own into it. What is missing is nothing that could be kept.
fn was_changed(app: &Path, list: &PackageList, system: &System) -> Result<bool, InstallError> {
    let Some(parts) = everything_in(app, MAX_ENTRIES).map_err(InstallError::disk)? else {
        return Ok(true);
    };
    for (path, kind) in parts {
        if kind.is_dir() || system.is_sealed(&path) || is_note_of_the_system(&path) {
            continue;
        }
        let as_it_was = match list.file(&path) {
            Some(file) if kind.is_file() => {
                holds(&place_of(app, &path), file).map_err(InstallError::disk)?
            }
            _ => false,
        };
        if !as_it_was {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Why two programs did not take each other's place.
fn not_exchanged(error: WriteError) -> InstallError {
    match error {
        // The rights to both folders were looked at before. What is left is that macOS keeps a
        // program from being changed by another one.
        WriteError::Io {
            kind: ErrorKind::PermissionDenied,
            ..
        } => InstallError::not_allowed(error),
        WriteError::Io {
            kind: ErrorKind::Unsupported,
            ..
        } => InstallError::drive_cannot(error),
        error => InstallError::held(PROGRAM, error),
    }
}

/// Why something an earlier update left did not go. The folder it lies in is our own: what may not go
/// is a program macOS keeps from being changed by this one.
fn not_removed(error: io::Error) -> InstallError {
    if error.kind() == ErrorKind::PermissionDenied {
        InstallError::not_allowed(error)
    } else {
        InstallError::disk(error)
    }
}

impl Installation {
    /// The other program while there are two of them: the new version before the exchange, and the
    /// old one after it.
    pub(crate) fn other(&self) -> PathBuf {
        self.own_file(NEW).join(PROGRAM)
    }

    /// The list of the files of the other program; `None` if there is none.
    fn other_list(&self) -> Result<Option<PackageList>, InstallError> {
        PackageList::at(&self.other().join(self.system().list_file()))
    }

    /// Makes the folder of the update if there is none. A link that has its name is not followed.
    pub(crate) fn make_folder_beside(&self) -> io::Result<()> {
        let folder = self.own_folder();
        let made = fs::create_dir(&folder);
        if made.is_err() && fs::symlink_metadata(&folder).is_ok_and(|found| found.is_dir()) {
            return Ok(());
        }
        made
    }

    /// Why this account cannot put another program in the place of this one; `None` if it can.
    /// Nothing is written to find out.
    pub(crate) fn hindrance_beside(&self) -> Option<InstallError> {
        let app = self.folder();
        let mut parts = app.components();
        if parts.any(|part| part.as_os_str() == MOVED_BY_THE_SYSTEM) {
            return Some(InstallError::NotInPlace);
        }
        // Its name stands in the folder around it, and a folder that goes to another place is
        // written to itself: it knows where it lies.
        let folders = [app.parent()?, app];
        folders
            .into_iter()
            .find_map(|folder| match may_write(folder) {
                Ok(()) => None,
                // An open disk image, or the place macOS runs it from.
                Err(error) if error.kind() == ErrorKind::ReadOnlyFilesystem => {
                    Some(InstallError::NotInPlace)
                }
                Err(error) => Some(InstallError::not_writable(error)),
            })
    }

    /// Whether two programs can take each other's place here: two empty folders do it first. Nothing
    /// of that stays.
    pub(crate) fn try_out_beside(&self) -> Result<(), InstallError> {
        if let Some(why) = self.hindrance_beside() {
            return Err(why);
        }
        reached("making the folder of the update");
        self.make_folder_beside()
            .map_err(InstallError::not_writable)?;
        let [one, two] = TRIAL.map(|name| self.own_file(name));
        let tried = self.try_out_on(&one, &two);
        // The last one goes only if nothing else is in it.
        for folder in [one, two, self.own_folder()] {
            let _ = fs::remove_dir(folder);
        }
        tried
    }

    /// Makes the folders `one` and `two`, and lets them take each other's place.
    fn try_out_on(&self, one: &Path, two: &Path) -> Result<(), InstallError> {
        for folder in [one, two] {
            match fs::create_dir(folder) {
                Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                    return Err(InstallError::not_writable(error));
                }
                _ => {}
            }
        }
        reached("trying out an exchange");
        exchange_folders(one, two, &RetryLimits::default()).map_err(InstallError::drive_cannot)
    }

    /// Locks the list of the other program alone, if there are two of them. Once the two have
    /// exchanged their places, its lock is the one of this place: left open, it would let somebody
    /// begin while nobody has decided yet which version counts.
    ///
    /// # Errors
    ///
    /// [`InstallError::InUse`] while a program that was started from there still holds it.
    pub(crate) fn hold_other(&self) -> Result<Option<HeldLock>, InstallError> {
        if !self.system().is_bundle() {
            return Ok(None);
        }
        let place = self.other().join(self.system().list_file());
        let list = match File::open(&place) {
            Ok(list) => list,
            Err(error) if nothing_at(&place, &error) => return Ok(None),
            Err(error) => return Err(InstallError::disk(error)),
        };
        match list.try_lock() {
            Ok(()) => Ok(Some(HeldLock::of(list))),
            Err(TryLockError::WouldBlock) => Err(InstallError::InUse),
            Err(TryLockError::Error(error)) => Err(InstallError::drive_cannot(error)),
        }
    }

    /// Puts the program of `list`, which lies ready beside this one, in its place, and looks at it
    /// there. Only for who holds the locks of both alone.
    ///
    /// # Errors
    ///
    /// Says what kept it from that. [`Installation::settle`] then puts the old one back, if it is
    /// not there any more.
    pub(crate) fn exchange_programs(
        &self,
        list: &PackageList,
        machine: &dyn Machine,
    ) -> Result<(), InstallError> {
        let ours = self.ours()?;
        let other = self.other();
        // Checked when it came out of its image; this looks whether anybody changed it since.
        for file in list.files() {
            file.open_at(&place_of(&other, &file.path))?;
        }
        machine.check_seal(&other).map_err(InstallError::damaged)?;
        self.note_exchange(&ours, list)?;
        reached("exchanging the programs");
        exchange_folders(self.folder(), &other, &RetryLimits::default()).map_err(not_exchanged)?;
        // It takes its place by its name, and that could be the name of another one by then.
        for file in list.files() {
            file.open_at(&self.place(&file.path)?)?;
        }
        machine
            .check_seal(self.folder())
            .map_err(|why| InstallError::held(PROGRAM, why))
    }

    /// Puts the program of the version `from` back in its place, if it is not there. It looks first
    /// whether it is whole, and touches nothing if not.
    ///
    /// # Errors
    ///
    /// [`InstallError::NotUndone`].
    pub(crate) fn exchange_programs_back(&self, from: &str) -> Result<Settled, InstallError> {
        let not_undone = |why: String| InstallError::not_undone(PROGRAM, why);
        let is_from = |list: &PackageList| list.version().to_string() == from;
        let here = match self.list() {
            // Nobody decides as long as it cannot be read.
            Err(error @ InstallError::Disk { .. }) => return Err(not_undone(error.to_string())),
            list => list.ok().flatten(),
        };
        if here.as_ref().is_some_and(is_from) {
            return Ok(Settled::PutBack);
        }
        let old = match self.other_list() {
            Err(error @ InstallError::Disk { .. }) => return Err(not_undone(error.to_string())),
            list => list.ok().flatten().filter(is_from),
        };
        let is_lost = old.is_none_or(|old| !self.is_all_there(&old));
        if is_lost {
            // For good. A whole version is the way out then, whichever it is.
            if here.is_some_and(|list| self.is_whole(&list)) {
                return Ok(Settled::Kept);
            }
            return Err(not_undone("the version from before is gone".to_owned()));
        }
        reached("exchanging the programs back");
        exchange_folders(self.folder(), &self.other(), &RetryLimits::default())
            .map_err(|error| not_undone(error.to_string()))?;
        Ok(Settled::PutBack)
    }

    /// Whether the other program has every file of `list`, whatever the person wrote into them.
    fn is_all_there(&self, list: &PackageList) -> bool {
        let other = self.other();
        let listed = list.files().iter().map(|file| file.path.as_str());
        let mut paths = listed.chain(self.system().sealed().iter().copied());
        paths.all(|path| {
            fs::symlink_metadata(place_of(&other, path)).is_ok_and(|found| found.is_file())
        })
    }

    /// Removes the version from before, for the program of that version itself, once the new one counts.
    /// The new one would do it at its start, too, but macOS may not let it, and then what stays is in
    /// the way of every later update. The folder of the update itself stays for the new one, which may
    /// just be writing there that its window is open. Only for who holds the locks of both alone.
    pub(crate) fn remove_itself(&self) {
        if self.system().is_bundle() && self.keep_changed_program().is_ok() {
            reached("removing the version from before");
            // What does not go now goes at a later start.
            let _ = fs::remove_dir_all(self.own_file(NEW));
        }
    }

    /// Removes the folder of the update with everything in it. An old version the person had changed
    /// goes beside the program first.
    pub(crate) fn tidy_beside(&self) -> Result<(), InstallError> {
        let own = self.own_folder();
        match fs::symlink_metadata(&own) {
            Err(error) if nothing_at(&own, &error) => return Ok(()),
            // Somebody else has that name.
            Ok(found) if !found.is_dir() => return Ok(()),
            _ => {}
        }
        self.keep_changed_program()?;
        clear(&own).map_err(not_removed)?;
        reached("tidying up");
        fs::remove_dir(&own).map_err(InstallError::disk)
    }

    /// Puts the version from before aside, whole as it is, if the person had changed a file in it or
    /// put one of their own there. Which one that was the person knows.
    fn keep_changed_program(&self) -> Result<(), InstallError> {
        let (Ok(Some(before)), Ok(Some(now))) = (self.other_list(), self.list()) else {
            return Ok(());
        };
        // A newer one was got ready here and never counted, so nobody had it to change it.
        if before.version().precedence(now.version()) != Ordering::Less
            || !was_changed(&self.other(), &before, self.system())?
        {
            return Ok(());
        }
        for number in 1..=MAX_CHANGED_FOLDERS {
            let name = match number {
                1 => format!("EasyLabs-changed-{}", before.version()),
                _ => format!("EasyLabs-changed-{}-{number}", before.version()),
            };
            let place = self.folder().with_file_name(name);
            if is_missing(&place) {
                reached("setting a changed program aside");
                return rename_folder(&self.other(), &place, &RetryLimits::default())
                    .map_err(InstallError::disk);
            }
        }
        Err(InstallError::disk(
            "there are too many folders of changed programs",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{around, beside, everything_in, is_note_of_the_system, place_of};
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("easylabs-bundle-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            // The folder for temporary files of a Mac is reached through a link.
            Self(fs::canonicalize(folder).unwrap())
        }

        fn write(&self, path: &str) -> PathBuf {
            let file = place_of(&self.0, path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, path).unwrap();
            file
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_program_belongs_to_the_folder_with_everything_in_it() {
        let scratch = Scratch::new("around");
        let program = scratch.write("My EasyLabs.app/Contents/MacOS/easylabs");
        assert_eq!(around(&program), Some(scratch.0.join("My EasyLabs.app")));
        // One that somebody built lies in a folder like any other.
        let built = scratch.write("target/release/easylabs");
        assert_eq!(around(&built), Some(place_of(&scratch.0, "target/release")));
        assert_eq!(around(&scratch.0.join("missing")), None);
        // A person calls the command line from everywhere by a link that leads there.
        #[cfg(unix)]
        {
            let link = scratch.0.join("easylabs");
            std::os::unix::fs::symlink(&program, &link).unwrap();
            assert_eq!(around(&link), Some(scratch.0.join("My EasyLabs.app")));
        }
    }

    #[test]
    fn the_folder_of_the_update_lies_hidden_beside_the_program() {
        assert_eq!(
            beside(Path::new("/Applications/EasyLabs.app")),
            Path::new("/Applications/.EasyLabs.app-update")
        );
        assert_eq!(
            beside(Path::new("/Applications/é/My EasyLabs.app")),
            Path::new("/Applications/é/.My EasyLabs.app-update")
        );
    }

    #[test]
    fn everything_in_a_folder_is_found_up_to_a_bound() {
        let scratch = Scratch::new("everything");
        for path in ["one", "a/two", "a/b/three", "a/.DS_Store"] {
            scratch.write(path);
        }
        let mut found: Vec<String> = everything_in(&scratch.0, 6)
            .unwrap()
            .expect("six")
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        found.sort();
        assert_eq!(
            found,
            ["a", "a/.DS_Store", "a/b", "a/b/three", "a/two", "one"]
        );
        assert!(everything_in(&scratch.0, 5).unwrap().is_none());
        assert!(everything_in(&scratch.0.join("missing"), 5).is_err());
        let notes: Vec<&String> = found
            .iter()
            .filter(|path| is_note_of_the_system(path))
            .collect();
        assert_eq!(notes, ["a/.DS_Store"]);
        assert!(is_note_of_the_system("Contents/._Info.plist"));
        assert!(!is_note_of_the_system("Contents/notes.DS_Store"));
    }
}
