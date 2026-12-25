//! Reading a file line by line with bounded memory, while hashing and counting its bytes.

use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::File,
    io::{self, BufRead, BufWriter, ErrorKind, Read, Write},
};

/// How a line ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineEnding {
    /// `\n`.
    Lf,
    /// `\r\n`.
    CrLf,
    /// The last line of a file without a line break.
    None,
}

/// Marks the error a [`Tap`] raises when the file grows past its limit.
#[derive(Debug)]
struct OverLimit;

impl fmt::Display for OverLimit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the file is larger than the limit")
    }
}

impl std::error::Error for OverLimit {}

/// Marks an error of writing the copy, so that it is not taken for an error of reading.
#[derive(Debug)]
pub(crate) struct CopyFailed(pub(crate) io::Error);

impl fmt::Display for CopyFailed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for CopyFailed {}

/// Whether `error` says that the file grew past the limit of its [`Tap`].
pub(crate) fn is_over_limit(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.downcast_ref::<OverLimit>().is_some())
}

/// The write error inside `error`, if it is one.
pub(crate) fn copy_failure(error: &io::Error) -> Option<&io::Error> {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<CopyFailed>())
        .map(|copy| &copy.0)
}

/// Passes the bytes of a file through: hashes and counts them, refuses more than `limit`
/// bytes, and writes them to a copy if there is one.
pub(crate) struct Tap {
    file: File,
    hasher: Sha256,
    bytes: u64,
    limit: u64,
    copy: Option<BufWriter<File>>,
}

impl Tap {
    /// A tap on `file` that refuses more than `limit` bytes.
    pub(crate) fn new(file: File, limit: u64, copy: Option<File>) -> Self {
        Self {
            file,
            hasher: Sha256::new(),
            bytes: 0,
            limit,
            copy: copy.map(BufWriter::new),
        }
    }

    /// The number of bytes read and their SHA-256 checksum, and the copy, if there is one.
    pub(crate) fn finish(self) -> (u64, String, Option<BufWriter<File>>) {
        let sha256 = format!("{:x}", self.hasher.finalize());
        (self.bytes, sha256, self.copy)
    }
}

impl Read for Tap {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.file.read(buffer)?;
        let read = buffer.get(..count).unwrap_or_default();
        self.bytes = self.bytes.saturating_add(read.len() as u64);
        if self.bytes > self.limit {
            return Err(io::Error::other(OverLimit));
        }
        self.hasher.update(read);
        if let Some(copy) = &mut self.copy {
            copy.write_all(read)
                .map_err(|error| io::Error::other(CopyFailed(error)))?;
        }
        Ok(count)
    }
}

/// One line of a file.
#[derive(Debug)]
pub(crate) struct Line<'a> {
    /// The number of the line, from 1.
    pub(crate) number: u64,
    /// The offset of its first byte in the file.
    pub(crate) start: u64,
    /// Its bytes without the line break.
    pub(crate) content: &'a [u8],
    /// How it ended.
    pub(crate) ending: LineEnding,
}

/// Why no line could be read.
#[derive(Debug)]
pub(crate) enum LineFault {
    /// Reading failed.
    Io(io::Error),
    /// The line with this number is longer than the limit.
    TooLong(u64),
}

/// Reads lines of at most `max_line` bytes, without holding more than one line.
pub(crate) struct LineReader<R> {
    inner: R,
    max_line: u64,
    buffer: Vec<u8>,
    offset: u64,
    number: u64,
}

impl<R: BufRead> LineReader<R> {
    /// A reader of lines of at most `max_line` bytes from `inner`, whose first byte is at
    /// `offset` in the file and whose first line has the number `number + 1`.
    pub(crate) fn new(inner: R, max_line: u64, offset: u64, number: u64) -> Self {
        Self {
            inner,
            max_line,
            buffer: Vec::new(),
            offset,
            number,
        }
    }

