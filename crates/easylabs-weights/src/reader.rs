//! Reading single tensors from a file, piece by piece.

use crate::{
    Dtype, Header, Values, WeightLimits, WeightsChecksums, WeightsError,
    checksum::{TensorChecksum, hex},
    error::{preview, reserve},
    values::Decoder,
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    path::Path,
};

/// How many bytes are read at a time. A multiple of every element size, so that every
/// piece of a tensor holds whole elements.
const CHUNK_BYTES: usize = 64 * 1024;

/// A weight file whose header has been checked, from which single tensors are read.
///
/// Only the header is read when the reader is made. A tensor is read when it is asked for,
/// from its own range only, in pieces of 64 KiB, so that a file need not fit in memory;
/// [`WeightsReader::copy_to`] passes a tensor on without holding it at all.
///
/// Everything is read through the one source the header was read from. The reader trusts
/// nothing it reads later either: before and after every read the size of the source has to
/// be the size it had when the header was read, and [`WeightsReader::checksums`] also
/// compares the header bytes with those read at the start; otherwise the read fails with
/// [`WeightsError::FileChanged`].
///
/// A file opened with [`WeightsReader::open`] cannot change: on Windows nobody can write,
/// rename or delete it while the reader is open. For any other source the caller promises
/// that it does not change while the reader holds it; a change that keeps the size and the
/// header and only alters tensor bytes cannot be noticed by a single read, only by
/// comparing [`WeightsReader::checksums`] with checksums known from before.
#[derive(Debug)]
pub struct WeightsReader<R> {
    source: R,
    header: Header,
    header_sha256: [u8; 32],
}

impl WeightsReader<File> {
    /// Opens the file at `path` and reads its header under `limits`.
    ///
    /// On Windows the file is opened so that, while the reader is open, other programs may
    /// read it but not write, rename or delete it; a file another program has open for
    /// writing cannot be opened and gives [`WeightsError::Io`].
    pub fn open(path: &Path, limits: &WeightLimits) -> Result<Self, WeightsError> {
        let file = open_unchangeable(path)
            .map_err(|error| WeightsError::io("opening the file", &error))?;
        Self::new(file, limits)
    }
}

