//! Writing a weight file: the same tensors always give the same bytes.

use crate::header_text::HeaderText;
use crate::{
    Dtype, WeightLimits, WeightsError,
    dtype::{SizeFault, tensor_size},
    error::{preview, reserve},
    header::LENGTH_PREFIX_BYTES,
    names::{METADATA_KEY, check_length, check_tensor_name},
};
use easylabs_ir::{WriteOptions, Written, write_atomic};
use std::{cmp::Reverse, collections::BTreeMap, path::Path};

/// Collects tensors and metadata and writes them as one safetensors file.
///
/// The bytes depend only on the tensors and metadata, never on the order they were added
/// in: tensors are laid out by dtype, largest element first, then by name; metadata is
/// sorted by key and comes first in the header; the header is padded with spaces to a
/// multiple of 8 bytes. For the same tensors these are the bytes the upstream writer of
/// huggingface/safetensors produces, and every tensor starts at a multiple of its element
/// size in the file.
///
/// ```
/// use easylabs_weights::{WeightLimits, WeightsBuilder};
///
/// let mut builder = WeightsBuilder::new();
/// builder.add_f32("layer.weight", vec![2, 2], &[1.0, 0.0, 0.0, 1.0])?;
/// builder.insert_metadata("format", "pt")?;
/// let bytes = builder.to_bytes(&WeightLimits::unbounded())?;
/// assert_eq!(bytes.len() % 4, 0);
/// # Ok::<(), easylabs_weights::WeightsError>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeightsBuilder {
    tensors: BTreeMap<String, Pending>,
    metadata: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    dtype: Dtype,
    shape: Vec<u64>,
    data: Vec<u8>,
}

impl WeightsBuilder {
    /// An empty builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the tensor `name` with its bytes as stored: little-endian, row-major.
    ///
    /// Refused are a name that is empty, holds a control character, is `__metadata__` or
    /// was added before, a shape whose size does not fit in 64 bits, `data` whose length
    /// is not the size the shape and dtype demand, and for BOOL a byte other than 0 or 1,
    /// which no reader would take back.
    pub fn add_raw(
        &mut self,
        name: impl Into<String>,
        dtype: Dtype,
        shape: Vec<u64>,
        data: Vec<u8>,
    ) -> Result<(), WeightsError> {
        let name = name.into();
        check_tensor_name(&name)?;
        let (_, bytes) = tensor_size(dtype, &shape).map_err(|fault| match fault {
            SizeFault::Overflow => WeightsError::ShapeOverflow {
                name: preview(&name),
            },
            SizeFault::PartialByte(bits) => WeightsError::PartialByte {
                name: preview(&name),
                bits,
            },
        })?;
        let found = data.len() as u64;
        if found != bytes {
            return Err(WeightsError::SizeMismatch {
                name: preview(&name),
                expected: bytes,
                found,
            });
        }
        if self.tensors.contains_key(&name) {
            return Err(WeightsError::DuplicateKey {
                key: preview(&name),
            });
        }
        if dtype == Dtype::Bool
            && let Some(index) = data.iter().position(|&byte| byte > 1)
        {
            return Err(WeightsError::InvalidBool {
                name: preview(&name),
                index: index as u64,
                byte: data[index],
            });
        }
        self.tensors.insert(name, Pending { dtype, shape, data });
        Ok(())
    }

    /// Adds an F32 tensor.
    pub fn add_f32(
        &mut self,
        name: impl Into<String>,
        shape: Vec<u64>,
        values: &[f32],
    ) -> Result<(), WeightsError> {
        self.add_raw(
            name,
            Dtype::F32,
            shape,
            encode(values, |v| v.to_le_bytes())?,
        )
    }

    /// Adds an F64 tensor.
    pub fn add_f64(
        &mut self,
        name: impl Into<String>,
        shape: Vec<u64>,
        values: &[f64],
    ) -> Result<(), WeightsError> {
        self.add_raw(
            name,
            Dtype::F64,
            shape,
            encode(values, |v| v.to_le_bytes())?,
        )
    }

    /// Adds an I64 tensor.
    pub fn add_i64(
        &mut self,
        name: impl Into<String>,
        shape: Vec<u64>,
        values: &[i64],
    ) -> Result<(), WeightsError> {
        self.add_raw(
            name,
            Dtype::I64,
            shape,
            encode(values, |v| v.to_le_bytes())?,
        )
    }

