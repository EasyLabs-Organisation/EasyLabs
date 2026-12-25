//! Removing a dataset of text.
//!
//! The files of such a dataset can be large and there can be several, so a removal can be
//! ended between two of them. It therefore first writes a journal (see `journal`) that names
//! every file it is about to remove with its size and checksum, then removes the manifest,
//! and only then the files. Ended before the manifest is gone, the dataset is still whole;
//! ended after that, what is left is told and removed exactly like what a stopped import
//! left ([`remove_unfinished`](crate::remove_unfinished)). There is no moment at which a
//! manifest names files that are gone already.
//!
//! A dataset whose manifest is damaged goes the same way, but only through a call of its
//! own ([`remove_dataset_or_damaged`]): nothing says any more what its files were.

use crate::{
    DataError, DataLimits, DatasetRef, TRAIN_SPLIT, VALIDATION_SPLIT,
    dataset::{
        check_name, file_extension, is_link, is_regular, load_manifest, manifest_file, resolve,
    },
    journal::{self, JournalWriter, Record, is_split_file, journal_file},
    unfinished::{self, State, checksum, dataset_folder, remove_left_over, remove_temporary},
};
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, OwnFile, OwnRemoval, RetryLimits,
    TEMPORARY_SUFFIX, printable, remove_own,
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

/// Removes the dataset of text `dataset` from its project: its manifest, the files in its
/// folder `data/<name>`, and the folder. Returns the number of files removed, the manifest
/// included.
///
/// Only what an import or a split made is removed, and only while it is unchanged: every
/// entry of the folder has to be a file the manifest names there, with the size and SHA-256
/// checksum it states. Anything else, also a file that was changed, is named in
/// [`DataError::NotOwnFile`], and then nothing at all is removed: what changed may be work of
/// the user. A file that is gone already is not missed. Temporary files a finished step could
/// not remove are removed first, as [`remove_left_over`] does.
///
/// A file the manifest names outside of `data/<name>` was not put there by an import or a
/// split, so it stays; so does the file the dataset was taken from, and every other dataset,
/// also one that was made from this one.
///
/// A removal that is ended in between leaves the dataset whole, or what
/// [`remove_unfinished`](crate::remove_unfinished) removes. A name with nothing under it gives
/// 0; an unfinished dataset is [`DataError::Unfinished`], one another step works on
/// [`DataError::StillRuns`], something EasyLabs did not make [`DataError::Foreign`], and a
/// media dataset [`DataError::NotText`] ([`remove_media`](crate::remove_media) removes it).
pub fn remove_dataset(dataset: &DatasetRef<'_>, limits: &DataLimits) -> Result<u64, DataError> {
    if !is_there(dataset, limits)? {
        return Ok(0);
    }
    let manifest = load_manifest(dataset, limits)?;
    remove_whole(dataset, Some(&manifest), limits)
}

