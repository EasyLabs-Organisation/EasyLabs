//! The exchange of one version for another, file by file, and the way back.
//!
//! Every file of the old version that goes or is replaced first gets a second name in the
//! folder `old`; only then its first name is moved onto the file of the new version, in one
//! step. That works for the file of a program that runs, too, and the name is never missing.
//! What is to happen stands in a journal before the first file goes, and three small facts on
//! the disk, each of them made in one step, say which version counts:
//!
//! 1. **The journal is there: the old one counts.** Whoever holds the lock alone next puts every
//!    file back ([`Installation::settle`]): the old program itself if something fails, or
//!    whatever program of EasyLabs is started next after a power cut.
//! 2. **The new window has said that it is open: the new one counts.** Then the journal goes.
//! 3. **The journal has its second name: it goes back,** whatever a new window may still say.
//!    A new name takes no space, so that also a full disk is no obstacle.
//!
//! Any step can be the last one before the power goes. Each of them can be made again.
//!
//! On a Mac the two versions exchange their places as a whole (`bundle.rs`). The three facts are the
//! same there; the journal names no files then.

use crate::{
    InstallError, PackageFile, PackageList,
    crash_points::reached,
    folder::{
        Installation, NEW, OLD, as_it_is, folders_of, holds, make_folder_of, remove, same_file,
    },
    lock::PAUSE,
};
use easylabs_ir::{
    ReadError, RetryLimits, VerifyError, WriteError, WriteOptions, is_missing, link_verified,
    move_over, read_bounded, rename_file, verify_file, write_atomic,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// The journal of an exchange that is not over.
const JOURNAL: &str = "journal.json";
/// The same journal once it goes back.
const BACK: &str = "back.json";
/// The file by which the new window says that it is open. It holds nothing.
const OPENED: &str = "opened";
/// The third name of an old file on its way back, so that it keeps its second one.
const RETURNING: &str = "returning.tmp";

/// The form of the journal. Every later version has to read this one: when the power goes in
/// the middle of an exchange, it may be the new version that finds the journal of the old one.
const JOURNAL_FORM: u32 = 1;

/// The largest journal. Two packages with the most files a package may have stay below it.
const MAX_JOURNAL_BYTES: u64 = 4 << 20;

/// The longest time the way back is tried again while somebody holds a file.
const WAY_BACK: Duration = Duration::from_secs(20);

/// What an exchange does.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    schema_version: u32,
    /// The version that was there.
    from: String,
    /// The version that takes its place.
    to: String,
    /// The files that go or are replaced, as they were. Each has a second name in `old`.
    old: Vec<PackageFile>,
    /// The files that take their places, in this order. They come from `new`.
    new: Vec<PackageFile>,
    /// The folders that are made for them, the outer ones first.
    folders: Vec<String>,
}

impl Journal {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let journal: Self = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        if journal.schema_version == JOURNAL_FORM {
            Ok(journal)
        } else {
            Err("it is written in a form this version does not know".to_owned())
        }
    }

    /// The files of the old version the new one does not have.
    fn gone(&self) -> impl Iterator<Item = &PackageFile> {
        let is_gone = move |file: &&PackageFile| !has(&self.new, &file.path);
        self.old.iter().filter(is_gone)
    }

    /// The files of the new version the old one did not have, the last one first.
    fn added(&self) -> impl Iterator<Item = &PackageFile> {
        let is_added = move |file: &&PackageFile| !has(&self.old, &file.path);
        self.new.iter().rev().filter(is_added)
    }
}

/// Whether one of `files` has the path `path`.
fn has(files: &[PackageFile], path: &str) -> bool {
    files.iter().any(|file| file.path == path)
}

/// Whether one of `files` has the path `path`, or one that is the same on Windows.
fn has_key(files: &[PackageFile], path: &str) -> bool {
    files
        .iter()
        .any(|file| file.path.eq_ignore_ascii_case(path))
}

/// Whether the old file `file` is at its `place`: it has its second name `second` as well,
/// whatever was written into it since, or somebody put the very same there.
fn is_back(place: &Path, second: &Path, file: &PackageFile) -> Result<bool, VerifyError> {
    Ok(same_file(place, second) || holds(place, file)?)
}

