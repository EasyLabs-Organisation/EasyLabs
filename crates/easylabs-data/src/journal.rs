//! The journal of an import or a split: the proof that EasyLabs created the files it may
//! later remove.
//!
//! Before an import or a split of the dataset `name` creates anything for it, it creates the
//! journal `data/.<name>.journal` and, before every later step, writes what it is about to
//! create: the folder of the dataset, each temporary file under the name it will have, the
//! size and SHA-256 checksum of each file once it is complete, and the name each complete
//! file is about to get. Every record is flushed to the disk before the step it announces
//! is taken, so the journal also tells the truth after a power failure or a process that
//! was killed. A finished step removes its journal; one that leaves temporary files it
//! could not remove keeps it, because it is their proof.
//!
//! Removing a dataset of text writes such a journal too, before it removes the manifest: it
//! names the folder and every file of the dataset as the step that made them did, each with
//! its size and checksum and under a temporary name nothing has any more. So a removal that
//! was ended in between leaves what a stopped import leaves (see `remove`).
//!
//! [`remove_unfinished`](crate::remove_unfinished) and
//! [`remove_left_over`](crate::remove_left_over) remove nothing but what a journal names,
//! and only while it still matches: a complete file by its size and checksum, a file that
//! was being written by its creation time, a file that was only announced by being empty.
//! A folder without a journal is not taken for an unfinished dataset; it is someone else's.
//!
//! A journal is one JSON object per line. Its first line names the dataset. A last line
//! without its line break was being written when the step ended; the step it announces
//! never started, so it is ignored, as long as it is no longer than a record can be.
//! Anything else that does not read as a record of this dataset makes the whole journal
//! untrusted, and nothing is removed.
//!
//! A creation time is a proof only where the file system keeps one: there a journal that
//! leaves it out proves nothing. Where it keeps none, a file that was being written counts
//! only while it is empty, and once it is complete by its size and checksum.
//!
//! The journal is held while the step runs, on Windows by its share mode and elsewhere by a
//! lock, so that no other EasyLabs reads or removes it: a removal started at the same time
//! fails instead of removing the files of a running step ([`in_use`]).

use crate::{
    DataError, DataLimits,
    dataset::{DATA_FOLDER, file_extension, is_link, manifest_file, resolve},
    media::is_stored_name,
};
use easylabs_ir::{DatasetFormat, HeldLock, TEMPORARY_SUFFIX, check_file_identifier};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, TryLockError},
    io::{BufRead, ErrorKind, Read, Write},
    path::PathBuf,
    time::UNIX_EPOCH,
};

/// The version of the journal format.
const VERSION: u32 = 1;

/// The most records a journal may hold, [`DataLimits::max_journal_records`]. An import of
/// text writes about ten, a split about fifteen, a media import four per file, a few more
/// when a temporary name is taken; a longer journal was not written by EasyLabs.
pub(crate) fn max_records(limits: &DataLimits) -> usize {
    limits.max_journal_records()
}

/// The path of the journal of the dataset `name` inside the project folder. No dataset,
/// manifest or temporary file has this name: a dataset name does not start with a dot,
/// and a temporary name ends in [`TEMPORARY_SUFFIX`].
pub(crate) fn journal_file(name: &str) -> String {
    format!("{DATA_FOLDER}/.{name}.journal")
}

/// The most bytes one line of a journal of a dataset may have under `limits`, its line
/// break included. A journal is read one line at a time, so this bounds what is read at
/// once; what is kept are the paths of the records, which only pass if they are files of the
/// dataset, and there are at most [`max_records`] of them.
///
/// Every path a step names is made of the dataset name and a split name or the name of a
/// copy of a media file, identifiers of at most `max_identifier_bytes` bytes that need no
/// escaping in JSON, and of at most 64 bytes more: `data/`, the dots and the slash, the
/// extension, the process and the counter of a temporary name (at most 20 digits each) and
/// its suffix. A record names at most two paths; the rest of the longest record (field
/// names, a size, a SHA-256 checksum or a creation time) takes less than 256 bytes.
pub(crate) fn max_record_bytes(limits: &DataLimits) -> u64 {
    let identifier = limits.project.graph.max_identifier_bytes as u64;
    let path = identifier.saturating_mul(2).saturating_add(64);
    path.saturating_mul(2).saturating_add(256)
}

