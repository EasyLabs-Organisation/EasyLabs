//! Host functions that change the shape of tensors, fold them or normalize them.

use super::{Made, host_fn};
use crate::protocol::Request;
use crate::value::ScriptTensor;
use crate::worker::link::{Link, Stop, lengths, number, wrong_value};
use easylabs_api::Reduction;
use rhai::{Array, Dynamic, Engine, INT};
use std::rc::Rc;

pub(super) fn register(engine: &mut Engine, link: &Rc<Link>) {
    host_fn! { engine, link, "matmul", |a: ScriptTensor, b: ScriptTensor| -> Made {
        link.tensor(Request::Matmul(a.0, b.0))
    }}
    host_fn! { engine, link, "transpose", |x: ScriptTensor, first: INT, second: INT| -> Made {
        let first = link.axis(x.0, first, "transpose")?;
        let second = link.axis(x.0, second, "transpose")?;
        link.tensor(Request::Transpose(x.0, first, second))
    }}
    host_fn! { engine, link, "reshape", |x: ScriptTensor, shape: Array| -> Made {
        link.tensor(Request::Reshape(x.0, lengths(&shape, "reshape")?))
    }}
    host_fn! { engine, link, "slice", |x: ScriptTensor, axis: INT, start: INT, length: INT| -> Made {
        let axis = link.axis(x.0, axis, "slice")?;
        let start = position(start, "slice")?;
        let length = position(length, "slice")?;
        link.tensor(Request::Slice(x.0, axis, start, length))
    }}
    host_fn! { engine, link, "select", |x: ScriptTensor, axis: INT, indices: ScriptTensor| -> Made {
        let axis = link.axis(x.0, axis, "select")?;
        link.tensor(Request::Select(x.0, axis, indices.0))
    }}
    host_fn! { engine, link, "gather", |x: ScriptTensor, axis: INT, indices: ScriptTensor| -> Made {
        let axis = link.axis(x.0, axis, "gather")?;
        link.tensor(Request::Gather(x.0, axis, indices.0))
    }}
    reductions(engine, link);
    host_fn! { engine, link, "argmax", |x: ScriptTensor, axis: INT| -> Made {
        let axis = link.axis(x.0, axis, "argmax")?;
        link.tensor(Request::Argmax(x.0, axis))
    }}
    host_fn! { engine, link, "softmax", |x: ScriptTensor, axis: INT| -> Made {
        let axis = link.axis(x.0, axis, "softmax")?;
        link.tensor(Request::Softmax(x.0, axis))
    }}
    host_fn! { engine, link, "log_softmax", |x: ScriptTensor, axis: INT| -> Made {
        let axis = link.axis(x.0, axis, "log_softmax")?;
        link.tensor(Request::LogSoftmax(x.0, axis))
    }}
    host_fn! { engine, link, "norm", |x: ScriptTensor| -> Made {
        link.tensor(Request::Norm(x.0))
    }}
    host_fn! { engine, link, "detach", |x: ScriptTensor| -> Made {
        link.tensor(Request::Detach(x.0))
    }}
    host_fn! { engine, link, "layer_norm", |x: ScriptTensor, gain: ScriptTensor, bias: ScriptTensor, epsilon: Dynamic| -> Made {
        let epsilon = number(&epsilon, "layer_norm", "a number as epsilon")?;
        link.tensor(Request::LayerNorm(x.0, gain.0, bias.0, epsilon))
    }}
    host_fn! { engine, link, "rms_norm", |x: ScriptTensor, gain: ScriptTensor, epsilon: Dynamic| -> Made {
        let epsilon = number(&epsilon, "rms_norm", "a number as epsilon")?;
        link.tensor(Request::RmsNorm(x.0, gain.0, epsilon))
    }}
}

/// Registers a reduction over the whole tensor and along one axis.
macro_rules! reduction {
    ($engine:ident, $link:ident, $name:literal, $reduction:expr) => {
        host_fn! { $engine, $link, $name, |x: ScriptTensor| -> Made {
            $link.tensor(Request::Reduce($reduction, x.0, None))
        }}
        host_fn! { $engine, $link, $name, |x: ScriptTensor, axis: INT| -> Made {
            let axis = $link.axis(x.0, axis, $name)?;
            $link.tensor(Request::Reduce($reduction, x.0, Some(axis)))
        }}
    };
}

/// Registers the reductions. The largest value along an axis is `max_axis`, because
/// `max(a, b)` of two numbers is the larger one; `max` of a tensor and a number is
/// refused, see the comparisons.
fn reductions(engine: &mut Engine, link: &Rc<Link>) {
    reduction!(engine, link, "sum", Reduction::Sum);
    reduction!(engine, link, "mean", Reduction::Mean);
    host_fn! { engine, link, "max", |x: ScriptTensor| -> Made {
        link.tensor(Request::Reduce(Reduction::Max, x.0, None))
    }}
    host_fn! { engine, link, "max_axis", |x: ScriptTensor, axis: INT| -> Made {
        let axis = link.axis(x.0, axis, "max_axis")?;
        link.tensor(Request::Reduce(Reduction::Max, x.0, Some(axis)))
    }}
}

/// A position or length given as a whole number of at least 0.
fn position(value: INT, function: &str) -> Result<usize, Stop> {
    usize::try_from(value).map_err(|_| {
        wrong_value(
            function,
            "a whole number of at least 0",
            &Dynamic::from_int(value),
        )
    })
}
