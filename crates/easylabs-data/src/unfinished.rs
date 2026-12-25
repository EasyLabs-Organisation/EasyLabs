//! What an import or a split leaves when it is stopped before its manifest is written, a
//! removal when it is stopped after the manifest is gone, or a step when a temporary file
//! cannot be removed once its file has its name.
//!
//! An import or a split writes its journal (see `journal`) before anything else and the
//! manifest `data/<name>.json` last. If the program is ended in between, the journal stays
//! without a manifest: such a dataset is listed as [`DataError::Unfinished`], a new import
//! or split under its name is refused with that error instead of a bare "exists", and
//! [`remove_unfinished`] removes what the journal proves the step created. A temporary file
//! that a finished step could not remove is named in its report and removed later by
//! [`remove_left_over`].
//!
//! Nothing else is ever removed. A folder `data/<name>` without a journal was not made by
//! an import or a split of this EasyLabs, or by one of a version before the journal: it is
//! [`DataError::Foreign`], it is neither used nor removed, and no dataset can be created
//! under its name until the user moves it away.

use crate::{
    DataError, DataLimits, DatasetRef,
    dataset::{
        DATA_FOLDER, check_name, check_spelling, is_link, is_regular, manifest_file, resolve,
    },
    journal::{self, Evidence, Journal, journal_file},
    media::dataset_files,
};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

/// The folder of the dataset `name` inside the project folder.
pub(crate) fn dataset_folder(name: &str) -> String {
    format!("{DATA_FOLDER}/{name}")
}

/// What the project holds under the name of a dataset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    /// Nothing.
    Missing,
    /// A manifest: the dataset is finished, or what is there is checked as its manifest.
    Finished,
    /// A journal without a finished manifest: an import, a split or a removal was stopped.
    Unfinished,
    /// Something that no step of EasyLabs can be proven to have made, at this path.
    Foreign(String),
}

/// What `project` holds under the dataset name `name`, which has to be checked already.
///
/// A manifest makes a finished dataset, unless it is the empty file a step creates for a
/// moment to hold the name while its journal is there. Without a manifest, a journal makes
/// an unfinished dataset, and a folder or file of the name without one is foreign. A name
/// that differs only in case from one in `data` is [`DataError::NameCase`].
pub(crate) fn state(project: &Path, name: &str, limits: &DataLimits) -> Result<State, DataError> {
    check_spelling(project, name, limits)?;
    state_as_spelled(project, name, limits)
}

/// [`state`] without the check of the spelling, for a caller that checked it.
pub(crate) fn state_as_spelled(
    project: &Path,
    name: &str,
    limits: &DataLimits,
) -> Result<State, DataError> {
    let journal_shown = journal_file(name);
    let journal = match metadata(project, &journal_shown, limits)? {
        Some(found) if is_regular(&found) => true,
        Some(_) => return Ok(State::Foreign(journal_shown)),
        None => false,
    };
    let manifest_shown = manifest_file(name);
    if let Some(found) = metadata(project, &manifest_shown, limits)? {
        let holds_the_name = journal && is_regular(&found) && found.len() == 0;
        return Ok(if holds_the_name {
            State::Unfinished
        } else {
            State::Finished
        });
    }
    if journal {
        return Ok(State::Unfinished);
    }
    let folder_shown = dataset_folder(name);
    if metadata(project, &folder_shown, limits)?.is_some() {
        return Ok(State::Foreign(folder_shown));
    }
    Ok(State::Missing)
}

/// The metadata of `relative` in the project, without following a link, if it exists.
fn metadata(
    project: &Path,
    relative: &str,
    limits: &DataLimits,
) -> Result<Option<fs::Metadata>, DataError> {
    let path = resolve(project, relative, limits)?;
    match path.symlink_metadata() {
        Ok(found) => Ok(Some(found)),
        Err(error) if easylabs_ir::nothing_at(&path, &error) => Ok(None),
        Err(error) => Err(DataError::io_at(relative, "reading its metadata", &error)),
    }
}

