//! Reading single tensors: as raw bytes, as a stream and as typed values.

mod common;

use common::{f32_bytes, file_with, reader_of, roomy_limits, scratch_folder};
use easylabs_weights::{Values, WeightsReader, f16_to_f32};
use std::{
    fs::{self, OpenOptions},
    io::{self, Cursor, Read, Seek, SeekFrom},
};

fn single(dtype: &str, shape: &str, data: &[u8]) -> Vec<u8> {
    let header = format!(
        r#"{{"t":{{"dtype":"{dtype}","shape":{shape},"data_offsets":[0,{}]}}}}"#,
        data.len()
    );
    file_with(&header, data)
}

fn values_of(dtype: &str, shape: &str, data: &[u8]) -> Values {
    reader_of(single(dtype, shape, data))
        .read_values("t")
        .unwrap()
}

fn code_of(dtype: &str, shape: &str, data: &[u8]) -> &'static str {
    reader_of(single(dtype, shape, data))
        .read_values("t")
        .unwrap_err()
        .code()
}

#[test]
fn raw_bytes_of_one_tensor_are_read_as_they_are_stored() {
    let data: Vec<u8> = (0..=255).collect();
    let header = r#"{"a":{"dtype":"U8","shape":[16],"data_offsets":[0,16]},"b":{"dtype":"U8","shape":[16,15],"data_offsets":[16,256]}}"#;
    let mut reader = reader_of(file_with(header, &data));
    assert_eq!(reader.read_bytes("a").unwrap(), &data[..16]);
    assert_eq!(reader.read_bytes("b").unwrap(), &data[16..]);
    assert_eq!(reader.read_bytes("a").unwrap(), &data[..16]);
    assert_eq!(reader.read_bytes("c").unwrap_err().code(), "EL-WEIGHTS-025");
}

#[test]
fn values_are_little_endian() {
    let Values::F32(values) = values_of("F32", "[1]", &[0, 0, 0x80, 0x3f]) else {
        panic!("not f32");
    };
    assert_eq!(values, [1.0]);
    let Values::I32(values) = values_of("I32", "[2]", &[1, 0, 0, 0, 0, 0, 0, 0x80]) else {
        panic!("not i32");
    };
    assert_eq!(values, [1, i32::MIN]);
}

#[test]
fn every_typed_kind_is_read() {
    let f64s = [1.5f64, -0.0, f64::MAX];
    let data: Vec<u8> = f64s.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(values_of("F64", "[3]", &data), Values::F64(f64s.to_vec()));

    let i64s = [-2i64, i64::MAX, 0];
    let data: Vec<u8> = i64s.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(values_of("I64", "[3,1]", &data), Values::I64(i64s.to_vec()));

    let i32s = [-7i32, 65_536];
    let data: Vec<u8> = i32s.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(values_of("I32", "[2]", &data), Values::I32(i32s.to_vec()));

    assert_eq!(
        values_of("U8", "[3]", &[0, 7, 255]),
        Values::U8(vec![0, 7, 255])
    );
    assert_eq!(
        values_of("BOOL", "[3]", &[1, 0, 1]),
        Values::Bool(vec![true, false, true])
    );
    assert_eq!(values_of("F32", "[0,4]", &[]), Values::F32(Vec::new()));
}

#[test]
fn a_bool_byte_other_than_zero_or_one_is_refused() {
    assert_eq!(code_of("BOOL", "[3]", &[1, 2, 0]), "EL-WEIGHTS-027");
}

#[test]
fn types_without_a_typed_reading_are_refused_but_their_bytes_can_be_read() {
    assert_eq!(code_of("U16", "[1]", &[1, 0]), "EL-WEIGHTS-026");
    assert_eq!(code_of("C64", "[1]", &[0; 8]), "EL-WEIGHTS-026");
    assert_eq!(code_of("F8_E4M3", "[1]", &[0]), "EL-WEIGHTS-026");
    let mut reader = reader_of(single("U16", "[1]", &[1, 0]));
    assert_eq!(reader.read_bytes("t").unwrap(), [1, 0]);
    let mut reader = reader_of(single("F64", "[1]", &[0; 8]));
    assert_eq!(reader.read_f32("t").unwrap_err().code(), "EL-WEIGHTS-026");
}

#[test]
fn f16_bit_patterns_become_the_right_f32() {
    let cases: [(u16, f32); 12] = [
        (0x0000, 0.0),
        (0x3c00, 1.0),
        (0xc000, -2.0),
        (0x3555, 0.333_251_95),
        (0x7bff, 65_504.0),
        (0xfbff, -65_504.0),
        (0x0400, 1.0 / 16_384.0),        // smallest normal, 2^-14
        (0x0001, 1.0 / 16_777_216.0),    // smallest subnormal, 2^-24
        (0x03ff, 1023.0 / 16_777_216.0), // largest subnormal, 1023 * 2^-24
        (0x7c00, f32::INFINITY),
        (0xfc00, f32::NEG_INFINITY),
        (0x3800, 0.5),
    ];
    for (bits, expected) in cases {
        assert_eq!(
            f16_to_f32(bits).to_bits(),
            expected.to_bits(),
            "{bits:#06x}"
        );
    }
    assert_eq!(f16_to_f32(0x8000).to_bits(), (-0.0f32).to_bits());
    for nan in [0x7e00u16, 0x7c01, 0xfe00, 0x7fff] {
        assert!(f16_to_f32(nan).is_nan(), "{nan:#06x}");
    }
}

