//! The checkpoint file: everything a session needs to continue as if it had never stopped.
//!
//! A checkpoint is a safetensors file. The trainable tensors are stored under their names
//! in the model (`<node>/<name>`), so the file reads as an ordinary file of weights. What
//! blocks keep between steps is stored as `state:<block>:<key>`. The header carries one
//! entry, `easylabs`, with the number of steps done, the number of steps the run was
//! planned for, the position of every stream of random numbers and the fingerprint of the
//! request the session was prepared for.

pub(crate) mod adapter;
mod header;
pub(crate) mod reference;

pub(crate) use header::HeaderLimits;

use crate::{error::CheckpointError, fingerprint::STANDARD_BLOCKS_REVISION};
use easylabs_api::element_count;
use easylabs_ir::DType;
use safetensors::{
    Dtype, View,
    tensor::{Metadata, TensorInfo},
};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, collections::HashMap};

/// The value of `format` in the header.
const FORMAT: &str = "easylabs-checkpoint";
/// The version of the checkpoint format this build reads and writes.
const SCHEMA_VERSION: u32 = 1;
/// The key of the header entry.
const HEADER_KEY: &str = "easylabs";
/// What the name of a kept tensor starts with. A node id cannot contain a colon, so the
/// name of a trainable tensor never starts like this.
const STATE_PREFIX: &str = "state:";
/// The bytes before the header: its length, as a 64-bit number.
const LENGTH_FIELD: usize = 8;
/// The header is padded with spaces to a multiple of this many bytes.
const HEADER_ALIGNMENT: usize = 8;

/// The elements of a saved tensor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SavedValues {
    /// Floating point numbers.
    F32(Vec<f32>),
    /// Whole numbers.
    I64(Vec<i64>),
    /// Truth values.
    Bool(Vec<bool>),
}

/// A tensor as a checkpoint holds it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SavedTensor {
    /// The length of every axis.
    pub shape: Vec<usize>,
    /// The elements, outermost axis first.
    pub values: SavedValues,
}

/// What a checkpoint holds.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Checkpoint {
    /// The fingerprint of the request the session was prepared for.
    pub fingerprint: String,
    /// The number of steps the run was planned for.
    pub total_steps: u64,
    /// The number of training steps done.
    pub steps_done: u64,
    /// The trainable tensors, by their names in the model.
    pub parameters: BTreeMap<String, SavedTensor>,
    /// What blocks keep between steps, by the name of the block and their key.
    pub states: BTreeMap<(String, String), SavedTensor>,
    /// The state of the generator of every block that drew random numbers.
    pub generators: BTreeMap<String, u64>,
}

impl Checkpoint {
    /// Requires the trainable tensors and the state the block `scope` keeps to hold finite
    /// numbers only. A model with such a number cannot train on; a checkpoint of it is
    /// neither written nor loaded.
    pub(crate) fn check_finite(&self, scope: &str) -> Result<(), CheckpointError> {
        let finite = |tensor: &SavedTensor| match &tensor.values {
            SavedValues::F32(values) => values.iter().all(|value| value.is_finite()),
            SavedValues::I64(_) | SavedValues::Bool(_) => true,
        };
        let broken_parameter = self
            .parameters
            .iter()
            .find(|(_, tensor)| !finite(tensor))
            .map(|(name, _)| name.clone());
        let broken_state = || {
            self.states
                .iter()
                .find(|((block, _), tensor)| block == scope && !finite(tensor))
                .map(|((block, key), _)| state_name(block, key))
        };
        match broken_parameter.or_else(broken_state) {
            Some(tensor) => Err(CheckpointError::NotFinite { tensor }),
            None => Ok(()),
        }
    }

    /// Requires the checkpoint to belong to the request it is to be used with, whose run is
    /// planned for `total_steps`. `revision` is the revision of the standard blocks that
    /// wrote it for that request; none if it was written for another one. Only what the
    /// header states is looked at.
    pub(crate) fn check_stated(
        &self,
        revision: Option<u32>,
        total_steps: u64,
    ) -> Result<(), CheckpointError> {
        match revision {
            Some(STANDARD_BLOCKS_REVISION) => {}
            Some(found) => {
                return Err(CheckpointError::OtherRevision {
                    found,
                    expected: STANDARD_BLOCKS_REVISION,
                });
            }
            None => return Err(CheckpointError::OtherRequest),
        }
        self.check_length(total_steps)
    }

