//! The reference file: what the reference of a run on preference pairs gives its pairs.
//!
//! A run that continues from a checkpoint needs the reference it started with. Once the
//! run has taken a step, the model is no longer the one it started with, and a reference
//! computed from it would be another; so the reference is saved at the start and read back
//! bit for bit.
//!
//! A reference file is a safetensors file like a checkpoint. It holds two tensors of one
//! axis, `chosen` and `rejected`, with the log-probability the reference gives each answer,
//! pair by pair, and one header entry, `easylabs`, with the identity of the model the run
//! started with and the identity of every pair, in the order of the tensors.

use super::{
    Bytes, HEADER_KEY, HeaderLimits, Kind, SavedTensor, SavedValues, header, saved_of_file,
};
use crate::error::CheckpointError;
use easylabs_api::{EngineError, PairReference, PreferenceReference};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

/// The value of `format` in the header of a reference file.
const FORMAT: &str = "easylabs-preference-reference";
/// The version of the reference format this build reads and writes.
const SCHEMA_VERSION: u32 = 1;
/// The name of the tensor of the chosen answers.
const CHOSEN: &str = "chosen";
/// The name of the tensor of the rejected answers.
const REJECTED: &str = "rejected";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format: String,
    schema_version: u32,
    model: String,
    pairs: Vec<String>,
}

/// The bytes of the reference file. The same reference always gives the same bytes.
pub(crate) fn encode(reference: &PreferenceReference) -> Result<Vec<u8>, CheckpointError> {
    let failed = |reason: String| CheckpointError::Encode { reason };
    let header = Header {
        format: FORMAT.to_owned(),
        schema_version: SCHEMA_VERSION,
        model: reference.model.clone(),
        pairs: reference
            .pairs
            .iter()
            .map(|entry| entry.pair.clone())
            .collect(),
    };
    let header = serde_json::to_string(&header).map_err(|error| failed(error.to_string()))?;
    let column = |value: fn(&PairReference) -> f32| SavedTensor {
        shape: vec![reference.pairs.len()],
        values: SavedValues::F32(reference.pairs.iter().map(value).collect()),
    };
    let (chosen, rejected) = (column(|entry| entry.chosen), column(|entry| entry.rejected));
    let tensors = BTreeMap::from([(CHOSEN, Bytes(&chosen)), (REJECTED, Bytes(&rejected))]);
    let entries = HashMap::from([(HEADER_KEY.to_owned(), header)]);
    safetensors::serialize(tensors.iter(), Some(entries)).map_err(|error| failed(error.to_string()))
}

/// The identity of the model a run on preference pairs started with, from the free entries
/// `entries` of the header of its reference file at `path`; its tensors are not read.
/// [`checkpoint_origin`](crate::checkpoint_origin) asks for it.
pub fn reference_start(
    path: &Path,
    entries: &BTreeMap<String, String>,
) -> Result<String, EngineError> {
    let read = || {
        let entry = entries
            .get(HEADER_KEY)
            .ok_or(CheckpointError::NoHeader { key: HEADER_KEY })?;
        Kind::read(entry, FORMAT, SCHEMA_VERSION)?;
        let entry: Header =
            serde_json::from_str(entry).map_err(|error| CheckpointError::Malformed {
                detail: error.to_string(),
            })?;
        Ok(entry.model)
    };
    read().map_err(|error: CheckpointError| error.at(path))
}

