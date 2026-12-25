//! SHA-256 checksums as 64 lower-case hex digits.

use crate::{Cancel, RemoteError};
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path};

/// The bytes read per step.
const STEP_BYTES: usize = 64 * 1024;

/// A digest as lower-case hex.
pub(crate) fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The checksum of a local file, read in steps so that it can be cancelled.
pub(crate) fn of_file(path: &Path, cancel: &Cancel) -> Result<String, RemoteError> {
    let mut file = std::fs::File::open(path)
        .map_err(|error| RemoteError::local("a local file could not be read", &error))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; STEP_BYTES];
    loop {
        cancel.check()?;
        let count = match file.read(&mut buffer) {
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(RemoteError::local("a local file could not be read", &error)),
        };
        if count == 0 {
            return Ok(hex(&hasher.finalize()));
        }
        hasher.update(&buffer[..count]);
    }
}

/// Whether a text is a checksum in the form this crate writes.
pub(crate) fn is_valid(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
