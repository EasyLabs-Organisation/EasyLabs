//! Values that cross between the thread of the caller and the thread of the script.
//!
//! The values of the script language are not `Send`; these are, and they hold tensors as
//! handles only.

use easylabs_api::TensorHandle;
use rhai::{Array, Dynamic, Map};
use std::collections::BTreeMap;

/// A tensor as the script sees it: a handle, never the numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScriptTensor(pub TensorHandle);

/// A value of a script in a form that can cross threads.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    /// Nothing: `()` in the script.
    Unit,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A number with a fraction.
    Float(f64),
    /// Text.
    Text(String),
    /// A tensor.
    Tensor(TensorHandle),
    /// A list.
    Array(Vec<Value>),
    /// A map from names to values.
    Map(BTreeMap<String, Value>),
}

impl Value {
    /// A map from pairs.
    pub(crate) fn map<const N: usize>(pairs: [(&str, Value); N]) -> Self {
        Self::Map(
            pairs
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
        )
    }

    /// What kind of value this is, in words for a message.
    pub(crate) fn describe(&self) -> &'static str {
        match self {
            Self::Unit => "nothing (`()`)",
            Self::Bool(_) => "true or false",
            Self::Int(_) => "a whole number",
            Self::Float(_) => "a number",
            Self::Text(_) => "text",
            Self::Tensor(_) => "a tensor",
            Self::Array(_) => "a list",
            Self::Map(_) => "a map",
        }
    }

    /// The value as a value of the script language.
    pub(crate) fn into_dynamic(self) -> Dynamic {
        match self {
            Self::Unit => Dynamic::UNIT,
            Self::Bool(value) => Dynamic::from_bool(value),
            Self::Int(value) => Dynamic::from_int(value),
            Self::Float(value) => Dynamic::from_float(value),
            Self::Text(value) => Dynamic::from(value),
            Self::Tensor(handle) => Dynamic::from(ScriptTensor(handle)),
            Self::Array(values) => Dynamic::from_array(
                values
                    .into_iter()
                    .map(Self::into_dynamic)
                    .collect::<Array>(),
            ),
            Self::Map(entries) => Dynamic::from_map(
                entries
                    .into_iter()
                    .map(|(name, value)| (name.into(), value.into_dynamic()))
                    .collect::<Map>(),
            ),
        }
    }

    /// A value of the script language as a value that crosses threads. Lists and maps
    /// nested deeper than `depth` are refused, as are values of other types, such as
    /// function pointers; the error names the type.
    pub(crate) fn from_dynamic(value: Dynamic, depth: usize) -> Result<Self, String> {
        let value = value.flatten();
        if value.is_unit() {
            return Ok(Self::Unit);
        }
        if let Ok(flag) = value.as_bool() {
            return Ok(Self::Bool(flag));
        }
        if let Ok(whole) = value.as_int() {
            return Ok(Self::Int(whole));
        }
        if let Ok(number) = value.as_float() {
            return Ok(Self::Float(number));
        }
        if value.is::<ScriptTensor>() {
            let type_name = value.type_name();
            return value
                .try_cast::<ScriptTensor>()
                .map(|tensor| Self::Tensor(tensor.0))
                .ok_or_else(|| type_name.to_owned());
        }
        if value.is_string() {
            return value.into_string().map(Self::Text).map_err(str::to_owned);
        }
        let nested = |depth: usize| {
            depth
                .checked_sub(1)
                .ok_or_else(|| "a list or map nested too deeply".to_owned())
        };
        if value.is_array() {
            let inner = nested(depth)?;
            let items = value.into_array().map_err(str::to_owned)?;
            return items
                .into_iter()
                .map(|item| Self::from_dynamic(item, inner))
                .collect::<Result<_, _>>()
                .map(Self::Array);
        }
        if value.is_map() {
            let inner = nested(depth)?;
            let type_name = value.type_name();
            let entries = value
                .try_cast::<Map>()
                .ok_or_else(|| type_name.to_owned())?;
            return entries
                .into_iter()
                .map(|(name, item)| Ok((name.to_string(), Self::from_dynamic(item, inner)?)))
                .collect::<Result<_, String>>()
                .map(Self::Map);
        }
        Err(value.type_name().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_survive_the_round_trip() {
        let value = Value::map([
            ("tensor", Value::Tensor(TensorHandle::from_raw(7))),
            (
                "list",
                Value::Array(vec![Value::Int(1), Value::Float(0.5), Value::Unit]),
            ),
            ("text", Value::Text("f32".to_owned())),
            ("flag", Value::Bool(true)),
        ]);
        let back = Value::from_dynamic(value.clone().into_dynamic(), 4).unwrap();
        assert_eq!(back, value);
    }

    #[test]
    fn deep_nesting_and_foreign_types_are_refused() {
        let nested = Value::Array(vec![Value::Array(vec![Value::Int(1)])]);
        assert!(Value::from_dynamic(nested.clone().into_dynamic(), 2).is_ok());
        assert!(Value::from_dynamic(nested.into_dynamic(), 1).is_err());
        let range = Dynamic::from(0_i64..3);
        assert!(Value::from_dynamic(range, 4).is_err());
    }
}