    /// Adds an I32 tensor.
    pub fn add_i32(
        &mut self,
        name: impl Into<String>,
        shape: Vec<u64>,
        values: &[i32],
    ) -> Result<(), WeightsError> {
        self.add_raw(
            name,
            Dtype::I32,
            shape,
            encode(values, |v| v.to_le_bytes())?,
        )
    }

    /// Adds a U8 tensor.
    pub fn add_u8(
        &mut self,
        name: impl Into<String>,
        shape: Vec<u64>,
        values: &[u8],
    ) -> Result<(), WeightsError> {
        self.add_raw(name, Dtype::U8, shape, encode(values, |v| [*v])?)
    }

    /// Adds a BOOL tensor: one byte per value, 1 for true and 0 for false.
    pub fn add_bool(
        &mut self,
        name: impl Into<String>,
        shape: Vec<u64>,
        values: &[bool],
    ) -> Result<(), WeightsError> {
        self.add_raw(
            name,
            Dtype::Bool,
            shape,
            encode(values, |v| [u8::from(*v)])?,
        )
    }

    /// Adds the free text pair `key` = `value` to `__metadata__`. A key added before is
    /// refused.
    pub fn insert_metadata(
        &mut self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> Result<(), WeightsError> {
        let key = key.into();
        if self.metadata.contains_key(&key) {
            return Err(WeightsError::DuplicateKey { key: preview(&key) });
        }
        self.metadata.insert(key, value.into());
        Ok(())
    }

    /// The bytes of the file, checked against `limits` as the reader checks them.
    pub fn to_bytes(&self, limits: &WeightLimits) -> Result<Vec<u8>, WeightsError> {
        self.check(limits)?;
        let mut order: Vec<(&String, &Pending)> = self.tensors.iter().collect();
        // Stable: within one dtype the names stay in the order of the map.
        order.sort_by_key(|(_, pending)| Reverse(pending.dtype));
        let entries: Vec<Entry<'_>> = order
            .iter()
            .map(|(name, pending)| Entry {
                name,
                dtype: pending.dtype,
                shape: &pending.shape,
                bytes: pending.data.len() as u64,
            })
            .collect();
        let (head, data_bytes) = file_head(&entries, &self.metadata, limits)?;
        let total = (head.len() as u64)
            .checked_add(data_bytes)
            .and_then(|sum| usize::try_from(sum).ok())
            .ok_or(WeightsError::OutOfMemory { bytes: u64::MAX })?;
        let mut bytes = Vec::new();
        reserve(&mut bytes, total)?;
        bytes.extend_from_slice(&head);
        for (_, pending) in order {
            bytes.extend_from_slice(&pending.data);
        }
        Ok(bytes)
    }

    /// Writes the file to `path` in one step: the bytes go to a temporary file next to it,
    /// which then takes the name `path`. An existing file is replaced only with
    /// `options.overwrite` (see [`easylabs_ir::write_atomic`]); without it nothing is ever
    /// replaced, also not on a file system without hard links or when another writer takes
    /// the name at the same moment, and a taken name is the error `EL-IR-221`. After a failure
    /// the file that had the name is unchanged. The folder has to exist.
    ///
    /// Returns what the write did: a temporary file that could not be removed once the
    /// file had its name is named in [`Written::left_over`]; a failed write names it in its
    /// [`WriteError`](easylabs_ir::WriteError).
    ///
    /// The whole file is built in memory first, so writing takes about twice the size of
    /// the tensors.
    pub fn write_file(
        &self,
        path: &Path,
        options: WriteOptions,
        limits: &WeightLimits,
    ) -> Result<Written, WeightsError> {
        let bytes = self.to_bytes(limits)?;
        Ok(write_atomic(path, &bytes, options)?)
    }

    /// Checks the counts, names and ranks against `limits`.
    fn check(&self, limits: &WeightLimits) -> Result<(), WeightsError> {
        if self.tensors.len() > limits.max_tensors {
            return Err(WeightsError::TooManyTensors {
                limit: limits.max_tensors,
            });
        }
        if self.metadata.len() > limits.max_metadata_entries {
            return Err(WeightsError::TooManyMetadataEntries {
                limit: limits.max_metadata_entries,
            });
        }
        for key in self.metadata.keys() {
            check_length(key, limits.max_name_bytes)?;
        }
        for (name, pending) in &self.tensors {
            check_length(name, limits.max_name_bytes)?;
            if pending.shape.len() > limits.max_rank {
                return Err(WeightsError::RankTooLarge {
                    name: preview(name),
                    limit: limits.max_rank,
                });
            }
        }
        Ok(())
    }
}

/// One tensor of a file being written, described without its bytes.
pub(crate) struct Entry<'a> {
    /// The name of the tensor.
    pub(crate) name: &'a str,
    /// How its numbers are stored.
    pub(crate) dtype: Dtype,
    /// The length of every axis.
    pub(crate) shape: &'a [u64],
    /// The bytes of its data.
    pub(crate) bytes: u64,
}