/// Opens `path` for reading so that nobody can write, rename or delete the file while it is
/// open.
#[cfg(windows)]
fn open_unchangeable(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    /// Others may open the file for reading only (`FILE_SHARE_READ` of the Windows API).
    const FILE_SHARE_READ: u32 = 0x1;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

/// Opens `path` for reading. Other systems have no share modes: a file replaced by a rename
/// keeps its old content for this handle, but a file written in place is only noticed when
/// its size or header changes (see [`WeightsReader`]).
#[cfg(not(windows))]
fn open_unchangeable(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

impl<R: Read + Seek> WeightsReader<R> {
    /// Reads the header of the file in `source` under `limits`; see [`Header::read`].
    ///
    /// `source` must not change while the reader holds it; see [`WeightsReader`] for what
    /// is noticed if it does.
    pub fn new(mut source: R, limits: &WeightLimits) -> Result<Self, WeightsError> {
        let (header, header_sha256) = Header::read_hashed(&mut source, limits)?;
        Ok(Self {
            source,
            header,
            header_sha256,
        })
    }

    /// The checked header.
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The source, for example to close the file.
    pub fn into_inner(self) -> R {
        self.source
    }

    /// The bytes of the tensor `name`, as stored: little-endian, row-major.
    ///
    /// Memory for them is reserved fallibly; a failure is [`WeightsError::OutOfMemory`].
    pub fn read_bytes(&mut self, name: &str) -> Result<Vec<u8>, WeightsError> {
        let (start, length, _, _) = self.place(name)?;
        let capacity =
            usize::try_from(length).map_err(|_| WeightsError::OutOfMemory { bytes: length })?;
        let mut bytes = Vec::new();
        reserve(&mut bytes, capacity)?;
        self.read_range(start, length, |piece| {
            bytes.extend_from_slice(piece);
            Ok(())
        })?;
        Ok(bytes)
    }

    /// Writes the bytes of the tensor `name` to `out`, a piece at a time, and returns how
    /// many were written. If the source turns out to have changed, part of the bytes may
    /// already be in `out`, and the error says so.
    pub fn copy_to<W: Write>(&mut self, name: &str, out: &mut W) -> Result<u64, WeightsError> {
        let (start, length, _, _) = self.place(name)?;
        self.read_range(start, length, |piece| {
            out.write_all(piece)
                .map_err(|error| WeightsError::io("writing the copy of a tensor", &error))
        })?;
        Ok(length)
    }

    /// The values of the tensor `name`. F32, F16 and BF16 give [`Values::F32`]; F64, I64,
    /// I32, U8 and BOOL give their own kind. Any other dtype is
    /// [`WeightsError::UnsupportedDtype`]; its bytes can still be read with
    /// [`WeightsReader::read_bytes`]. A BOOL byte other than 0 or 1 is refused.
    pub fn read_values(&mut self, name: &str) -> Result<Values, WeightsError> {
        let (start, length, dtype, elements) = self.place(name)?;
        let mut decoder = Decoder::new(name, dtype, elements)?;
        self.read_range(start, length, |piece| decoder.push(piece))?;
        Ok(decoder.finish())
    }

    /// The values of the tensor `name` as `f32`, for a tensor of dtype F32, F16 or BF16.
    /// The conversion of F16 and BF16 is exact.
    pub fn read_f32(&mut self, name: &str) -> Result<Vec<f32>, WeightsError> {
        let (_, _, dtype, _) = self.place(name)?;
        let unsupported = || WeightsError::UnsupportedDtype {
            name: preview(name),
            dtype: dtype.name(),
            wanted: "f32",
        };
        if !matches!(dtype, Dtype::F32 | Dtype::F16 | Dtype::Bf16) {
            return Err(unsupported());
        }
        match self.read_values(name)? {
            Values::F32(values) => Ok(values),
            _ => Err(unsupported()),
        }
    }

    /// The SHA-256 checksum of the bytes of the tensor `name`, as 64 lower-case hex digits.
    pub fn tensor_sha256(&mut self, name: &str) -> Result<String, WeightsError> {
        let (start, length, _, _) = self.place(name)?;
        let mut hasher = Sha256::new();
        self.read_range(start, length, |piece| {
            hasher.update(piece);
            Ok(())
        })?;
        Ok(hex(hasher))
    }

    /// The SHA-256 checksums of the whole file and of every tensor, from one pass over the
    /// file. The file has to be exactly as long as when its header was read, and its length
    /// prefix and header have to be the bytes that were checked then.
    pub fn checksums(&mut self) -> Result<WeightsChecksums, WeightsError> {
        self.check_size()?;
        let mut file = Sha256::new();
        let mut head = Sha256::new();
        stream(&mut self.source, 0, self.header.data_start(), |piece| {
            file.update(piece);
            head.update(piece);
            Ok(())
        })?;
        let head: [u8; 32] = head.finalize().into();
        if head != self.header_sha256 {
            return Err(WeightsError::FileChanged {
                detail: "its header is not the header that was read when it was opened".to_owned(),
            });
        }
        let mut tensors = Vec::new();
        reserve(&mut tensors, self.header.tensors().len())?;
        let data_start = self.header.data_start();
        for tensor in self.header.tensors() {
            let mut one = Sha256::new();
            let (begin, _) = tensor.data_offsets();
            stream(
                &mut self.source,
                data_start + begin,
                tensor.byte_len(),
                |piece| {
                    file.update(piece);
                    one.update(piece);
                    Ok(())
                },
            )?;
            tensors.push(TensorChecksum {
                name: tensor.name().to_owned(),
                bytes: tensor.byte_len(),
                sha256: hex(one),
            });
        }
        self.check_size()?;
        Ok(WeightsChecksums {
            file_bytes: self.header.file_bytes(),
            file_sha256: hex(file),
            tensors,
        })
    }

    /// Reads `length` bytes from `start` into `sink`, with the size of the source checked
    /// before and after.
    fn read_range(
        &mut self,
        start: u64,
        length: u64,
        sink: impl FnMut(&[u8]) -> Result<(), WeightsError>,
    ) -> Result<(), WeightsError> {
        self.check_size()?;
        stream(&mut self.source, start, length, sink)?;
        self.check_size()
    }

    /// Fails with [`WeightsError::FileChanged`] unless the source is as long as it was when
    /// its header was read.
    fn check_size(&mut self) -> Result<(), WeightsError> {
        let now = self
            .source
            .seek(SeekFrom::End(0))
            .map_err(|error| WeightsError::io("finding the size of the file", &error))?;
        let then = self.header.file_bytes();
        if now == then {
            Ok(())
        } else {
            Err(WeightsError::FileChanged {
                detail: format!("it has {now} bytes, it had {then} when its header was read"),
            })
        }
    }

    /// Where the tensor `name` lies in the file, how long it is, its dtype and its number
    /// of elements.
    fn place(&self, name: &str) -> Result<(u64, u64, Dtype, u64), WeightsError> {
        let tensor = self
            .header
            .tensor(name)
            .ok_or_else(|| WeightsError::TensorNotFound {
                name: preview(name),
            })?;
        let start = self.header.data_start() + tensor.data_offsets().0;
        Ok((
            start,
            tensor.byte_len(),
            tensor.dtype(),
            tensor.element_count(),
        ))
    }
}

/// Reads `length` bytes from `start` in pieces and hands each to `sink`.
fn stream<R: Read + Seek>(
    source: &mut R,
    start: u64,
    length: u64,
    mut sink: impl FnMut(&[u8]) -> Result<(), WeightsError>,
) -> Result<(), WeightsError> {
    source
        .seek(SeekFrom::Start(start))
        .map_err(|error| WeightsError::io("going to the data of a tensor", &error))?;
    let size = usize::try_from(length).map_or(CHUNK_BYTES, |length| length.min(CHUNK_BYTES));
    let mut buffer = vec![0u8; size];
    let mut left = length;
    while left > 0 {
        let take = buffer
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        let piece = &mut buffer[..take];
        source
            .read_exact(piece)
            .map_err(|error| match error.kind() {
                ErrorKind::UnexpectedEof => WeightsError::FileChanged {
                    detail: "it ends inside the data its header describes".to_owned(),
                },
                _ => WeightsError::io("reading the data of a tensor", &error),
            })?;
        sink(piece)?;
        left -= take as u64;
    }
    Ok(())
}
