//! Typed values of a tensor, decoded from little-endian bytes.

use crate::{Dtype, WeightsError, error::preview, error::reserve};

/// The values of one tensor, in row-major order.
///
/// F16 and BF16 tensors are read as `F32`: every value of either type is exactly an `f32`.
#[derive(Debug, Clone, PartialEq)]
pub enum Values {
    /// From F32, F16 or BF16.
    F32(Vec<f32>),
    /// From F64.
    F64(Vec<f64>),
    /// From I64.
    I64(Vec<i64>),
    /// From I32.
    I32(Vec<i32>),
    /// From U8.
    U8(Vec<u8>),
    /// From BOOL.
    Bool(Vec<bool>),
}

/// The value of the IEEE 754 binary16 number with the bits `bits`, as an `f32`.
///
/// Every binary16 value is exactly an `f32`, so nothing is rounded: subnormal numbers
/// become normal `f32` numbers, infinities stay infinite, and a NaN stays a NaN with its
/// payload moved to the top of the `f32` mantissa.
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = u32::from((bits >> 10) & 0x1f);
    let mantissa = u32::from(bits & 0x03ff);
    let magnitude = match exponent {
        0 => {
            // Zero or subnormal: mantissa * 2^-24, exact in f32 (2^-24 is 0x3380_0000).
            (f32::from(bits & 0x03ff) * f32::from_bits(0x3380_0000)).to_bits()
        }
        0x1f => 0x7f80_0000 | (mantissa << 13),
        // The exponent bias moves from 15 to 127.
        _ => ((exponent + 112) << 23) | (mantissa << 13),
    };
    f32::from_bits(sign | magnitude)
}

/// The value of the bfloat16 number with the bits `bits`, as an `f32`: its upper half.
pub fn bf16_to_f32(bits: u16) -> f32 {
    f32::from_bits(u32::from(bits) << 16)
}

/// Collects the values of a tensor from its bytes, which arrive in pieces of whole
/// elements.
pub(crate) struct Decoder {
    name: String,
    dtype: Dtype,
    values: Values,
    decoded: u64,
}

impl Decoder {
    /// A decoder for `count` elements of the tensor `name`, or why it cannot read them as
    /// typed values. Room for all values is reserved here, fallibly.
    pub(crate) fn new(name: &str, dtype: Dtype, count: u64) -> Result<Self, WeightsError> {
        let unsupported = || WeightsError::UnsupportedDtype {
            name: preview(name),
            dtype: dtype.name(),
            wanted: "typed values",
        };
        let count =
            usize::try_from(count).map_err(|_| WeightsError::OutOfMemory { bytes: count })?;
        let values = match dtype {
            Dtype::F32 | Dtype::F16 | Dtype::Bf16 => Values::F32(reserved(count)?),
            Dtype::F64 => Values::F64(reserved(count)?),
            Dtype::I64 => Values::I64(reserved(count)?),
            Dtype::I32 => Values::I32(reserved(count)?),
            Dtype::U8 => Values::U8(reserved(count)?),
            Dtype::Bool => Values::Bool(reserved(count)?),
            _ => return Err(unsupported()),
        };
        Ok(Self {
            name: name.to_owned(),
            dtype,
            values,
            decoded: 0,
        })
    }

    /// Decodes `bytes`, which hold whole elements.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<(), WeightsError> {
        match (&mut self.values, self.dtype) {
            (Values::F32(out), Dtype::F32) => {
                out.extend(bytes.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)));
            }
            (Values::F32(out), Dtype::F16) => {
                let bits = bytes.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b));
                out.extend(bits.map(f16_to_f32));
            }
            (Values::F32(out), _) => {
                let bits = bytes.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b));
                out.extend(bits.map(bf16_to_f32));
            }
            (Values::F64(out), _) => {
                out.extend(bytes.as_chunks().0.iter().map(|b| f64::from_le_bytes(*b)));
            }
            (Values::I64(out), _) => {
                out.extend(bytes.as_chunks().0.iter().map(|b| i64::from_le_bytes(*b)));
            }
            (Values::I32(out), _) => {
                out.extend(bytes.as_chunks().0.iter().map(|b| i32::from_le_bytes(*b)));
            }
            (Values::U8(out), _) => out.extend_from_slice(bytes),
            (Values::Bool(out), _) => {
                for (position, &byte) in bytes.iter().enumerate() {
                    match byte {
                        0 | 1 => out.push(byte == 1),
                        _ => {
                            return Err(WeightsError::InvalidBool {
                                name: preview(&self.name),
                                index: self.decoded + position as u64,
                                byte,
                            });
                        }
                    }
                }
            }
        }
        self.decoded += bytes.len() as u64 / u64::from(self.dtype.bits() / 8);
        Ok(())
    }

    /// The values decoded.
    pub(crate) fn finish(self) -> Values {
        self.values
    }
}

fn reserved<T>(count: usize) -> Result<Vec<T>, WeightsError> {
    let mut items = Vec::new();
    reserve(&mut items, count)?;
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::{Decoder, Values, bf16_to_f32, f16_to_f32};
    use crate::Dtype;

    #[test]
    fn pieces_are_decoded_in_order() {
        let mut decoder = Decoder::new("t", Dtype::I32, 3).unwrap();
        decoder.push(&[1, 0, 0, 0, 2, 0, 0, 0]).unwrap();
        decoder.push(&[0xff, 0xff, 0xff, 0xff]).unwrap();
        assert_eq!(decoder.finish(), Values::I32(vec![1, 2, -1]));
    }

    #[test]
    fn a_bad_bool_is_reported_at_its_position() {
        let mut decoder = Decoder::new("m", Dtype::Bool, 4).unwrap();
        decoder.push(&[1, 0]).unwrap();
        let error = decoder.push(&[1, 7]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the BOOL tensor \"m\" holds the byte 7 at element 3"
        );
    }

    #[test]
    fn half_precision_keeps_signs_and_payloads() {
        assert_eq!(f16_to_f32(0x7e01).to_bits(), 0x7fc0_2000);
        assert_eq!(bf16_to_f32(0x8000).to_bits(), 0x8000_0000);
        assert_eq!(bf16_to_f32(0xffc1).to_bits(), 0xffc1_0000);
    }
}