/// When a file was created, as the file system states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Birth {
    /// Seconds since 1970-01-01 UTC.
    pub(crate) secs: u64,
    /// Nanoseconds within the second.
    pub(crate) nanos: u32,
}

impl Birth {
    /// The creation time in `metadata`, if the file system keeps one.
    pub(crate) fn of(metadata: &fs::Metadata) -> Option<Self> {
        let since = metadata.created().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self {
            secs: since.as_secs(),
            nanos: since.subsec_nanos(),
        })
    }
}

/// One line of a journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Record {
    /// The first line: the journal of which dataset, in which format.
    Journal {
        /// The version of the format.
        version: u32,
        /// The name of the dataset.
        dataset: String,
    },
    /// The step takes in pictures, sounds or videos; a step without this record works on
    /// text.
    Media {},
    /// The folder of the dataset is about to be created.
    Folder {
        /// The folder inside the project folder.
        path: String,
    },
    /// A new temporary file is about to be created. Until a later record names it again,
    /// it is empty.
    Create {
        /// The file inside the project folder.
        path: String,
    },
    /// The file was created; from now on it is written to.
    Opened {
        /// The file inside the project folder.
        path: String,
        /// When it was created, if the file system keeps the time.
        birth: Option<Birth>,
    },
    /// The file is complete and flushed.
    Written {
        /// The file inside the project folder.
        path: String,
        /// Its size in bytes.
        bytes: u64,
        /// Its SHA-256 checksum.
        sha256: String,
    },
    /// The complete file `from` is about to get the name `path`. Until it has it, `path`
    /// may be an empty file that holds the name.
    Name {
        /// The new name, inside the project folder.
        path: String,
        /// The temporary file, inside the project folder.
        from: String,
    },
}

/// The first line of the journal of the dataset `name`, with its line break.
fn header(name: &str) -> Vec<u8> {
    line(&Record::Journal {
        version: VERSION,
        dataset: name.to_owned(),
    })
}

/// `record` as one line of a journal.
fn line(record: &Record) -> Vec<u8> {
    // A record of strings and numbers always has a JSON form.
    let mut bytes = serde_json::to_vec(record).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

/// A journal being written.
pub(crate) struct JournalWriter {
    file: HeldLock,
    path: PathBuf,
    shown: String,
}

impl JournalWriter {
    /// Creates the journal of the dataset `name` at `path`, shown as `shown`, and writes its
    /// first line. Something that has the name already is [`DataError::Exists`].
    pub(crate) fn create(path: PathBuf, shown: String, name: &str) -> Result<Self, DataError> {
        let file = open_new(&path).map_err(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                DataError::Exists {
                    path: shown.clone(),
                }
            } else {
                DataError::io_at(&shown, "creating the journal", &error)
            }
        })?;
        let mut writer = Self {
            file: HeldLock::of(file),
            path,
            shown,
        };
        if let Err(error) = writer.write(&header(name)) {
            // What was written is a part of the first line at most, and only this step
            // created the file.
            let _ = writer.remove();
            return Err(error);
        }
        Ok(writer)
    }

    /// The journal inside the project folder.
    pub(crate) fn shown(&self) -> &str {
        &self.shown
    }

    /// The full path of the journal.
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Adds `record` and flushes it to the disk.
    pub(crate) fn append(&mut self, record: &Record) -> Result<(), DataError> {
        self.write(&line(record))
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), DataError> {
        let mut file: &File = &self.file;
        file.write_all(bytes)
            .and_then(|()| easylabs_ir::flush_file_data(file))
            .map_err(|error| DataError::io_at(&self.shown, "writing the journal", &error))
    }

    /// Closes the journal and removes it.
    pub(crate) fn remove(self) -> std::io::Result<()> {
        let Self { file, path, .. } = self;
        drop(file);
        fs::remove_file(path)
    }
}