    /// Requires the checkpoint to be of a run planned for `total_steps` and to hold no more
    /// steps than that.
    pub(crate) fn check_length(&self, total_steps: u64) -> Result<(), CheckpointError> {
        if self.total_steps != total_steps {
            return Err(CheckpointError::OtherLength {
                found: self.total_steps,
                expected: total_steps,
            });
        }
        if self.steps_done > self.total_steps {
            return Err(CheckpointError::PastTheEnd {
                done: self.steps_done,
                total: self.total_steps,
            });
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format: String,
    schema_version: u32,
    fingerprint: String,
    total_steps: u64,
    steps_done: u64,
    #[serde(deserialize_with = "header::unique")]
    generators: BTreeMap<String, u64>,
}

/// The format a header entry names and its version: what is read of an entry before the
/// rest of it, so that a file of another format is named as such.
#[derive(Deserialize)]
struct Kind {
    format: String,
    schema_version: u32,
}

impl Kind {
    /// Requires the header entry `entry` to name `format` in the version `version`.
    fn read(entry: &str, format: &str, version: u32) -> Result<(), CheckpointError> {
        let kind: Self =
            serde_json::from_str(entry).map_err(|error| CheckpointError::Malformed {
                detail: error.to_string(),
            })?;
        if kind.format != format {
            return Err(CheckpointError::WrongFormat {
                format: kind.format,
            });
        }
        if kind.schema_version != version {
            return Err(CheckpointError::UnsupportedVersion {
                found: kind.schema_version,
                supported: version,
            });
        }
        Ok(())
    }
}

/// A saved tensor as safetensors writes it. Its bytes are made only when they are written,
/// one tensor after the other, so that the file being built and the values are the only
/// whole copies of the checkpoint in memory, besides the bytes of one tensor.
struct Bytes<'a>(&'a SavedTensor);

impl View for &Bytes<'_> {
    fn dtype(&self) -> Dtype {
        match &self.0.values {
            SavedValues::F32(_) => Dtype::F32,
            SavedValues::I64(_) => Dtype::I64,
            SavedValues::Bool(_) => Dtype::BOOL,
        }
    }

    fn shape(&self) -> &[usize] {
        &self.0.shape
    }

    fn data(&self) -> Cow<'_, [u8]> {
        Cow::Owned(match &self.0.values {
            SavedValues::F32(values) => values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
            SavedValues::I64(values) => values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
            SavedValues::Bool(values) => values.iter().map(|value| u8::from(*value)).collect(),
        })
    }

    fn data_len(&self) -> usize {
        match &self.0.values {
            SavedValues::F32(values) => values.len() * element_bytes(DType::F32),
            SavedValues::I64(values) => values.len() * element_bytes(DType::I64),
            SavedValues::Bool(values) => values.len() * element_bytes(DType::Bool),
        }
    }
}

/// The name a kept tensor has in the file.
pub(crate) fn state_name(block: &str, key: &str) -> String {
    format!("{STATE_PREFIX}{block}:{key}")
}

/// The bytes of the checkpoint file. The same checkpoint always gives the same bytes.
pub(crate) fn encode(checkpoint: &Checkpoint) -> Result<Vec<u8>, CheckpointError> {
    if let Some((block, _)) = checkpoint
        .states
        .keys()
        .find(|(block, _)| block.contains(':'))
    {
        return Err(CheckpointError::BlockName {
            block: block.clone(),
        });
    }
    let failed = |reason: String| CheckpointError::Encode { reason };
    let header = header_text(checkpoint)?;
    let mut tensors: BTreeMap<String, Bytes<'_>> = BTreeMap::new();
    for (name, tensor) in &checkpoint.parameters {
        tensors.insert(name.clone(), Bytes(tensor));
    }
    for ((block, key), tensor) in &checkpoint.states {
        tensors.insert(state_name(block, key), Bytes(tensor));
    }
    let entries = HashMap::from([(HEADER_KEY.to_owned(), header)]);
    safetensors::serialize(tensors.iter(), Some(entries)).map_err(|error| failed(error.to_string()))
}

/// The bytes one element of this type takes in the file.
fn element_bytes(dtype: DType) -> usize {
    match dtype {
        DType::F32 => 4,
        DType::I64 => 8,
        DType::Bool => 1,
    }
}

/// The type of the file for elements of this type.
fn file_dtype(dtype: DType) -> Dtype {
    match dtype {
        DType::F32 => Dtype::F32,
        DType::I64 => Dtype::I64,
        DType::Bool => Dtype::BOOL,
    }
}

/// The header entry of `checkpoint`, as text.
fn header_text(checkpoint: &Checkpoint) -> Result<String, CheckpointError> {
    let header = Header {
        format: FORMAT.to_owned(),
        schema_version: SCHEMA_VERSION,
        fingerprint: checkpoint.fingerprint.clone(),
        total_steps: checkpoint.total_steps,
        steps_done: checkpoint.steps_done,
        generators: checkpoint.generators.clone(),
    };
    serde_json::to_string(&header).map_err(|error| CheckpointError::Encode {
        reason: error.to_string(),
    })
}

