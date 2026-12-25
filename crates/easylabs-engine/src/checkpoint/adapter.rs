//! The adapter file: a low-rank adapter without the model under it.
//!
//! An adapter file is a safetensors file like a checkpoint. It holds `A` and `B` of every
//! adapted matrix under their names (`lora:<node>/<name>:a` and `:b`), and one header entry,
//! `easylabs`, with the adapter as it was asked for, the name and shape of every adapted
//! matrix and the identity of the model under the adapter: the identity of its graph and
//! the checksums of all of its trainable tensors. So it can be put on the model it was
//! trained on, and on no other.
//!
//! Version 1 of the format named the numbers of the model but not its graph. Such a file is
//! refused with its own reason: it cannot be told apart from an adapter of another model
//! with the same numbers.

use super::{Bytes, HEADER_KEY, HeaderLimits, Kind, SavedTensor, header, saved_of_file};
use crate::error::{AdapterError, CheckpointError};
use easylabs_ir::LoraSpec;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// The value of `format` in the header of an adapter file.
const FORMAT: &str = "easylabs-adapter";
/// The version of the adapter format this build reads and writes.
const SCHEMA_VERSION: u32 = 2;
/// The version of the format that did not bind an adapter to the graph of its model.
const UNBOUND_VERSION: u32 = 1;

/// One adapted matrix of the model, as the file names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AdaptedMatrix {
    /// The name of the matrix in the model, `<node>/<name>`.
    pub tensor: String,
    /// Its shape, `[d_in, d_out]`.
    pub shape: Vec<usize>,
}

/// What an adapter file holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AdapterFile {
    /// The adapter as it was asked for.
    pub spec: LoraSpec,
    /// The adapted matrices, in the order of the trainable tensors of the model.
    pub adapted: Vec<AdaptedMatrix>,
    /// The identity of the model under the adapter without its numbers: its graph and the
    /// blocks it uses.
    pub graph: String,
    /// The identity of the numbers of the model under the adapter.
    pub base: String,
    /// `A` and `B` of every adapted matrix, by name.
    pub tensors: BTreeMap<String, SavedTensor>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format: String,
    schema_version: u32,
    adapter: LoraSpec,
    adapted: Vec<AdaptedMatrix>,
    graph: String,
    base: String,
}

/// Why an adapter file cannot be read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Unreadable {
    /// It is not a whole adapter file of this format.
    File(CheckpointError),
    /// It is an adapter file of the version that does not name the graph of its model.
    Unbound(AdapterError),
}

impl Unreadable {
    /// The stable code of the reason.
    #[cfg(test)]
    pub fn code(&self) -> &'static str {
        match self {
            Self::File(error) => error.code(),
            Self::Unbound(error) => error.code(),
        }
    }
}

impl From<CheckpointError> for Unreadable {
    fn from(error: CheckpointError) -> Self {
        Self::File(error)
    }
}

/// The bytes of the adapter file. The same adapter always gives the same bytes.
pub(crate) fn encode(file: &AdapterFile) -> Result<Vec<u8>, CheckpointError> {
    let failed = |reason: String| CheckpointError::Encode { reason };
    let header = Header {
        format: FORMAT.to_owned(),
        schema_version: SCHEMA_VERSION,
        adapter: file.spec.clone(),
        adapted: file.adapted.clone(),
        graph: file.graph.clone(),
        base: file.base.clone(),
    };
    let header = serde_json::to_string(&header).map_err(|error| failed(error.to_string()))?;
    let tensors: BTreeMap<&String, Bytes> = file
        .tensors
        .iter()
        .map(|(name, tensor)| (name, Bytes(tensor)))
        .collect();
    let entries = HashMap::from([(HEADER_KEY.to_owned(), header)]);
    safetensors::serialize(tensors.iter(), Some(entries)).map_err(|error| failed(error.to_string()))
}