/// Creates the new file `path` for writing. On Windows no other program may open it while
/// it is open.
#[cfg(windows)]
fn open_new(path: &std::path::Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path)
}

/// Creates the new file `path` for writing. Other systems have no share modes; the file is
/// locked instead for as long as it is open, where the file system knows locks.
#[cfg(not(windows))]
fn open_new(path: &std::path::Path) -> std::io::Result<File> {
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let _ = file.try_lock();
    Ok(file)
}

/// Whether the step that writes the journal at `path` still runs, in this program or
/// another one.
pub(crate) fn in_use(path: &std::path::Path) -> bool {
    /// `ERROR_SHARING_VIOLATION`: another handle does not share the file.
    #[cfg(windows)]
    const SHARING_VIOLATION: i32 = 32;
    match File::open(path) {
        #[cfg(windows)]
        Err(error) => error.raw_os_error() == Some(SHARING_VIOLATION),
        #[cfg(not(windows))]
        Err(_) => false,
        Ok(file) => is_locked(&file),
    }
}

/// Whether the step that writes the open journal `file` holds its lock. On Windows such a
/// journal cannot even be opened.
fn is_locked(file: &File) -> bool {
    cfg!(not(windows)) && matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

/// What a journal says about one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Evidence {
    /// The file was created; with its creation time, if the file system keeps one.
    pub(crate) opened: Option<Option<Birth>>,
    /// The file was complete with this size and checksum.
    pub(crate) written: Option<(u64, String)>,
    /// The file is a name the temporary file of this path was about to get.
    pub(crate) named_from: Option<String>,
}

/// What a journal says, checked against the rules of its dataset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Journal {
    /// Whether the step takes in media.
    pub(crate) media: bool,
    /// Whether the folder of the dataset was about to be created.
    pub(crate) folder: bool,
    /// Every file the journal names, by its path inside the project folder.
    pub(crate) files: BTreeMap<String, Evidence>,
}

/// Reads the journal of the dataset `name` of `project`, if there is one, and returns it
/// with its path.
///
/// A journal that is only the start of its first line belongs to a step that ended while
/// creating it and names nothing. Anything that does not read as a journal of this dataset
/// is [`DataError::Journal`]; something at its path that is no regular file is
/// [`DataError::NotOwnFile`].
pub(crate) fn read(
    project: &std::path::Path,
    name: &str,
    limits: &DataLimits,
) -> Result<Option<(PathBuf, Journal)>, DataError> {
    let shown = journal_file(name);
    let path = resolve(project, &shown, limits)?;
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if easylabs_ir::nothing_at(&path, &error) => return Ok(None),
        Err(error) => return Err(DataError::io_at(&shown, "reading its metadata", &error)),
    };
    if !metadata.is_file() || is_link(&metadata) {
        return Err(DataError::NotOwnFile { path: shown });
    }
    let untrusted = |reason| DataError::Journal {
        file: shown.clone(),
        reason,
    };
    let file = File::open(&path)
        .map_err(|error| DataError::io_at(&shown, "reading the journal", &error))?;
    if is_locked(&file) {
        return Err(DataError::Io {
            path: shown,
            operation: "reading the journal",
            detail: "the step that writes it still runs".to_owned(),
        });
    }
    let mut reader = std::io::BufReader::new(file);
    let most = max_record_bytes(limits);
    let mut parser = Parser::new(name, limits);
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = (&mut reader)
            .take(most.saturating_add(1))
            .read_until(b'\n', &mut line)
            .map_err(|error| DataError::io_at(&shown, "reading the journal", &error))?;
        if count == 0 {
            break;
        }
        if line.len() as u64 > most {
            return Err(untrusted(format!(
                "line {} is longer than the {most} bytes a record can have",
                parser.lines + 1
            )));
        }
        parser.line(&line).map_err(untrusted)?;
    }
    Ok(Some((path, parser.journal)))
}