/// Why the dataset `name` of `project`, whose state is [`State::Unfinished`], cannot be used:
/// [`DataError::StillRuns`] while the step that makes it runs, [`DataError::Unfinished`] once
/// that was stopped.
pub(crate) fn not_finished(project: &Path, name: &str, limits: &DataLimits) -> DataError {
    let dataset = name.to_owned();
    match resolve(project, &journal_file(name), limits) {
        Ok(journal) if journal::in_use(&journal) => DataError::StillRuns { dataset },
        Ok(_) => DataError::Unfinished { dataset },
        Err(error) => error,
    }
}

/// Fails unless no dataset and nothing else has the name `name` in `project`: a finished
/// dataset is [`DataError::Exists`], one that is being made [`DataError::StillRuns`], one
/// whose step was stopped [`DataError::Unfinished`], anything else [`DataError::Foreign`].
pub(crate) fn refuse_taken(
    project: &Path,
    name: &str,
    limits: &DataLimits,
) -> Result<(), DataError> {
    match state(project, name, limits)? {
        State::Missing => Ok(()),
        State::Finished => Err(DataError::Exists {
            path: manifest_file(name),
        }),
        State::Unfinished => Err(not_finished(project, name, limits)),
        State::Foreign(path) => Err(DataError::Foreign { path }),
    }
}

/// What an import, a split or a removal that has no finished manifest is
/// ([`unfinished_step`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnfinishedStep {
    /// It still runs, in this program or another one; nothing of it is left behind.
    Running,
    /// An import of pictures, sounds or videos that was stopped.
    Media,
    /// Any other step that was stopped: an import, a split or a removal of text, or one that
    /// was stopped before it said what it takes in, and so before it created anything.
    Other,
}

