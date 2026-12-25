//! The one pass over a dataset file every step shares: bounded, hashed, checked, reported.

use crate::{
    DataError, DataLimits, Entry, LineEndings,
    content::EntryChecker,
    lines::{self, Line, LineEnding, LineFault, LineReader, Tap},
    progress::{ProgressFn, Reporter, Stage},
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, BufWriter},
    path::Path,
};

/// What the manifest states about a file.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Expected<'a> {
    /// The size in bytes.
    pub(crate) bytes: u64,
    /// The SHA-256 checksum.
    pub(crate) sha256: &'a str,
}

/// A file to pass over.
pub(crate) struct Source<'a> {
    /// The open file.
    pub(crate) file: File,
    /// Its name in messages.
    pub(crate) shown: &'a str,
    /// What its manifest states, when it has one.
    pub(crate) expected: Option<Expected<'a>>,
    /// A file every byte is copied to.
    pub(crate) copy: Option<File>,
    /// The part of the step, for progress reports.
    pub(crate) stage: Stage,
}

/// What a pass found.
pub(crate) struct Summary {
    /// The size of the file in bytes.
    pub(crate) bytes: u64,
    /// Its SHA-256 checksum.
    pub(crate) sha256: String,
    /// The number of lines.
    pub(crate) lines: u64,
    /// The number of entries the training reader hands out: every line of JSON Lines,
    /// every line of text that is not blank.
    pub(crate) entries: u64,
    /// How the lines ended.
    pub(crate) endings: LineEndings,
    /// The copy, still to be flushed.
    pub(crate) copy: Option<BufWriter<File>>,
}