/// The journal of the dataset `name` in `bytes`, or why it cannot be trusted.
#[cfg(test)]
pub(crate) fn parse(bytes: &[u8], name: &str, limits: &DataLimits) -> Result<Journal, String> {
    let mut parser = Parser::new(name, limits);
    for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
        parser.line(piece)?;
    }
    Ok(parser.journal)
}

/// Reads a journal line by line.
struct Parser<'a> {
    forms: Forms<'a>,
    first: Vec<u8>,
    most: usize,
    /// The most bytes of one line, [`max_record_bytes`].
    longest: u64,
    /// The lines read so far.
    lines: usize,
    /// A line without its break was read: the journal ends there.
    ended: bool,
    journal: Journal,
}

impl<'a> Parser<'a> {
    fn new(name: &'a str, limits: &'a DataLimits) -> Self {
        Self {
            forms: Forms { name, limits },
            first: header(name),
            most: max_records(limits),
            longest: max_record_bytes(limits),
            lines: 0,
            ended: false,
            journal: Journal::default(),
        }
    }

    /// Takes the next line, `piece`, with its line break if it has one.
    fn line(&mut self, piece: &[u8]) -> Result<(), String> {
        if self.ended {
            return Ok(());
        }
        self.lines += 1;
        let number = self.lines;
        // Not even a line that was being written can be longer than a record.
        if piece.len() as u64 > self.longest {
            return Err(format!(
                "line {number} is longer than the {} bytes of a record",
                self.longest
            ));
        }
        let Some(text) = piece.strip_suffix(b"\n") else {
            // A last line without its break was being written when the step ended: the step
            // it announces never started. Only the start of the first line counts as an
            // empty journal.
            self.ended = true;
            if number == 1 && !self.first.starts_with(piece) {
                return Err(self.foreign());
            }
            return Ok(());
        };
        if number == 1 {
            return if piece == self.first.as_slice() {
                Ok(())
            } else {
                Err(self.foreign())
            };
        }
        if number > self.most {
            return Err(format!("it has more than {} records", self.most));
        }
        let record = easylabs_ir::parse_limited(
            text,
            &easylabs_ir::JsonLimits {
                max_bytes: text.len(),
            },
        )
        .ok()
        .and_then(|value| serde_json::from_value::<Record>(value).ok())
        .ok_or_else(|| format!("line {number} is not a record of a journal"))?;
        self.forms
            .add(&mut self.journal, record)
            .map_err(|reason| format!("line {number} {reason}"))
    }

    fn foreign(&self) -> String {
        format!(
            "it does not start as the journal of the dataset \"{}\"",
            self.forms.name
        )
    }
}

/// The paths a journal of the dataset `name` may name: its folder, the split files and
/// their temporary files in it, the manifest and its temporary files next to it.
struct Forms<'a> {
    name: &'a str,
    limits: &'a DataLimits,
}

