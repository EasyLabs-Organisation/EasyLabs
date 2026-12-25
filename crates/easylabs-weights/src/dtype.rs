//! The element types the format defines.

use serde::{Serialize, Serializer};
use std::fmt;

/// The type of the elements of a tensor, as the safetensors format names it.
///
/// The order of the variants is the order of the upstream library, from the smallest
/// alignment to the largest. The writer sorts tensors by it, largest first, so that every
/// tensor starts at a multiple of its element size and the bytes are the bytes the upstream
/// writer produces for the same tensors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dtype {
    /// Truth values, one byte each: 0 or 1.
    Bool,
    /// 4-bit floating point (MXFP4).
    F4,
    /// 6-bit floating point, 2 exponent and 3 mantissa bits (MXFP6).
    F6E2M3,
    /// 6-bit floating point, 3 exponent and 2 mantissa bits (MXFP6).
    F6E3M2,
    /// Unsigned 8-bit whole numbers.
    U8,
    /// Signed 8-bit whole numbers.
    I8,
    /// 8-bit floating point, 5 exponent and 2 mantissa bits.
    F8E5M2,
    /// 8-bit floating point, 4 exponent and 3 mantissa bits.
    F8E4M3,
    /// 8-bit scale, 8 exponent bits and no mantissa.
    F8E8M0,
    /// 8-bit floating point, 4 exponent and 3 mantissa bits, "finite, no negative zero".
    F8E4M3Fnuz,
    /// 8-bit floating point, 5 exponent and 2 mantissa bits, "finite, no negative zero".
    F8E5M2Fnuz,
    /// Signed 16-bit whole numbers.
    I16,
    /// Unsigned 16-bit whole numbers.
    U16,
    /// 16-bit floating point (IEEE 754 binary16).
    F16,
    /// 16-bit "brain" floating point: the upper half of an `f32`.
    Bf16,
    /// Signed 32-bit whole numbers.
    I32,
    /// Unsigned 32-bit whole numbers.
    U32,
    /// 32-bit floating point.
    F32,
    /// Complex numbers of two 32-bit floating point parts.
    C64,
    /// 64-bit floating point.
    F64,
    /// Signed 64-bit whole numbers.
    I64,
    /// Unsigned 64-bit whole numbers.
    U64,
}

/// Every dtype with its name in a file and its size in bits.
const TABLE: [(Dtype, &str, u32); 22] = [
    (Dtype::Bool, "BOOL", 8),
    (Dtype::F4, "F4", 4),
    (Dtype::F6E2M3, "F6_E2M3", 6),
    (Dtype::F6E3M2, "F6_E3M2", 6),
    (Dtype::U8, "U8", 8),
    (Dtype::I8, "I8", 8),
    (Dtype::F8E5M2, "F8_E5M2", 8),
    (Dtype::F8E4M3, "F8_E4M3", 8),
    (Dtype::F8E8M0, "F8_E8M0", 8),
    (Dtype::F8E4M3Fnuz, "F8_E4M3FNUZ", 8),
    (Dtype::F8E5M2Fnuz, "F8_E5M2FNUZ", 8),
    (Dtype::I16, "I16", 16),
    (Dtype::U16, "U16", 16),
    (Dtype::F16, "F16", 16),
    (Dtype::Bf16, "BF16", 16),
    (Dtype::I32, "I32", 32),
    (Dtype::U32, "U32", 32),
    (Dtype::F32, "F32", 32),
    (Dtype::C64, "C64", 64),
    (Dtype::F64, "F64", 64),
    (Dtype::I64, "I64", 64),
    (Dtype::U64, "U64", 64),
];

impl Dtype {
    /// The dtype a file names `name`, exactly as written (`"F32"`, `"BF16"`, ...). Other
    /// spellings, such as `"f32"`, are not the format and give `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        TABLE
            .iter()
            .find(|(_, known, _)| *known == name)
            .map(|(dtype, _, _)| *dtype)
    }

    /// The name of the dtype in a file.
    pub fn name(self) -> &'static str {
        self.entry().1
    }

    /// The size of one element in bits.
    pub fn bits(self) -> u32 {
        self.entry().2
    }

    fn entry(self) -> &'static (Dtype, &'static str, u32) {
        // The table lists the variants in declaration order.
        &TABLE[self as usize]
    }
}

impl fmt::Display for Dtype {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// Written as its name in a file: `"F32"`.
impl Serialize for Dtype {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// Why the size of a tensor could not be worked out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SizeFault {
    /// The number of elements or of bits does not fit in 64 bits.
    Overflow,
    /// The bits are not whole bytes.
    PartialByte(u64),
}

/// The number of elements of a tensor of `shape`, and its size in bytes as `dtype`.
///
/// An axis of length zero makes the tensor empty; the other axes still have to fit in 64
/// bits together, as in the upstream reader, because readers derive strides from them.
pub(crate) fn tensor_size(dtype: Dtype, shape: &[u64]) -> Result<(u64, u64), SizeFault> {
    let nonzero = shape
        .iter()
        .filter(|&&length| length != 0)
        .try_fold(1u64, |product, &length| product.checked_mul(length))
        .ok_or(SizeFault::Overflow)?;
    let elements = if shape.contains(&0) { 0 } else { nonzero };
    let bits = elements
        .checked_mul(u64::from(dtype.bits()))
        .ok_or(SizeFault::Overflow)?;
    if bits % 8 == 0 {
        Ok((elements, bits / 8))
    } else {
        Err(SizeFault::PartialByte(bits))
    }
}

#[cfg(test)]
mod tests {
    use super::{Dtype, SizeFault, TABLE, tensor_size};

    #[test]
    fn the_table_follows_the_declaration_order() {
        for (index, (dtype, name, _)) in TABLE.iter().enumerate() {
            assert_eq!(*dtype as usize, index, "{name}");
            assert_eq!(Dtype::from_name(name), Some(*dtype));
        }
        assert!(Dtype::U64 > Dtype::F32 && Dtype::F32 > Dtype::Bf16 && Dtype::U8 > Dtype::F4);
    }

    #[test]
    fn sizes_are_checked() {
        assert_eq!(tensor_size(Dtype::F32, &[2, 3]), Ok((6, 24)));
        assert_eq!(tensor_size(Dtype::F32, &[]), Ok((1, 4)));
        assert_eq!(tensor_size(Dtype::F32, &[0, 7]), Ok((0, 0)));
        assert_eq!(tensor_size(Dtype::F4, &[2]), Ok((2, 1)));
        assert_eq!(
            tensor_size(Dtype::F6E2M3, &[2]),
            Err(SizeFault::PartialByte(12))
        );
        assert_eq!(
            tensor_size(Dtype::U8, &[u64::MAX, 2]),
            Err(SizeFault::Overflow)
        );
        assert_eq!(
            tensor_size(Dtype::U16, &[1 << 63]),
            Err(SizeFault::Overflow)
        );
        // The size is worked out in bits, as upstream: 2^64 - 1 bytes do not fit.
        assert_eq!(
            tensor_size(Dtype::U8, &[u64::MAX]),
            Err(SizeFault::Overflow)
        );
        assert_eq!(
            tensor_size(Dtype::U8, &[u64::MAX / 8]),
            Ok((u64::MAX / 8, u64::MAX / 8))
        );
    }
}
