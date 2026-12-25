//! Every dtype, every shape the format allows, and every byte comes back exactly as it was
//! written: scalars, empty tensors, axes of length zero, NaN patterns and all.

mod common;

use common::{roomy_limits, scratch_folder};
use easylabs_ir::WriteOptions;
use easylabs_weights::{Dtype, Values, WeightsBuilder, WeightsError, WeightsReader};
use std::io::Cursor;

/// The names of all dtypes the format defines.
const NAMES: [&str; 22] = [
    "BOOL",
    "F4",
    "F6_E2M3",
    "F6_E3M2",
    "U8",
    "I8",
    "F8_E5M2",
    "F8_E4M3",
    "F8_E8M0",
    "F8_E4M3FNUZ",
    "F8_E5M2FNUZ",
    "I16",
    "U16",
    "F16",
    "BF16",
    "I32",
    "U32",
    "F32",
    "C64",
    "F64",
    "I64",
    "U64",
];

/// `count` bytes that run through many patterns, NaN and infinity bit patterns included;
/// only 0 and 1 for BOOL.
fn bytes_for(dtype: Dtype, count: u64, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..count)
        .map(|index| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let byte = match index % 5 {
                0 => 0xFF,
                1 => 0x7F,
                2 => 0x80,
                _ => (state >> 24) as u8,
            };
            if dtype == Dtype::Bool { byte & 1 } else { byte }
        })
        .collect()
}

/// The shapes tried for `dtype`: a scalar, empty tensors, and a tensor with data whose
/// size is a whole number of bytes for every dtype.
fn shapes() -> Vec<Vec<u64>> {
    vec![
        vec![],
        vec![0],
        vec![3, 0, 2],
        vec![0, 0],
        vec![8],
        vec![2, 4, 3],
        vec![1, 1, 1, 1, 8],
    ]
}

#[test]
fn every_dtype_and_shape_comes_back_bit_for_bit() {
    let mut builder = WeightsBuilder::new();
    let mut written: Vec<(String, Dtype, Vec<u64>, Vec<u8>)> = Vec::new();
    for (index, name) in NAMES.iter().enumerate() {
        let dtype = Dtype::from_name(name).unwrap();
        assert_eq!(dtype.name(), *name);
        for (shape_index, shape) in shapes().into_iter().enumerate() {
            let count: u64 = shape.iter().product();
            let bits = count * u64::from(dtype.bits());
            let tensor = format!("{name}.{shape_index}");
            let data = bytes_for(dtype, bits.div_ceil(8), (index * 10 + shape_index) as u64);
            let added = builder.add_raw(&tensor, dtype, shape.clone(), data.clone());
            if bits.is_multiple_of(8) {
                added.unwrap();
                written.push((tensor, dtype, shape, data));
            } else {
                // Only a scalar of a sub-byte type is not a whole number of bytes; the
                // format has no way to store it, and it is refused, not padded.
                assert!(shape.is_empty(), "{tensor}");
                assert!(
                    matches!(added, Err(WeightsError::PartialByte { .. })),
                    "{tensor}: {added:?}"
                );
            }
        }
    }
    // 22 dtypes with 7 shapes, minus the scalars of F4, F6_E2M3 and F6_E3M2.
    assert_eq!(written.len(), 22 * 7 - 3);

    let bytes = builder.to_bytes(&roomy_limits()).unwrap();
    assert_eq!(builder.to_bytes(&roomy_limits()).unwrap(), bytes);
    let folder = scratch_folder("round-trip");
    let path = folder.join("all.safetensors");
    builder
        .write_file(&path, WriteOptions { overwrite: false }, &roomy_limits())
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    let mut from_memory = WeightsReader::new(Cursor::new(bytes), &roomy_limits()).unwrap();
    let mut from_disk = WeightsReader::open(&path, &roomy_limits()).unwrap();
    assert_eq!(from_memory.header().tensors().len(), written.len());
    for (name, dtype, shape, data) in &written {
        let info = from_memory.header().tensor(name).unwrap().clone();
        assert_eq!(info.dtype(), *dtype, "{name}");
        assert_eq!(info.shape(), shape.as_slice(), "{name}");
        assert_eq!(info.byte_len(), data.len() as u64, "{name}");
        let start = info.data_offsets().0;
        assert_eq!(
            start % u64::from(dtype.bits().div_ceil(8)),
            0,
            "{name} aligned"
        );
        assert_eq!(&from_memory.read_bytes(name).unwrap(), data, "{name}");
        assert_eq!(&from_disk.read_bytes(name).unwrap(), data, "{name}");
        let mut copied = Vec::new();
        assert_eq!(
            from_disk.copy_to(name, &mut copied).unwrap(),
            data.len() as u64
        );
        assert_eq!(&copied, data, "{name}");
        check_typed(&mut from_memory, name, *dtype, data);
    }
    drop(from_disk);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The typed values of the tensor `name`, where the reader offers them, carry exactly the
/// bits of `data`.
fn check_typed(reader: &mut WeightsReader<Cursor<Vec<u8>>>, name: &str, dtype: Dtype, data: &[u8]) {
    let values = reader.read_values(name);
    let typed = match (dtype, values) {
        (Dtype::F32, Ok(Values::F32(v))) => {
            v.iter().flat_map(|x| x.to_bits().to_le_bytes()).collect()
        }
        (Dtype::F64, Ok(Values::F64(v))) => {
            v.iter().flat_map(|x| x.to_bits().to_le_bytes()).collect()
        }
        (Dtype::I64, Ok(Values::I64(v))) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        (Dtype::I32, Ok(Values::I32(v))) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        (Dtype::U8, Ok(Values::U8(v))) => v,
        (Dtype::Bool, Ok(Values::Bool(v))) => v.iter().map(|&x| u8::from(x)).collect(),
        // Widened to f32: every value is exact, so the upper bits give the BF16 back.
        (Dtype::Bf16, Ok(Values::F32(v))) => v
            .iter()
            .flat_map(|x| ((x.to_bits() >> 16) as u16).to_le_bytes())
            .collect(),
        // F16 widens without rounding; only the count is checked here, the values are
        // checked against the formula for all bit patterns elsewhere.
        (Dtype::F16, Ok(Values::F32(v))) => {
            assert_eq!(v.len() * 2, data.len(), "{name}");
            return;
        }
        (_, Err(WeightsError::UnsupportedDtype { .. })) => return,
        (_, other) => panic!("{name}: {other:?}"),
    };
    assert_eq!(typed, data, "{name}");
}