/// What became of an exchange that was not over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Settled {
    /// There was none.
    Nothing,
    /// The version that is there counts: its window was open, or somebody unpacked it by hand.
    Kept,
    /// The old version is back.
    PutBack,
}

impl Installation {
    /// Whether an exchange is not over.
    pub(crate) fn is_unsettled(&self) -> bool {
        !is_missing(&self.own_file(JOURNAL)) || !is_missing(&self.own_file(BACK))
    }

    /// Whether this account can see nothing in the folder of the update. Nobody can tell then if an
    /// exchange is over, and [`Self::is_unsettled`] takes it for one that is not.
    pub(crate) fn is_closed(&self) -> bool {
        fs::symlink_metadata(self.own_file(JOURNAL))
            .is_err_and(|error| error.kind() == ErrorKind::PermissionDenied)
    }

    /// Says that the window of the new version is open. From here on the new version counts.
    /// For the window an exchange opened, once a person can see it.
    ///
    /// # Errors
    ///
    /// The file that says so could not be written. The old version comes back then.
    pub fn window_is_open(&self) -> Result<(), InstallError> {
        reached("saying that the new window is open");
        write_atomic(
            &self.own_file(OPENED),
            b"",
            WriteOptions { overwrite: true },
        )
        .map(|_| ())
        .map_err(InstallError::disk)
    }

    /// Whether the window of the new version has said that it is open.
    pub(crate) fn new_window_is_open(&self) -> bool {
        !is_missing(&self.own_file(OPENED))
    }

    /// Puts the files of `list`, which lie unpacked and checked in `new`, in the places of
    /// those of the version that is there, and looks at each of them there. Only for who holds the
    /// lock alone.
    ///
    /// # Errors
    ///
    /// Says what kept a file from it. [`Installation::settle`] then puts back what was
    /// exchanged by then, if anything was.
    pub(crate) fn exchange_files(&self, list: &PackageList) -> Result<(), InstallError> {
        let ours = self.ours()?;
        self.nothing_in_the_way(&ours, list)?;
        for file in list.files() {
            // Checked when it was unpacked; this looks whether anybody changed it since.
            file.open_at(&self.second_place(NEW, &file.path)?)?;
        }
        let journal = self.give_second_names(&ours, list)?;
        self.write_journal(&journal)?;
        self.move_files(&journal)?;
        // A file takes its place by its name, and that could be the name of another one by then.
        for file in list.files() {
            file.open_at(&self.place(&file.path)?)?;
        }
        Ok(())
    }

    /// Writes down that the program with the files `list` takes the place of that with the files
    /// `ours` as a whole. From here on the old one counts, until the window of the new one is open.
    pub(crate) fn note_exchange(
        &self,
        ours: &PackageList,
        list: &PackageList,
    ) -> Result<(), InstallError> {
        self.write_journal(&Journal {
            schema_version: JOURNAL_FORM,
            from: ours.version().to_string(),
            to: list.version().to_string(),
            old: Vec::new(),
            new: Vec::new(),
            folders: Vec::new(),
        })
    }

    /// Writes the journal of an exchange that begins now.
    fn write_journal(&self, journal: &Journal) -> Result<(), InstallError> {
        // A window that said so long ago says nothing about the one that is to open.
        reached("forgetting an earlier window");
        remove(&self.own_file(OPENED)).map_err(InstallError::disk)?;
        let bytes = serde_json::to_vec_pretty(journal).map_err(InstallError::disk)?;
        reached("writing the journal");
        let keep = WriteOptions { overwrite: false };
        write_atomic(&self.own_file(JOURNAL), &bytes, keep)
            .map(|_| ())
            .map_err(InstallError::disk)
    }

