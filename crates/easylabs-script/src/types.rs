//! What blocks exchange with a script: tensor types, trainable tensors, settings, and the
//! checks of what a script returns.

use crate::error::{Fault, Report, ScriptError};
use crate::exact;
use crate::value::Value;
use crate::worker::{dtype_from_name, dtype_name};
use easylabs_api::{Init, ParamDecl, ParamGroup, Params, PortTypes, TensorHandle, Tensors};
use easylabs_ir::{Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

/// The error for a value a function of the script returned that does not fit.
pub(crate) fn wrong_result(function: &str, what: impl Into<String>, expected: &str) -> ScriptError {
    Fault::WrongResult.with(Report::new(
        format!("`{function}` returned {}", what.into()),
        format!("`{function}` has to return {expected}"),
    ))
}

/// The settings of a block as the script reads them with `setting(name)`.
pub(crate) fn settings(params: &Params) -> BTreeMap<String, Value> {
    params
        .iter()
        .map(|(name, value)| {
            let value = match value {
                ParamValue::Int(whole) => Value::Int(*whole),
                ParamValue::Float(number) => Value::Float(*number),
                ParamValue::Bool(flag) => Value::Bool(*flag),
                ParamValue::Text(text) => Value::Text(text.clone()),
            };
            (name.to_owned(), value)
        })
        .collect()
}

/// A tensor type as a map `#{ dtype: "f32", shape: [2, "batch"] }`.
pub(crate) fn type_value(tensor_type: &TensorType) -> Value {
    let shape = tensor_type
        .shape
        .iter()
        .map(|dim| match dim {
            Dim::Fixed(length) => Value::Int(i64::try_from(*length).unwrap_or(i64::MAX)),
            Dim::Symbol(name) => Value::Text(name.clone()),
        })
        .collect();
    Value::map([
        (
            "dtype",
            Value::Text(dtype_name(tensor_type.dtype).to_owned()),
        ),
        ("shape", Value::Array(shape)),
    ])
}

/// Types by port name as a map of type maps.
pub(crate) fn types_value(types: &PortTypes) -> Value {
    Value::Map(
        types
            .iter()
            .map(|(name, tensor_type)| (name.clone(), type_value(tensor_type)))
            .collect(),
    )
}

const TYPE_EXPECTED: &str = "a map from names to types such as `#{ out: #{ dtype: \"f32\", shape: [\"batch\", 4] } }`; \
     a type can be copied from an input, as in `#{ out: inputs.x }`";

/// The types `infer` returned.
pub(crate) fn types_from(value: Value, function: &str) -> Result<PortTypes, ScriptError> {
    let Value::Map(entries) = value else {
        return Err(wrong_result(function, value.describe(), TYPE_EXPECTED));
    };
    entries
        .into_iter()
        .map(|(name, entry)| {
            let tensor_type = type_from(&entry).ok_or_else(|| {
                wrong_result(
                    function,
                    format!("an unusable type for \"{name}\""),
                    TYPE_EXPECTED,
                )
            })?;
            Ok((name, tensor_type))
        })
        .collect()
}

fn type_from(value: &Value) -> Option<TensorType> {
    let Value::Map(fields) = value else {
        return None;
    };
    if fields.len() != 2 {
        return None;
    }
    let dtype = match fields.get("dtype")? {
        Value::Text(name) => dtype_from_name(name)?,
        _ => return None,
    };
    let Value::Array(lengths) = fields.get("shape")? else {
        return None;
    };
    let shape = lengths
        .iter()
        .map(|length| match length {
            Value::Int(whole) => usize::try_from(*whole).ok().map(Dim::Fixed),
            Value::Text(name) if !name.is_empty() => Some(Dim::Symbol(name.clone())),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(TensorType { dtype, shape })
}

const DECL_EXPECTED: &str = "a list of maps such as `#{ name: \"weight\", shape: [4, 4], init: \"uniform\", \
     bound: 0.5, group: \"weight\" }`; `init` is \"constant\" (with `value`), \"uniform\" (with \
     `bound`) or \"normal\" (with `deviation`); `group` is \"weight\", \"bias\", \"gain\" or \
     \"embedding\" and may be left out";

/// The trainable tensors `params` returned.
pub(crate) fn decls_from(value: Value) -> Result<Vec<ParamDecl>, ScriptError> {
    let Value::Array(items) = value else {
        return Err(wrong_result("params", value.describe(), DECL_EXPECTED));
    };
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            decl_from(item).map_err(|problem| match problem {
                Problem::Unusable(what) => wrong_result(
                    "params",
                    format!("an unusable entry {index}: {what}"),
                    DECL_EXPECTED,
                ),
                Problem::Inexact(what) => Fault::Inexact.with(Report::new(
                    format!("entry {index} of `params` holds a number that would change: {what}"),
                    "trainable tensors hold f32 values: numbers from about 1.2e-38 to 3.4e38 in \
                     size, rounded to 24 bits (about 7 digits), and whole numbers up to 16777216 \
                     exactly",
                )),
            })
        })
        .collect()
}

/// Why an entry of `params` cannot be used.
enum Problem {
    /// It is not a declaration of a tensor.
    Unusable(String),
    /// It holds a number that an `f32` cannot hold.
    Inexact(String),
}

impl From<String> for Problem {
    fn from(what: String) -> Self {
        Self::Unusable(what)
    }
}

impl From<&str> for Problem {
    fn from(what: &str) -> Self {
        Self::Unusable(what.to_owned())
    }
}

fn decl_from(value: &Value) -> Result<ParamDecl, Problem> {
    let Value::Map(fields) = value else {
        return Err(format!("it is {}", value.describe()).into());
    };
    let text = |key: &str| match fields.get(key) {
        Some(Value::Text(text)) => Ok(Some(text.as_str())),
        None => Ok(None),
        Some(other) => Err(format!("`{key}` is {}, text is needed", other.describe())),
    };
    let number = |key: &str| {
        let (given, single, became) = match fields.get(key) {
            Some(Value::Float(number)) => (
                format!("{number:?}"),
                exact::float_as_f32(*number),
                *number as f32,
            ),
            Some(Value::Int(whole)) => {
                (whole.to_string(), exact::int_as_f32(*whole), *whole as f32)
            }
            Some(other) => {
                return Err(Problem::Unusable(format!(
                    "`{key}` is {}, a number is needed",
                    other.describe()
                )));
            }
            None => return Err(Problem::Unusable(format!("`{key}` is missing"))),
        };
        single.ok_or_else(|| {
            Problem::Inexact(format!(
                "`{key}` is {given}, which an f32 cannot hold: it would become {became:?}"
            ))
        })
    };
    let name = text("name")?.ok_or("`name` is missing")?.to_owned();
    let Some(Value::Array(lengths)) = fields.get("shape") else {
        return Err("`shape` has to be a list of whole numbers".into());
    };
    let shape = lengths
        .iter()
        .map(|length| match length {
            Value::Int(whole) => usize::try_from(*whole).ok(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .ok_or("`shape` has to be a list of whole numbers of at least 0; a named length such as \"batch\" is not known here")?;
    let init = text("init")?.unwrap_or("constant");
    let extra = match init {
        "constant" => "value",
        "uniform" => "bound",
        "normal" => "deviation",
        other => return Err(format!("`init` is \"{other}\"").into()),
    };
    let known = ["name", "shape", "init", "group", extra];
    if let Some(unknown) = fields.keys().find(|key| !known.contains(&key.as_str())) {
        return Err(format!("the field `{unknown}` is not known").into());
    }
    let amount = number(extra)?;
    let init = match init {
        "uniform" => Init::Uniform { bound: amount },
        "normal" => Init::Normal { deviation: amount },
        _ => Init::Constant(amount),
    };
    let group = match text("group")?.unwrap_or("weight") {
        "weight" => ParamGroup::Weight,
        "bias" => ParamGroup::Bias,
        "gain" => ParamGroup::Gain,
        "embedding" => ParamGroup::Embedding,
        other => return Err(format!("`group` is \"{other}\"").into()),
    };
    Ok(ParamDecl {
        name,
        shape,
        init,
        group,
    })
}

/// Tensors by name as a map.
pub(crate) fn tensors_value(tensors: &Tensors) -> Value {
    Value::Map(
        tensors
            .iter()
            .map(|(name, tensor)| (name.to_owned(), Value::Tensor(tensor)))
            .collect(),
    )
}

/// The tensors `forward` returned.
pub(crate) fn tensors_from(value: Value, function: &str) -> Result<Tensors, ScriptError> {
    let expected = "a map from output names to tensors, such as `#{ out: y }`";
    let Value::Map(entries) = value else {
        return Err(wrong_result(function, value.describe(), expected));
    };
    entries
        .into_iter()
        .map(|(name, entry)| match entry {
            Value::Tensor(tensor) => Ok((name, tensor)),
            other => Err(wrong_result(
                function,
                format!("{} for \"{name}\"", other.describe()),
                expected,
            )),
        })
        .collect()
}

/// The tensor a function returned.
pub(crate) fn tensor_from(
    value: Value,
    function: &str,
    expected: &str,
) -> Result<TensorHandle, ScriptError> {
    match value {
        Value::Tensor(tensor) => Ok(tensor),
        other => Err(wrong_result(function, other.describe(), expected)),
    }
}

/// The list of tensors a function returned.
pub(crate) fn tensor_list_from(
    value: Value,
    function: &str,
    expected: &str,
) -> Result<Vec<TensorHandle>, ScriptError> {
    let Value::Array(items) = value else {
        return Err(wrong_result(function, value.describe(), expected));
    };
    items
        .into_iter()
        .map(|item| tensor_from(item, function, expected))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::DType;

    #[test]
    fn types_survive_the_round_trip() {
        let tensor_type = TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(4)],
        };
        let types = PortTypes::from([("x".to_owned(), tensor_type)]);
        assert_eq!(types_from(types_value(&types), "infer"), Ok(types));
        let error = types_from(Value::Int(1), "infer").unwrap_err();
        assert_eq!(error.code(), "EL-SCRIPT-009");
    }

    #[test]
    fn declarations_are_read_strictly() {
        let decl = Value::map([
            ("name", Value::Text("factor".to_owned())),
            ("shape", Value::Array(vec![Value::Int(3)])),
            ("init", Value::Text("uniform".to_owned())),
            ("bound", Value::Float(0.5)),
            ("group", Value::Text("gain".to_owned())),
        ]);
        let decls = decls_from(Value::Array(vec![decl])).unwrap();
        assert_eq!(decls[0].init, Init::Uniform { bound: 0.5 });
        assert_eq!(decls[0].group, ParamGroup::Gain);
        let unknown = Value::map([
            ("name", Value::Text("w".to_owned())),
            ("shape", Value::Array(Vec::new())),
            ("bonud", Value::Float(0.5)),
        ]);
        let error = decls_from(Value::Array(vec![unknown])).unwrap_err();
        assert!(error.report().what.contains("bonud"));
    }
}
