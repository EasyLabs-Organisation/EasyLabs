//! Writing new files in one step each, and removing all of them if the step fails.
//!
//! A single write goes into a temporary file and then gets its name without replacing
//! anything, through the shared write path of `easylabs-ir` ([`publish_temporary_file`]);
//! this module keeps the list of what a step created, of the temporary files that could not
//! be removed, and its journal (`journal`), which names every file before it is created.

use crate::{
    DataError, DataLimits,
    dataset::{check_spelling, resolve},
    journal::{Birth, JournalWriter, Record, journal_file},
};
use easylabs_ir::{
    AnnouncedError, LeftOver, OwnFile, OwnRemoval, RetryLimits, WriteError, WriteStage,
    create_temporary_file_announced, flush_file, is_missing, publish_temporary_file, remove_own,
};
use std::{
    fs::{self, File},
    io::{self, BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
};

/// A refused write of the file shown as `shown`, with the code of this crate: a taken name
/// is [`DataError::Exists`], a refusal of the operating system [`DataError::Io`].
fn write_failure(error: WriteError, shown: &str) -> DataError {
    match error {
        WriteError::Exists { .. } => DataError::Exists {
            path: shown.to_owned(),
        },
        WriteError::Io {
            operation,
            ref detail,
            ..
        } => DataError::Io {
            path: shown.to_owned(),
            operation,
            // A temporary file that stays is named with the reason, never passed over.
            detail: match error.left_over() {
                Some(left) => format!("{detail}; {}", left.clone().beside(shown)),
                None => detail.clone(),
            },
        },
        error @ WriteError::NoFileName { .. } => DataError::Write(error),
    }
}

/// The files and folders a step creates, and its journal. Unless [`NewFiles::keep`] is
/// called, [`NewFiles::abandon`] or dropping it removes all of them again, newest first, and
/// then the journal: after an error or a cancel nothing is left. A file is removed only while
/// its name still holds the file the step made ([`remove_own`]); a file another program put
/// under the name meanwhile stays. What cannot be removed stays named in the journal, and
/// `abandon` names the temporary files among it for the error.
pub(crate) struct NewFiles {
    journal: Option<JournalWriter>,
    data_folder: Option<PathBuf>,
    folders: Vec<PathBuf>,
    files: Vec<NewFile>,
    left_over: Vec<LeftOver>,
    kept: bool,
    /// A test ended the step as if the program had been killed: nothing is cleaned up.
    stopped: bool,
}

/// A file a step made.
struct NewFile {
    path: PathBuf,
    /// The name messages use, inside the project.
    shown: String,
    /// What it is, if the system can tell files apart.
    own: Option<OwnFile>,
    /// Whether it has its final name; otherwise it is a temporary file.
    published: bool,
}

impl NewFiles {
    /// Starts the files of the dataset `name` in `project`: creates its journal
    /// ([`journal_file`]). `data_folder` is the data folder if this step created it; it is
    /// removed with the rest if it is empty then. A journal that exists already is
    /// [`DataError::Exists`].
    pub(crate) fn begin(
        project: &Path,
        name: &str,
        data_folder: Option<PathBuf>,
        limits: &DataLimits,
    ) -> Result<Self, DataError> {
        let mut created = Self {
            journal: None,
            data_folder,
            folders: Vec::new(),
            files: Vec::new(),
            left_over: Vec::new(),
            kept: false,
            stopped: false,
        };
        let shown = journal_file(name);
        let path = resolve(project, &shown, limits)?;
        created.point()?;
        created.journal = Some(JournalWriter::create(path, shown, name)?);
        // The caller checked that no name in other case is taken. Where case counts, another
        // step may have begun under such a name since; now that this journal is there, any
        // such step sees it, and this one sees that step. Dropping `created` removes the
        // journal again.
        check_spelling(project, name, limits)?;
        Ok(created)
    }

    /// Notes in the journal that the step takes in media, so that what it leaves when it is
    /// stopped is known as that. Called right after [`Self::begin`].
    pub(crate) fn holds_media(&mut self) -> Result<(), DataError> {
        self.record(Record::Media {})
    }

    /// Writes `record` to the journal, flushed, before the step it announces.
    fn record(&mut self, record: Record) -> Result<(), DataError> {
        self.point()?;
        if let Some(journal) = &mut self.journal {
            journal.append(&record)?;
        }
        self.point()
    }

    /// A place where a test can end the step as if the program had been killed.
    #[cfg(test)]
    fn point(&mut self) -> Result<(), DataError> {
        if crash::now() {
            self.stopped = true;
            return Err(DataError::Cancelled);
        }
        Ok(())
    }

    #[cfg(not(test))]
    #[allow(clippy::unnecessary_wraps, clippy::unused_self)]
    fn point(&mut self) -> Result<(), DataError> {
        Ok(())
    }

    /// Creates the new folder `path`, shown as `shown`; an existing one is
    /// [`DataError::Exists`].
    pub(crate) fn create_folder(&mut self, path: &Path, shown: &str) -> Result<(), DataError> {
        self.record(Record::Folder {
            path: shown.to_owned(),
        })?;
        match fs::create_dir(path) {
            Ok(()) => {
                self.folders.push(path.to_path_buf());
                Ok(())
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(DataError::Exists {
                path: shown.to_owned(),
            }),
            Err(error) => Err(DataError::io_at(shown, "creating the folder", &error)),
        }
    }

    /// Creates a new temporary file next to `target`, the file shown as `shown`, named
    /// `.<file name>.<process>.<number>` and [`easylabs_ir::TEMPORARY_SUFFIX`], through the shared
    /// write path. Its name is in the journal before it is created, its creation time right
    /// after.
    pub(crate) fn temporary(
        &mut self,
        target: &Path,
        shown: &str,
    ) -> Result<NewTemporary, DataError> {
        if target.file_name().and_then(|name| name.to_str()).is_none() {
            return Err(DataError::request("name", "the file has no name"));
        }
        // The shared write path chooses the name and creates the file, locked against a
        // removal of left-over files by another program; each name it tries is in the
        // journal before a file has it.
        let created = create_temporary_file_announced(target, |path| {
            self.record(Record::Create {
                path: sibling(shown, &shown_name(path)),
            })
        });
        let (path, file) = match created {
            Ok(created) => created,
            Err(AnnouncedError::Announce(error)) => return Err(error),
            Err(AnnouncedError::Write(WriteError::Io {
                kind: ErrorKind::AlreadyExists,
                ..
            })) => {
                return Err(DataError::Exists {
                    path: shown.to_owned(),
                });
            }
            Err(AnnouncedError::Write(error)) => return Err(write_failure(error, shown)),
        };
        let temporary_shown = sibling(shown, &shown_name(&path));
        // Read through the open file: exactly the file this step made.
        let own = OwnFile::of_open(&file).ok();
        self.files.push(NewFile {
            path: path.clone(),
            shown: temporary_shown.clone(),
            own,
            published: false,
        });
        // A creation time the file system keeps but that cannot be read would leave the
        // file without proof: the step fails instead.
        let metadata = file
            .metadata()
            .map_err(|error| DataError::io_at(&temporary_shown, "reading its metadata", &error))?;
        let birth = Birth::of(&metadata);
        self.record(Record::Opened {
            path: temporary_shown.clone(),
            birth,
        })?;
        Ok(NewTemporary {
            path,
            shown: temporary_shown,
            file,
        })
    }

    /// Notes in the journal that the temporary file shown as `shown` is complete with
    /// `bytes` bytes and the SHA-256 checksum `sha256`.
    pub(crate) fn written(
        &mut self,
        shown: &str,
        bytes: u64,
        sha256: &str,
    ) -> Result<(), DataError> {
        self.record(Record::Written {
            path: shown.to_owned(),
            bytes,
            sha256: sha256.to_owned(),
        })
    }

    /// Gives the finished temporary file `temporary`, shown as `temporary_shown`, the name
    /// `target`, shown as `shown`, unless something has that name, with
    /// [`publish_temporary_file`]: nothing is ever replaced, also not on a file system without
    /// hard links. A temporary name that cannot be removed afterwards is noted, see
    /// [`NewFiles::keep`].
    pub(crate) fn publish(
        &mut self,
        temporary: &Path,
        temporary_shown: &str,
        target: &Path,
        shown: &str,
    ) -> Result<(), DataError> {
        self.record(Record::Name {
            path: shown.to_owned(),
            from: temporary_shown.to_owned(),
        })?;
        let before = self
            .files
            .iter()
            .find(|file| file.path == temporary)
            .and_then(|file| file.own);
        let written = publish_temporary_file(temporary, target).map_err(|error| {
            // The file may have its name all the same; if it has, it goes with the others.
            if error.stage() == WriteStage::Unclear {
                self.files.push(NewFile {
                    path: target.to_path_buf(),
                    shown: shown.to_owned(),
                    own: before,
                    published: true,
                });
            }
            write_failure(error, shown)
        })?;
        // The target is the temporary file under its new name.
        self.files.push(NewFile {
            path: target.to_path_buf(),
            shown: shown.to_owned(),
            own: before.and_then(|before| under_its_new_name(before, target, written.bytes)),
            published: true,
        });
        self.left_over
            .extend(written.left_over.map(|left| left.beside(shown)));
        Ok(())
    }

    /// Writes the small file `target` in one step: into a temporary file, flushed, and then
    /// given its name with [`NewFiles::publish`], never replacing an existing one.
    pub(crate) fn write_small(
        &mut self,
        target: &Path,
        bytes: &[u8],
        shown: &str,
    ) -> Result<(), DataError> {
        use sha2::Digest;
        let NewTemporary {
            path,
            shown: temporary_shown,
            mut file,
        } = self.temporary(target, shown)?;
        file.write_all(bytes)
            .and_then(|()| flush_file(&file))
            .map_err(|error| DataError::io_at(shown, "writing the temporary file", &error))?;
        drop(file);
        let sha256 = format!("{:x}", sha2::Sha256::digest(bytes));
        self.written(&temporary_shown, bytes.len() as u64, &sha256)?;
        self.publish(&path, &temporary_shown, target, shown)
    }

    /// Keeps everything that was created, and returns the temporary files that could not
    /// be removed after their files got their names, by path inside the project folder.
    /// Each is a second name of a kept file: it takes room on the disk but is no part of
    /// the dataset. The journal is removed, unless there are such files: it is their proof
    /// for [`remove_left_over`](crate::remove_left_over). A journal that cannot be removed
    /// is returned among them.
    pub(crate) fn keep(mut self) -> Result<Vec<LeftOver>, DataError> {
        self.point()?;
        self.kept = true;
        let mut left_over = std::mem::take(&mut self.left_over);
        if let Some(journal) = self.journal.take()
            && left_over.is_empty()
        {
            let shown = journal.shown().to_owned();
            let path = journal.path().display().to_string();
            if let Err(error) = journal.remove() {
                left_over.push(LeftOver {
                    path,
                    shown,
                    reason: error.to_string(),
                    kind: error.kind(),
                    os_code: error.raw_os_error(),
                });
            }
        }
        Ok(left_over)
    }
}

/// A temporary file just created.
pub(crate) struct NewTemporary {
    /// Its path.
    pub(crate) path: PathBuf,
    /// Its path inside the project folder, as messages and the journal name it.
    pub(crate) shown: String,
    /// The file, open for writing.
    pub(crate) file: File,
}

/// How messages name the file `name` in the same folder as the file shown as `shown`.
fn sibling(shown: &str, name: &str) -> String {
    match shown.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{name}"),
        None => name.to_owned(),
    }
}

/// The file name of `path`, as messages and the journal name it inside its folder.
fn shown_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl NewFiles {
    /// Removes everything that was created, newest first, for a step that failed, and
    /// returns the files that stay, each with the reason, named by its path inside the
    /// project folder; the error of the step names them with [`DataError::leaving`]. While
    /// anything stays, so does the journal that names it, as the proof for
    /// [`remove_left_over`](crate::remove_left_over). A step a test ended as if the program
    /// had been killed removes nothing.
    pub(crate) fn abandon(mut self) -> Vec<LeftOver> {
        self.kept = true;
        if self.stopped {
            return Vec::new();
        }
        self.remove_all()
    }

    /// Removes everything that was created, newest first, then the journal and the data
    /// folder this step made, and returns the files that stay, also those that have their
    /// final name already: the next step of that name is refused as long as they are there.
    /// Removing is best effort: a file that is already gone is fine; a name that holds
    /// another file than the step made, and a folder that is not empty, hold something this
    /// step did not create and stay. While anything this step made stays, so does the
    /// journal that names it; a journal that cannot be removed is returned too.
    fn remove_all(&mut self) -> Vec<LeftOver> {
        let mut stays = Vec::new();
        let mut all_gone = true;
        for file in self.files.iter().rev() {
            let error = match file.own {
                Some(own) => match remove_own(&file.path, own, &RetryLimits::default()) {
                    Ok(OwnRemoval::Removed | OwnRemoval::Gone | OwnRemoval::NotOurs) => continue,
                    Err(error) => error,
                },
                // Nothing has the name any more: nothing stays.
                None if is_missing(&file.path) => continue,
                // A file the system cannot tell apart from one of another program stays.
                None => io::Error::other(NOT_TOLD_APART),
            };
            all_gone = false;
            let reason = if file.published {
                format!("{error}; it has its final name, but the step that made it failed")
            } else {
                error.to_string()
            };
            stays.push(LeftOver {
                path: file.path.display().to_string(),
                shown: file.shown.clone(),
                reason,
                kind: error.kind(),
                os_code: error.raw_os_error(),
            });
        }
        for folder in self.folders.iter().rev() {
            if fs::remove_dir(folder).is_err() && folder.symlink_metadata().is_ok() {
                all_gone = false;
            }
        }
        if let Some(journal) = self.journal.take()
            && all_gone
        {
            let shown = journal.shown().to_owned();
            let path = journal.path().display().to_string();
            if let Err(error) = journal.remove() {
                stays.push(LeftOver {
                    path,
                    shown,
                    reason: error.to_string(),
                    kind: error.kind(),
                    os_code: error.raw_os_error(),
                });
            }
        }
        if let Some(folder) = &self.data_folder {
            let _ = fs::remove_dir(folder);
        }
        stays
    }
}

/// What the file `before` of `bytes` bytes is now that it was given the name `target`.
///
/// On NTFS it is the same: the number of a file stays when it gets another name. On FAT the
/// number is the place of the file in its folder and changes with the name, so it is read
/// again under the new one. Another program that put a file of its own there in the moment
/// since then would be taken for this one; one of another size is not. Without an answer the
/// file is not told apart, stays when the step fails, and is named.
fn under_its_new_name(before: OwnFile, target: &Path, bytes: u64) -> Option<OwnFile> {
    let now = OwnFile::of_name(target).ok()?;
    let same_size =
        || fs::symlink_metadata(target).is_ok_and(|found| found.is_file() && found.len() == bytes);
    (now == before || same_size()).then_some(now)
}

/// Why a file stays that the system cannot tell apart from a file of another program.
const NOT_TOLD_APART: &str =
    "the system cannot tell it apart from a file of another program, so it is left alone";

impl Drop for NewFiles {
    fn drop(&mut self) {
        if self.kept || self.stopped {
            return;
        }
        // Neither kept nor abandoned, as while a panic unwinds: what stays cannot be
        // reported here. The steps of this crate call `abandon` after an error.
        let _ = self.remove_all();
    }
}

/// Flushes a written copy, shown as `shown` in messages, to the disk and closes it.
pub(crate) fn finish_file(writer: BufWriter<File>, shown: &str) -> Result<(), DataError> {
    let file = writer
        .into_inner()
        .map_err(|error| DataError::io_at(shown, "writing the file", error.error()))?;
    flush_file(&file).map_err(|error| DataError::io_at(shown, "flushing the file", &error))
}

/// A file being written that counts and hashes its bytes.
pub(crate) struct HashingWriter {
    writer: BufWriter<File>,
    hasher: sha2::Sha256,
    bytes: u64,
    path: PathBuf,
    shown: String,
}

impl HashingWriter {
    /// A writer into `file`, the temporary file at `path`, shown as `shown`.
    pub(crate) fn new(file: File, path: PathBuf, shown: String) -> Self {
        use sha2::Digest;
        Self {
            writer: BufWriter::new(file),
            hasher: sha2::Sha256::new(),
            bytes: 0,
            path,
            shown,
        }
    }

    /// Writes `bytes`.
    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<(), DataError> {
        use sha2::Digest;
        self.writer
            .write_all(bytes)
            .map_err(|error| DataError::io_at(&self.shown, "writing the file", &error))?;
        self.hasher.update(bytes);
        self.bytes = self.bytes.saturating_add(bytes.len() as u64);
        Ok(())
    }

    /// Whether nothing was written yet.
    pub(crate) fn is_empty(&self) -> bool {
        self.bytes == 0
    }

    /// Flushes the file to the disk and gives its path, its path inside the project
    /// folder, its size and its SHA-256 checksum.
    pub(crate) fn finish(self) -> Result<Finished, DataError> {
        use sha2::Digest;
        finish_file(self.writer, &self.shown)?;
        Ok(Finished {
            path: self.path,
            shown: self.shown,
            bytes: self.bytes,
            sha256: format!("{:x}", self.hasher.finalize()),
        })
    }
}

/// A file a [`HashingWriter`] finished.
pub(crate) struct Finished {
    /// Its path.
    pub(crate) path: PathBuf,
    /// Its path inside the project folder.
    pub(crate) shown: String,
    /// Its size in bytes.
    pub(crate) bytes: u64,
    /// Its SHA-256 checksum.
    pub(crate) sha256: String,
}

/// Ending a step as if the program had been killed, for the tests of what is left then.
#[cfg(test)]
pub(crate) mod crash {
    use std::cell::Cell;

    thread_local! {
        static AT: Cell<Option<usize>> = const { Cell::new(None) };
        static SEEN: Cell<usize> = const { Cell::new(0) };
    }

    /// Ends the next step on this thread at its `at`-th place, counted from 0.
    pub(crate) fn arm(at: usize) {
        AT.set(Some(at));
        SEEN.set(0);
    }

    /// Stops ending steps and returns how many places the last step passed.
    pub(crate) fn disarm() -> usize {
        AT.set(None);
        SEEN.get()
    }

    /// Whether the step ends here.
    pub(crate) fn now() -> bool {
        let seen = SEEN.get();
        SEEN.set(seen + 1);
        AT.get() == Some(seen)
    }
}

/// A new file never replaces what has its name, also on a file system without hard links
/// and against another writer, and a temporary file that cannot be removed is named. The
/// last step of a write is the one of `easylabs-ir`; the file system is played with its
/// `faults` feature.
#[cfg(test)]
mod tests {
    use super::{NewFiles, NewTemporary};
    use crate::{DataError, DataLimits};
    use easylabs_ir::{
        Hardware, SafetyProfile,
        faults::{FileSystem, on_this_thread},
    };
    use std::{
        fs::{self, OpenOptions},
        io::{self, Write},
        path::{Path, PathBuf},
        sync::{Arc, Barrier},
    };

    /// How the tests show the new file.
    const SHOWN: &str = "data/t";

    /// A fresh project folder with a data folder, removed when the value is dropped, also
    /// after a failure.
    struct Scratch {
        project: PathBuf,
        data: PathBuf,
    }

    impl Scratch {
        fn new(test: &str) -> Self {
            let project = std::env::temp_dir().join(format!(
                "easylabs-data-new-file-{test}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&project);
            let data = project.join("data");
            fs::create_dir_all(&data).unwrap();
            Self { project, data }
        }

        /// The names in the data folder, sorted.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.data)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        /// Starts a step of the dataset `d`, with its journal.
        fn begin(&self) -> NewFiles {
            NewFiles::begin(&self.project, "d", None, &limits()).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.project);
        }
    }

    fn limits() -> DataLimits {
        DataLimits {
            project: SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 }),
            max_file_bytes: 1 << 20,
            max_line_bytes: 1 << 10,
            max_entries: 1 << 10,
            max_listed: 8,
            media: crate::MediaLimits {
                max_files: 256,
                max_file_bytes: 1 << 20,
                max_total_bytes: 1 << 24,
                max_name_bytes: 256,
                max_label_bytes: 64,
                max_depth: 4,
                max_source_entries: 1_024,
            },
        }
    }

    /// Creates the temporary file of `target` with `content`, flushed and closed, and
    /// returns its path and how messages name it.
    fn prepare(created: &mut NewFiles, target: &Path, content: &[u8]) -> (PathBuf, String) {
        let NewTemporary {
            path,
            shown,
            mut file,
        } = created.temporary(target, SHOWN).unwrap();
        file.write_all(content).unwrap();
        file.sync_all().unwrap();
        (path, shown)
    }

    /// Writes `content` as the new file `target` through the steps of a data step.
    fn write(created: &mut NewFiles, target: &Path, content: &[u8]) -> Result<(), DataError> {
        let (temporary, temporary_shown) = prepare(created, target, content);
        created.publish(&temporary, &temporary_shown, target, SHOWN)
    }

    #[test]
    fn a_step_does_not_begin_while_its_name_is_taken_in_other_case() {
        // Two steps on "d" and "D" at the same time each check the name before they begin
        // and see nothing; where case counts, both journals can be created. Each step
        // therefore checks the name again once its journal is there.
        let root =
            std::env::temp_dir().join(format!("easylabs-data-publish-case-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = root.join("project");
        fs::create_dir_all(project.join("data/D")).unwrap();
        let begun = NewFiles::begin(&project, "d", None, &limits());
        let error = begun.err().map(|error| error.code());
        let left: Vec<_> = fs::read_dir(project.join("data"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        let _ = fs::remove_dir_all(&root);
        assert_eq!(error, Some("EL-DATA-027"));
        assert_eq!(left, ["D"]);
    }

    #[test]
    fn with_hard_links_a_new_name_is_given_and_the_temporary_one_goes() {
        let scratch = Scratch::new("link");
        let target = scratch.data.join("t");
        let mut created = scratch.begin();
        write(&mut created, &target, b"ours").unwrap();
        assert!(created.keep().unwrap().is_empty());
        assert_eq!(fs::read(&target).unwrap(), b"ours");
        assert_eq!(scratch.names(), ["t"]);
        // A second step finds the name taken; it fails, and dropping it, as every failed
        // step does, removes its temporary file and leaves the first file alone.
        let mut again = scratch.begin();
        let error = write(&mut again, &target, b"again").unwrap_err();
        assert!(matches!(error, DataError::Exists { .. }), "{error}");
        drop(again);
        assert_eq!(fs::read(&target).unwrap(), b"ours");
        assert_eq!(scratch.names(), ["t"]);
    }

    #[test]
    fn a_file_another_program_put_under_a_new_name_stays_when_the_step_fails() {
        let scratch = Scratch::new("theirs");
        let target = scratch.data.join("t");
        let mut created = scratch.begin();
        write(&mut created, &target, b"ours").unwrap();
        // Another program puts its own file under the name before the step ends.
        let theirs = scratch.data.join("theirs");
        fs::write(&theirs, b"theirs").unwrap();
        fs::remove_file(&target).unwrap();
        fs::rename(&theirs, &target).unwrap();
        // The step fails: what it made goes, what the other program made stays.
        let stays = created.abandon();
        assert!(stays.is_empty(), "{stays:?}");
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
        assert_eq!(scratch.names(), ["t"]);
    }

    /// On FAT the number of a file changes with its name. Here the rename makes a new file
    /// under the new name, which has another number too.
    #[test]
    fn a_file_whose_number_changes_with_its_name_goes_when_the_step_fails() {
        let scratch = Scratch::new("renumbered");
        let target = scratch.data.join("t");
        let renumbering = FileSystem {
            rename_free: Box::new(|from, to| {
                fs::copy(from, to)?;
                fs::remove_file(from)
            }),
            ..FileSystem::without_hard_links()
        };
        let mut created = scratch.begin();
        on_this_thread(renumbering, || write(&mut created, &target, b"ours")).unwrap();
        // The journal of the step goes with its end.
        assert_eq!(scratch.names(), [".d.journal", "t"]);
        let stays = created.abandon();
        assert!(stays.is_empty(), "{stays:?}");
        assert_eq!(scratch.names(), Vec::<String>::new());
    }

    /// A finished file that cannot be removed is in the way of the next step: it is named.
    #[test]
    fn a_finished_file_that_stays_after_a_failed_step_is_named() {
        let scratch = Scratch::new("finished-stays");
        let target = scratch.data.join("t");
        let mut created = scratch.begin();
        write(&mut created, &target, b"ours").unwrap();
        let name = target.clone();
        let held = FileSystem {
            remove: Box::new(move |path| {
                if path == name {
                    Err(io::Error::other("held open"))
                } else {
                    fs::remove_file(path)
                }
            }),
            ..FileSystem::default()
        };
        let stays = on_this_thread(held, || created.abandon());
        assert_eq!(stays.len(), 1, "{stays:?}");
        assert_eq!(stays[0].shown, SHOWN);
        assert!(stays[0].reason.contains("held open"), "{stays:?}");
        // The journal stays as the proof for removing the file later.
        assert_eq!(scratch.names(), [".d.journal", "t"]);
    }

    #[test]
    fn without_hard_links_a_new_name_is_given() {
        let scratch = Scratch::new("no-links");
        let target = scratch.data.join("t");
        let mut created = scratch.begin();
        on_this_thread(FileSystem::without_hard_links(), || {
            write(&mut created, &target, b"ours")
        })
        .unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"ours");
        assert!(created.keep().unwrap().is_empty());
        assert_eq!(scratch.names(), ["t"]);
    }

    #[test]
    fn without_hard_links_a_taken_name_is_refused_and_kept() {
        let scratch = Scratch::new("no-links-taken");
        let target = scratch.data.join("t");
        // Another writer takes the name just when the hard link is tried.
        let other_writer = FileSystem {
            link: Box::new(|_, to| {
                fs::write(to, b"theirs")?;
                Err(io::ErrorKind::Unsupported.into())
            }),
            ..FileSystem::without_hard_links()
        };
        let mut created = scratch.begin();
        let (temporary, temporary_shown) = prepare(&mut created, &target, b"ours");
        let error = on_this_thread(other_writer, || {
            created.publish(&temporary, &temporary_shown, &target, SHOWN)
        })
        .unwrap_err();
        assert!(matches!(error, DataError::Exists { .. }), "{error}");
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
        assert_eq!(fs::read(&temporary).unwrap(), b"ours");
        // Dropping the step removes its temporary file, never the file of the other writer.
        drop(created);
        assert_eq!(scratch.names(), ["t"]);
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
    }

    #[test]
    fn without_hard_links_a_writer_that_comes_first_is_never_replaced() {
        let scratch = Scratch::new("no-links-race");
        let target = scratch.data.join("t");
        let mut replaced = 0;
        for round in 0..2_000_u32 {
            let barrier = Arc::new(Barrier::new(2));
            let racer = {
                let (barrier, target) = (Arc::clone(&barrier), target.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    for _ in 0..(round % 100) * 20 {
                        std::hint::spin_loop();
                    }
                    let created = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target);
                    created
                        .and_then(|mut file| file.write_all(b"theirs"))
                        .is_ok()
                })
            };
            let mut created = scratch.begin();
            let (temporary, temporary_shown) = prepare(&mut created, &target, b"ours");
            barrier.wait();
            let ours = on_this_thread(FileSystem::without_hard_links(), || {
                created.publish(&temporary, &temporary_shown, &target, SHOWN)
            });
            let theirs = racer.join().unwrap();
            let content = fs::read(&target).unwrap();
            if theirs && content != b"theirs" {
                replaced += 1;
            }
            assert!(ours.is_ok() || theirs, "round {round}: {ours:?}");
            if ours.is_ok() {
                assert!(created.keep().unwrap().is_empty());
            } else {
                drop(created);
            }
            fs::remove_file(&target).unwrap();
        }
        assert_eq!(replaced, 0, "the file of another writer was replaced");
        assert!(scratch.names().is_empty(), "{:?}", scratch.names());
    }

    #[test]
    fn a_temporary_name_that_cannot_be_removed_is_never_passed_over() {
        let scratch = Scratch::new("left-over");
        let target = scratch.data.join("t");
        let mut created = scratch.begin();
        let held = FileSystem::keeping_temporary_files("held open");
        on_this_thread(held, || write(&mut created, &target, b"ours")).unwrap();
        let left_over = created.keep().unwrap();
        let left: Vec<String> = scratch
            .names()
            .into_iter()
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left_over.len(), 1, "{left_over:?}");
        assert_eq!(left_over[0].shown, format!("data/{}", left[0]));
        assert!(left_over[0].reason.contains("held open"));
        // The journal stays as the proof for removing the temporary file later.
        assert!(scratch.names().contains(&".d.journal".to_owned()));
    }

    #[test]
    fn a_temporary_name_that_cannot_be_removed_is_reported_and_the_new_name_kept() {
        let scratch = Scratch::new("left");
        let target = scratch.data.join("t");
        let mut created = scratch.begin();
        let (temporary, temporary_shown) = prepare(&mut created, &target, b"ours");
        let held = FileSystem {
            remove: Box::new(|_| Err(io::Error::other("held open by another program"))),
            ..FileSystem::default()
        };
        on_this_thread(held, || {
            created.publish(&temporary, &temporary_shown, &target, SHOWN)
        })
        .unwrap();
        let left = created.keep().unwrap();
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0].shown, temporary_shown);
        assert!(left[0].reason.contains("held open"), "{left:?}");
        assert_eq!(fs::read(&target).unwrap(), b"ours");
        assert!(temporary.exists());
        // A temporary name that is gone already is no failure.
        let other = scratch.data.join("u");
        let mut created = NewFiles::begin(&scratch.project, "e", None, &limits()).unwrap();
        let (temporary, temporary_shown) = prepare(&mut created, &other, b"ours");
        let gone = FileSystem {
            remove: Box::new(|_| Err(io::ErrorKind::NotFound.into())),
            ..FileSystem::default()
        };
        on_this_thread(gone, || {
            created.publish(&temporary, &temporary_shown, &other, "data/u")
        })
        .unwrap();
        assert!(created.keep().unwrap().is_empty());
        assert_eq!(fs::read(&other).unwrap(), b"ours");
    }

    /// A step that fails removes what it created and names the temporary files that stay,
    /// here one a virus scanner holds open without letting anyone remove it. The journal
    /// stays as their proof.
    #[cfg(windows)]
    #[test]
    fn an_abandoned_step_names_the_temporary_files_that_stay() {
        use std::{cell::RefCell, fs::File, os::windows::fs::OpenOptionsExt, rc::Rc};
        let scratch = Scratch::new("abandoned");
        let target = scratch.data.join("t");
        let held: Rc<RefCell<Option<File>>> = Rc::default();
        let scanner = {
            let held = Rc::clone(&held);
            FileSystem {
                link: Box::new(move |from, to| {
                    let file = OpenOptions::new()
                        .read(true)
                        // Reading and writing are shared, removing is not.
                        .share_mode(0x1 | 0x2)
                        .open(from)?;
                    *held.borrow_mut() = Some(file);
                    fs::hard_link(from, to)
                }),
                ..FileSystem::default()
            }
        };
        let mut created = scratch.begin();
        on_this_thread(scanner, || write(&mut created, &target, b"ours")).unwrap();
        let stays = created.abandon();
        let names = scratch.names();
        held.borrow_mut().take();
        // The new file went; its temporary file stays and is named, and so does the journal.
        assert!(!names.contains(&"t".to_owned()), "{names:?}");
        assert!(names.contains(&".d.journal".to_owned()), "{names:?}");
        let left: Vec<String> = names
            .iter()
            .filter(|name| name.ends_with(".tmp"))
            .map(|name| format!("data/{name}"))
            .collect();
        assert_eq!(left.len(), 1, "{names:?}");
        assert_eq!(stays.len(), 1, "{stays:?}");
        assert_eq!(stays[0].shown, left[0]);
        let error = DataError::Cancelled.leaving(stays);
        assert_eq!(error.code(), "EL-DATA-003");
        assert_eq!(error.left_over().len(), 1);
        assert!(error.to_string().contains(left[0].as_str()), "{error}");
    }
}
