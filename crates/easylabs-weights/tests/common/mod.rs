//! Helpers shared by the integration tests.

use easylabs_weights::{Header, WeightLimits, WeightsError, WeightsReader};
use std::{
    fs,
    io::Cursor,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

/// Limits that no ordinary test comes near, and that are still small: a file that claims
/// more than these is refused before anything large is reserved.
#[allow(dead_code)]
pub fn roomy_limits() -> WeightLimits {
    WeightLimits {
        max_header_bytes: 1 << 20,
        max_tensors: 1_000,
        max_data_bytes: 64 << 20,
        max_name_bytes: 256,
        max_rank: 8,
        max_metadata_entries: 64,
    }
}

/// The bytes of a file with the header text `header` (taken as it is, no padding) and
/// `data` as its byte buffer.
#[allow(dead_code)]
pub fn file_with(header: &str, data: &[u8]) -> Vec<u8> {
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(data);
    bytes
}

/// Reads the header of `bytes` under `limits`.
#[allow(dead_code)]
pub fn header_of(bytes: &[u8], limits: &WeightLimits) -> Result<Header, WeightsError> {
    Header::read(&mut Cursor::new(bytes), limits)
}

/// The code of the error that reading the header of `bytes` under roomy limits gives.
#[allow(dead_code)]
pub fn refusal(bytes: &[u8]) -> &'static str {
    match header_of(bytes, &roomy_limits()) {
        Ok(header) => panic!("the file was accepted: {header:?}"),
        Err(error) => error.code(),
    }
}

/// A reader over `bytes` in memory.
#[allow(dead_code)]
pub fn reader_of(bytes: Vec<u8>) -> WeightsReader<Cursor<Vec<u8>>> {
    WeightsReader::new(Cursor::new(bytes), &roomy_limits()).unwrap()
}

/// Little-endian bytes of `values`.
#[allow(dead_code)]
pub fn f32_bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// A fresh, empty folder inside the build folder for one test. The caller removes it.
#[allow(dead_code)]
pub fn scratch_folder(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "weights-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&folder).unwrap();
    folder
}