/// Reads an adapter file. Anything that is not a whole adapter file of this format is
/// refused with an error that says why; a name that appears twice is refused, and so is a
/// file of the version that does not name the graph of its model. Whether the adapter fits
/// a model is decided by the session.
pub(crate) fn decode(bytes: &[u8], limits: &HeaderLimits) -> Result<AdapterFile, Unreadable> {
    let malformed = |detail: String| CheckpointError::Malformed { detail };
    let file = header::read(bytes, limits).map_err(malformed)?;
    let entry = file
        .entries
        .get(HEADER_KEY)
        .ok_or(CheckpointError::NoHeader { key: HEADER_KEY })?;
    // The format is read on its own first, so that another kind of file is named as such,
    // and an adapter file of the version without the graph as that.
    if let Ok(kind) = serde_json::from_str::<Kind>(entry)
        && kind.format == FORMAT
        && kind.schema_version == UNBOUND_VERSION
    {
        return Err(Unreadable::Unbound(AdapterError::Unbound {
            version: kind.schema_version,
        }));
    }
    Kind::read(entry, FORMAT, SCHEMA_VERSION)?;
    let entry: Header =
        serde_json::from_str(entry).map_err(|error| malformed(error.to_string()))?;
    let mut tensors = BTreeMap::new();
    for (name, info) in &file.tensors {
        let (start, end) = info.data_offsets;
        let data = bytes
            .get(file.data_start + start..file.data_start + end)
            .ok_or_else(|| malformed(format!("the data of the tensor \"{name}\" is missing")))?;
        tensors.insert(
            name.clone(),
            saved_of_file(name, info.dtype, &info.shape, data)?,
        );
    }
    Ok(AdapterFile {
        spec: entry.adapter,
        adapted: entry.adapted,
        graph: entry.graph,
        base: entry.base,
        tensors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkpoint::SavedValues;
    use easylabs_ir::LoraTarget;

    fn file() -> AdapterFile {
        AdapterFile {
            spec: LoraSpec {
                rank: 1,
                alpha: 2.0,
                targets: vec![LoraTarget {
                    tensor: "l1/weight".to_owned(),
                    block: None,
                }],
            },
            adapted: vec![AdaptedMatrix {
                tensor: "l1/weight".to_owned(),
                shape: vec![2, 3],
            }],
            graph: "def".to_owned(),
            base: "abc".to_owned(),
            tensors: BTreeMap::from([
                (
                    "lora:l1/weight:a".to_owned(),
                    SavedTensor {
                        shape: vec![2, 1],
                        values: SavedValues::F32(vec![0.5, -0.0]),
                    },
                ),
                (
                    "lora:l1/weight:b".to_owned(),
                    SavedTensor {
                        shape: vec![1, 3],
                        values: SavedValues::F32(vec![1.0, f32::MIN_POSITIVE, -3.0]),
                    },
                ),
            ]),
        }
    }

    #[test]
    fn an_adapter_file_reads_back_bit_for_bit() {
        let bytes = encode(&file()).unwrap();
        assert_eq!(encode(&file()).unwrap(), bytes);
        let back = decode(&bytes, &HeaderLimits::NONE).unwrap();
        assert_eq!(back, file());
        let SavedValues::F32(values) = &back.tensors["lora:l1/weight:a"].values else {
            panic!("f32 expected");
        };
        assert_eq!(values[1].to_bits(), (-0.0_f32).to_bits());
    }

    #[test]
    fn a_checkpoint_an_older_or_a_newer_adapter_file_is_refused_as_such() {
        let checkpoint = crate::checkpoint::encode(&crate::checkpoint::Checkpoint::default());
        let error = decode(&checkpoint.unwrap(), &HeaderLimits::NONE).unwrap_err();
        assert_eq!(error.code(), "EL-ENGINE-009", "{error:?}");
        let bytes = encode(&file()).unwrap();
        let pattern = b"\\\"schema_version\\\":2";
        let at = bytes
            .windows(pattern.len())
            .position(|window| window == pattern)
            .unwrap();
        let mut newer = bytes.clone();
        newer[at + pattern.len() - 1] = b'3';
        let error = decode(&newer, &HeaderLimits::NONE).unwrap_err();
        assert_eq!(error.code(), "EL-ENGINE-010", "{error:?}");
        // The version that does not name the graph of the model has a reason of its own.
        let mut older = bytes.clone();
        older[at + pattern.len() - 1] = b'1';
        let error = decode(&older, &HeaderLimits::NONE).unwrap_err();
        assert_eq!(error.code(), "EL-ENGINE-415", "{error:?}");
        assert!(decode(&bytes[..bytes.len() - 1], &HeaderLimits::NONE).is_err());
        let error = decode(b"not a file", &HeaderLimits::NONE).unwrap_err();
        assert_eq!(error.code(), "EL-ENGINE-007");
    }
}