/// What the unfinished import or split of `dataset` is, as its journal says. A journal that
/// cannot be trusted is [`DataError::Journal`]; a name without a journal counts as
/// [`UnfinishedStep::Other`].
pub fn unfinished_step(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<UnfinishedStep, DataError> {
    limits.check()?;
    let DatasetRef { project, name } = *dataset;
    check_name(name, limits)?;
    if journal::in_use(&resolve(project, &journal_file(name), limits)?) {
        return Ok(UnfinishedStep::Running);
    }
    let media = journal::read(project, name, limits)?.is_some_and(|(_, journal)| journal.media);
    Ok(if media {
        UnfinishedStep::Media
    } else {
        UnfinishedStep::Other
    })
}

/// Removes what an import or a split of `dataset` left when it was stopped before its
/// manifest was finished, or a removal once the manifest was gone, and returns the number of
/// files removed, the journal included.
///
/// Only what the journal of the step names is removed, and only while it still is what the
/// step made: a complete file with the size and SHA-256 checksum the journal states, a
/// file that was being written with the creation time the journal states (where the file
/// system keeps none, only while it is empty), a file that was only announced or that held
/// a name for a moment as long as it is empty. Then the folder `data/<name>`, if the journal says the step created
/// it, and last the journal.
///
/// If anything is in doubt, nothing at all is removed: a file in the folder that the
/// journal does not name, or one that changed since, a link, or more entries than
/// `limits.project.files.max_entries`, is named in [`DataError::NotOwnFile`]; a journal
/// that cannot be read as one of this dataset is [`DataError::Journal`]. A folder without a
/// journal is [`DataError::Foreign`]; a finished dataset is [`DataError::Exists`]; a name
/// under which nothing is left gives 0. The journal of a step that is still running cannot
/// be read, which is [`DataError::Io`]. A step that gets done while this call begins keeps
/// its dataset.
pub fn remove_unfinished(dataset: &DatasetRef<'_>, limits: &DataLimits) -> Result<u64, DataError> {
    remove_unfinished_with(dataset, limits, || {})
}

/// Whether the name `name` of `project` holds a step that has no finished manifest. `false`
/// if nothing has the name; a finished dataset and something foreign are errors.
fn is_unfinished(project: &Path, name: &str, limits: &DataLimits) -> Result<bool, DataError> {
    match state(project, name, limits)? {
        State::Missing => Ok(false),
        State::Unfinished => Ok(true),
        State::Finished => Err(DataError::Exists {
            path: manifest_file(name),
        }),
        State::Foreign(path) => Err(DataError::Foreign { path }),
    }
}

/// [`remove_unfinished`], which calls `between` after it looked at the state of the dataset and
/// before it reads the journal.
fn remove_unfinished_with(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
    between: impl FnOnce(),
) -> Result<u64, DataError> {
    limits.check()?;
    let DatasetRef { project, name } = *dataset;
    check_name(name, limits)?;
    if !is_unfinished(project, name, limits)? {
        return Ok(0);
    }
    between();
    let Some((journal_path, journal)) = journal::read(project, name, limits)? else {
        // The journal went away since the state was taken: another removal was faster, or the
        // step got done.
        return Ok(0);
    };
    // The step may have ended since the state was taken, with its dataset done and a journal
    // that stays for a temporary file. No step holds the journal that was read, so the state is
    // final now.
    if !is_unfinished(project, name, limits)? {
        return Ok(0);
    }
    let mut doomed = Vec::new();
    let folder_shown = dataset_folder(name);
    let folder = resolve(project, &folder_shown, limits)?;
    let in_folder = match folder.symlink_metadata() {
        Ok(found) if found.is_dir() && !is_link(&found) => true,
        Ok(_) => return Err(DataError::NotOwnFile { path: folder_shown }),
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => false,
        Err(error) => {
            return Err(DataError::io_at(
                &folder_shown,
                "reading its metadata",
                &error,
            ));
        }
    };
    if in_folder {
        if !journal.folder {
            return Err(DataError::NotOwnFile { path: folder_shown });
        }
        let most = limits.max_folder_entries();
        let listing = fs::read_dir(&folder)
            .map_err(|error| DataError::io_at(&folder_shown, "listing the folder", &error))?;
        for entry in listing {
            let entry = entry
                .map_err(|error| DataError::io_at(&folder_shown, "listing the folder", &error))?;
            let file_name = entry.file_name();
            let shown = format!("{folder_shown}/{}", file_name.to_string_lossy());
            if file_name.to_str().is_none() || doomed.len() >= most {
                return Err(DataError::NotOwnFile { path: shown });
            }
            match proven(project, &shown, &journal, limits)? {
                Some(path) => doomed.push((path, shown)),
                None => return Err(DataError::NotOwnFile { path: shown }),
            }
        }
    }
    // The files next to the folder: the manifest and its temporary files.
    let inside = format!("{folder_shown}/");
    for shown in journal
        .files
        .keys()
        .filter(|path| !path.starts_with(&inside))
    {
        if let Some(path) = proven(project, shown, &journal, limits)? {
            doomed.push((path, shown.clone()));
        }
    }
    let mut removed = remove_files(&doomed)?;
    if in_folder {
        fs::remove_dir(&folder)
            .map_err(|error| DataError::io_at(&folder_shown, "removing the folder", &error))?;
    }
    fs::remove_file(&journal_path)
        .map_err(|error| DataError::io_at(&journal_file(name), "removing the file", &error))?;
    removed += 1;
    Ok(removed)
}

/// Removes the temporary files a finished import or split of `dataset` could not remove
/// when it was done (they are listed in its report as `left_over`), and returns the number
/// of files removed, its journal included.
///
/// Such files are named in the journal the step then kept. Removed are only the temporary
/// files it names that are still what the step made (see [`remove_unfinished`]) and whose
/// names have the exact form of the temporary files of a step, then the journal. The
/// dataset itself is never touched: its manifest, the files the manifest names and any
/// other file the journal names under a final name stay. Without a journal nothing is removed and the result is 0; a file that is in
/// doubt is named in [`DataError::NotOwnFile`] and nothing is removed. An unfinished dataset
/// is [`DataError::Unfinished`]: [`remove_unfinished`] removes it as a whole. One that is
/// being made is [`DataError::StillRuns`].
pub fn remove_left_over(dataset: &DatasetRef<'_>, limits: &DataLimits) -> Result<u64, DataError> {
    limits.check()?;
    let DatasetRef { project, name } = *dataset;
    check_name(name, limits)?;
    match state(project, name, limits)? {
        State::Unfinished => return Err(not_finished(project, name, limits)),
        State::Foreign(path) => return Err(DataError::Foreign { path }),
        State::Missing | State::Finished => {}
    }
    remove_temporary(dataset, &dataset_files(dataset, limits)?, limits)
}

/// Removes the temporary files the journal of `dataset` names, except those among `own`, the
/// files of the dataset, and the journal: what [`remove_left_over`] does for a dataset whose
/// name and state are checked.
pub(crate) fn remove_temporary(
    dataset: &DatasetRef<'_>,
    own: &BTreeSet<String>,
    limits: &DataLimits,
) -> Result<u64, DataError> {
    let DatasetRef { project, name } = *dataset;
    let Some((journal_path, journal)) = journal::read(project, name, limits)? else {
        return Ok(0);
    };
    let mut doomed = Vec::new();
    for (shown, evidence) in &journal.files {
        // Only a temporary file of the step: named so by the journal, not as a final name,
        // and named exactly as the step names its temporary files.
        let temporary = evidence.named_from.is_none()
            && shown
                .rsplit_once('/')
                .and_then(|(_, file)| journal::temporary_of(file))
                .is_some();
        if own.contains(shown) || !temporary {
            continue;
        }
        // A file that is gone needs no removing; one that cannot be described is an error.
        if let Some(path) = proven(project, shown, &journal, limits)? {
            doomed.push((path, shown.clone()));
        }
    }
    let mut removed = remove_files(&doomed)?;
    fs::remove_file(&journal_path)
        .map_err(|error| DataError::io_at(&journal_file(name), "removing the file", &error))?;
    removed += 1;
    Ok(removed)
}

/// The path of the file `shown`, if the journal proves that the step made it as it is now,
/// or `None` if it does not exist. A file the journal does not name, or that is no longer
/// what the step made, is [`DataError::NotOwnFile`].
fn proven(
    project: &Path,
    shown: &str,
    journal: &Journal,
    limits: &DataLimits,
) -> Result<Option<PathBuf>, DataError> {
    let refused = || DataError::NotOwnFile {
        path: shown.to_owned(),
    };
    let path = resolve(project, shown, limits)?;
    let found = match path.symlink_metadata() {
        Ok(found) => found,
        Err(error) if easylabs_ir::nothing_at(&path, &error) => return Ok(None),
        Err(error) => return Err(DataError::io_at(shown, "reading its metadata", &error)),
    };
    let Some(evidence) = journal.files.get(shown) else {
        return Err(refused());
    };
    if !is_regular(&found) {
        return Err(refused());
    }
    let complete = |written: &(u64, String)| -> Result<bool, DataError> {
        let (bytes, sha256) = written;
        Ok(found.len() == *bytes && checksum(&path, shown, *bytes)? == *sha256)
    };
    let ours = match evidence {
        // A final name: the empty file that held it, or the complete file it was given. A
        // step names only a complete file, so without the size and checksum of the temporary
        // file the name proves nothing.
        Evidence {
            named_from: Some(from),
            ..
        } => match journal.files.get(from).and_then(|of| of.written.as_ref()) {
            Some(written) => found.len() == 0 || complete(written)?,
            None => false,
        },
        Evidence {
            written: Some(written),
            ..
        } => complete(written)?,
        // A file that was being written: by its creation time where the file system keeps
        // one. A journal that leaves out a time the file system keeps, or states one it does
        // not keep, proves nothing. Where creation times are kept by neither, nothing can
        // take their place while the file is written: the file counts only while it is
        // still empty, like one that was only announced (a complete one counts by its size
        // and checksum above), and anything else stays for the user.
        Evidence {
            opened: Some(stated),
            ..
        } => match (stated, journal::Birth::of(&found)) {
            (Some(stated), Some(now)) => *stated == now,
            (None, None) => found.len() == 0,
            (Some(_), None) | (None, Some(_)) => false,
        },
        Evidence { opened: None, .. } => found.len() == 0,
    };
    if ours { Ok(Some(path)) } else { Err(refused()) }
}

/// The SHA-256 checksum of the file at `path`, shown as `shown`, of which at most `bytes`
/// bytes are read.
pub(crate) fn checksum(path: &Path, shown: &str, bytes: u64) -> Result<String, DataError> {
    use sha2::{Digest, Sha256};
    let mut file = File::open(path)
        .map_err(|error| DataError::io_at(shown, "opening the file", &error))?
        .take(bytes);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(DataError::io_at(shown, "reading the file", &error)),
        };
        hasher.update(buffer.get(..count).unwrap_or_default());
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Removes the files `doomed`, each with the path messages name it by, and returns their
/// number.
fn remove_files(doomed: &[(PathBuf, String)]) -> Result<u64, DataError> {
    let mut removed = 0;
    for (path, shown) in doomed {
        fs::remove_file(path)
            .map_err(|error| DataError::io_at(shown, "removing the file", &error))?;
        removed += 1;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Content, HoldOut, ImportRequest, SplitOptions, SplitRequest, SplitUnit, check_dataset,
        import_dataset, import_in_parts, list_datasets, publish::crash, split_dataset,
    };
    use easylabs_ir::{DatasetFormat, Hardware, SafetyProfile};
    use std::{fmt::Write as _, ops::ControlFlow};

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

    fn go(_: crate::Progress) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    /// A new folder with an empty `project` folder and a source file next to it.
    struct Scratch {
        root: PathBuf,
        project: PathBuf,
        source: PathBuf,
    }

    impl Scratch {
        fn new(test: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "easylabs-data-unfinished-{test}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            let project = root.join("project");
            fs::create_dir_all(&project).unwrap();
            let mut text = String::new();
            for number in 0..40 {
                writeln!(text, "{{\"n\":{number}}}").unwrap();
            }
            let source = root.join("source.jsonl");
            fs::write(&source, text).unwrap();
            Self {
                root,
                project,
                source,
            }
        }

        fn request<'a>(&'a self, name: &'a str) -> ImportRequest<'a> {
            ImportRequest {
                source: &self.source,
                project: &self.project,
                name,
                split: "train",
                format: DatasetFormat::JsonLines,
                content: &Content::Any,
            }
        }

        fn import(&self, name: &str) -> Result<(), DataError> {
            import_dataset(&self.request(name), &limits(), &mut go).map(|_| ())
        }

        fn import_in_parts(&self) -> Result<(), DataError> {
            let hold_out = HoldOut::default();
            import_in_parts(&self.request("d"), &hold_out, &limits(), &mut go).map(|_| ())
        }

        fn split(&self) -> Result<(), DataError> {
            split_dataset(
                &SplitRequest {
                    source: self.dataset("whole"),
                    split: "train",
                    content: &Content::Any,
                    target: "d",
                    options: SplitOptions {
                        seed: 3,
                        validation_per_mille: 250,
                        unit: SplitUnit::Entries,
                        deduplicate: false,
                    },
                },
                &limits(),
                &mut go,
            )
            .map(|_| ())
        }

        fn dataset<'a>(&'a self, name: &'a str) -> DatasetRef<'a> {
            DatasetRef {
                project: &self.project,
                name,
            }
        }

        /// Every file and folder below the project folder, relative, sorted.
        fn tree(&self) -> Vec<String> {
            fn walk(root: &Path, folder: &Path, found: &mut Vec<String>) {
                for entry in fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    let relative = path
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    if path.is_dir() {
                        found.push(format!("{relative}/"));
                        walk(root, &path, found);
                    } else {
                        found.push(relative);
                    }
                }
            }
            let mut found = Vec::new();
            walk(&self.project, &self.project, &mut found);
            found.sort();
            found
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// Ends `step` at every place a killed program could end it, one after the other, and
    /// checks what is left each time: a finished dataset whose left-overs can be removed,
    /// or an unfinished one that is removed completely, or nothing; never anything else.
    fn end_everywhere(
        test: &str,
        prepare: impl Fn(&Scratch),
        step: impl Fn(&Scratch) -> Result<(), DataError>,
    ) -> usize {
        for at in 0.. {
            let scratch = Scratch::new(test);
            prepare(&scratch);
            let before = scratch.tree();
            crash::arm(at);
            let result = step(&scratch);
            let places = crash::disarm();
            if result.is_ok() {
                assert!(at >= places, "{at}: the step ran past its end");
                assert!(at > 0);
                return at;
            }
            assert_eq!(result, Err(DataError::Cancelled), "{at}");
            let listed = list_datasets(&scratch.project, &limits()).unwrap();
            let listed = listed.datasets.iter().find(|listed| listed.name == "d");
            match state(&scratch.project, "d", &limits()).unwrap() {
                State::Finished => {
                    assert!(listed.unwrap().manifest.is_ok(), "{at}");
                    check_dataset(&scratch.dataset("d"), &Content::Any, &limits(), &mut go)
                        .unwrap();
                    let finished = scratch.tree();
                    remove_left_over(&scratch.dataset("d"), &limits()).unwrap();
                    let journal = journal_file("d");
                    let expected: Vec<String> = finished
                        .into_iter()
                        .filter(|path| *path != journal)
                        .collect();
                    assert_eq!(scratch.tree(), expected, "{at}");
                    assert!(
                        expected.iter().all(|path| !path.ends_with(".tmp")),
                        "{at}: {expected:?}"
                    );
                }
                State::Unfinished => {
                    let error = listed.unwrap().manifest.as_ref().unwrap_err();
                    assert_eq!(error.code(), "EL-DATA-019", "{at}");
                    assert_eq!(step(&scratch).unwrap_err().code(), "EL-DATA-019", "{at}");
                    assert!(remove_unfinished(&scratch.dataset("d"), &limits()).unwrap() >= 1);
                    let mut left = scratch.tree();
                    left.retain(|path| !before.contains(path));
                    assert!(left.is_empty() || left == ["data/"], "{at}: {left:?}");
                    step(&scratch).unwrap();
                }
                State::Missing => {
                    assert!(listed.is_none(), "{at}");
                    let mut left = scratch.tree();
                    left.retain(|path| !before.contains(path));
                    assert!(left.is_empty() || left == ["data/"], "{at}: {left:?}");
                    step(&scratch).unwrap();
                }
                State::Foreign(path) => panic!("{at}: {path} is foreign"),
            }
        }
        unreachable!()
    }

    #[test]
    fn an_import_ended_anywhere_leaves_a_dataset_or_what_can_be_removed_completely() {
        let places = end_everywhere("import", |_| {}, |scratch| scratch.import("d"));
        // The journal, the folder, the copy and the manifest each take places.
        assert!(places >= 18, "{places}");
    }

    #[test]
    fn a_split_ended_anywhere_leaves_a_dataset_or_what_can_be_removed_completely() {
        let places = end_everywhere(
            "split",
            |scratch| scratch.import("whole").unwrap(),
            Scratch::split,
        );
        assert!(places >= 24, "{places}");
    }

    #[test]
    fn an_import_in_parts_ended_anywhere_leaves_a_dataset_or_what_can_be_removed_completely() {
        let places = end_everywhere("parts", |_| {}, Scratch::import_in_parts);
        assert!(places >= 24, "{places}");
    }

    /// Ends an import of `d` right after the journal record `record` was written.
    fn ended_after(scratch: &Scratch, record: &str) {
        for at in 0.. {
            crash::arm(at);
            let result = scratch.import("d");
            crash::disarm();
            assert!(result.is_err(), "the import has no record {record}");
            let text =
                fs::read_to_string(scratch.project.join(journal_file("d"))).unwrap_or_default();
            if text
                .lines()
                .last()
                .is_some_and(|line| line.contains(record))
            {
                return;
            }
            let _ = fs::remove_dir_all(scratch.project.join("data"));
        }
    }

    /// The temporary copy of an import ended after its copy was complete.
    fn the_copy(scratch: &Scratch) -> PathBuf {
        fs::read_dir(scratch.project.join("data/d"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.to_string_lossy().ends_with(".tmp"))
            .unwrap()
    }

    #[test]
    fn a_complete_file_that_changed_after_the_journal_is_left_alone() {
        for change in ["other content, same size?", "short", ""] {
            let scratch = Scratch::new("changed");
            ended_after(&scratch, "\"written\"");
            let copy = the_copy(&scratch);
            let size = fs::metadata(&copy).unwrap().len() as usize;
            let mut bytes = change.as_bytes().to_vec();
            if change.ends_with('?') {
                bytes = vec![b'x'; size];
            }
            fs::write(&copy, &bytes).unwrap();
            let before = scratch.tree();
            let error = remove_unfinished(&scratch.dataset("d"), &limits()).unwrap_err();
            assert_eq!(error.code(), "EL-DATA-025", "{change}: {error:?}");
            assert_eq!(scratch.tree(), before, "{change}");
        }
    }

    #[test]
    fn a_file_being_written_counts_by_its_creation_time() {
        let scratch = Scratch::new("birth");
        ended_after(&scratch, "\"opened\"");
        let journal_path = scratch.project.join(journal_file("d"));
        let text = fs::read_to_string(&journal_path).unwrap();
        let (_, journal) = journal::read(&scratch.project, "d", &limits())
            .unwrap()
            .unwrap();
        let Some((
            _,
            Evidence {
                opened: Some(Some(birth)),
                ..
            },
        )) = journal.files.iter().next()
        else {
            panic!("no creation time in {text}");
        };
        // The journal states another creation time than the file has: it is not the file
        // the step created.
        let other = text.replace(
            &format!("\"nanos\":{}", birth.nanos),
            &format!("\"nanos\":{}", (birth.nanos + 1) % 1_000_000_000),
        );
        fs::write(&journal_path, other).unwrap();
        let before = scratch.tree();
        let error = remove_unfinished(&scratch.dataset("d"), &limits()).unwrap_err();
        assert_eq!(error.code(), "EL-DATA-025", "{error:?}");
        assert_eq!(scratch.tree(), before);
        // With the true time it is removed.
        fs::write(&journal_path, text).unwrap();
        remove_unfinished(&scratch.dataset("d"), &limits()).unwrap();
        assert_eq!(scratch.tree(), ["data/"]);
    }

    #[test]
    fn the_empty_manifest_that_held_the_name_is_removed_with_the_rest() {
        // Without hard links a step holds the name of the manifest with an empty file for a
        // moment; a program killed then leaves it.
        let scratch = Scratch::new("claim");
        ended_after(&scratch, "\"name\":{\"path\":\"data/d.json\"");
        fs::write(scratch.project.join("data/d.json"), b"").unwrap();
        assert_eq!(
            state(&scratch.project, "d", &limits()).unwrap(),
            State::Unfinished
        );
        remove_unfinished(&scratch.dataset("d"), &limits()).unwrap();
        assert_eq!(scratch.tree(), ["data/"]);
        // A manifest with content is never taken for one.
        let scratch = Scratch::new("claim-full");
        ended_after(&scratch, "\"name\":{\"path\":\"data/d.json\"");
        fs::write(scratch.project.join("data/d.json"), b"{}").unwrap();
        let before = scratch.tree();
        let error = remove_unfinished(&scratch.dataset("d"), &limits()).unwrap_err();
        assert_eq!(error.code(), "EL-DATA-013");
        assert_eq!(scratch.tree(), before);
    }

    #[test]
    fn a_dataset_that_gets_done_while_its_rests_are_looked_at_is_kept() {
        let scratch = Scratch::new("done-meanwhile");
        // The step is about to give the manifest its name.
        ended_after(&scratch, "\"name\":{\"path\":\"data/d.json\"");
        let data = scratch.project.join("data");
        let temporary = fs::read_dir(&data)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.to_string_lossy().ends_with(".tmp"))
            .unwrap();
        // It does so right after the state was looked at; its journal stays, as it does when a
        // temporary file could not be removed.
        let result = remove_unfinished_with(&scratch.dataset("d"), &limits(), || {
            fs::rename(&temporary, data.join("d.json")).unwrap();
        });
        assert_eq!(result.unwrap_err().code(), "EL-DATA-013");
        check_dataset(&scratch.dataset("d"), &Content::Any, &limits(), &mut go).unwrap();
        // One whose journal went away meanwhile has nothing left to remove.
        let scratch = Scratch::new("removed-meanwhile");
        ended_after(&scratch, "\"opened\"");
        let journal = scratch.project.join(journal_file("d"));
        let result = remove_unfinished_with(&scratch.dataset("d"), &limits(), || {
            fs::remove_file(&journal).unwrap();
        });
        assert_eq!(result, Ok(0));
    }

    #[test]
    fn a_step_that_still_runs_is_not_called_stopped() {
        let scratch = Scratch::new("running");
        scratch.import("whole").unwrap();
        let codes = std::cell::RefCell::new(Vec::new());
        import_dataset(&scratch.request("d"), &limits(), &mut |_| {
            if scratch.project.join(journal_file("d")).exists() {
                let dataset = scratch.dataset("d");
                let list = list_datasets(&scratch.project, &limits()).unwrap();
                let listed = list.datasets.into_iter().find(|listed| listed.name == "d");
                codes.borrow_mut().extend([
                    listed.unwrap().manifest.unwrap_err(),
                    crate::load_manifest(&dataset, &limits()).unwrap_err(),
                    crate::load_media_manifest(&dataset, &limits()).unwrap_err(),
                    crate::remove_media(&dataset, &limits()).unwrap_err(),
                    remove_left_over(&dataset, &limits()).unwrap_err(),
                    scratch.import("d").unwrap_err(),
                    scratch.split().unwrap_err(),
                ]);
            }
            ControlFlow::Continue(())
        })
        .unwrap();
        let codes = codes.into_inner();
        assert!(!codes.is_empty());
        for error in codes {
            assert_eq!(error.code(), "EL-DATA-041", "{error:?}");
        }
        check_dataset(&scratch.dataset("d"), &Content::Any, &limits(), &mut go).unwrap();
    }

    #[test]
    fn a_forged_or_damaged_journal_proves_nothing() {
        let scratch = Scratch::new("forged");
        let notes = scratch.project.join("data/notes");
        fs::create_dir_all(&notes).unwrap();
        fs::write(notes.join("ideas.txt"), b"mine").unwrap();
        fs::write(notes.join(".train.txt.1.0.tmp"), b"mine too").unwrap();
        let header = "{\"journal\":{\"version\":1,\"dataset\":\"notes\"}}\n";
        let journals = [
            // Names a file of the user that no step writes.
            format!(
                "{header}{{\"folder\":{{\"path\":\"data/notes\"}}}}\n{{\"create\":{{\"path\":\"data/notes/ideas.txt\"}}}}\n"
            ),
            // Names a temporary file that is not empty as only announced.
            format!(
                "{header}{{\"folder\":{{\"path\":\"data/notes\"}}}}\n{{\"create\":{{\"path\":\"data/notes/.train.txt.1.0.tmp\"}}}}\n"
            ),
            // A damaged record before the last one.
            format!(
                "{header}{{\"folder\":\n{{\"create\":{{\"path\":\"data/notes/.train.txt.1.0.tmp\"}}}}\n"
            ),
            // The journal of another dataset.
            "{\"journal\":{\"version\":1,\"dataset\":\"other\"}}\n".to_owned(),
            // No folder record: the folder is not the step's.
            header.to_owned(),
        ];
        for journal in journals {
            fs::write(scratch.project.join(journal_file("notes")), &journal).unwrap();
            let before = scratch.tree();
            let error = remove_unfinished(&scratch.dataset("notes"), &limits()).unwrap_err();
            assert!(
                ["EL-DATA-025", "EL-DATA-028"].contains(&error.code()),
                "{journal}: {error:?}"
            );
            assert_eq!(scratch.tree(), before, "{journal}");
        }
    }
}
