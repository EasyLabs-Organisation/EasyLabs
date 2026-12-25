//! Handing out the entries of a checked dataset for training: shuffled from a seed, epoch
//! after epoch, with a state that lets a resumed run read on at the same place.

use crate::{
    Content, DataError, DataLimits, DatasetRef, Entry,
    content::EntryChecker,
    dataset::{SplitFile, find_split},
    lines::{Line, LineEnding, LineFault, LineReader},
    progress::{ProgressFn, Stage},
    scan::{self, Expected, Source},
    shuffle, summary,
};
use easylabs_ir::{DatasetFormat, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{BufReader, Seek, SeekFrom},
};

/// Where a [`TrainingReader`] stands. A run saves it with its checkpoint and gives it to
/// [`TrainingReader::resume`] to read on at the same place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReaderState {
    /// The version of the format the state was written in.
    pub schema_version: u32,
    /// The name of the dataset.
    pub dataset: String,
    /// The name of the split.
    pub split: String,
    /// How the file is read; the same bytes read in another format are other entries.
    pub format: DatasetFormat,
    /// The rules the entries were checked against, as [`Content::fingerprint`] writes them.
    pub content: String,
    /// The SHA-256 checksum of the file the state belongs to.
    pub sha256: String,
    /// The number of entries the reader hands out per epoch.
    pub entries: u64,
    /// The seed of the shuffle.
    pub seed: u64,
    /// The epoch, from 0.
    pub epoch: u64,
    /// How many entries of the epoch were handed out, 0 to `entries`.
    pub position: u64,
}

impl ReaderState {
    /// The state as the bytes of a JSON file.
    pub fn to_json(&self) -> Result<Vec<u8>, DataError> {
        summary::to_json(self, "reader state")
    }

    /// Reads a state written by [`ReaderState::to_json`].
    pub fn from_json(bytes: &[u8]) -> Result<Self, DataError> {
        summary::from_json(bytes, "reader state", |state: &Self| state.schema_version)
    }
}

/// Hands out the entries of one split of a checked dataset, in an order shuffled from a
/// seed, epoch after epoch, without end.
///
/// Opening reads the file once: it is checked against its manifest, and the start of every
/// entry is noted with its line number and a checksum of its bytes. What it holds per entry
/// is bounded by [`DataLimits::READER_BYTES_PER_ENTRY`]. Entries are then read one at a
/// time, so the file never sits in memory. Blank lines of a text file are not handed out.
/// Each epoch is a new shuffle of all entries, drawn from the seed and the number of the
/// epoch; the same seed gives the same order on every machine.
///
/// On Windows the file is opened so that nobody can change it while the reader is open.
/// Everywhere each entry is checked again when it is read, and compared with its checksum:
/// a change of an entry that is handed out is [`DataError::State`], also one that keeps the
/// length and the entry valid.
#[derive(Debug)]
pub struct TrainingReader {
    file: File,
    shown: String,
    format: DatasetFormat,
    content: Content,
    max_line_bytes: u64,
    starts: Vec<Start>,
    order: Vec<usize>,
    state: ReaderState,
}

impl TrainingReader {
    /// Opens the split `split` of `dataset` at the start of epoch 0 of the shuffle `seed`.
    pub fn open(
        dataset: &DatasetRef<'_>,
        split: &str,
        content: &Content,
        seed: u64,
        limits: &DataLimits,
        progress: &mut ProgressFn<'_>,
    ) -> Result<Self, DataError> {
        limits.check()?;
        let found = find_split(dataset, split, limits)?;
        let state = ReaderState {
            schema_version: SCHEMA_VERSION,
            dataset: dataset.name.to_owned(),
            split: split.to_owned(),
            format: found.format,
            content: content.fingerprint(),
            sha256: found.split.sha256.clone(),
            entries: 0,
            seed,
            epoch: 0,
            position: 0,
        };
        Self::index(found, content, state, limits, progress)
    }