/// Every one of the 65536 f16 values, against the definition of the format computed in f64.
#[test]
fn every_f16_value_matches_its_definition() {
    for bits in 0..=u16::MAX {
        let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
        let exponent = i32::from((bits >> 10) & 0x1f);
        let fraction = f64::from(bits & 0x3ff);
        let converted = f16_to_f32(bits);
        match exponent {
            0x1f if fraction == 0.0 => assert_eq!(f64::from(converted), sign * f64::INFINITY),
            0x1f => assert!(converted.is_nan()),
            0 => assert_eq!(f64::from(converted), sign * fraction * 2f64.powi(-24)),
            _ => assert_eq!(
                f64::from(converted),
                sign * (1.0 + fraction / 1024.0) * 2f64.powi(exponent - 15),
                "{bits:#06x}"
            ),
        }
        assert_eq!(
            converted.is_sign_negative(),
            bits & 0x8000 != 0,
            "{bits:#06x}"
        );
    }
}

#[test]
fn f16_and_bf16_tensors_are_read_as_f32() {
    let data: Vec<u8> = [0x3c00u16, 0xc000, 0x7bff]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        values_of("F16", "[3]", &data),
        Values::F32(vec![1.0, -2.0, 65_504.0])
    );
    // bf16 is the upper half of an f32: 0x3f80 is 1.0, 0xc2f7 is -123.5.
    let data: Vec<u8> = [0x3f80u16, 0xc2f7, 0x7f80, 0x0001]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut reader = reader_of(single("BF16", "[2,2]", &data));
    let values = reader.read_f32("t").unwrap();
    assert_eq!(values[..3], [1.0, -123.5, f32::INFINITY]);
    assert_eq!(values[3].to_bits(), 0x0001_0000);
}

#[test]
fn a_tensor_larger_than_one_chunk_is_read_whole() {
    let values: Vec<f32> = (0..100_000).map(|index| index as f32 * 0.25).collect();
    let mut reader = reader_of(single("F32", "[100000]", &f32_bytes(&values)));
    assert_eq!(reader.read_f32("t").unwrap(), values);
    let mut copied = Vec::new();
    assert_eq!(reader.copy_to("t", &mut copied).unwrap(), 400_000);
    assert_eq!(copied, f32_bytes(&values));

    let halves: Vec<u8> = (0..150_001u32)
        .flat_map(|index| (0x3c00u16 + (index % 7) as u16).to_le_bytes())
        .collect();
    let mut reader = reader_of(single("F16", "[150001]", &halves));
    let read = reader.read_f32("t").unwrap();
    assert_eq!(read.len(), 150_001);
    assert_eq!(read[150_000], f16_to_f32(0x3c00 + (150_000 % 7) as u16));
}

/// Counts the bytes taken out of a source.
struct Counting {
    inner: Cursor<Vec<u8>>,
    read: u64,
}

impl Read for Counting {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.read += count as u64;
        Ok(count)
    }
}

impl Seek for Counting {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.inner.seek(position)
    }
}

#[test]
fn one_tensor_is_read_without_reading_the_others() {
    let header = r#"{"big":{"dtype":"U8","shape":[1000000],"data_offsets":[0,1000000]},"small":{"dtype":"F32","shape":[2],"data_offsets":[1000000,1000008]}}"#;
    let mut data = vec![7u8; 1_000_000];
    data.extend(f32_bytes(&[3.0, 4.0]));
    let source = Counting {
        inner: Cursor::new(file_with(header, &data)),
        read: 0,
    };
    let mut reader = WeightsReader::new(source, &roomy_limits()).unwrap();
    assert_eq!(reader.read_f32("small").unwrap(), [3.0, 4.0]);
    let read = reader.into_inner().read;
    assert!(read <= 8 + header.len() as u64 + 8, "{read} bytes read");
}

#[test]
fn a_file_cut_after_opening_is_reported_not_trusted() {
    let folder = scratch_folder("read-cut");
    let path = folder.join("cut.safetensors");
    let header = r#"{"a":{"dtype":"F32","shape":[4],"data_offsets":[0,16]}}"#;
    fs::write(&path, file_with(header, &f32_bytes(&[1.0, 2.0, 3.0, 4.0]))).unwrap();
    let mut reader = WeightsReader::open(&path, &roomy_limits()).unwrap();
    let length = fs::metadata(&path).unwrap().len();
    let opened = OpenOptions::new().write(true).open(&path);
    if cfg!(windows) {
        // On Windows the open reader does not let anyone write the file, so it cannot be
        // cut at all; a source that is cut anyway is covered in `tests/stability.rs`.
        assert!(opened.is_err(), "the file could be opened for writing");
        assert_eq!(reader.read_f32("a").unwrap(), [1.0, 2.0, 3.0, 4.0]);
        assert!(reader.checksums().is_ok());
    } else {
        opened.unwrap().set_len(length - 6).unwrap();
        assert_eq!(reader.read_f32("a").unwrap_err().code(), "EL-WEIGHTS-029");
        assert_eq!(reader.checksums().unwrap_err().code(), "EL-WEIGHTS-029");
    }
    drop(reader);
    fs::remove_dir_all(folder).unwrap();
}
