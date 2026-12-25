//! Writing and removing the files of a run: new files only through the one writer of
//! `easylabs-ir`, events one whole line at a time.

use crate::{CoreError, crash_points};
use easylabs_ir::{
    Event, LeftOver, OwnFile, OwnRemoval, RetryLimits, WriteError, WriteLimits, WriteOptions,
    flush_file, flush_file_data, nothing_at, publish_temporary_file, remove_own, write_atomic_by,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// Writes `bytes` as the new file `path`, which must not exist.
///
/// The file is written in one step through the one writer of `easylabs-ir`
/// ([`write_atomic_by`]): the bytes go to a temporary file in the same folder, are flushed
/// and only then get the name `path`, which never replaces an existing file, also not one
/// another writer creates at the same moment and also on a file system without hard links.
/// An interrupted write leaves at most a temporary file `.<name>.<process>.<number>.tmp`,
/// never a half file under the real name.
///
/// Returns the temporary file of the write if it could not be removed once the file had
/// its name; a failed write names it in its message.
pub(crate) fn publish_new(path: &Path, bytes: &[u8]) -> Result<Option<LeftOver>, CoreError> {
    crash_points::reached("creating the temporary file of a new file", || {});
    let limits = WriteLimits::new(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
    write_atomic_by(path, WriteOptions { overwrite: false }, &limits, |file| {
        crash_points::reached("writing the temporary file of a new file", || {});
        file.write_all(bytes)?;
        file.flush()?;
        crash_points::reached("giving a new file its name", || {});
        Ok(())
    })
    .map(|written| written.left_over)
    .map_err(|error| publish_error(path, &error))
}

/// Removes the file `path`. One that is gone already is not missed, and one that another program
/// holds is tried again within `patience`. If another program gives the name to another file in
/// this moment, that file stays, which is an error.
pub(crate) fn remove_file(path: &Path, patience: &RetryLimits) -> io::Result<()> {
    let own = match OwnFile::of_name(path) {
        Ok(own) => own,
        Err(error) if nothing_at(path, &error) => return Ok(()),
        // Some drives do not tell their files apart.
        Err(_) => return fs::remove_file(path),
    };
    match remove_own(path, own, patience)? {
        OwnRemoval::Removed | OwnRemoval::Gone => Ok(()),
        OwnRemoval::NotOurs => Err(io::Error::other("another file has its name now")),
    }
}

/// The error of a write of the new file `path` that failed.
fn publish_error(path: &Path, error: &WriteError) -> CoreError {
    CoreError::Publish {
        path: path.display().to_string(),
        detail: match error {
            WriteError::Exists { .. } => {
                let left = error
                    .left_over()
                    .map(|left| format!("; {left}"))
                    .unwrap_or_default();
                format!("a file of that name already exists and is not replaced{left}")
            }
            _ => error.to_string(),
        },
        left_over: error.left_over().cloned().map(Box::new),
    }
}

/// Begins a new run: creates its event log `events`, appends its start `started`, and only
/// then writes `bytes` as its new manifest `manifest`, so that a run with a manifest always
/// has a log that begins with its start. Returns the log, the line of the start, and the
/// temporary file of the manifest that could not be removed; a failed write of the manifest
/// names its temporary file in the error.
pub(crate) fn begin_new_run(
    manifest: &Path,
    bytes: &[u8],
    events: &Path,
    started: &Event,
) -> Result<(EventWriter, Written, Option<LeftOver>), CoreError> {
    let mut log = EventWriter::create(events)?;
    let written = log.append(started)?;
    let left = publish_new(manifest, bytes)?;
    Ok((log, written, left))
}

/// Gives the complete file `staged`, which another program wrote and the core checked, the
/// new name `path`, which must not exist, and then removes the name `staged`, through the
/// one writer of `easylabs-ir` ([`publish_temporary_file`]): the file is whole under its new
/// name, an existing file is never replaced, and a stop in between leaves the file under
/// both names or under `staged` alone (on a file system without hard links, possibly with
/// an empty file under the new name, which no record names). Returns the name `staged` if
/// it could not be removed; a failure leaves `staged` as it was.
pub(crate) fn publish_staged(staged: &Path, path: &Path) -> Result<Option<LeftOver>, CoreError> {
    crash_points::reached("giving a staged file its name", || {});
    publish_temporary_file(staged, path)
        .map(|written| written.left_over)
        .map_err(|error| publish_error(path, &error))
}

/// How many lines of an event log wait at most to be flushed to the disk together.
const MOST_UNFLUSHED: u64 = 64;

/// The event log of a run, opened by the one writer of the run.
#[derive(Debug)]
pub(crate) struct EventWriter {
    file: File,
    path: PathBuf,
    /// The bytes of the log, where the next line starts.
    length: u64,
    /// The lines at its end that were not flushed to the disk yet.
    unflushed: u64,
}

impl EventWriter {
    /// Creates the log of a new run; it must not exist yet.
    pub(crate) fn create(path: &Path) -> Result<Self, CoreError> {
        crash_points::reached("creating the event log", || {});
        let file = OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(path)
            .map_err(|error| CoreError::io("creating the event log", path, &error))?;
        Ok(Self {
            file,
            path: path.to_owned(),
            length: 0,
            unflushed: 0,
        })
    }

    /// Opens the log of a run to continue it.
    ///
    /// Everything after the first `valid_bytes` bytes is the rest of a line a writer left
    /// unfinished. It is kept in a file of its own beside the log, `events.torn-<n>.jsonl`,
    /// and cut off, so that the next line starts on a line of its own. Returns the log and
    /// the temporary file of that file that could not be removed.
    pub(crate) fn resume(
        path: &Path,
        valid_bytes: u64,
        max_bytes: u64,
    ) -> Result<(Self, Option<LeftOver>), CoreError> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|error| CoreError::io("opening the event log", path, &error))?;
        let size = file
            .metadata()
            .map_err(|error| CoreError::io("reading the size of the event log", path, &error))?
            .len();
        let mut left_over = None;
        if size > valid_bytes {
            let mut tail = Vec::new();
            file.seek(SeekFrom::Start(valid_bytes))
                .and_then(|_| (&file).take(max_bytes).read_to_end(&mut tail))
                .map_err(|error| CoreError::io("reading the end of the event log", path, &error))?;
            left_over = keep_torn_tail(path, &tail)?;
            crash_points::reached("cutting the torn tail off the event log", || {});
        }
        // From here on a failure names the temporary file of the kept tail that stays.
        let stays = |error: CoreError| error.leaving(left_over.iter().cloned().collect());
        if size > valid_bytes {
            file.set_len(valid_bytes)
                .and_then(|()| flush_file(&file))
                .map_err(|error| stays(CoreError::io("cutting the event log", path, &error)))?;
        }
        let length = file
            .seek(SeekFrom::End(0))
            .map_err(|error| stays(CoreError::io("opening the event log", path, &error)))?;
        Ok((
            Self {
                file,
                path: path.to_owned(),
                length,
                unflushed: 0,
            },
            left_over,
        ))
    }

    /// The bytes of the log.
    pub(crate) fn length(&self) -> u64 {
        self.length
    }

    /// Appends `event` as one line and flushes it to the disk before it returns, with the lines
    /// before it that are not there yet; returns where the line starts and what it holds.
    ///
    /// The line is written with one call, so a crash leaves the line whole or a tail
    /// without a line break, which [`scan_log`](crate::scan_log) recognises.
    pub(crate) fn append(&mut self, event: &Event) -> Result<Written, CoreError> {
        let line = self.write_line(event)?;
        self.flush()?;
        Ok(self.end_after(line))
    }

    /// Appends `event` as [`Self::append`] does, but leaves flushing it to the next line, which
    /// has to follow at once. No more than [`MOST_UNFLUSHED`] lines wait for that.
    pub(crate) fn append_before_another(&mut self, event: &Event) -> Result<Written, CoreError> {
        let line = self.write_line(event)?;
        if self.unflushed >= MOST_UNFLUSHED {
            self.flush()?;
        }
        Ok(self.end_after(line))
    }

    /// Flushes the lines to the disk that are not there yet.
    pub(crate) fn flush(&mut self) -> Result<(), CoreError> {
        if self.unflushed == 0 {
            return Ok(());
        }
        flush_file_data(&self.file)
            .map_err(|error| CoreError::io("appending to the event log", &self.path, &error))?;
        self.unflushed = 0;
        Ok(())
    }

    /// Writes `event` as one line at the end of the log and returns the line.
    fn write_line(&mut self, event: &Event) -> Result<String, CoreError> {
        let line = event.to_line()?;
        crash_points::reached("appending a line to the event log", || {});
        crash_points::reached("half a line of the event log", || {
            let half = line.as_bytes().get(..line.len() / 2).unwrap_or_default();
            let _ = self.file.write_all(half);
            let _ = self.file.sync_data();
        });
        self.file
            .write_all(line.as_bytes())
            .map_err(|error| CoreError::io("appending to the event log", &self.path, &error))?;
        self.unflushed = self.unflushed.saturating_add(1);
        Ok(line)
    }

    /// Moves the end of the log behind `line`, which stands there now.
    fn end_after(&mut self, line: String) -> Written {
        let offset = self.length;
        self.length = offset.saturating_add(u64::try_from(line.len()).unwrap_or(u64::MAX));
        Written { offset, line }
    }
}

