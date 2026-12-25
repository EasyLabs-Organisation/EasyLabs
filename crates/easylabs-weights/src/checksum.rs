//! Checksums of a weight file, for the manifest of a run.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The SHA-256 checksums of a weight file and of each of its tensors, as
/// [`WeightsReader::checksums`](crate::WeightsReader::checksums) computes them in one pass.
///
/// The checksum of the file identifies it exactly; those of the tensors show which tensors
/// two files share, also when their headers differ (another order, other metadata).
/// Checksums are 64 lower-case hex digits, as everywhere in EasyLabs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightsChecksums {
    /// The size of the file in bytes.
    pub file_bytes: u64,
    /// The checksum of the whole file.
    pub file_sha256: String,
    /// One entry per tensor, in the order of the data in the file.
    pub tensors: Vec<TensorChecksum>,
}

/// The checksum of the bytes of one tensor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TensorChecksum {
    /// The name of the tensor.
    pub name: String,
    /// The number of its bytes.
    pub bytes: u64,
    /// The checksum of its bytes.
    pub sha256: String,
}

/// The digest of `hasher` as 64 lower-case hex digits.
pub(crate) fn hex(hasher: Sha256) -> String {
    format!("{:x}", hasher.finalize())
}