    /// Opens the split of `dataset` that `state` belongs to, at the place `state` names.
    ///
    /// The state has to name this dataset and split, the checksum and the format the
    /// manifest states, the content rules `content`, and the number of entries the file
    /// holds. Format and rules decide how the bytes are read, so a state made under others
    /// is refused.
    pub fn resume(
        dataset: &DatasetRef<'_>,
        split: &str,
        content: &Content,
        state: &ReaderState,
        limits: &DataLimits,
        progress: &mut ProgressFn<'_>,
    ) -> Result<Self, DataError> {
        limits.check()?;
        let refuse = |reason: String| Err(DataError::State { reason });
        if state.schema_version != SCHEMA_VERSION {
            return refuse(format!(
                "it has the schema version {}, this program reads {SCHEMA_VERSION}",
                state.schema_version
            ));
        }
        if state.dataset != dataset.name || state.split != split {
            return refuse(format!(
                "it belongs to the split \"{}\" of the dataset \"{}\"",
                state.split, state.dataset
            ));
        }
        if state.position > state.entries {
            return refuse(format!(
                "its position {} is beyond its {} entries",
                state.position, state.entries
            ));
        }
        let found = find_split(dataset, split, limits)?;
        if found.split.sha256 != state.sha256 {
            return refuse("it belongs to another version of the file".to_owned());
        }
        if found.format != state.format {
            return refuse(format!(
                "it was read as {:?}, the manifest now says {:?}",
                state.format, found.format
            ));
        }
        if content.fingerprint() != state.content {
            return refuse(format!(
                "it was read under the content rules \"{}\", now they are \"{}\"",
                state.content,
                content.fingerprint()
            ));
        }
        let reader = Self::index(found, content, state.clone(), limits, progress)?;
        if reader.entries() != state.entries {
            return refuse(format!(
                "it counts {} entries, the file holds {}",
                state.entries,
                reader.entries()
            ));
        }
        Ok(reader)
    }

    /// Reads the file once, checks it and notes the start of every entry.
    fn index(
        found: SplitFile,
        content: &Content,
        mut state: ReaderState,
        limits: &DataLimits,
        progress: &mut ProgressFn<'_>,
    ) -> Result<Self, DataError> {
        let shown = &found.split.file;
        let file = open_unchangeable(&found.path, shown)?;
        let scanned = file
            .try_clone()
            .map_err(|error| DataError::io_at(shown, "opening the file", &error))?;
        let mut checker = EntryChecker::new(found.format, content, limits.max_line_bytes)?;
        let mut starts = Vec::new();
        scan::scan(
            Source {
                file: scanned,
                shown,
                expected: Some(Expected {
                    bytes: found.split.bytes,
                    sha256: &found.split.sha256,
                }),
                copy: None,
                stage: Stage::Indexing,
            },
            &mut checker,
            limits,
            progress,
            &mut |line, entry| {
                if !entry.is_blank_line() {
                    starts.push(Start {
                        offset: line.start,
                        line: line.number,
                        digest: digest(line),
                    });
                }
                Ok(())
            },
        )?;
        state.entries = starts.len() as u64;
        let order = shuffle::permutation(starts.len(), state.seed, state.epoch);
        Ok(Self {
            file,
            shown: found.split.file,
            format: found.format,
            content: content.clone(),
            max_line_bytes: limits.max_line_bytes,
            starts,
            order,
            state,
        })
    }

    /// The number of entries per epoch.
    pub fn entries(&self) -> u64 {
        self.starts.len() as u64
    }

    /// Where the reader stands now.
    pub fn state(&self) -> ReaderState {
        self.state.clone()
    }

    /// The next entry. After the last entry of an epoch the next epoch begins; after the
    /// epoch numbered `u64::MAX` there is none, which is [`DataError::State`].
    pub fn next_entry(&mut self) -> Result<Entry, DataError> {
        if self.state.position >= self.entries() {
            self.state.epoch = self
                .state
                .epoch
                .checked_add(1)
                .ok_or_else(|| DataError::State {
                    reason: "the reader has handed out its last possible epoch".to_owned(),
                })?;
            self.state.position = 0;
            self.order = shuffle::permutation(self.starts.len(), self.state.seed, self.state.epoch);
        }
        let changed = || DataError::State {
            reason: "the file changed while it was read".to_owned(),
        };
        let index = usize::try_from(self.state.position)
            .ok()
            .and_then(|position| self.order.get(position))
            .copied()
            .ok_or_else(changed)?;
        let start = self.starts.get(index).copied().ok_or_else(changed)?;
        let entry = self.read_at(start)?;
        self.state.position += 1;
        Ok(entry)
    }

