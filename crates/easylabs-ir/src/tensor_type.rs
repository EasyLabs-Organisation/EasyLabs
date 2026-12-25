//! The type of a tensor: what its elements are and how many there are along each axis.

use crate::identifier::check_characters;
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, Visitor},
};
use std::fmt;

/// The type of the elements of a tensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DType {
    /// 32-bit floating point numbers.
    F32,
    /// 64-bit signed whole numbers, for example token ids.
    I64,
    /// Truth values, for example a mask.
    Bool,
}

impl fmt::Display for DType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::F32 => "f32",
            Self::I64 => "i64",
            Self::Bool => "bool",
        })
    }
}

/// The length of one axis of a tensor.
///
/// In a file a fixed length is a number and a symbol is text: `["batch", "seq", 32]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Dim {
    /// A length known before any data is seen.
    Fixed(usize),
    /// A length that the data decides, under a name such as `batch` or `seq`. Two axes with
    /// the same name have the same length. A name read from a file follows the character rule
    /// of [`check_identifier`](crate::check_identifier).
    Symbol(String),
}

impl fmt::Display for Dim {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fixed(length) => write!(formatter, "{length}"),
            Self::Symbol(name) => formatter.write_str(name),
        }
    }
}

impl Serialize for Dim {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Fixed(length) => serializer.serialize_u64(*length as u64),
            Self::Symbol(name) => serializer.serialize_str(name),
        }
    }
}

impl<'de> Deserialize<'de> for Dim {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(DimVisitor)
    }
}

struct DimVisitor;

impl Visitor<'_> for DimVisitor {
    type Value = Dim;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a length that is not negative, or the name of a length")
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Dim, E> {
        usize::try_from(value)
            .map(Dim::Fixed)
            .map_err(|_| E::custom(format!("the length {value} is too large")))
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Dim, E> {
        check_characters(value)
            .map(|()| Dim::Symbol(value.to_owned()))
            .map_err(|fault| E::custom(format!("{value:?} is not the name of a length: {fault}")))
    }
}

/// The type of a tensor: element type and shape.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TensorType {
    /// The type of every element.
    pub dtype: DType,
    /// The length of every axis, outermost first. Empty for a single value.
    pub shape: Vec<Dim>,
}

impl TensorType {
    /// The number of axes.
    pub fn rank(&self) -> usize {
        self.shape.len()
    }

    /// Whether every axis has a fixed length, so that the number of elements is known.
    pub fn is_fixed(&self) -> bool {
        self.shape.iter().all(|dim| matches!(dim, Dim::Fixed(_)))
    }
}

/// Writes the type like a signature: `f32[batch, seq, 32]`.
impl fmt::Display for TensorType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}[", self.dtype)?;
        for (index, dim) in self.shape.iter().enumerate() {
            if index > 0 {
                formatter.write_str(", ")?;
            }
            write!(formatter, "{dim}")?;
        }
        formatter.write_str("]")
    }
}