/// Removes `dataset` as [`remove_dataset`] does, and also if its manifest makes no sense any
/// more ([`DataError::is_damaged_manifest`]). For a person who wants it gone and was told
/// that its files cannot be checked any more.
///
/// Without the manifest nothing says whether a file was changed. So only the manifest goes and
/// what every import and split calls its two parts: `train` and `validation`, as text or as
/// JSON Lines, in `data/<name>`. Anything else in that folder is named in
/// [`DataError::NotOwnFile`], and then nothing at all is removed.
///
/// A manifest that can be read is held to: then this is [`remove_dataset`].
pub fn remove_dataset_or_damaged(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<u64, DataError> {
    if !is_there(dataset, limits)? {
        return Ok(0);
    }
    match load_manifest(dataset, limits) {
        Ok(manifest) => remove_whole(dataset, Some(&manifest), limits),
        Err(error) if error.is_damaged_manifest() => remove_whole(dataset, None, limits),
        Err(error) => Err(error),
    }
}

/// Whether the project holds something with a manifest under the name of `dataset`; `false` if
/// it holds nothing. A stopped or running step and something foreign are errors.
fn is_there(dataset: &DatasetRef<'_>, limits: &DataLimits) -> Result<bool, DataError> {
    limits.check()?;
    let DatasetRef { project, name } = *dataset;
    check_name(name, limits)?;
    match unfinished::state(project, name, limits)? {
        State::Missing => Ok(false),
        State::Unfinished => Err(unfinished::not_finished(project, name, limits)),
        State::Foreign(path) => Err(DataError::Foreign { path }),
        State::Finished => Ok(true),
    }
}

/// Removes the manifest of `dataset`, its files and its folder; `manifest` is none if it is
/// damaged.
fn remove_whole(
    dataset: &DatasetRef<'_>,
    manifest: Option<&DatasetManifest>,
    limits: &DataLimits,
) -> Result<u64, DataError> {
    let DatasetRef { project, name } = *dataset;
    let journal_shown = journal_file(name);
    let journal_path = resolve(project, &journal_shown, limits)?;
    let still_runs = || DataError::StillRuns {
        dataset: name.to_owned(),
    };
    if journal::in_use(&journal_path) {
        return Err(still_runs());
    }
    let mut removed = 0;
    if journal::read(project, name, limits)?.is_some() {
        removed += match manifest {
            Some(_) => remove_left_over(dataset, limits)?,
            // The dataset has no file named as a temporary one, as far as anybody can tell.
            None => remove_temporary(dataset, &BTreeSet::new(), limits)?,
        };
    }
    let folder = own_folder(project, name, limits)?;
    let doomed = match &folder {
        Some(folder) => files_in(folder, dataset, manifest, limits)?,
        None => Vec::new(),
    };

    // Two removals at the same time: the one that makes the journal goes on.
    let journal = match JournalWriter::create(journal_path, journal_shown, name) {
        Err(DataError::Exists { .. }) => return Err(still_runs()),
        journal => journal?,
    };
    let mut removal = Removal {
        journal: Some(journal),
        begun: false,
    };
    if folder.is_some() {
        removal.note(&Record::Folder {
            path: dataset_folder(name),
        })?;
    }
    for file in &doomed {
        file.note(&mut removal)?;
    }
    removal.remove_manifest(project, name, limits)?;
    removed += 1;
    for file in &doomed {
        removal.point()?;
        removed += file.remove()?;
    }
    removal.point()?;
    if let Some(folder) = &folder {
        fs::remove_dir(folder).map_err(|error| {
            DataError::io_at(&dataset_folder(name), "removing the folder", &error)
        })?;
    }
    removal.point()?;
    removal.done()?;
    Ok(removed)
}

/// The folder `data/<name>` of `project`, if there is one. Something else of that name, also
/// a link to a folder, is [`DataError::NotOwnFile`].
fn own_folder(
    project: &Path,
    name: &str,
    limits: &DataLimits,
) -> Result<Option<PathBuf>, DataError> {
    let shown = dataset_folder(name);
    let folder = resolve(project, &shown, limits)?;
    match folder.symlink_metadata() {
        Ok(found) if found.is_dir() && !is_link(&found) => Ok(Some(folder)),
        Ok(_) => Err(DataError::NotOwnFile { path: shown }),
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => Ok(None),
        Err(error) => Err(DataError::io_at(&shown, "reading its metadata", &error)),
    }
}

/// Whether `file_name` is what every import and split calls one of the two parts it makes.
fn is_usual_file(file_name: &str) -> bool {
    [DatasetFormat::Text, DatasetFormat::JsonLines]
        .into_iter()
        .filter_map(|format| file_name.strip_suffix(file_extension(format)))
        .filter_map(|stem| stem.strip_suffix('.'))
        .any(|part| part == TRAIN_SPLIT || part == VALIDATION_SPLIT)
}

/// Every file in `folder`, the folder of `dataset`, if each of them is a file `manifest` names
/// there and unchanged since, or without a manifest one of the usual files; else the first that
/// is not, as [`DataError::NotOwnFile`].
fn files_in(
    folder: &Path,
    dataset: &DatasetRef<'_>,
    manifest: Option<&DatasetManifest>,
    limits: &DataLimits,
) -> Result<Vec<Doomed>, DataError> {
    let shown_folder = dataset_folder(dataset.name);
    let listing = |error| DataError::io_at(&shown_folder, "listing the folder", &error);
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(listing)? {
        let file_name = entry.map_err(listing)?.file_name();
        let file_name = file_name.to_string_lossy();
        let shown = format!("{shown_folder}/{file_name}");
        // A split file named as an import names it: the journal takes no other name.
        let is_own =
            |split: &&DatasetSplit| split.file == shown && is_split_file(&file_name, limits);
        let split = manifest.and_then(|manifest| manifest.splits.iter().find(is_own));
        let goes = split.is_some() || (manifest.is_none() && is_usual_file(&file_name));
        let own = if goes {
            Doomed::as_expected(dataset.project, &shown, split, limits)?
        } else {
            None
        };
        files.push(own.ok_or_else(|| DataError::NotOwnFile {
            path: format!("{shown_folder}/{}", printable(&file_name)),
        })?);
    }
    Ok(files)
}

/// A file of the dataset that goes with it.
struct Doomed {
    path: PathBuf,
    /// The file inside the project folder.
    shown: String,
    bytes: u64,
    sha256: String,
    /// Which file was looked at, if the system can tell files apart.
    own: Option<OwnFile>,
}

impl Doomed {
    /// The file `shown` of the project, or `None` if it is no regular file, or not what the
    /// manifest says in `split` any more; without that it goes as it is.
    fn as_expected(
        project: &Path,
        shown: &str,
        split: Option<&DatasetSplit>,
        limits: &DataLimits,
    ) -> Result<Option<Self>, DataError> {
        let path = resolve(project, shown, limits)?;
        let own = OwnFile::of_name(&path).ok();
        let found = path
            .symlink_metadata()
            .map_err(|error| DataError::io_at(shown, "reading its metadata", &error))?;
        let bytes = found.len();
        if !is_regular(&found) || split.is_some_and(|split| split.bytes != bytes) {
            return Ok(None);
        }
        let sha256 = checksum(&path, shown, bytes)?;
        let unchanged = split.is_none_or(|split| split.sha256 == sha256);
        Ok(unchanged.then(|| Self {
            path,
            shown: shown.to_owned(),
            bytes,
            sha256,
            own,
        }))
    }

    /// Names the file in the journal, as the step that made it named it: complete under a
    /// temporary name, which nothing has now, and given its own name from there.
    fn note(&self, removal: &mut Removal) -> Result<(), DataError> {
        let shown = &self.shown;
        let (folder, file) = shown.rsplit_once('/').unwrap_or(("", shown));
        let from = format!("{folder}/.{file}.0.0{TEMPORARY_SUFFIX}");
        removal.note(&Record::Written {
            path: from.clone(),
            bytes: self.bytes,
            sha256: self.sha256.clone(),
        })?;
        removal.note(&Record::Name {
            path: shown.clone(),
            from,
        })
    }

    /// Removes the file, unless another one has its name since it was looked at. Returns how
    /// many files that were: none if it is gone already.
    fn remove(&self) -> Result<u64, DataError> {
        let shown = &self.shown;
        let failed = |error| DataError::io_at(shown, "removing the file", &error);
        let Some(own) = self.own else {
            return fs::remove_file(&self.path).map(|()| 1).map_err(failed);
        };
        match remove_own(&self.path, own, &RetryLimits::default()).map_err(failed)? {
            OwnRemoval::Removed => Ok(1),
            OwnRemoval::Gone => Ok(0),
            OwnRemoval::NotOurs => Err(DataError::NotOwnFile {
                path: shown.clone(),
            }),
        }
    }
}

/// A removal on its way, with its journal. As long as the manifest is there, giving up takes
/// the journal away again, and the dataset is whole; from then on the journal stays until
/// everything it names is gone.
struct Removal {
    journal: Option<JournalWriter>,
    /// Whether the manifest is gone, so that there is no way back.
    begun: bool,
}

impl Removal {
    /// Writes `record` to the journal, flushed, before anything it names is removed.
    fn note(&mut self, record: &Record) -> Result<(), DataError> {
        self.point()?;
        if let Some(journal) = &mut self.journal {
            journal.append(record)?;
        }
        self.point()
    }

    /// Removes the manifest of the dataset `name`.
    fn remove_manifest(
        &mut self,
        project: &Path,
        name: &str,
        limits: &DataLimits,
    ) -> Result<(), DataError> {
        let shown = manifest_file(name);
        let path = resolve(project, &shown, limits)?;
        let failed = |error| DataError::io_at(&shown, "removing the file", &error);
        match OwnFile::of_name(&path) {
            Ok(own) => match remove_own(&path, own, &RetryLimits::default()).map_err(failed)? {
                OwnRemoval::Removed | OwnRemoval::Gone => {}
                OwnRemoval::NotOurs => return Err(DataError::NotOwnFile { path: shown }),
            },
            Err(_) => fs::remove_file(&path).map_err(failed)?,
        }
        self.begun = true;
        Ok(())
    }

    /// Everything the journal names is gone: the journal goes last.
    fn done(mut self) -> Result<(), DataError> {
        let Some(journal) = self.journal.take() else {
            return Ok(());
        };
        let shown = journal.shown().to_owned();
        journal
            .remove()
            .map_err(|error| DataError::io_at(&shown, "removing the file", &error))
    }

    /// A place where a test can end the removal as if the program had been killed.
    #[cfg(test)]
    fn point(&mut self) -> Result<(), DataError> {
        if crate::publish::crash::now() {
            // Closes the journal and leaves it, as the end of the program does.
            drop(self.journal.take());
            return Err(DataError::Cancelled);
        }
        Ok(())
    }

    #[cfg(not(test))]
    #[allow(clippy::unnecessary_wraps, clippy::unused_self)]
    fn point(&mut self) -> Result<(), DataError> {
        Ok(())
    }
}

impl Drop for Removal {
    /// The removal was given up. While the manifest is there nothing is gone yet, and the
    /// journal would only name files that stay.
    fn drop(&mut self) {
        if !self.begun
            && let Some(journal) = self.journal.take()
        {
            // A journal that cannot be removed does no harm next to its manifest: the
            // dataset is finished all the same, and the next removal takes it away.
            let _ = journal.remove();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Content, HoldOut, ImportRequest, Progress, check_dataset, import_in_parts, list_datasets,
        publish::crash, remove_unfinished,
    };
    use easylabs_ir::{
        DatasetFormat, Hardware, SafetyProfile,
        faults::{FileSystem, on_this_thread},
    };
    use std::{io, ops::ControlFlow};

    fn limits() -> DataLimits {
        DataLimits {
            project: SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 }),
            max_file_bytes: 1 << 20,
            max_line_bytes: 1 << 10,
            max_entries: 1 << 16,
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

    fn go(_: Progress) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    /// A project with the dataset `d` in two parts.
    struct Scratch {
        root: PathBuf,
        project: PathBuf,
    }

    impl Scratch {
        fn new(test: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "easylabs-data-remove-{test}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            let project = root.join("project");
            fs::create_dir_all(&project).unwrap();
            let lines: String = (0..40).map(|number| format!("line {number}\n")).collect();
            fs::write(root.join("source.txt"), lines).unwrap();
            let scratch = Self { root, project };
            scratch.import();
            scratch
        }

        fn import(&self) {
            let request = ImportRequest {
                source: &self.root.join("source.txt"),
                project: &self.project,
                name: "d",
                split: "train",
                format: DatasetFormat::Text,
                content: &Content::Any,
            };
            import_in_parts(&request, &HoldOut::default(), &limits(), &mut go).unwrap();
        }

        fn dataset(&self) -> DatasetRef<'_> {
            DatasetRef {
                project: &self.project,
                name: "d",
            }
        }

        fn remove(&self) -> Result<u64, DataError> {
            remove_dataset(&self.dataset(), &limits())
        }

        fn state(&self) -> State {
            unfinished::state(&self.project, "d", &limits()).unwrap()
        }

        /// Whether the dataset is there with every file as its manifest says.
        fn is_whole(&self) -> bool {
            check_dataset(&self.dataset(), &Content::Any, &limits(), &mut go).is_ok()
        }

        /// What is in the data folder, and in the folder of the dataset, sorted.
        fn names(&self) -> Vec<String> {
            let mut names = Vec::new();
            for folder in ["data", "data/d"] {
                let Ok(entries) = fs::read_dir(self.project.join(folder)) else {
                    continue;
                };
                names.extend(entries.map(|entry| {
                    let name = entry.unwrap().file_name();
                    format!("{folder}/{}", name.to_string_lossy())
                }));
            }
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_removal_ended_anywhere_leaves_the_dataset_whole_or_a_rest_that_can_be_removed() {
        for at in 0.. {
            let scratch = Scratch::new("anywhere");
            crash::arm(at);
            let result = scratch.remove();
            let places = crash::disarm();
            if result.is_ok() {
                assert_eq!(result, Ok(3));
                assert!(scratch.names().is_empty(), "{:?}", scratch.names());
                // The journal, both files, the folder and the journal again take places.
                assert!(at >= places && places >= 14, "{at}: {places}");
                return;
            }
            assert_eq!(result, Err(DataError::Cancelled), "{at}");
            match scratch.state() {
                State::Finished => {
                    // Nothing is gone, and it can be removed as if nothing had happened.
                    assert!(scratch.is_whole(), "{at}");
                    scratch.remove().unwrap();
                }
                State::Unfinished => {
                    // Never a dataset without its files: it is told as what it is.
                    let listed = list_datasets(&scratch.project, &limits()).unwrap();
                    let error = listed.datasets[0].manifest.as_ref().unwrap_err();
                    assert_eq!(error.code(), "EL-DATA-019", "{at}");
                    let again = scratch.remove().unwrap_err();
                    assert_eq!(again.code(), "EL-DATA-019", "{at}");
                    remove_unfinished(&scratch.dataset(), &limits()).unwrap();
                }
                other => panic!("{at}: {other:?}"),
            }
            assert!(scratch.names().is_empty(), "{at}: {:?}", scratch.names());
            // The name is free again.
            scratch.import();
            assert!(scratch.is_whole(), "{at}");
        }
    }

    /// The same for one whose manifest is damaged, also if a removal before was ended while
    /// the manifest was still there.
    #[test]
    fn a_removal_of_a_damaged_dataset_ended_anywhere_can_be_finished() {
        for at in 0.. {
            let scratch = Scratch::new("damaged-anywhere");
            fs::write(scratch.project.join("data/d.json"), b"{").unwrap();
            let remove = || remove_dataset_or_damaged(&scratch.dataset(), &limits());
            crash::arm(at);
            let result = remove();
            crash::disarm();
            if result.is_ok() {
                assert_eq!(result, Ok(3));
                assert!(scratch.names().is_empty(), "{:?}", scratch.names());
                return;
            }
            assert_eq!(result, Err(DataError::Cancelled), "{at}");
            match scratch.state() {
                State::Finished => {
                    assert!(scratch.project.join("data/d/train.txt").is_file(), "{at}");
                    remove().unwrap();
                }
                State::Unfinished => {
                    remove_unfinished(&scratch.dataset(), &limits()).unwrap();
                }
                other => panic!("{at}: {other:?}"),
            }
            assert!(scratch.names().is_empty(), "{at}: {:?}", scratch.names());
        }
    }

    /// The real file system, on which the file named `held` cannot be removed.
    fn holding(held: &'static str) -> FileSystem {
        FileSystem {
            remove: Box::new(move |path| {
                if path.ends_with(held) {
                    Err(io::Error::other("another program holds it"))
                } else {
                    fs::remove_file(path)
                }
            }),
            ..FileSystem::default()
        }
    }

    #[test]
    fn a_manifest_that_cannot_be_removed_keeps_the_whole_dataset() {
        let scratch = Scratch::new("held-manifest");
        let before = scratch.names();
        let error = on_this_thread(holding("d.json"), || scratch.remove()).unwrap_err();
        assert!(
            matches!(&error, DataError::Io { path, .. } if path == "data/d.json"),
            "{error:?}"
        );
        assert_eq!(scratch.names(), before);
        assert!(scratch.is_whole());
        assert_eq!(scratch.remove(), Ok(3));
    }

    #[test]
    fn a_file_that_cannot_be_removed_is_named_and_the_rest_can_be_removed_later() {
        let scratch = Scratch::new("held-file");
        let error = on_this_thread(holding("validation.txt"), || scratch.remove()).unwrap_err();
        assert!(
            matches!(&error, DataError::Io { path, .. } if path == "data/d/validation.txt"),
            "{error:?}"
        );
        assert_eq!(scratch.state(), State::Unfinished);
        remove_unfinished(&scratch.dataset(), &limits()).unwrap();
        assert!(scratch.names().is_empty(), "{:?}", scratch.names());
    }

    #[test]
    fn a_dataset_another_step_works_on_is_left_to_it() {
        let scratch = Scratch::new("at-once");
        let shown = journal_file("d");
        let path = resolve(&scratch.project, &shown, &limits()).unwrap();
        let other = JournalWriter::create(path, shown, "d").unwrap();
        let error = scratch.remove().unwrap_err();
        assert_eq!(error.code(), "EL-DATA-041", "{error:?}");
        assert!(scratch.project.join("data/d/train.txt").is_file());
        // The other one was ended before it removed anything.
        drop(other);
        assert!(scratch.is_whole());
        scratch.remove().unwrap();
        assert!(scratch.names().is_empty(), "{:?}", scratch.names());
    }
}
