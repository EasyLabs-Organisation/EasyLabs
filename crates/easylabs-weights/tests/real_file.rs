//! A real weight file: the file named by `EASYLABS_WEIGHTS_REAL_FILE`.
//!
//! The test is ignored unless asked for with `--ignored`, so a run without a real file
//! says so instead of passing. When it runs, the variable has to name a file; anything else
//! fails. The real file is only read: the subset written again stays in memory.

mod common;

use easylabs_weights::{Dtype, Values, WeightLimits, WeightsBuilder, WeightsReader, summarize};
use std::{fs, io::Cursor, io::Write, path::PathBuf};

const VARIABLE: &str = "EASYLABS_WEIGHTS_REAL_FILE";

fn say(line: &str) {
    let mut error = std::io::stderr();
    let _ = writeln!(error, "real_file: {line}");
}

/// Generous limits that still refuse a header over the 100 MB the upstream reader accepts.
fn real_limits() -> WeightLimits {
    WeightLimits {
        max_header_bytes: 100_000_000,
        max_tensors: 1_000_000,
        max_data_bytes: 1 << 40,
        max_name_bytes: 4_096,
        max_rank: 16,
        max_metadata_entries: 4_096,
    }
}

#[test]
#[ignore = "needs EASYLABS_WEIGHTS_REAL_FILE naming a safetensors file; run with --ignored"]
fn a_real_file_is_read_checked_and_written_again() {
    let Some(path) = std::env::var_os(VARIABLE).map(PathBuf::from) else {
        panic!("{VARIABLE} is not set: it has to name the real file this test reads");
    };
    assert!(path.is_file(), "{VARIABLE} does not name a file");
    let limits = real_limits();
    let mut reader = WeightsReader::open(&path, &limits).unwrap();
    let summary = summarize(reader.header());
    say(&format!(
        "{} tensors, {} parameters, {} data bytes, architecture {:?}",
        summary.tensor_count, summary.parameter_count, summary.data_bytes, summary.architecture
    ));
    for usage in &summary.by_dtype {
        say(&format!(
            "  {}: {} tensors, {} parameters, {} bytes",
            usage.dtype.name(),
            usage.tensors,
            usage.parameters,
            usage.bytes
        ));
    }
    say(&format!("{} layers listed", summary.layers.len()));

    let sums = reader.checksums().unwrap();
    say(&format!(
        "file sha256 {} over {} bytes",
        sums.file_sha256, sums.file_bytes
    ));
    assert_eq!(sums.file_bytes, fs::metadata(&path).unwrap().len());
    let indexed: u64 = sums.tensors.iter().map(|t| t.bytes).sum();
    assert_eq!(indexed, reader.header().data_bytes());

    // The three smallest tensors that hold data: read, checked, written and read again.
    let mut chosen = reader.header().tensors().to_vec();
    chosen.retain(|tensor| tensor.byte_len() > 0);
    chosen.sort_by_key(|tensor| (tensor.byte_len(), tensor.name().to_owned()));
    chosen.truncate(3);
    let mut builder = WeightsBuilder::new();
    for tensor in &chosen {
        let raw = reader.read_bytes(tensor.name()).unwrap();
        let recorded = sums
            .tensors
            .iter()
            .find(|t| t.name == tensor.name())
            .unwrap();
        assert_eq!(
            reader.tensor_sha256(tensor.name()).unwrap(),
            recorded.sha256
        );
        if matches!(tensor.dtype(), Dtype::Bf16 | Dtype::F16 | Dtype::F32) {
            let values = reader.read_f32(tensor.name()).unwrap();
            assert_eq!(values.len() as u64, tensor.element_count());
            if tensor.dtype() == Dtype::Bf16 {
                for (value, pair) in values.iter().zip(raw.as_chunks::<2>().0) {
                    let bits = u32::from(u16::from_le_bytes(*pair)) << 16;
                    assert_eq!(value.to_bits(), bits);
                }
            }
        } else if let Ok(values) = reader.read_values(tensor.name()) {
            assert!(!matches!(values, Values::Bool(ref v) if v.is_empty()));
        }
        say(&format!(
            "read {} ({}, {:?}, {} bytes)",
            tensor.name(),
            tensor.dtype().name(),
            tensor.shape(),
            tensor.byte_len()
        ));
        builder
            .add_raw(tensor.name(), tensor.dtype(), tensor.shape().to_vec(), raw)
            .unwrap();
    }
    let subset = builder.to_bytes(&limits).unwrap();
    let mut again = WeightsReader::new(Cursor::new(subset), &limits).unwrap();
    let copied = again.checksums().unwrap();
    assert_eq!(copied.tensors.len(), chosen.len());
    for tensor in &copied.tensors {
        let original = sums.tensors.iter().find(|t| t.name == tensor.name).unwrap();
        assert_eq!(tensor.sha256, original.sha256, "{}", tensor.name);
    }
    say("checked: header, checksums, typed reading and a written subset");
}