impl Forms<'_> {
    fn folder(&self) -> String {
        format!("{DATA_FOLDER}/{}", self.name)
    }

    /// Whether `path` is a file a step of this dataset gives its final name: a split file
    /// or the copy of a media file in its folder, or its manifest.
    fn is_final(&self, path: &str) -> bool {
        if path == manifest_file(self.name) {
            return true;
        }
        let folder = self.folder();
        path.strip_prefix(&folder)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|file| is_split_file(file, self.limits) || is_stored_name(file))
    }

    /// Whether `path` is a temporary file of a final file of this dataset, and of which.
    fn temporary_of(&self, path: &str) -> Option<String> {
        let (folder, file) = path.rsplit_once('/')?;
        let of = temporary_of(file)?;
        let target = format!("{folder}/{of}");
        self.is_final(&target).then_some(target)
    }

    fn add(&self, journal: &mut Journal, record: Record) -> Result<(), String> {
        let temporary = |path: &str| {
            self.temporary_of(path)
                .map(|_| ())
                .ok_or_else(|| format!("names \"{path}\", which is no temporary file of it"))
        };
        match record {
            Record::Journal { .. } => return Err("starts a second journal".to_owned()),
            Record::Media {} => journal.media = true,
            Record::Folder { path } => {
                if path != self.folder() {
                    return Err(format!("names the folder \"{path}\""));
                }
                journal.folder = true;
            }
            Record::Create { path } => {
                temporary(&path)?;
                journal.files.entry(path).or_default();
            }
            Record::Opened { path, birth } => {
                temporary(&path)?;
                journal.files.entry(path).or_default().opened = Some(birth);
            }
            Record::Written {
                path,
                bytes,
                sha256,
            } => {
                temporary(&path)?;
                let valid = sha256.len() == 64
                    && sha256
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
                if !valid {
                    return Err("holds no SHA-256 checksum".to_owned());
                }
                journal.files.entry(path).or_default().written = Some((bytes, sha256));
            }
            Record::Name { path, from } => {
                if self.temporary_of(&from).as_deref() != Some(path.as_str()) {
                    return Err(format!(
                        "names \"{from}\" as the temporary file of \"{path}\""
                    ));
                }
                journal.files.entry(path).or_default().named_from = Some(from);
            }
        }
        Ok(())
    }
}

/// Whether `file_name` is the name of a split file as an import or a split writes it.
pub(crate) fn is_split_file(file_name: &str, limits: &DataLimits) -> bool {
    [DatasetFormat::Text, DatasetFormat::JsonLines]
        .into_iter()
        .any(|format| {
            file_name
                .strip_suffix(file_extension(format))
                .and_then(|stem| stem.strip_suffix('.'))
                .is_some_and(|split| {
                    check_file_identifier(split, limits.project.graph.max_identifier_bytes).is_ok()
                })
        })
}

