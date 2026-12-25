//! The header of a weight file: what tensors it holds and where, checked before anything
//! else is read.

mod json;

use crate::{
    Dtype, WeightLimits, WeightsError,
    dtype::{SizeFault, tensor_size},
    error::{preview, reserve},
};
use json::RawTensor;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
};

/// The bytes before the header that state its length: a little-endian `u64`.
pub const LENGTH_PREFIX_BYTES: u64 = 8;

/// One tensor as the header describes it. Its range has been checked against the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TensorInfo {
    name: String,
    dtype: Dtype,
    shape: Vec<u64>,
    offsets: (u64, u64),
    elements: u64,
}

impl TensorInfo {
    /// The name of the tensor, such as `model.layers.0.mlp.up_proj.weight`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The type of its elements.
    pub fn dtype(&self) -> Dtype {
        self.dtype
    }

    /// The length of every axis, outermost first; empty for a single value.
    pub fn shape(&self) -> &[u64] {
        &self.shape
    }

    /// Where its bytes begin and end, counted from the start of the data (the first byte
    /// after the header), the end not included.
    pub fn data_offsets(&self) -> (u64, u64) {
        self.offsets
    }

    /// The number of elements: the product of the shape.
    pub fn element_count(&self) -> u64 {
        self.elements
    }

    /// The number of bytes of its data.
    pub fn byte_len(&self) -> u64 {
        self.offsets.1 - self.offsets.0
    }
}

/// The checked header of a weight file.
///
/// [`Header::read`] accepts a header only if every rule of the format holds: the header
/// fits in the file and in the caller's bounds, is UTF-8 JSON that begins with `{`, names
/// no key twice and only known dtypes, and the ranges of the tensors match their shapes,
/// lie inside the file, and cover the data without a hole or an overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// In the order of the data.
    tensors: Vec<TensorInfo>,
    /// Positions in `tensors`, sorted by name.
    by_name: Vec<usize>,
    metadata: BTreeMap<String, String>,
    header_bytes: u64,
    file_bytes: u64,
}

impl Header {
    /// Reads and checks the header of the file in `source`, under `limits`.
    ///
    /// The size of the file is taken from `source` first. The header length it states is
    /// checked against that size and against `limits` before the header is read, and only
    /// the header is read; no tensor data is touched.
    pub fn read<R: Read + Seek>(
        source: &mut R,
        limits: &WeightLimits,
    ) -> Result<Self, WeightsError> {
        Self::read_hashed(source, limits).map(|(header, _)| header)
    }

    /// Reads and checks the header as [`Header::read`] does, and gives the SHA-256 digest
    /// of the bytes it was read from: the length prefix and the header text.
    pub(crate) fn read_hashed<R: Read + Seek>(
        source: &mut R,
        limits: &WeightLimits,
    ) -> Result<(Self, [u8; 32]), WeightsError> {
        let file_bytes = source
            .seek(SeekFrom::End(0))
            .map_err(|error| WeightsError::io("finding the size of the file", &error))?;
        if file_bytes < LENGTH_PREFIX_BYTES {
            return Err(WeightsError::FileTooShort { bytes: file_bytes });
        }
        source
            .seek(SeekFrom::Start(0))
            .map_err(|error| WeightsError::io("going to the start of the file", &error))?;
        let mut prefix = [0; 8];
        source
            .read_exact(&mut prefix)
            .map_err(|error| WeightsError::io("reading the header length", &error))?;
        let header_bytes = u64::from_le_bytes(prefix);
        if header_bytes > limits.max_header_bytes {
            return Err(WeightsError::HeaderTooLarge {
                bytes: header_bytes,
                limit: limits.max_header_bytes,
            });
        }
        let available = file_bytes - LENGTH_PREFIX_BYTES;
        if header_bytes > available {
            return Err(WeightsError::HeaderBeyondFile {
                header_bytes,
                available,
            });
        }
        let data_bytes = available - header_bytes;
        if data_bytes > limits.max_data_bytes {
            return Err(WeightsError::DataTooLarge {
                bytes: data_bytes,
                limit: limits.max_data_bytes,
            });
        }
        let length = usize::try_from(header_bytes).map_err(|_| WeightsError::OutOfMemory {
            bytes: header_bytes,
        })?;
        let mut text = Vec::new();
        reserve(&mut text, length)?;
        source
            .take(header_bytes)
            .read_to_end(&mut text)
            .map_err(|error| WeightsError::io("reading the header", &error))?;
        if text.len() != length {
            return Err(WeightsError::FileChanged {
                detail: format!("the header ended after {} of {length} bytes", text.len()),
            });
        }
        let mut digest = Sha256::new();
        digest.update(prefix);
        digest.update(&text);
        let header = Self::check(&text, header_bytes, file_bytes, limits)?;
        Ok((header, digest.finalize().into()))
    }