/// Reads a reference file. Anything that is not a whole reference file of this format is
/// refused with an error that says why: another kind of file, a name that appears twice, a
/// missing or extra tensor, other elements or another length than the pairs it names, and a
/// value that is not finite. Whether the reference belongs to a run is decided by the
/// session.
///
/// The header names every pair, so it grows with them: `limits` bounds the tensors a file of
/// another kind may list, not the bytes of the header.
pub(crate) fn decode(
    bytes: &[u8],
    limits: &HeaderLimits,
) -> Result<PreferenceReference, CheckpointError> {
    let limits = &HeaderLimits {
        max_bytes: u64::MAX,
        ..*limits
    };
    let malformed = |detail: String| CheckpointError::Malformed { detail };
    let file = header::read(bytes, limits).map_err(malformed)?;
    let entry = file
        .entries
        .get(HEADER_KEY)
        .ok_or(CheckpointError::NoHeader { key: HEADER_KEY })?;
    // The format is read on its own first, so that another kind of file is named as such.
    Kind::read(entry, FORMAT, SCHEMA_VERSION)?;
    let entry: Header =
        serde_json::from_str(entry).map_err(|error| malformed(error.to_string()))?;
    if file.tensors.len() != 2 {
        return Err(CheckpointError::TensorCount {
            found: file.tensors.len(),
            expected: 2,
        });
    }
    let mut columns = Vec::with_capacity(2);
    for name in [CHOSEN, REJECTED] {
        let tensor = || name.to_owned();
        let info = file
            .tensors
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, info)| info)
            .ok_or_else(|| CheckpointError::MissingTensor { tensor: tensor() })?;
        let (start, end) = info.data_offsets;
        let data = bytes
            .get(file.data_start + start..file.data_start + end)
            .ok_or_else(|| malformed(format!("the data of the tensor \"{name}\" is missing")))?;
        let saved = saved_of_file(name, info.dtype, &info.shape, data)?;
        let SavedValues::F32(values) = saved.values else {
            return Err(CheckpointError::TensorType { tensor: tensor() });
        };
        let expected = vec![entry.pairs.len()];
        if saved.shape != expected {
            return Err(CheckpointError::TensorShape {
                tensor: tensor(),
                found: saved.shape,
                expected,
            });
        }
        if values.iter().any(|value| !value.is_finite()) {
            return Err(CheckpointError::NotFinite { tensor: tensor() });
        }
        columns.push(values);
    }
    let rejected = columns.pop().unwrap_or_default();
    let chosen = columns.pop().unwrap_or_default();
    let pairs = entry
        .pairs
        .into_iter()
        .zip(chosen.into_iter().zip(rejected))
        .map(|(pair, (chosen, rejected))| PairReference {
            pair,
            chosen,
            rejected,
        })
        .collect();
    Ok(PreferenceReference {
        model: entry.model,
        pairs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference() -> PreferenceReference {
        let entry = |pair: &str, chosen: f32, rejected: f32| PairReference {
            pair: pair.to_owned(),
            chosen,
            rejected,
        };
        PreferenceReference {
            model: "abc".to_owned(),
            pairs: vec![
                entry("p0", -0.0, -f32::MIN_POSITIVE / 4.0),
                entry("p1", -f32::MAX, -1.0e-30),
                entry("p2", -1.5, 0.0),
            ],
        }
    }

    fn bits(reference: &PreferenceReference) -> Vec<(String, u32, u32)> {
        reference
            .pairs
            .iter()
            .map(|entry| {
                (
                    entry.pair.clone(),
                    entry.chosen.to_bits(),
                    entry.rejected.to_bits(),
                )
            })
            .collect()
    }

    #[test]
    fn a_reference_file_reads_back_bit_for_bit() {
        let bytes = encode(&reference()).unwrap();
        assert_eq!(encode(&reference()).unwrap(), bytes);
        let back = decode(&bytes, &HeaderLimits::NONE).unwrap();
        assert_eq!(back.model, "abc");
        assert_eq!(bits(&back), bits(&reference()));
    }

    #[test]
    fn a_damaged_or_foreign_reference_file_is_refused_with_its_reason() {
        let checkpoint = crate::checkpoint::encode(&crate::checkpoint::Checkpoint::default());
        assert_eq!(
            decode(&checkpoint.unwrap(), &HeaderLimits::NONE)
                .unwrap_err()
                .code(),
            "EL-ENGINE-009"
        );
        let mut not_finite = reference();
        not_finite.pairs[1].chosen = f32::NEG_INFINITY;
        let error = decode(&encode(&not_finite).unwrap(), &HeaderLimits::NONE).unwrap_err();
        assert_eq!(error.code(), "EL-ENGINE-006", "{error}");
        let bytes = encode(&reference()).unwrap();
        assert!(decode(&bytes[..bytes.len() - 1], &HeaderLimits::NONE).is_err());
        let error = decode(b"not a file", &HeaderLimits::NONE).unwrap_err();
        assert_eq!(error.code(), "EL-ENGINE-007");
    }
}