/// Reads the file of `source` once, line by line.
///
/// The file may be at most `limits.max_file_bytes` long, a line at most
/// `limits.max_line_bytes`, and it may have at most `limits.max_entries` lines. Every line
/// is checked by `checker` and handed to `visit` with its entry. With a manifest, a problem
/// in an entry is reported after the size and the checksum, so that a changed file is
/// named as changed; without one, the first problem ends the pass. A file without an entry
/// is refused: an empty file, or a text file of nothing but blank lines.
pub(crate) fn scan(
    source: Source<'_>,
    checker: &mut EntryChecker<'_>,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
    visit: &mut dyn FnMut(&Line<'_>, &Entry) -> Result<(), DataError>,
) -> Result<Summary, DataError> {
    let Source {
        file,
        shown,
        expected,
        copy,
        stage,
    } = source;
    let size = size_before(&file, shown, expected, limits)?;
    let read_failed = |error: io::Error| read_failure(&error, shown, limits);
    let mut reporter = Reporter::new(progress, stage, size);
    reporter.report(0)?;
    let tap = Tap::new(file, limits.max_file_bytes, copy);
    let mut reader = LineReader::new(BufReader::new(tap), limits.max_line_bytes, 0, 0);
    let (mut lines, mut entries) = (0_u64, 0_u64);
    let mut endings = LineEndings::default();
    let mut problem = None;
    loop {
        let line = match reader.next_line() {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(LineFault::Io(error)) => return Err(read_failed(error)),
            Err(LineFault::TooLong(line)) => {
                return Err(DataError::LineTooLong {
                    file: shown.to_owned(),
                    line,
                    limit: limits.max_line_bytes,
                });
            }
        };
        lines += 1;
        if lines > limits.max_entries {
            return Err(DataError::TooManyEntries {
                file: shown.to_owned(),
                limit: limits.max_entries,
            });
        }
        match line.ending {
            LineEnding::Lf => endings.lf += 1,
            LineEnding::CrLf => endings.crlf += 1,
            LineEnding::None => endings.none += 1,
        }
        let done = line.start.saturating_add(line.content.len() as u64);
        match checker.entry(&line) {
            Ok(entry) => {
                if !entry.is_blank_line() {
                    entries += 1;
                }
                visit(&line, &entry)?;
            }
            Err(found) => {
                let error = DataError::Entry {
                    file: shown.to_owned(),
                    line: line.number,
                    problem: found,
                };
                if expected.is_none() {
                    return Err(error);
                }
                problem = Some(error);
                break;
            }
        }
        reporter.advance(done)?;
    }
    if problem.is_some() {
        // Read the rest without looking at it, so that the checksum covers the whole file,
        // still reporting progress, so that the caller can cancel.
        read_rest(&mut reader, &mut reporter, &read_failed)?;
    }
    let (bytes, sha256, copy) = reader.into_inner().into_inner().finish();
    reporter.report(bytes)?;
    compare(shown, expected, bytes, sha256.as_str())?;
    if let Some(error) = problem {
        return Err(error);
    }
    if entries == 0 {
        return Err(DataError::NoEntries {
            file: shown.to_owned(),
        });
    }
    Ok(Summary {
        bytes,
        sha256,
        lines,
        entries,
        endings,
        copy,
    })
}

/// Reads the first `wanted` entries of the file of `source`, each checked by `checker`, and
/// then the rest of the file without looking at it, so that its size and checksum are
/// checked against its manifest as in [`scan`]. Returns the entries and whether they are all
/// entries of the file. A problem in a line that is read is reported after the size and the
/// checksum, so that a changed file is named as changed.
pub(crate) fn head(
    source: Source<'_>,
    checker: &mut EntryChecker<'_>,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
    wanted: usize,
) -> Result<(Vec<Entry>, bool), DataError> {
    let Source {
        file,
        shown,
        expected,
        copy: _,
        stage,
    } = source;
    let size = size_before(&file, shown, expected, limits)?;
    let read_failed = |error: io::Error| read_failure(&error, shown, limits);
    let mut reporter = Reporter::new(progress, stage, size);
    reporter.report(0)?;
    let tap = Tap::new(file, limits.max_file_bytes, None);
    let mut reader = LineReader::new(BufReader::new(tap), limits.max_line_bytes, 0, 0);
    let mut entries = Vec::new();
    let mut complete = true;
    let mut problem = None;
    loop {
        let line = match reader.next_line() {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(LineFault::Io(error)) => return Err(read_failed(error)),
            Err(LineFault::TooLong(line)) => {
                problem = Some(DataError::LineTooLong {
                    file: shown.to_owned(),
                    line,
                    limit: limits.max_line_bytes,
                });
                break;
            }
        };
        if entries.len() >= wanted {
            complete = false;
            break;
        }
        match checker.entry(&line) {
            Ok(entry) => entries.push(entry),
            Err(found) => {
                problem = Some(DataError::Entry {
                    file: shown.to_owned(),
                    line: line.number,
                    problem: found,
                });
                break;
            }
        }
        reporter.advance(reader.offset())?;
    }
    read_rest(&mut reader, &mut reporter, &read_failed)?;
    let (bytes, sha256, _) = reader.into_inner().into_inner().finish();
    reporter.report(bytes)?;
    compare(shown, expected, bytes, &sha256)?;
    match problem {
        Some(error) => Err(error),
        None => Ok((entries, complete)),
    }
}

/// The size of `file`, shown as `shown`, once it is checked to be a regular file within
/// `limits` and, with a manifest, of the size it states.
fn size_before(
    file: &File,
    shown: &str,
    expected: Option<Expected<'_>>,
    limits: &DataLimits,
) -> Result<u64, DataError> {
    let metadata = file
        .metadata()
        .map_err(|error| DataError::io_at(shown, "reading its metadata", &error))?;
    if !metadata.is_file() {
        return Err(DataError::NotAFile {
            path: shown.to_owned(),
        });
    }
    if metadata.len() > limits.max_file_bytes {
        return Err(DataError::TooLarge {
            file: shown.to_owned(),
            limit: limits.max_file_bytes,
        });
    }
    if let Some(expected) = expected
        && metadata.len() != expected.bytes
    {
        return Err(DataError::SizeMismatch {
            file: shown.to_owned(),
            expected: expected.bytes,
            found: metadata.len(),
        });
    }
    Ok(metadata.len())
}

/// What a failed read of the file shown as `shown` is.
fn read_failure(error: &io::Error, shown: &str, limits: &DataLimits) -> DataError {
    if lines::is_over_limit(error) {
        DataError::TooLarge {
            file: shown.to_owned(),
            limit: limits.max_file_bytes,
        }
    } else if let Some(copy) = lines::copy_failure(error) {
        DataError::io_at(shown, "writing the copy", copy)
    } else {
        DataError::io_at(shown, "reading the file", error)
    }
}

/// Reads the rest of the file behind `reader` without looking at it, reporting progress.
fn read_rest<R: BufRead>(
    reader: &mut LineReader<R>,
    reporter: &mut Reporter<'_, '_>,
    read_failed: &dyn Fn(io::Error) -> DataError,
) -> Result<(), DataError> {
    let mut done = reader.offset();
    let mut interrupted = 0_u32;
    loop {
        let count = match reader.inner_mut().fill_buf() {
            Ok(available) => available.len(),
            Err(error)
                if error.kind() == io::ErrorKind::Interrupted
                    && interrupted < easylabs_ir::MAX_INTERRUPTIONS =>
            {
                interrupted += 1;
                continue;
            }
            Err(error) => return Err(read_failed(error)),
        };
        interrupted = 0;
        if count == 0 {
            return Ok(());
        }
        reader.inner_mut().consume(count);
        done = done.saturating_add(count as u64);
        reporter.advance(done)?;
    }
}

/// Fails if `bytes` and `sha256`, what was read of the file shown as `shown`, are not what
/// its manifest states.
fn compare(
    shown: &str,
    expected: Option<Expected<'_>>,
    bytes: u64,
    sha256: &str,
) -> Result<(), DataError> {
    let Some(expected) = expected else {
        return Ok(());
    };
    if bytes != expected.bytes {
        return Err(DataError::SizeMismatch {
            file: shown.to_owned(),
            expected: expected.bytes,
            found: bytes,
        });
    }
    if sha256 != expected.sha256 {
        return Err(DataError::ChecksumMismatch {
            file: shown.to_owned(),
            expected: expected.sha256.to_owned(),
            found: sha256.to_owned(),
        });
    }
    Ok(())
}

/// Opens the file at `path`, shown as `shown`, for reading.
pub(crate) fn open(path: &Path, shown: &str) -> Result<File, DataError> {
    File::open(path).map_err(|error| DataError::io_at(shown, "opening the file", &error))
}

/// Calls `visit` for nothing; for passes that only check.
pub(crate) fn ignore(_line: &Line<'_>, _entry: &Entry) -> Result<(), DataError> {
    Ok(())
}