/// The name of the file `file_name` is a temporary file of, if it is named as the
/// temporary files of this crate and of `easylabs-ir` are: `.<name>.<process>.<number>`
/// and then [`TEMPORARY_SUFFIX`].
pub(crate) fn temporary_of(file_name: &str) -> Option<&str> {
    let inner = file_name
        .strip_prefix('.')?
        .strip_suffix(TEMPORARY_SUFFIX)?;
    let (rest, number) = inner.rsplit_once('.')?;
    let (of, process) = rest.rsplit_once('.')?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    (digits(number) && digits(process) && !of.is_empty()).then_some(of)
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::{Hardware, SafetyProfile};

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

    fn journal(lines: &[Record]) -> Vec<u8> {
        let mut bytes = header("d");
        for record in lines {
            bytes.extend(line(record));
        }
        bytes
    }

    fn create(path: &str) -> Record {
        Record::Create {
            path: path.to_owned(),
        }
    }

    #[test]
    fn temporary_names_are_recognised_by_their_form() {
        assert_eq!(temporary_of(".train.jsonl.4242.0.tmp"), Some("train.jsonl"));
        assert_eq!(temporary_of(".a.json.1.22.tmp"), Some("a.json"));
        for other in [
            "train.jsonl",
            ".train.jsonl.tmp",
            ".train.jsonl.x.0.tmp",
            ".train.jsonl.1..tmp",
            "..1.2.tmp",
            "train.jsonl.1.2.tmp",
        ] {
            assert_eq!(temporary_of(other), None, "{other}");
        }
    }

    #[test]
    fn every_start_of_the_first_line_is_a_journal_that_names_nothing() {
        let first = header("d");
        for end in 0..first.len() {
            assert_eq!(
                parse(&first[..end], "d", &limits()),
                Ok(Journal::default()),
                "{end}"
            );
        }
        assert_eq!(parse(&first, "d", &limits()), Ok(Journal::default()));
        // The journal of another dataset, or anything else, is not.
        assert!(parse(&header("e"), "d", &limits()).is_err());
        assert!(
            parse(
                b"{\"journal\":{\"version\":1,\"dataset\":\"d\"}}  \n",
                "d",
                &limits()
            )
            .is_err()
        );
        assert!(parse(b"x", "d", &limits()).is_err());
    }

    #[test]
    fn a_last_line_without_its_break_is_ignored_and_anything_else_unreadable_refuses_all() {
        let full = journal(&[
            Record::Folder {
                path: "data/d".to_owned(),
            },
            create("data/d/.train.txt.1.0.tmp"),
        ]);
        let parsed = parse(&full, "d", &limits()).unwrap();
        assert!(parsed.folder);
        assert_eq!(parsed.files.len(), 1);
        // Cut anywhere inside the last record: that record is not there.
        let second_end = full.len() - line(&create("data/d/.train.txt.1.0.tmp")).len();
        for end in second_end..full.len() {
            let parsed = parse(&full[..end], "d", &limits()).unwrap();
            assert!(parsed.folder);
            assert!(parsed.files.is_empty(), "{end}");
        }
        // A damaged record before the last one.
        let mut damaged = header("d");
        damaged.extend_from_slice(b"{\"folder\":{\"path\":\"data/d\"\n");
        damaged.extend(line(&create("data/d/.train.txt.1.0.tmp")));
        assert!(parse(&damaged, "d", &limits()).is_err());
        // An unknown field, a second header.
        let mut unknown = header("d");
        unknown.extend_from_slice(b"{\"folder\":{\"path\":\"data/d\",\"x\":1}}\n");
        assert!(parse(&unknown, "d", &limits()).is_err());
        assert!(
            parse(
                &journal(&[Record::Journal {
                    version: 1,
                    dataset: "d".to_owned()
                }]),
                "d",
                &limits()
            )
            .is_err()
        );
    }

    #[test]
    fn a_journal_may_name_only_the_files_of_its_own_dataset() {
        let refused = [
            Record::Folder {
                path: "data/e".to_owned(),
            },
            create("data/d/ideas.txt"),
            create("data/d/train.txt"),
            create("data/d/.ideas.md.1.0.tmp"),
            create("data/e/.train.txt.1.0.tmp"),
            create("data/.e.json.1.0.tmp"),
            create("data/d/../x/.train.txt.1.0.tmp"),
            create("data/d/sub/.train.txt.1.0.tmp"),
            create("outside/.train.txt.1.0.tmp"),
            Record::Name {
                path: "data/d/train.txt".to_owned(),
                from: "data/d/.validation.txt.1.0.tmp".to_owned(),
            },
            Record::Name {
                path: "data/d/notes.md".to_owned(),
                from: "data/d/.notes.md.1.0.tmp".to_owned(),
            },
            Record::Written {
                path: "data/d/.train.txt.1.0.tmp".to_owned(),
                bytes: 1,
                sha256: "not a checksum".to_owned(),
            },
        ];
        for record in refused {
            assert!(
                parse(&journal(std::slice::from_ref(&record)), "d", &limits()).is_err(),
                "{record:?}"
            );
        }
        let accepted = [
            create("data/d/.train.txt.1.0.tmp"),
            create("data/d/.validation.jsonl.77.3.tmp"),
            create("data/.d.json.5.6.tmp"),
            Record::Name {
                path: "data/d.json".to_owned(),
                from: "data/.d.json.5.6.tmp".to_owned(),
            },
        ];
        let parsed = parse(&journal(&accepted), "d", &limits()).unwrap();
        assert_eq!(parsed.files.len(), 4);
    }

    #[test]
    fn a_journal_has_a_bounded_number_of_records() {
        // The bound follows the limits: a media import writes records for every file.
        let most = max_records(&limits());
        assert_eq!(most, 64 + 6 * limits().media.max_files);
        let records: Vec<Record> = (0..most)
            .map(|number| create(&format!("data/d/.train.txt.1.{number}.tmp")))
            .collect();
        assert!(parse(&journal(&records[..most - 1]), "d", &limits()).is_ok());
        assert!(parse(&journal(&records), "d", &limits()).is_err());
        // A journal is read one line at a time; every line a step writes fits the bound.
        let longest = journal(&records)
            .split(|byte| *byte == b'\n')
            .map(<[u8]>::len)
            .max()
            .unwrap();
        assert!(max_record_bytes(&limits()) >= longest as u64);
    }

    #[test]
    fn a_journal_may_name_the_copies_of_a_media_dataset() {
        let accepted = [
            Record::Folder {
                path: "data/d".to_owned(),
            },
            create("data/d/.000001.png.7.0.tmp"),
            Record::Name {
                path: "data/d/000001.png".to_owned(),
                from: "data/d/.000001.png.7.0.tmp".to_owned(),
            },
            create("data/d/.1234567.m4a.7.1.tmp"),
        ];
        assert_eq!(
            parse(&journal(&accepted), "d", &limits())
                .unwrap()
                .files
                .len(),
            3
        );
        for refused in [
            create("data/d/.00001.png.7.0.tmp"),
            create("data/d/.000001.exe.7.0.tmp"),
            create("data/d/.000001.PNG.7.0.tmp"),
            create("data/d/sub/.000001.png.7.0.tmp"),
        ] {
            assert!(
                parse(&journal(std::slice::from_ref(&refused)), "d", &limits()).is_err(),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn a_journal_is_no_longer_than_the_records_of_its_names_can_make_it() {
        let limits = limits();
        // A last line without its break is ignored only while it can still be a record.
        let mut long = header("d");
        long.extend(std::iter::repeat_n(b' ', 1_000_000));
        assert!(parse(&long, "d", &limits).is_err());
        // The bound follows the length of names, which are short, not of texts: what is read
        // at once is one line, and the 64 records of a step on text stay within 64 KiB.
        let most = max_record_bytes(&limits);
        assert!(most <= 1024, "{most}");
        // The longest records a step writes fit, with the longest names.
        let longest = limits.project.graph.max_identifier_bytes;
        let name = "n".repeat(longest);
        let split = "s".repeat(longest);
        let folder = format!("data/{name}");
        let temporary = format!("{folder}/.{split}.jsonl.{}.{}.tmp", u64::MAX, u64::MAX);
        let records = [
            Record::Folder {
                path: folder.clone(),
            },
            Record::Create {
                path: temporary.clone(),
            },
            Record::Opened {
                path: temporary.clone(),
                birth: Some(Birth {
                    secs: u64::MAX,
                    nanos: 999_999_999,
                }),
            },
            Record::Written {
                path: temporary.clone(),
                bytes: u64::MAX,
                sha256: "f".repeat(64),
            },
            Record::Name {
                path: format!("{folder}/{split}.jsonl"),
                from: temporary,
            },
        ];
        let mut bytes = header(&name);
        for record in &records {
            let one = line(record);
            assert!(one.len() as u64 <= max_record_bytes(&limits), "{record:?}");
            bytes.extend(one);
        }
        assert!(parse(&bytes, &name, &limits).is_ok());
        let records_most = max_records(&limits);
        let full: Vec<u8> = (0..records_most).flat_map(|_| line(&records[4])).collect();
        assert!(full.len() as u64 <= most.saturating_mul(records_most as u64));
    }
}
