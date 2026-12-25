//! The value of one parameter of a node.

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, Visitor},
    ser,
};
use std::fmt;

/// The value of one parameter of a node.
///
/// In a file it is a plain JSON value. A number written without fraction and exponent is an
/// [`Int`](Self::Int); every other number is a [`Float`](Self::Float), and it is written back
/// with a fraction, so the two never change into each other.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamValue {
    /// A whole number.
    Int(i64),
    /// A number with a fraction. A value that is not finite cannot be written or read.
    Float(f64),
    /// A switch.
    Bool(bool),
    /// Text.
    Text(String),
}

impl ParamValue {
    /// The whole number, if this is one.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            _ => None,
        }
    }

    /// The number with a fraction, if this is one. A whole number is not converted.
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(value) => Some(*value),
            _ => None,
        }
    }

    /// The switch, if this is one.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// The text, if this is one.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }

    /// The name of the kind of value, for messages: `int`, `float`, `bool` or `text`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::Bool(_) => "bool",
            Self::Text(_) => "text",
        }
    }
}

impl Serialize for ParamValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Int(value) => serializer.serialize_i64(*value),
            Self::Float(value) if value.is_finite() => serializer.serialize_f64(*value),
            Self::Float(_) => Err(ser::Error::custom("a parameter value is not finite")),
            Self::Bool(value) => serializer.serialize_bool(*value),
            Self::Text(value) => serializer.serialize_str(value),
        }
    }
}

impl<'de> Deserialize<'de> for ParamValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ParamVisitor)
    }
}

struct ParamVisitor;

impl Visitor<'_> for ParamVisitor {
    type Value = ParamValue;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a whole number, a finite number, true, false or text")
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<ParamValue, E> {
        Ok(ParamValue::Int(value))
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<ParamValue, E> {
        i64::try_from(value)
            .map(ParamValue::Int)
            .map_err(|_| E::custom(format!("the whole number {value} is too large")))
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<ParamValue, E> {
        if value.is_finite() {
            Ok(ParamValue::Float(value))
        } else {
            Err(E::custom("a parameter value is not finite"))
        }
    }
    fn visit_bool<E: de::Error>(self, value: bool) -> Result<ParamValue, E> {
        Ok(ParamValue::Bool(value))
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<ParamValue, E> {
        Ok(ParamValue::Text(value.to_owned()))
    }
}