    /// The offset in the file of the first byte not read yet.
    pub(crate) fn offset(&self) -> u64 {
        self.offset
    }

    /// The source of the lines.
    pub(crate) fn inner_mut(&mut self) -> &mut R {
        &mut self.inner
    }

    /// Gives the source of the lines back.
    pub(crate) fn into_inner(self) -> R {
        self.inner
    }

    /// The next line, or `None` at the end of the file.
    ///
    /// A line ends at `\n`; a `\r` right before it belongs to the line break. The last line
    /// of a file may end without a line break. A file that ends with a line break has no
    /// empty line after it.
    pub(crate) fn next_line(&mut self) -> Result<Option<Line<'_>>, LineFault> {
        self.buffer.clear();
        let start = self.offset;
        let mut read_any = false;
        let limit_with_cr = self.max_line.saturating_add(1);
        // Interruptions in a row, without anything read in between.
        let mut interrupted = 0_u32;
        loop {
            let available = match self.inner.fill_buf() {
                Ok(available) => available,
                Err(error)
                    if error.kind() == ErrorKind::Interrupted
                        && interrupted < easylabs_ir::MAX_INTERRUPTIONS =>
                {
                    interrupted += 1;
                    continue;
                }
                Err(error) => return Err(LineFault::Io(error)),
            };
            interrupted = 0;
            if available.is_empty() {
                if !read_any {
                    return Ok(None);
                }
                return self.finish(start, LineEnding::None);
            }
            read_any = true;
            match available.iter().position(|byte| *byte == b'\n') {
                Some(end) => {
                    self.buffer
                        .extend_from_slice(available.get(..end).unwrap_or_default());
                    self.inner.consume(end + 1);
                    self.offset = self.offset.saturating_add(end as u64 + 1);
                    let ending = if self.buffer.last() == Some(&b'\r') {
                        self.buffer.pop();
                        LineEnding::CrLf
                    } else {
                        LineEnding::Lf
                    };
                    return self.finish(start, ending);
                }
                None => {
                    let count = available.len();
                    self.buffer.extend_from_slice(available);
                    self.inner.consume(count);
                    self.offset = self.offset.saturating_add(count as u64);
                    if self.buffer.len() as u64 > limit_with_cr {
                        return Err(LineFault::TooLong(self.number + 1));
                    }
                }
            }
        }
    }

    fn finish(&mut self, start: u64, ending: LineEnding) -> Result<Option<Line<'_>>, LineFault> {
        self.number += 1;
        if self.buffer.len() as u64 > self.max_line {
            return Err(LineFault::TooLong(self.number));
        }
        Ok(Some(Line {
            number: self.number,
            start,
            content: &self.buffer,
            ending,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Number, start, content and ending of a line.
    type Found = (u64, u64, Vec<u8>, LineEnding);

    fn lines(bytes: &[u8], max_line: u64) -> Result<Vec<Found>, u64> {
        let mut reader = LineReader::new(bytes, max_line, 0, 0);
        let mut found = Vec::new();
        loop {
            match reader.next_line() {
                Ok(Some(line)) => {
                    found.push((line.number, line.start, line.content.to_vec(), line.ending))
                }
                Ok(None) => return Ok(found),
                Err(LineFault::TooLong(line)) => return Err(line),
                Err(LineFault::Io(error)) => panic!("{error}"),
            }
        }
    }

    /// A reader interrupted `times` times before every byte; it stops the test where a
    /// read would be tried again without end.
    struct Interrupting(u32, u32, Vec<u8>, u32);

    impl io::Read for Interrupting {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.3 += 1;
            assert!(
                self.3 < 100_000,
                "an interrupted read was tried again without end"
            );
            if self.1 < self.0 {
                self.1 += 1;
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            self.1 = 0;
            match (self.2.is_empty(), buffer.first_mut()) {
                (false, Some(first)) => {
                    *first = self.2.remove(0);
                    Ok(1)
                }
                _ => Ok(0),
            }
        }
    }

    #[test]
    fn interruptions_without_end_fail_and_a_few_before_every_byte_pass() {
        let endless = Interrupting(u32::MAX, 0, b"a\n".to_vec(), 0);
        let mut reader = LineReader::new(io::BufReader::new(endless), 10, 0, 0);
        match reader.next_line() {
            Err(LineFault::Io(error)) => assert_eq!(error.kind(), io::ErrorKind::Interrupted),
            Err(LineFault::TooLong(line)) => panic!("too long: {line}"),
            Ok(found) => panic!("{:?}", found.map(|line| line.content.to_vec())),
        }
        let few = Interrupting(easylabs_ir::MAX_INTERRUPTIONS, 0, b"ab\nc".to_vec(), 0);
        let mut reader = LineReader::new(io::BufReader::new(few), 10, 0, 0);
        assert_eq!(reader.next_line().unwrap().unwrap().content, b"ab");
        assert_eq!(reader.next_line().unwrap().unwrap().content, b"c");
        assert!(reader.next_line().unwrap().is_none());
    }

    #[test]
    fn line_breaks_of_both_kinds_and_a_last_line_without_one() {
        let found = lines(b"a\r\nbb\n\nccc", 10).unwrap();
        assert_eq!(
            found,
            [
                (1, 0, b"a".to_vec(), LineEnding::CrLf),
                (2, 3, b"bb".to_vec(), LineEnding::Lf),
                (3, 6, b"".to_vec(), LineEnding::Lf),
                (4, 7, b"ccc".to_vec(), LineEnding::None),
            ]
        );
    }

    #[test]
    fn an_empty_input_has_no_line_and_a_final_break_adds_none() {
        assert!(lines(b"", 10).unwrap().is_empty());
        assert_eq!(lines(b"x\n", 10).unwrap().len(), 1);
    }

    #[test]
    fn a_lone_carriage_return_stays_in_the_line() {
        let found = lines(b"a\rb\nc\r", 10).unwrap();
        assert_eq!(found[0].2, b"a\rb");
        assert_eq!(found[1].2, b"c\r");
    }

    #[test]
    fn the_limit_counts_the_line_without_its_break() {
        assert!(lines(b"abc\r\nabc", 3).is_ok());
        assert_eq!(lines(b"abc\nabcd\n", 3), Err(2));
        assert_eq!(lines(b"abcd", 3), Err(1));
    }

    #[test]
    fn the_tap_hashes_copies_and_stops_at_its_limit() {
        let folder = std::env::temp_dir().join(format!("easylabs-data-tap-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let source = folder.join("source.txt");
        let copy = folder.join("copy.txt");
        std::fs::write(&source, b"0123456789").unwrap();

        let mut tap = Tap::new(
            File::open(&source).unwrap(),
            10,
            Some(File::create(&copy).unwrap()),
        );
        io::copy(&mut tap, &mut io::sink()).unwrap();
        let (bytes, sha256, writer) = tap.finish();
        assert_eq!(bytes, 10);
        assert_eq!(sha256, easylabs_ir::fingerprint(b"0123456789"));
        drop(writer);
        assert_eq!(std::fs::read(&copy).unwrap(), b"0123456789");

        let mut small = Tap::new(File::open(&source).unwrap(), 9, None);
        let error = io::copy(&mut small, &mut io::sink()).unwrap_err();
        assert!(is_over_limit(&error), "{error}");
        assert!(copy_failure(&error).is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_long_line_is_refused_without_reading_it_whole() {
        let long = vec![b'x'; 1 << 20];
        let reader = io::BufReader::with_capacity(16, &long[..]);
        let mut lines = LineReader::new(reader, 8, 0, 0);
        assert!(matches!(lines.next_line(), Err(LineFault::TooLong(1))));
        assert!(lines.buffer.len() < 64);
    }
}