/// The number of bytes [`encode`] writes for a checkpoint with the header of `checkpoint`
/// and tensors of these names, element types and shapes, computed without their values.
/// The tensors of `checkpoint` itself are not looked at. A checkpoint whose header would be
/// beyond `limits` is refused: a session could not read it back.
///
/// The file is laid out as safetensors lays it out: the length of the header, the header
/// with the description of every tensor, padded with spaces to a multiple of 8 bytes, and
/// the values, ordered by falling alignment and then by name.
pub(crate) fn encoded_size(
    checkpoint: &Checkpoint,
    tensors: impl IntoIterator<Item = (String, DType, Vec<usize>)>,
    limits: &HeaderLimits,
) -> Result<u64, CheckpointError> {
    let too_large = || CheckpointError::Encode {
        reason: "the checkpoint would hold more bytes than this machine can count".to_owned(),
    };
    let mut tensors: Vec<(String, DType, Vec<usize>)> = tensors.into_iter().collect();
    tensors.sort_by(|(left_name, left, _), (right_name, right, _)| {
        file_dtype(*right)
            .cmp(&file_dtype(*left))
            .then_with(|| left_name.cmp(right_name))
    });
    let count = tensors.len();
    let mut offset = 0_usize;
    let mut described = Vec::with_capacity(tensors.len());
    for (name, dtype, shape) in tensors {
        let bytes = element_count(&shape)
            .and_then(|count| count.checked_mul(element_bytes(dtype)))
            .ok_or_else(too_large)?;
        let end = offset.checked_add(bytes).ok_or_else(too_large)?;
        let info = TensorInfo {
            dtype: file_dtype(dtype),
            shape,
            data_offsets: (offset, end),
        };
        described.push((name, info));
        offset = end;
    }
    let entries = HashMap::from([(HEADER_KEY.to_owned(), header_text(checkpoint)?)]);
    let failed = |reason: String| CheckpointError::Encode { reason };
    let metadata =
        Metadata::new(Some(entries), described).map_err(|error| failed(error.to_string()))?;
    let header = serde_json::to_string(&metadata).map_err(|error| failed(error.to_string()))?;
    let length = header
        .len()
        .checked_next_multiple_of(HEADER_ALIGNMENT)
        .ok_or_else(too_large)?;
    limits.check(length, count).map_err(failed)?;
    LENGTH_FIELD
        .checked_add(length)
        .and_then(|bytes| bytes.checked_add(offset))
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or_else(too_large)
}

/// Requires `bytes` to have the SHA-256 checksum `recorded`, as 64 lower-case hex digits:
/// the bytes read from a checked file are the bytes that were checked.
pub(crate) fn same_checksum(bytes: &[u8], recorded: &str) -> Result<(), CheckpointError> {
    if easylabs_ir::fingerprint(bytes) == recorded {
        Ok(())
    } else {
        Err(CheckpointError::Changed)
    }
}

/// Reads a checkpoint file. Anything that is not a whole checkpoint of this format is
/// refused with an error that says why.
///
/// The header is read once, and a name that appears twice in it is refused, among the
/// tensors, the free entries and the generators alike. A truth value is stored as one
/// byte that is 0 or 1; any other byte is refused.
///
/// This only turns bytes into a checkpoint; where the bytes come from is up to the caller.
/// Whether the checkpoint fits a session is decided by the session.
#[cfg(test)]
pub(crate) fn decode(bytes: &[u8]) -> Result<Checkpoint, CheckpointError> {
    decode_accepted(bytes, &HeaderLimits::NONE, |_| Ok(()), |_| Ok(()))
}

/// What the free entries `entries` of the header of a checkpoint file state: a checkpoint
/// without its tensors.
pub(crate) fn stated(entries: &BTreeMap<String, String>) -> Result<Checkpoint, CheckpointError> {
    let entry = entries
        .get(HEADER_KEY)
        .ok_or(CheckpointError::NoHeader { key: HEADER_KEY })?;
    // The format and its version are read on their own first, so that another kind of
    // file, such as an adapter file, is named as such.
    Kind::read(entry, FORMAT, SCHEMA_VERSION)?;
    let entry: Header =
        serde_json::from_str(entry).map_err(|error| CheckpointError::Malformed {
            detail: error.to_string(),
        })?;
    Ok(Checkpoint {
        fingerprint: entry.fingerprint,
        total_steps: entry.total_steps,
        steps_done: entry.steps_done,
        generators: entry.generators,
        ..Checkpoint::default()
    })
}

/// A tensor as the header of a checkpoint file describes it, before its values are read.
pub(crate) struct Described<'a> {
    /// The name in the file.
    pub name: &'a str,
    /// The block and key of kept state; `None` for a trainable tensor.
    pub state: Option<(&'a str, &'a str)>,
    /// The type of the elements.
    pub dtype: DType,
    /// The length of every axis.
    pub shape: &'a [usize],
}