    /// Checks the header text `text` of a file of `file_bytes` bytes.
    fn check(
        text: &[u8],
        header_bytes: u64,
        file_bytes: u64,
        limits: &WeightLimits,
    ) -> Result<Self, WeightsError> {
        let text = std::str::from_utf8(text).map_err(|error| WeightsError::HeaderNotUtf8 {
            valid_up_to: error.valid_up_to(),
        })?;
        if !text.starts_with('{') {
            return Err(WeightsError::HeaderNotObject);
        }
        let parsed = json::parse(text, limits)?;
        let data_bytes = file_bytes - LENGTH_PREFIX_BYTES - header_bytes;
        let mut by_name: Vec<usize> = (0..parsed.tensors.len()).collect();
        by_name.sort_unstable_by(|&a, &b| parsed.tensors[a].name.cmp(&parsed.tensors[b].name));
        if let Some(pair) = by_name
            .windows(2)
            .find(|pair| parsed.tensors[pair[0]].name == parsed.tensors[pair[1]].name)
        {
            return Err(json::duplicate(&parsed.tensors[pair[0]].name));
        }
        let mut tensors = Vec::new();
        reserve(&mut tensors, parsed.tensors.len())?;
        for raw in parsed.tensors {
            tensors.push(checked(raw, data_bytes)?);
        }
        // Empty tensors first where ranges begin at the same offset; a second non-empty
        // tensor at the same offset is an overlap.
        tensors.sort_by(|a, b| a.offsets.cmp(&b.offsets).then_with(|| a.name.cmp(&b.name)));
        check_coverage(&tensors, data_bytes)?;
        let mut by_name: Vec<usize> = (0..tensors.len()).collect();
        by_name.sort_unstable_by(|&a, &b| tensors[a].name.cmp(&tensors[b].name));
        Ok(Self {
            tensors,
            by_name,
            metadata: parsed.metadata,
            header_bytes,
            file_bytes,
        })
    }

    /// The tensors in the order of their data in the file.
    pub fn tensors(&self) -> &[TensorInfo] {
        &self.tensors
    }

    /// The tensor named `name`, if the file has one.
    pub fn tensor(&self, name: &str) -> Option<&TensorInfo> {
        self.by_name
            .binary_search_by(|&index| self.tensors[index].name.as_str().cmp(name))
            .ok()
            .map(|found| &self.tensors[self.by_name[found]])
    }

    /// The free text pairs of `__metadata__`, sorted by key. Empty if the file has none.
    pub fn metadata(&self) -> &BTreeMap<String, String> {
        &self.metadata
    }

    /// The length of the header text in bytes, as the file states it.
    pub fn header_bytes(&self) -> u64 {
        self.header_bytes
    }

    /// Where the data begins in the file: after the length and the header.
    pub fn data_start(&self) -> u64 {
        LENGTH_PREFIX_BYTES + self.header_bytes
    }

    /// The bytes of tensor data: everything after the header.
    pub fn data_bytes(&self) -> u64 {
        self.file_bytes - self.data_start()
    }

    /// The size of the whole file when its header was read.
    pub fn file_bytes(&self) -> u64 {
        self.file_bytes
    }
}

/// Checks one tensor on its own: its size against its range, and its range against the
/// data.
fn checked(raw: RawTensor, data_bytes: u64) -> Result<TensorInfo, WeightsError> {
    let name = || preview(&raw.name);
    let (elements, bytes) = tensor_size(raw.dtype, &raw.shape).map_err(|fault| match fault {
        SizeFault::Overflow => WeightsError::ShapeOverflow { name: name() },
        SizeFault::PartialByte(bits) => WeightsError::PartialByte { name: name(), bits },
    })?;
    let (begin, end) = raw.offsets;
    if end < begin {
        return Err(WeightsError::OffsetsReversed {
            name: name(),
            begin,
            end,
        });
    }
    if end - begin != bytes {
        return Err(WeightsError::SizeMismatch {
            name: name(),
            expected: bytes,
            found: end - begin,
        });
    }
    if end > data_bytes {
        return Err(WeightsError::RangeBeyondData {
            name: name(),
            end,
            data_bytes,
        });
    }
    Ok(TensorInfo {
        name: raw.name,
        dtype: raw.dtype,
        shape: raw.shape,
        offsets: raw.offsets,
        elements,
    })
}

/// Checks that the ranges, sorted by where they begin, follow each other without a hole or
/// an overlap and end where the data ends.
fn check_coverage(tensors: &[TensorInfo], data_bytes: u64) -> Result<(), WeightsError> {
    let mut covered = 0;
    let mut last: Option<&TensorInfo> = None;
    for tensor in tensors {
        let (begin, end) = tensor.offsets;
        if begin < covered {
            return Err(WeightsError::Overlap {
                name: last.map_or_else(String::new, |last| preview(&last.name)),
                other: preview(&tensor.name),
            });
        }
        if begin > covered {
            return Err(WeightsError::Gap {
                offset: covered,
                next: begin,
                name: preview(&tensor.name),
            });
        }
        covered = end;
        last = Some(tensor);
    }
    if covered == data_bytes {
        Ok(())
    } else {
        Err(WeightsError::UnindexedBytes {
            indexed: covered,
            data_bytes,
        })
    }
}
