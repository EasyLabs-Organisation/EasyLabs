//! Reading a file of the library that its publisher packed with gzip, such as the messages
//! of oasst1, without trusting how much it unpacks to.
//!
//! A few kilobytes of gzip can unpack to gigabytes. [`GzipReader`] therefore stops with an
//! error as soon as more than a given number of bytes would come out, before they are
//! handed on; whoever reads decides the bound, for example from the safety profile.

use flate2::read::MultiGzDecoder;
use std::io::{self, Read};

/// Unpacks gzip (also several members one after the other, as `cat a.gz b.gz` makes them)
/// and fails once more than `max_unpacked_bytes` would come out.
///
/// A damaged stream, a wrong checksum at the end of a member or a stream that ends too
/// early are errors of kind [`io::ErrorKind::InvalidData`] or
/// [`io::ErrorKind::UnexpectedEof`]; passing the bound is an error of kind
/// [`io::ErrorKind::FileTooLarge`]. After an error nothing more is read.
pub struct GzipReader<R> {
    inner: MultiGzDecoder<R>,
    max_unpacked_bytes: u64,
    unpacked: u64,
    failed: bool,
}

impl<R: Read> GzipReader<R> {
    /// Reads the packed bytes of `packed` and hands out at most `max_unpacked_bytes`.
    pub fn new(packed: R, max_unpacked_bytes: u64) -> Self {
        Self {
            inner: MultiGzDecoder::new(packed),
            max_unpacked_bytes,
            unpacked: 0,
            failed: false,
        }
    }

    /// The bytes handed out so far.
    pub fn unpacked_bytes(&self) -> u64 {
        self.unpacked
    }

    fn too_large(&mut self) -> io::Error {
        self.failed = true;
        io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!(
                "the file unpacks to more than {} bytes",
                self.max_unpacked_bytes
            ),
        )
    }
}

impl<R: Read> Read for GzipReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.failed {
            return Err(io::Error::other("reading stopped after an error"));
        }
        if buffer.is_empty() {
            return Ok(0);
        }
        let left = self.max_unpacked_bytes - self.unpacked;
        if left == 0 {
            // At the bound: one more byte that would come out is too much.
            let mut probe = [0_u8; 1];
            return match self.inner.read(&mut probe) {
                Ok(0) => Ok(0),
                Ok(_) => Err(self.too_large()),
                Err(error) => {
                    self.failed = true;
                    Err(error)
                }
            };
        }
        let wanted = buffer
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        match self.inner.read(&mut buffer[..wanted]) {
            Ok(count) => {
                self.unpacked += count as u64;
                Ok(count)
            }
            Err(error) => {
                self.failed = true;
                Err(error)
            }
        }
    }
}

impl<R> std::fmt::Debug for GzipReader<R> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GzipReader")
            .field("max_unpacked_bytes", &self.max_unpacked_bytes)
            .field("unpacked", &self.unpacked)
            .finish_non_exhaustive()
    }
}