/// Everything before the tensor data of a file that holds `entries` in this order and
/// `metadata`: the 8-byte length and the padded header. Also the size of the data. The
/// header and the data are checked against `limits` as the reader checks them.
pub(crate) fn file_head(
    entries: &[Entry<'_>],
    metadata: &BTreeMap<String, String>,
    limits: &WeightLimits,
) -> Result<(Vec<u8>, u64), WeightsError> {
    let (header, data_bytes) = header_text(entries, metadata, limits.max_header_bytes)?;
    if data_bytes > limits.max_data_bytes {
        return Err(WeightsError::DataTooLarge {
            bytes: data_bytes,
            limit: limits.max_data_bytes,
        });
    }
    let header = header.map_err(|bytes| WeightsError::HeaderTooLarge {
        bytes,
        limit: limits.max_header_bytes,
    })?;
    let header_bytes = header.len() as u64;
    let mut head = Vec::new();
    let length = usize::try_from(LENGTH_PREFIX_BYTES.saturating_add(header_bytes))
        .map_err(|_| WeightsError::OutOfMemory { bytes: u64::MAX })?;
    reserve(&mut head, length)?;
    head.extend_from_slice(&header_bytes.to_le_bytes());
    head.extend_from_slice(&header);
    Ok((head, data_bytes))
}

/// The padded header text for the tensors in `order`, or its length if that is more than
/// `limit` bytes, and the size of their data. The text is never held beyond `limit`.
fn header_text(
    order: &[Entry<'_>],
    metadata: &BTreeMap<String, String>,
    limit: u64,
) -> Result<(Result<Vec<u8>, u64>, u64), WeightsError> {
    let mut text = HeaderText::new(limit);
    text.push("{");
    let mut first = true;
    let mut separate = |text: &mut HeaderText| {
        if !std::mem::take(&mut first) {
            text.push(",");
        }
    };
    if !metadata.is_empty() {
        separate(&mut text);
        text.push_quoted(METADATA_KEY)?;
        text.push(":{");
        for (index, (key, value)) in metadata.iter().enumerate() {
            if index > 0 {
                text.push(",");
            }
            text.push_quoted(key)?;
            text.push(":");
            text.push_quoted(value)?;
        }
        text.push("}");
    }
    let mut offset = 0u64;
    for entry in order {
        let end = offset
            .checked_add(entry.bytes)
            .ok_or(WeightsError::DataTooLarge {
                bytes: u64::MAX,
                limit: u64::MAX,
            })?;
        let shape: Vec<String> = entry.shape.iter().map(u64::to_string).collect();
        separate(&mut text);
        text.push_quoted(entry.name)?;
        text.push(&format!(
            r#":{{"dtype":"{}","shape":[{}],"data_offsets":[{offset},{end}]}}"#,
            entry.dtype.name(),
            shape.join(",")
        ));
        offset = end;
    }
    text.push("}");
    Ok((text.finish(), offset))
}

/// The little-endian bytes of `values`, with the memory for them reserved fallibly.
fn encode<T, const N: usize>(
    values: &[T],
    bytes_of: impl Fn(&T) -> [u8; N],
) -> Result<Vec<u8>, WeightsError> {
    let mut bytes = Vec::new();
    reserve(&mut bytes, values.len().saturating_mul(N))?;
    for value in values {
        bytes.extend_from_slice(&bytes_of(value));
    }
    Ok(bytes)
}
