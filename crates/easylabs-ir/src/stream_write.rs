//! Writing a large file in one step without holding it in memory.

use crate::{
    RetryLimits, WriteError, WriteOptions, Written, atomic::write_through_temporary, read_retrying,
    write_error::Failed,
};
use std::{
    io::{self, BufWriter, ErrorKind, Read, Write},
    path::Path,
};

/// The bounds of a write from a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteLimits {
    /// The most bytes the file may get. A write that would make it larger fails before the
    /// first byte beyond the limit reaches the disk.
    pub max_bytes: u64,
    /// How long a step that another program holds up is tried again.
    pub retry: RetryLimits,
}

impl WriteLimits {
    /// At most `max_bytes` bytes, with the retry time of [`RetryLimits::default`].
    pub fn new(max_bytes: u64) -> Self {
        Self {
            max_bytes,
            retry: RetryLimits::default(),
        }
    }
}

/// How many bytes are read from a source at a time.
const CHUNK_BYTES: usize = 64 * 1024;

/// The step a stream write is in when its bytes are refused.
const WRITING: &str = "writing the temporary file";

/// A writer that refuses every byte beyond a limit, and remembers that it did.
struct Bounded<W> {
    inner: W,
    written: u64,
    limit: u64,
    exceeded: bool,
}

impl<W: Write> Bounded<W> {
    fn new(inner: W, limit: u64) -> Self {
        Self {
            inner,
            written: 0,
            limit,
            exceeded: false,
        }
    }

    /// The error of a write beyond the limit.
    fn too_large(&self) -> io::Error {
        io::Error::new(
            ErrorKind::FileTooLarge,
            format!(
                "the file would be larger than the limit of {} bytes",
                self.limit
            ),
        )
    }
}

impl<W: Write> Write for Bounded<W> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let length = u64::try_from(buffer.len()).unwrap_or(u64::MAX);
        if self.written.saturating_add(length) > self.limit {
            self.exceeded = true;
            return Err(self.too_large());
        }
        let count = self.inner.write(buffer)?;
        self.written = self
            .written
            .saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Fills `file` through a bounded, buffered writer handed to `write`, and returns the
/// number of bytes written.
///
/// A write beyond the limit fails also when `write` drops its error and returns `Ok`.
fn fill_bounded(
    file: &mut dyn Write,
    max_bytes: u64,
    write: impl FnOnce(&mut Bounded<BufWriter<&mut dyn Write>>) -> Result<(), Failed>,
) -> Result<u64, Failed> {
    let mut bounded = Bounded::new(BufWriter::new(file), max_bytes);
    let written = write(&mut bounded);
    if bounded.exceeded {
        return Err(Failed::new(WRITING, bounded.too_large()));
    }
    written?;
    bounded
        .flush()
        .map_err(|error| Failed::new(WRITING, error))?;
    Ok(bounded.written)
}

/// Writes what `source` yields to the file at `path` in one step, and returns what it did:
/// the number of bytes written in [`Written::bytes`], and a temporary file that could not
/// be removed in [`Written::left_over`].
///
/// It keeps every promise of [`write_atomic`](crate::write_atomic): the bytes go to a
/// temporary file in the same folder, are flushed, and only then get the name `path`; an
/// existing file is replaced only with `overwrite`, a folder never; the folder of `path`
/// has to exist. On top of that:
///
/// - only a small buffer is held in memory, so a file of any size can be written;
/// - the file gets at most `limits.max_bytes` bytes. A source that yields more ends the
///   write with [`WriteError::Io`] of kind [`ErrorKind::FileTooLarge`] before the first
///   byte beyond the limit reaches the disk;
/// - after any failure, also a failure of `source` ("reading the source"), the temporary
///   file is removed and the target is as it was
///   ([`WriteStage::TargetUnchanged`](crate::WriteStage::TargetUnchanged)); a temporary
///   file that cannot be removed is named in
///   [`WriteError::left_over`](crate::WriteError::left_over);
/// - a step that another program holds up is tried again for `limits.retry`.
pub fn write_atomic_from(
    path: &Path,
    source: &mut impl Read,
    options: WriteOptions,
    limits: &WriteLimits,
) -> Result<Written, WriteError> {
    write_atomic_by(path, options, limits, |writer| {
        let mut chunk = vec![0; CHUNK_BYTES];
        loop {
            let count = match read_retrying(source, &mut chunk) {
                Ok(0) => return Ok(()),
                Ok(count) => count,
                Err(error) => return Err(StreamError::Source(error)),
            };
            let piece = chunk.get(..count).unwrap_or_default();
            writer.write_all(piece).map_err(StreamError::Write)?;
        }
    })
}

/// Why the callback of [`write_atomic_by`] stopped: its own writing failed, or the source
/// it copies from did.
#[derive(Debug)]
pub enum StreamError {
    /// Writing to the writer failed, for example beyond the limit.
    Write(io::Error),
    /// Reading what is to be written failed.
    Source(io::Error),
}

impl From<io::Error> for StreamError {
    /// An error of the writer.
    fn from(error: io::Error) -> Self {
        Self::Write(error)
    }
}

/// Writes the file at `path` in one step through `write`, which gets a writer, and returns
/// what it did, as [`write_atomic_from`] does.
///
/// It keeps the promises of [`write_atomic_from`]: the writer leads to a temporary file in
/// the same folder and refuses every byte beyond `limits.max_bytes`; only when `write`
/// returns `Ok` is the file flushed and named `path`. If `write` returns an error, or if
/// it went over the limit and dropped that error, the temporary file is removed and the
/// target is as it was. A writer that serializes piece by piece, tensor by tensor, so
/// never needs the whole file in memory. The writer is buffered.
///
/// An error of `write` is [`WriteError::Io`] with the operation "writing the temporary
/// file" for [`StreamError::Write`] and "reading the source" for [`StreamError::Source`],
/// and the kind of the error it returned.
pub fn write_atomic_by(
    path: &Path,
    options: WriteOptions,
    limits: &WriteLimits,
    write: impl FnOnce(&mut dyn Write) -> Result<(), StreamError>,
) -> Result<Written, WriteError> {
    write_through_temporary(path, options, &limits.retry, |file| {
        fill_bounded(file, limits.max_bytes, |writer| {
            write(writer).map_err(|error| match error {
                StreamError::Write(error) => Failed::new(WRITING, error),
                StreamError::Source(error) => Failed::new("reading the source", error),
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::Bounded;
    use std::io::{ErrorKind, Write};

    #[test]
    fn the_limit_is_kept_to_the_byte() {
        let mut bounded = Bounded::new(Vec::new(), 4);
        bounded.write_all(b"abcd").unwrap();
        let error = bounded.write_all(b"e").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::FileTooLarge);
        assert!(bounded.exceeded);
        assert_eq!(bounded.inner, b"abcd");
        assert_eq!(bounded.written, 4);
    }

    #[test]
    fn a_piece_that_would_pass_the_limit_is_not_written_at_all() {
        let mut bounded = Bounded::new(Vec::new(), 4);
        bounded.write_all(b"ab").unwrap();
        assert!(bounded.write_all(b"cde").is_err());
        assert_eq!(bounded.inner, b"ab");
    }
}