    /// Gives each file of `ours` that goes or is replaced a second name in `old`, and says what
    /// is to be done then. What is there already as `list` has it stays as it is.
    fn give_second_names(
        &self,
        ours: &PackageList,
        list: &PackageList,
    ) -> Result<Journal, InstallError> {
        let mut new = Vec::new();
        for file in list.files() {
            let is_there = holds(&self.place(&file.path)?, file);
            if !is_there.map_err(|error| InstallError::held(&file.path, error))? {
                new.push(file.clone());
            }
        }
        // The programs go last: up to then a start after a power cut is one of the old version.
        let programs = self.system().programs();
        new.sort_by_key(|file| programs.iter().rev().position(|name| *name == file.path));
        let mut folders: Vec<String> = Vec::new();
        for folder in new.iter().flat_map(|file| folders_of(&file.path)) {
            if !folders.iter().any(|made| made == folder) && !self.folder().join(folder).is_dir() {
                folders.push(folder.to_owned());
            }
        }
        let mut old = Vec::new();
        for file in ours.files() {
            // The same on Windows: a name in another case is no other name there.
            if has_key(list.files(), &file.path) && !has_key(&new, &file.path) {
                continue;
            }
            let place = self.place(&file.path)?;
            let found = match as_it_is(&place) {
                Ok(found) => found,
                // The person deleted it.
                Err(_) if is_missing(&place) => continue,
                Err(error) => return Err(InstallError::held(&file.path, error)),
            };
            let second = self.second_place(OLD, &file.path)?;
            make_folder_of(&second).map_err(InstallError::disk)?;
            reached("giving an old file its second name");
            link_verified(&found, &second)
                .map_err(|error| InstallError::held(&file.path, error))?;
            old.push(PackageFile {
                path: file.path.clone(),
                bytes: found.size(),
                sha256: found.sha256().to_owned(),
            });
        }
        Ok(Journal {
            schema_version: JOURNAL_FORM,
            from: ours.version().to_string(),
            to: list.version().to_string(),
            old,
            new,
            folders,
        })
    }