/// Reads a checkpoint file whose header is within `limits` as [`decode`] does, but asks
/// first: `accept` with everything the header states, then `fits` with the name, element
/// type and shape of every tensor. A checkpoint either refuses is refused before a single
/// tensor is decoded, and with it before a second copy of its values is made.
pub(crate) fn decode_accepted(
    bytes: &[u8],
    limits: &HeaderLimits,
    accept: impl FnOnce(&Checkpoint) -> Result<(), CheckpointError>,
    fits: impl FnOnce(&[Described<'_>]) -> Result<(), CheckpointError>,
) -> Result<Checkpoint, CheckpointError> {
    let malformed = |detail: String| CheckpointError::Malformed { detail };
    let file = header::read(bytes, limits).map_err(malformed)?;
    let mut checkpoint = stated(&file.entries)?;
    accept(&checkpoint)?;
    let mut described = Vec::with_capacity(file.tensors.len());
    for (name, info) in &file.tensors {
        let dtype = kept_dtype(info.dtype).ok_or_else(|| CheckpointError::ElementType {
            tensor: name.to_owned(),
            dtype: info.dtype.to_string(),
        })?;
        let state = match name.strip_prefix(STATE_PREFIX) {
            None => None,
            Some(place) => {
                Some(
                    place
                        .split_once(':')
                        .ok_or_else(|| CheckpointError::StateName {
                            tensor: name.to_owned(),
                        })?,
                )
            }
        };
        described.push(Described {
            name,
            state,
            dtype,
            shape: &info.shape,
        });
    }
    fits(&described)?;
    for (tensor, (_, info)) in described.iter().zip(&file.tensors) {
        let (start, end) = info.data_offsets;
        let name = tensor.name;
        let data = bytes
            .get(file.data_start + start..file.data_start + end)
            .ok_or_else(|| malformed(format!("the data of the tensor \"{name}\" is missing")))?;
        let saved = saved(name, tensor.dtype, tensor.shape, data)?;
        match tensor.state {
            None => {
                checkpoint.parameters.insert(name.to_owned(), saved);
            }
            Some((block, key)) => {
                checkpoint
                    .states
                    .insert((block.to_owned(), key.to_owned()), saved);
            }
        }
    }
    Ok(checkpoint)
}

/// The type of elements of this build that the file type `dtype` stands for, if any.
fn kept_dtype(dtype: Dtype) -> Option<DType> {
    match dtype {
        Dtype::F32 => Some(DType::F32),
        Dtype::I64 => Some(DType::I64),
        Dtype::BOOL => Some(DType::Bool),
        _ => None,
    }
}

/// The tensor `name` behind the bytes of a file whose elements the file names as `dtype`;
/// an element type this build does not keep is refused.
fn saved_of_file(
    name: &str,
    dtype: Dtype,
    shape: &[usize],
    data: &[u8],
) -> Result<SavedTensor, CheckpointError> {
    let kept = kept_dtype(dtype).ok_or_else(|| CheckpointError::ElementType {
        tensor: name.to_owned(),
        dtype: dtype.to_string(),
    })?;
    saved(name, kept, shape, data)
}

/// The tensor `name` behind the bytes of a file. Room for its values is asked for before
/// they are copied: a machine without it refuses the checkpoint instead of stopping.
fn saved(
    name: &str,
    dtype: DType,
    shape: &[usize],
    data: &[u8],
) -> Result<SavedTensor, CheckpointError> {
    fn numbers<const N: usize, T>(
        data: &[u8],
        read: impl Fn([u8; N]) -> T,
    ) -> Result<Vec<T>, std::collections::TryReserveError> {
        let chunks = data.as_chunks::<N>().0;
        let mut values = Vec::new();
        values.try_reserve_exact(chunks.len())?;
        values.extend(chunks.iter().copied().map(read));
        Ok(values)
    }
    let no_room = |error: std::collections::TryReserveError| CheckpointError::Read {
        reason: format!("there is no memory for the tensor \"{name}\": {error}"),
    };
    let values = match dtype {
        DType::F32 => SavedValues::F32(numbers(data, f32::from_le_bytes).map_err(no_room)?),
        DType::I64 => SavedValues::I64(numbers(data, i64::from_le_bytes).map_err(no_room)?),
        DType::Bool => {
            if data.iter().any(|byte| *byte > 1) {
                return Err(CheckpointError::Malformed {
                    detail: format!(
                        "the tensor \"{name}\" holds a truth value that is neither 0 nor 1"
                    ),
                });
            }
            let read = |[byte]: [u8; 1]| byte == 1;
            SavedValues::Bool(numbers(data, read).map_err(no_room)?)
        }
    };
    Ok(SavedTensor {
        shape: shape.to_vec(),
        values,
    })
}

#[cfg(test)]
mod tests;