/// A line the writer of a log appended.
#[derive(Debug, Clone)]
pub(crate) struct Written {
    /// The byte at which the line starts.
    pub(crate) offset: u64,
    /// The line, with its line break.
    pub(crate) line: String,
}

impl Written {
    /// The byte after the line.
    pub(crate) fn end(&self) -> u64 {
        self.offset
            .saturating_add(u64::try_from(self.line.len()).unwrap_or(u64::MAX))
    }
}

/// Keeps the unfinished end of the log `path` in a new file beside it, and returns the
/// temporary file of the write that could not be removed.
fn keep_torn_tail(path: &Path, tail: &[u8]) -> Result<Option<LeftOver>, CoreError> {
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut number: u64 = 1;
    loop {
        let side = folder.join(format!("events.torn-{number}.jsonl"));
        if side.symlink_metadata().is_err() {
            return publish_new(&side, tail);
        }
        number = number.saturating_add(1);
        if number == u64::MAX {
            return Err(CoreError::Publish {
                path: side.display().to_string(),
                detail: "no free name was found".to_owned(),
                left_over: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::publish_new;
    use std::fs;

    #[test]
    fn a_new_file_is_published_and_an_existing_one_is_never_replaced() {
        let folder = std::env::temp_dir().join(format!("easylabs-publish-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("manifest.json");
        publish_new(&path, b"first").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");
        let error = publish_new(&path, b"second").unwrap_err();
        assert_eq!(error.code(), "EL-CORE-008");
        assert!(error.to_string().contains("already exists"), "{error}");
        assert_eq!(fs::read(&path).unwrap(), b"first");
        // No temporary file is left behind.
        let names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["manifest.json"]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn lines_that_wait_are_flushed_with_the_next_one_and_can_be_read_before() {
        use super::{EventWriter, MOST_UNFLUSHED};
        use easylabs_ir::Event;
        let folder =
            std::env::temp_dir().join(format!("easylabs-publish-lines-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("events.jsonl");
        let step = |step: u64| Event::Step {
            step,
            loss: 0.5,
            learning_rate: 0.1,
        };
        let mut log = EventWriter::create(&path).unwrap();
        let mut lines = String::new();
        for number in 1..=3 {
            let written = log.append_before_another(&step(number)).unwrap();
            assert_eq!(written.offset, lines.len() as u64);
            lines.push_str(&written.line);
            assert_eq!(log.unflushed, number);
            assert_eq!(fs::read_to_string(&path).unwrap(), lines);
        }
        let written = log.append(&step(4)).unwrap();
        assert_eq!(written.offset, lines.len() as u64);
        lines.push_str(&written.line);
        assert_eq!(log.unflushed, 0);
        assert_eq!(log.length(), lines.len() as u64);
        assert_eq!(fs::read_to_string(&path).unwrap(), lines);
        // Only so many wait: a power cut costs the last few steps at most.
        for number in 1..MOST_UNFLUSHED {
            log.append_before_another(&step(4 + number)).unwrap();
        }
        assert_eq!(log.unflushed, MOST_UNFLUSHED - 1);
        let last = step(4 + MOST_UNFLUSHED);
        log.append_before_another(&last).unwrap();
        assert_eq!(log.unflushed, 0);
        drop(log);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_temporary_file_that_cannot_be_removed_is_named() {
        use easylabs_ir::faults::{FileSystem, on_this_thread};
        let folder =
            std::env::temp_dir().join(format!("easylabs-publish-left-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("manifest.json");
        let held = FileSystem::keeping_temporary_files("held open");
        let left = on_this_thread(held, || publish_new(&path, b"first"));
        let stays = left
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .is_some_and(|left| folder.join(&left.shown).is_file());
        let _ = fs::remove_dir_all(&folder);
        let left = left.unwrap().expect("the temporary file is named");
        assert!(left.shown.starts_with(".manifest.json."), "{}", left.shown);
        assert!(left.reason.contains("held open"), "{}", left.reason);
        assert!(stays);
    }

    #[test]
    fn a_manifest_that_cannot_be_written_names_its_temporary_file_after_the_start() {
        use super::begin_new_run;
        use easylabs_ir::{
            Event, SCHEMA_VERSION,
            faults::{FileSystem, on_this_thread},
        };
        let folder =
            std::env::temp_dir().join(format!("easylabs-publish-begin-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        // A manifest is there already, so the new one is written to a temporary file and
        // then refused its name; the start is in the log by then.
        fs::write(folder.join("manifest.json"), b"{}").unwrap();
        let started = Event::Started {
            schema_version: SCHEMA_VERSION,
            run_id: "r1".to_owned(),
            step: 0,
            device: "CPU".to_owned(),
            inputs_sha256: None,
        };
        let held = FileSystem::keeping_temporary_files("held open");
        let begun = on_this_thread(held, || {
            begin_new_run(
                &folder.join("manifest.json"),
                b"{\"new\":1}",
                &folder.join("events.jsonl"),
                &started,
            )
        });
        let error = begun.unwrap_err();
        let left: Vec<_> = error.left_over().into_iter().cloned().collect();
        let stays = left
            .iter()
            .all(|left| fs::symlink_metadata(&left.path).is_ok());
        let log = fs::read_to_string(folder.join("events.jsonl")).unwrap_or_default();
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(error.code(), "EL-CORE-008", "{error}");
        assert_eq!(left.len(), 1, "{error}");
        assert!(left[0].shown.starts_with(".manifest.json."), "{left:?}");
        assert!(error.to_string().contains("held open"), "{error}");
        assert!(stays);
        assert_eq!(
            log,
            started.to_line().unwrap(),
            "the log begins with the start"
        );
    }
}

#[cfg(all(test, windows))]
mod held_tests {
    use super::publish_new;
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use std::{
        cell::RefCell,
        fs::{self, File, OpenOptions},
        os::windows::fs::OpenOptionsExt,
        rc::Rc,
    };

    /// A temporary file a virus scanner holds open, without letting anyone remove it, is
    /// never passed over. The scanner takes the temporary file in the moment it gets its
    /// second name, so the test does not depend on how threads are scheduled.
    #[test]
    fn a_temporary_name_that_cannot_be_removed_is_never_passed_over() {
        let folder =
            std::env::temp_dir().join(format!("easylabs-publish-held-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let held: Rc<RefCell<Option<File>>> = Rc::default();
        let file_system = {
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
        let result = on_this_thread(file_system, || {
            publish_new(&folder.join("manifest.json"), &vec![7_u8; 1 << 10])
        });
        let left: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        let was_held = held.borrow_mut().take().is_some();
        let reported = format!("{result:?}");
        let _ = fs::remove_dir_all(&folder);
        assert!(was_held, "{reported}");
        assert_eq!(left.len(), 1, "{left:?}: {reported}");
        assert!(
            left.iter().all(|name| reported.contains(name.as_str())),
            "{left:?} stays and the result {reported} does not name it"
        );
    }
}