    /// Does what `journal` says.
    fn move_files(&self, journal: &Journal) -> Result<(), InstallError> {
        for file in journal.gone() {
            let place = self.old_place(&file.path)?;
            reached("removing a file the new version does not have");
            remove(&place).map_err(|error| InstallError::held(&file.path, error))?;
        }
        for folder in &journal.folders {
            let place = self.place(folder)?;
            reached("making a folder of the new version");
            match fs::create_dir(&place) {
                // Two names that differ in their case only are one folder on Windows.
                Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                    return Err(InstallError::held(folder, error));
                }
                _ => {}
            }
        }
        for file in &journal.new {
            self.put_in_place(&file.path, has(&journal.old, &file.path))?;
        }
        // A folder that has become empty goes, too. One with something else in it stays.
        for file in journal.gone() {
            for folder in folders_of(&file.path).rev() {
                reached("removing an empty folder");
                if fs::remove_dir(self.place(folder)?).is_err() {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Puts the file `path` of the new version in its place, over the one of the old version if
    /// `replaces` says that there was one. Otherwise the place has to be free: what is there by now
    /// belongs to the person.
    fn put_in_place(&self, path: &str, replaces: bool) -> Result<(), InstallError> {
        let from = self.second_place(NEW, path)?;
        let retry = RetryLimits::default();
        let placed = if replaces {
            let to = self.old_place(path)?;
            reached("putting a file of the new version in its place");
            move_over(&from, &to, &retry)
        } else {
            let to = self.place(path)?;
            reached("putting a file of the new version in its place");
            rename_file(&from, &to, WriteOptions { overwrite: false }, &retry)
        };
        placed.map_err(|error| match error {
            WriteError::Exists { .. } => InstallError::InTheWay {
                path: path.to_owned(),
            },
            error => InstallError::held(path, error),
        })
    }

    /// The place of the file `path` of the old version, if it still is the one that got a second
    /// name. The person can have saved it anew since, and that is under no other name.
    fn old_place(&self, path: &str) -> Result<PathBuf, InstallError> {
        let place = self.place(path)?;
        if same_file(&place, &self.second_place(OLD, path)?) {
            Ok(place)
        } else {
            Err(InstallError::held(path, "it was changed during the update"))
        }
    }

    /// Settles what is not over ([`Installation::settle`]). While somebody holds a file it tries
    /// again for `patience`, and never longer than [`WAY_BACK`].
    ///
    /// # Errors
    ///
    /// The last one of [`Installation::settle`].
    pub(crate) fn settle_within(&self, patience: Duration) -> Result<Settled, InstallError> {
        let started = Instant::now();
        loop {
            match self.settle() {
                Err(_) if started.elapsed() < patience.min(WAY_BACK) => thread::sleep(PAUSE),
                done => return done,
            }
        }
    }

    /// Ends an exchange that is not over, if there is one: the new version counts once its
    /// window was open, and otherwise the old one comes back. Only for who holds the lock
    /// alone.
    ///
    /// # Errors
    ///
    /// [`InstallError::NotUndone`] with the file that could not be put back. The next call
    /// goes on where this one ended.
    pub(crate) fn settle(&self) -> Result<Settled, InstallError> {
        let (journal, back) = (self.own_file(JOURNAL), self.own_file(BACK));
        let not_undone = |name: &str, why: &dyn ToString| {
            InstallError::not_undone(&format!("{}/{name}", self.own_name()), why.to_string())
        };
        if is_missing(&back) {
            if is_missing(&journal) {
                return Ok(Settled::Nothing);
            }
            if self.new_window_is_open() {
                reached("ending the exchange");
                remove(&journal).map_err(|error| not_undone(JOURNAL, &error))?;
                return Ok(Settled::Kept);
            }
            reached("deciding to go back");
            move_over(&journal, &back, &RetryLimits::default())
                .map_err(|error| not_undone(JOURNAL, &error))?;
        }
        let journal = match read_bounded(&back, MAX_JOURNAL_BYTES) {
            Ok(bytes) => Journal::parse(&bytes),
            // Nobody decides as long as it cannot be read.
            Err(error @ ReadError::File { .. }) => return Err(not_undone(BACK, &error)),
            Err(error) => Err(error.to_string()),
        };
        let settled = if self.is_unpacked_by_hand(journal.as_ref().ok()) {
            Settled::Kept
        } else {
            let journal = journal.map_err(|why| not_undone(BACK, &why))?;
            if self.system().is_bundle() {
                self.exchange_programs_back(&journal.from)?
            } else {
                self.go_back(&journal)?
            }
        };
        reached("ending the way back");
        remove(&back).map_err(|error| not_undone(BACK, &error))?;
        Ok(settled)
    }

    /// Whether somebody unpacked another version by hand over what an exchange had left: the
    /// folder holds a whole version `journal` does not know. That one counts then.
    fn is_unpacked_by_hand(&self, journal: Option<&Journal>) -> bool {
        let Ok(Some(list)) = self.list() else {
            return false;
        };
        let version = list.version().to_string();
        let is_known = journal.is_some_and(|it| [&it.from, &it.to].contains(&&version));
        !is_known && self.is_whole(&list)
    }

    /// Whether every file of `list` is there as it says, and every one it cannot name.
    pub(crate) fn is_whole(&self, list: &PackageList) -> bool {
        let mut sealed = self.system().sealed().iter();
        list.files().iter().all(|file| {
            let place = self.place(&file.path);
            place.is_ok_and(|place| holds(&place, file).unwrap_or(false))
        }) && sealed.all(|path| self.place(path).is_ok_and(|place| place.is_file()))
    }

    /// Lets the version that is there count although the one from before could not come back: on a Mac, if
    /// it is whole. There is never a mixture there. macOS may keep the new program from touching the old
    /// one, and does so at every later start as well: EasyLabs would never start again. `false` if
    /// nothing was decided. Only for who holds the lock alone.
    pub(crate) fn goes_on_whole(&self) -> bool {
        if !self.system().is_bundle() {
            return false;
        }
        let list = self.list().ok().flatten();
        list.is_some_and(|list| self.is_whole(&list))
            && [JOURNAL, BACK].into_iter().all(|name| {
                reached("going on with the new version");
                remove(&self.own_file(name)).is_ok()
            })
    }

    /// Puts the old version back as `journal` says. It looks first whether everything for that
    /// is there, and touches nothing if not.
    fn go_back(&self, journal: &Journal) -> Result<Settled, InstallError> {
        for file in &journal.old {
            let not_undone = |why: String| InstallError::not_undone(&file.path, why);
            let place = self
                .place(&file.path)
                .map_err(|error| not_undone(error.to_string()))?;
            let second = self
                .second_place(OLD, &file.path)
                .map_err(|error| not_undone(error.to_string()))?;
            if is_back(&place, &second, file).map_err(|error| not_undone(error.to_string()))? {
                continue;
            }
            let Err(error) = verify_file(&second, &file.sha256, Some(file.bytes), file.bytes)
            else {
                continue;
            };
            // Lost for good, not only held by somebody. A whole version is the way out then,
            // whichever it is.
            let is_lost = !matches!(error, VerifyError::Io { .. }) || is_missing(&second);
            let list = self.list().ok().flatten();
            if is_lost && list.is_some_and(|list| self.is_whole(&list)) {
                return Ok(Settled::Kept);
            }
            return Err(not_undone(error.to_string()));
        }
        for file in journal.added() {
            self.take_out(file)
                .map_err(|error| InstallError::not_undone(&file.path, error))?;
        }
        for folder in journal.folders.iter().rev() {
            if let Ok(place) = self.place(folder) {
                reached("removing a folder of the new version");
                // One with something else in it stays.
                let _ = fs::remove_dir(place);
            }
        }
        for file in journal.old.iter().rev() {
            self.put_back(file, journal)
                .map_err(|error| InstallError::not_undone(&file.path, error))?;
        }
        Ok(Settled::PutBack)
    }

    /// Takes `file`, which the old version did not have, out of its place again. If it is
    /// another file by now, it is the person's and stays.
    fn take_out(&self, file: &PackageFile) -> Result<(), InstallError> {
        let place = self.place(&file.path)?;
        if !holds(&place, file).map_err(InstallError::disk)? {
            return Ok(());
        }
        let aside = self.second_place(NEW, &file.path)?;
        make_folder_of(&aside).map_err(InstallError::disk)?;
        reached("taking a file of the new version out again");
        move_over(&place, &aside, &RetryLimits::default()).map_err(InstallError::disk)
    }

    /// Gives the old file `file` its first name back. It keeps the second one until all are
    /// back (see [`is_back`]).
    fn put_back(&self, file: &PackageFile, journal: &Journal) -> Result<(), InstallError> {
        let place = self.place(&file.path)?;
        let second = self.second_place(OLD, &file.path)?;
        if is_back(&place, &second, file).map_err(InstallError::disk)? {
            return Ok(());
        }
        let returning = self.own_file(RETURNING);
        reached("clearing the third name");
        remove(&returning).map_err(InstallError::disk)?;
        let kept = verify_file(&second, &file.sha256, Some(file.bytes), file.bytes)
            .map_err(InstallError::disk)?;
        reached("giving an old file its third name");
        link_verified(&kept, &returning).map_err(InstallError::disk)?;
        // Open as it is, the file could not take another name.
        drop(kept);
        if !is_missing(&place) {
            let put_there = journal.new.iter().find(|new| new.path == file.path);
            let is_ours = put_there.map_or(Ok(false), |new| holds(&place, new));
            if is_ours.map_err(InstallError::disk)? {
                self.keep_a_second_name(&place, &file.path)?;
            } else {
                // Somebody changed it since: it is the person's.
                self.set_aside(&place, &file.path, &journal.to)?;
            }
        }
        make_folder_of(&place).map_err(InstallError::disk)?;
        reached("giving an old file its name back");
        move_over(&returning, &place, &RetryLimits::default()).map_err(InstallError::disk)
    }

    /// Gives the file of the new version at `place` its name in `new` again: Windows replaces
    /// the file of a program that runs only while it has another name.
    fn keep_a_second_name(&self, place: &Path, path: &str) -> Result<(), InstallError> {
        let aside = self.second_place(NEW, path)?;
        if !is_missing(&aside) {
            return Ok(());
        }
        make_folder_of(&aside).map_err(InstallError::disk)?;
        let found = as_it_is(place).map_err(InstallError::disk)?;
        reached("giving a new file its second name back");
        link_verified(&found, &aside).map_err(InstallError::disk)
    }
}
