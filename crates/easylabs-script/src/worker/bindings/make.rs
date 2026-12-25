//! Host functions that make tensors and read what a tensor is.

use super::{Made, host_fn};
use crate::error::Fault;
use crate::protocol::{Halt, Reply, Request};
use crate::value::ScriptTensor;
use crate::worker::link::{Link, Stop, lengths, number, stop, unexpected_reply, wrong_value};
use easylabs_api::Distribution;
use easylabs_ir::DType;
use rhai::{Array, Dynamic, Engine, FLOAT, INT};
use std::rc::Rc;

pub(super) fn register(engine: &mut Engine, link: &Rc<Link>) {
    host_fn! { engine, link, "tensor", |values: Array| -> Made {
        let values = floats(&values, "tensor")?;
        link.tensor(Request::TensorF32(vec![values.len()], values))
    }}
    host_fn! { engine, link, "tensor", |shape: Array, values: Array| -> Made {
        link.tensor(Request::TensorF32(lengths(&shape, "tensor")?, floats(&values, "tensor")?))
    }}
    host_fn! { engine, link, "tensor_int", |values: Array| -> Made {
        let values = wholes(&values, "tensor_int")?;
        link.tensor(Request::TensorI64(vec![values.len()], values))
    }}
    host_fn! { engine, link, "tensor_int", |shape: Array, values: Array| -> Made {
        let shape = lengths(&shape, "tensor_int")?;
        link.tensor(Request::TensorI64(shape, wholes(&values, "tensor_int")?))
    }}
    host_fn! { engine, link, "scalar", |value: Dynamic| -> Made {
        link.tensor(Request::Scalar(number(&value, "scalar", "a number")?))
    }}
    host_fn! { engine, link, "full", |shape: Array, value: Dynamic| -> Made {
        let shape = lengths(&shape, "full")?;
        let value = number(&value, "full", "a number as its second value")?;
        link.tensor(Request::Full(shape, value))
    }}
    host_fn! { engine, link, "zeros", |shape: Array| -> Made {
        link.tensor(Request::Full(lengths(&shape, "zeros")?, 0.0))
    }}
    host_fn! { engine, link, "ones", |shape: Array| -> Made {
        link.tensor(Request::Full(lengths(&shape, "ones")?, 1.0))
    }}
    host_fn! { engine, link, "zeros_like", |x: ScriptTensor| -> Made {
        link.tensor(Request::Full(link.shape(x.0)?, 0.0))
    }}
    host_fn! { engine, link, "ones_like", |x: ScriptTensor| -> Made {
        link.tensor(Request::Full(link.shape(x.0)?, 1.0))
    }}
    host_fn! { engine, link, "random_uniform", |shape: Array, low: Dynamic, high: Dynamic| -> Made {
        let low = number(&low, "random_uniform", "a number as the low end")? as f32;
        let high = number(&high, "random_uniform", "a number as the high end")? as f32;
        let shape = lengths(&shape, "random_uniform")?;
        link.tensor(Request::Random(Distribution::Uniform { low, high }, shape))
    }}
    host_fn! { engine, link, "random_normal", |shape: Array, mean: Dynamic, deviation: Dynamic| -> Made {
        let mean = number(&mean, "random_normal", "a number as the mean")? as f32;
        let deviation = number(&deviation, "random_normal", "a number as the deviation")? as f32;
        let shape = lengths(&shape, "random_normal")?;
        link.tensor(Request::Random(Distribution::Normal { mean, deviation }, shape))
    }}
    host_fn! { engine, link, "shape", |x: ScriptTensor| -> Result<Array, Stop> {
        link.shape(x.0)?
            .into_iter()
            .map(|length| whole(length, "shape").map(Dynamic::from_int))
            .collect()
    }}
    host_fn! { engine, link, "rank", |x: ScriptTensor| -> Result<INT, Stop> {
        whole(link.shape(x.0)?.len(), "rank")
    }}
    host_fn! { engine, link, "dtype", |x: ScriptTensor| -> Result<String, Stop> {
        match link.ask(Request::DType(x.0))? {
            Reply::DType(dtype) => Ok(dtype_name(dtype).to_owned()),
            other => Err(unexpected_reply(&other)),
        }
    }}
    host_fn! { engine, link, "item", |x: ScriptTensor| -> Result<FLOAT, Stop> {
        match link.ask(Request::Item(x.0))? {
            Reply::Number(value) => Ok(value),
            other => Err(unexpected_reply(&other)),
        }
    }}
}

/// The name of an element type in scripts.
pub(crate) fn dtype_name(dtype: DType) -> &'static str {
    match dtype {
        DType::F32 => "f32",
        DType::I64 => "i64",
        DType::Bool => "bool",
    }
}

/// The element type a script names.
pub(crate) fn dtype_from_name(name: &str) -> Option<DType> {
    match name {
        "f32" => Some(DType::F32),
        "i64" => Some(DType::I64),
        "bool" => Some(DType::Bool),
        _ => None,
    }
}

fn floats(values: &Array, function: &str) -> Result<Vec<f64>, Stop> {
    values
        .iter()
        .map(|value| number(value, function, "a list of numbers"))
        .collect()
}

fn wholes(values: &Array, function: &str) -> Result<Vec<i64>, Stop> {
    values
        .iter()
        .map(|value| {
            value
                .as_int()
                .map_err(|_| wrong_value(function, "a list of whole numbers", value))
        })
        .collect()
}

/// A length as a whole number of the script language, which ends at 2^63 - 1.
fn whole(length: usize, function: &str) -> Result<INT, Stop> {
    INT::try_from(length).map_err(|_| {
        stop(Halt::new(
            Fault::Inexact,
            format!(
                "`{function}` found the length {length}, more than the largest whole number of \
                 the script language"
            ),
            "this is a fault of the tensor operations, not of the script",
        ))
    })
}
