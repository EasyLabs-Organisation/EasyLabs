//! A valid file damaged at random, with a fixed seed: every damaged file is either refused
//! with a code or read exactly as an independent look at its header says.

mod common;

use common::{file_with, roomy_limits};
use easylabs_weights::WeightsReader;
use serde_json::Value;
use std::{collections::BTreeMap, io::Cursor};

/// SplitMix64: small, and the same numbers on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound.max(1) as u64).unwrap()
    }
}

/// The bits of one element, from the description of the format.
fn bits(dtype: &str) -> u64 {
    match dtype {
        "F4" => 4,
        "F6_E2M3" | "F6_E3M2" => 6,
        "BOOL" | "U8" | "I8" => 8,
        name if name.starts_with("F8_") => 8,
        "I16" | "U16" | "F16" | "BF16" => 16,
        "I32" | "U32" | "F32" => 32,
        "I64" | "U64" | "F64" | "C64" => 64,
        other => panic!("the reader accepted the element type {other}"),
    }
}

fn valid() -> Vec<u8> {
    let header = concat!(
        r#"{"__metadata__":{"format":"pt","note":"a \"b\" é"},"#,
        r#""l1/weight":{"dtype":"F32","shape":[2,3],"data_offsets":[0,24]},"#,
        r#""l1/bias":{"dtype":"F16","shape":[4],"data_offsets":[24,32]},"#,
        r#""ids":{"dtype":"I64","shape":[2],"data_offsets":[32,48]},"#,
        r#""half":{"dtype":"BF16","shape":[2,2],"data_offsets":[48,56]},"#,
        r#""none":{"dtype":"F32","shape":[0,7],"data_offsets":[56,56]},"#,
        r#""mask":{"dtype":"BOOL","shape":[8],"data_offsets":[56,64]}}"#
    );
    let mut data: Vec<u8> = (0..56_u8).collect();
    data.extend([0, 1, 1, 0, 0, 1, 0, 1]);
    file_with(header, &data)
}

/// One to three changes: a flipped bit, another byte, a digit of the header, a part cut out,
/// doubled or put elsewhere, a cut end, a changed length.
fn damage(rng: &mut Rng, valid: &[u8]) -> Vec<u8> {
    let mut bytes = valid.to_vec();
    for _ in 0..=rng.below(3) {
        if bytes.len() < 12 {
            break;
        }
        let at = rng.below(bytes.len());
        let length = 1 + rng.below(40);
        let end = (at + length).min(bytes.len());
        match rng.below(8) {
            0 => bytes[at] ^= 1 << rng.below(8),
            1 => bytes[at] = rng.next() as u8,
            2 | 3 => {
                let digits: Vec<usize> = (8..bytes.len())
                    .filter(|&at| bytes[at].is_ascii_digit())
                    .collect();
                if !digits.is_empty() {
                    let digit = b'0' + u8::try_from(rng.below(10)).unwrap();
                    bytes[digits[rng.below(digits.len())]] = digit;
                }
            }
            4 => drop(bytes.drain(at..end)),
            5 => {
                let part = bytes[at..end].to_vec();
                let to = rng.below(bytes.len());
                bytes.splice(to..to, part);
            }
            6 => bytes.truncate(at),
            _ => {
                // Often a length that still fits, so that the header itself is tested.
                let stated = u64::from_le_bytes(bytes[..8].try_into().unwrap());
                let changed = match rng.below(4) {
                    0 => rng.next(),
                    1 => stated.wrapping_sub(rng.below(4) as u64),
                    2 => stated.wrapping_add(rng.below(4) as u64),
                    _ => bytes.len() as u64 - 8,
                };
                bytes[..8].copy_from_slice(&changed.to_le_bytes());
            }
        }
    }
    bytes
}

#[test]
fn a_damaged_file_is_refused_or_read_as_its_header_says() {
    let valid = valid();
    assert!(WeightsReader::new(Cursor::new(valid.clone()), &roomy_limits()).is_ok());
    let mut rng = Rng(20_261_221);
    let (mut refused, mut read) = (BTreeMap::<&str, u32>::new(), 0_u32);
    for round in 0..40_000 {
        let bytes = damage(&mut rng, &valid);
        let mut reader = match WeightsReader::new(Cursor::new(bytes.clone()), &roomy_limits()) {
            Ok(reader) => reader,
            Err(error) => {
                assert!(error.code().starts_with("EL-WEIGHTS-"), "{error}");
                assert!(error.to_string().len() < 2_000, "round {round}: {error}");
                *refused.entry(error.code()).or_default() += 1;
                continue;
            }
        };
        read += 1;
        let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
        let header: Value = serde_json::from_slice(&bytes[8..8 + length]).unwrap();
        let data = &bytes[8 + length..];
        let mut stated: Vec<(String, String, Vec<u64>, usize, usize)> = header
            .as_object()
            .unwrap()
            .iter()
            .filter(|(name, _)| *name != "__metadata__")
            .map(|(name, entry)| {
                let number = |value: &Value| value.as_u64().unwrap();
                let shape = entry["shape"].as_array().unwrap().iter().map(number);
                let range = &entry["data_offsets"];
                (
                    name.clone(),
                    entry["dtype"].as_str().unwrap().to_owned(),
                    shape.collect(),
                    usize::try_from(number(&range[0])).unwrap(),
                    usize::try_from(number(&range[1])).unwrap(),
                )
            })
            .collect();
        stated.sort_by_key(|(_, _, _, start, end)| (*start, *end));
        assert_eq!(
            reader.header().tensors().len(),
            stated.len(),
            "round {round}"
        );
        let mut covered = 0;
        for (name, dtype, shape, start, end) in &stated {
            assert_eq!(*start, covered, "round {round}: a gap or an overlap");
            covered = *end;
            let elements: u64 = shape.iter().product();
            assert_eq!(elements * bits(dtype), ((end - start) * 8) as u64);
            let info = reader.header().tensor(name).unwrap();
            assert_eq!(info.shape(), &shape[..], "round {round}");
            assert_eq!(reader.read_bytes(name).unwrap(), &data[*start..*end]);
            // Whatever the values are, turning them into numbers ends with a result.
            let _ = reader.read_values(name);
            let _ = reader.read_f32(name);
        }
        assert_eq!(covered, data.len(), "round {round}: bytes nobody names");
    }
    println!("read {read}, refused {refused:?}");
    // Both ways are taken often enough for the test to mean something.
    assert!(read > 500, "{read}");
    assert!(refused.len() >= 8, "{refused:?}");
}