    /// Reads and checks the entry noted as `start`.
    fn read_at(&self, start: Start) -> Result<Entry, DataError> {
        let read_failed =
            |error: std::io::Error| DataError::io_at(&self.shown, "reading the file", &error);
        (&self.file)
            .seek(SeekFrom::Start(start.offset))
            .map_err(read_failed)?;
        let mut lines = LineReader::new(
            BufReader::new(&self.file),
            self.max_line_bytes,
            start.offset,
            start.line.saturating_sub(1),
        );
        let line = match lines.next_line() {
            Ok(Some(line)) => line,
            Ok(None) => {
                return Err(DataError::State {
                    reason: "the file changed while it was read".to_owned(),
                });
            }
            Err(LineFault::Io(error)) => return Err(read_failed(error)),
            Err(LineFault::TooLong(line)) => {
                return Err(DataError::LineTooLong {
                    file: self.shown.clone(),
                    line,
                    limit: self.max_line_bytes,
                });
            }
        };
        if digest(&line) != start.digest {
            return Err(DataError::State {
                reason: "the file changed while it was read".to_owned(),
            });
        }
        // Contradictions between pairs were checked when the reader was opened; one entry
        // alone is checked for everything else.
        let mut checker = EntryChecker::new(self.format, &self.content, self.max_line_bytes)?;
        checker.entry(&line).map_err(|problem| DataError::Entry {
            file: self.shown.clone(),
            line: start.line,
            problem,
        })
    }
}

/// Where an entry starts, and what it holds.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Start {
    /// The offset of its first byte in the file.
    offset: u64,
    /// The number of its line, from 1.
    line: u64,
    /// The first 8 bytes of the SHA-256 checksum of its bytes and line break.
    ///
    /// Eight bytes are enough for what it is for: the whole file was checked against the
    /// full checksum of its manifest when the reader was opened, on Windows nobody can write
    /// the file while it is open, and this checksum only has to notice an entry that was
    /// changed in between where the file cannot be locked. A change that is no attack passes
    /// unseen with a chance of 1 in 2^64 per entry read; finding another line with the same
    /// eight bytes on purpose takes about 2^64 SHA-256 computations. Sixteen bytes would add
    /// 8 bytes to every start, a third more (24 to 32 bytes).
    digest: u64,
}

/// The checksum of `line` a [`Start`] keeps.
fn digest(line: &Line<'_>) -> u64 {
    use sha2::{Digest, Sha256};
    let ending: &[u8] = match line.ending {
        LineEnding::Lf => b"\n",
        LineEnding::CrLf => b"\r\n",
        LineEnding::None => b"",
    };
    let hash = Sha256::new()
        .chain_update(line.content)
        .chain_update(ending)
        .finalize();
    let mut first = [0; 8];
    first.copy_from_slice(&hash[..8]);
    u64::from_le_bytes(first)
}

/// Opens `path`, shown as `shown`, for reading so that, on Windows, no one can write,
/// rename or delete it while it is open.
#[cfg(windows)]
fn open_unchangeable(path: &std::path::Path, shown: &str) -> Result<File, DataError> {
    use std::os::windows::fs::OpenOptionsExt;
    /// Others may open the file for reading only (`FILE_SHARE_READ` of the Windows API).
    const FILE_SHARE_READ: u32 = 0x1;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .map_err(|error| DataError::io_at(shown, "opening the file", &error))
}

/// Opens `path` for reading. Other systems have no share modes; see [`TrainingReader`].
#[cfg(not(windows))]
fn open_unchangeable(path: &std::path::Path, shown: &str) -> Result<File, DataError> {
    scan::open(path, shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImportRequest, import_dataset};
    use easylabs_ir::{Hardware, SafetyProfile};
    use std::{fmt::Write, mem::size_of, ops::ControlFlow, path::PathBuf};

    fn limits() -> DataLimits {
        DataLimits {
            project: SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 }),
            max_file_bytes: 1 << 20,
            max_line_bytes: 1 << 10,
            max_entries: 1 << 20,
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

    /// A new project folder for the test `test` with the text dataset `lines`, made of
    /// `text`.
    fn project_with_lines(test: &str, text: &str) -> PathBuf {
        let project = std::env::temp_dir().join(format!(
            "easylabs-data-reader-{test}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&project);
        std::fs::create_dir_all(&project).unwrap();
        let source = project.join("source.txt");
        std::fs::write(&source, text).unwrap();
        import_dataset(
            &ImportRequest {
                source: &source,
                project: &project,
                name: "lines",
                split: "train",
                format: DatasetFormat::Text,
                content: &Content::Any,
            },
            &limits(),
            &mut |_| ControlFlow::Continue(()),
        )
        .unwrap();
        project
    }

    fn open(project: &std::path::Path) -> TrainingReader {
        let dataset = DatasetRef {
            project,
            name: "lines",
        };
        TrainingReader::open(&dataset, "train", &Content::Any, 1, &limits(), &mut |_| {
            ControlFlow::Continue(())
        })
        .unwrap()
    }

    /// What the reader holds per entry: the starts and the order, at their capacity.
    fn held(reader: &TrainingReader) -> usize {
        reader.starts.capacity() * size_of::<Start>() + reader.order.capacity() * size_of::<usize>()
    }

    #[test]
    fn the_reader_holds_no_more_per_entry_than_documented() {
        let entries = 10_000_usize;
        let mut text = String::new();
        for index in 0..entries {
            writeln!(text, "line {index}").unwrap();
        }
        let project = project_with_lines("memory", &text);
        let mut reader = open(&project);
        let bound = usize::try_from(DataLimits::READER_BYTES_PER_ENTRY).unwrap() * entries;
        assert!(held(&reader) <= bound, "{} > {bound}", held(&reader));
        // Into the next epoch, which draws a new order.
        for _ in 0..=entries {
            reader.next_entry().unwrap();
        }
        assert!(held(&reader) <= bound, "{} > {bound}", held(&reader));
        drop(reader);
        std::fs::remove_dir_all(&project).unwrap();
    }

    #[test]
    fn the_checksum_of_an_entry_changes_with_every_bit_and_tells_many_entries_apart() {
        let content = b"{\"text\":\"an entry of a file\",\"n\":7}";
        let line = |content: &[u8], ending| {
            digest(&Line {
                number: 1,
                start: 0,
                content,
                ending,
            })
        };
        let original = line(content, LineEnding::Lf);
        for index in 0..content.len() {
            for bit in 0..8 {
                let mut changed = content.to_vec();
                changed[index] ^= 1 << bit;
                assert_ne!(line(&changed, LineEnding::Lf), original, "{index}.{bit}");
            }
        }
        // The line break is part of it, and so is the length.
        assert_ne!(line(content, LineEnding::CrLf), original);
        assert_ne!(line(content, LineEnding::None), original);
        assert_ne!(
            line(&content[..content.len() - 1], LineEnding::Lf),
            original
        );
        // Many entries that differ a little each have their own.
        let mut seen = std::collections::HashSet::new();
        for number in 0..200_000_u32 {
            let text = format!("{{\"text\":\"entry {number}\"}}");
            assert!(
                seen.insert(line(text.as_bytes(), LineEnding::Lf)),
                "{number}"
            );
        }
    }

    #[test]
    fn an_entry_changed_after_opening_is_refused_even_with_the_same_length() {
        let mut text = String::new();
        for index in 10..30 {
            writeln!(text, "line {index}").unwrap();
        }
        let project = project_with_lines("changed", &text);
        let mut reader = open(&project);
        reader.next_entry().unwrap();
        // Where the file cannot be locked, another program can write into it in place:
        // the same lengths, every line still a valid entry, but other bytes. The reader's
        // handle is pointed at such a file.
        let changed = project.join("changed.txt");
        std::fs::write(&changed, text.replace("line", "lime")).unwrap();
        reader.file = File::open(&changed).unwrap();
        let error = reader.next_entry().unwrap_err();
        assert_eq!(error.code(), "EL-DATA-050", "{error:?}");
        drop(reader);
        std::fs::remove_dir_all(&project).unwrap();
    }
}
