//! Host functions that tell the script where it runs, and keep state from step to step.

use super::host_fn;
use crate::error::Fault;
use crate::protocol::{Halt, Reply, Request};
use crate::value::ScriptTensor;
use crate::worker::link::{Link, Stop, stop, unexpected_reply, wrong_value};
use easylabs_api::ParamGroup;
use rhai::{Array, Dynamic, Engine, INT, ImmutableString, Map};
use std::rc::Rc;

pub(super) fn register(engine: &mut Engine, link: &Rc<Link>) {
    host_fn! { engine, link, "state", |key: ImmutableString| -> Result<Dynamic, Stop> {
        read_state(&link, own_key(&link, &key)?)
    }}
    host_fn! { engine, link, "state", |name: ImmutableString, key: ImmutableString| -> Result<Dynamic, Stop> {
        read_state(&link, tensor_key(&link, &name, &key)?)
    }}
    host_fn! { engine, link, "set_state", |key: ImmutableString, value: ScriptTensor| -> Result<(), Stop> {
        write_state(&link, own_key(&link, &key)?, value)
    }}
    host_fn! { engine, link, "set_state", |name: ImmutableString, key: ImmutableString, value: ScriptTensor| -> Result<(), Stop> {
        write_state(&link, tensor_key(&link, &name, &key)?, value)
    }}
    host_fn! { engine, link, "setting", |name: ImmutableString| -> Result<Dynamic, Stop> {
        link.setting(&name)
    }}
    host_fn! { engine, link, "step_number", | | -> Result<INT, Stop> {
        let step = link.context().step.ok_or_else(|| not_here("step_number", "an optimizer"))?;
        INT::try_from(step).map_err(|_| {
            stop(Halt::new(
                Fault::Inexact,
                format!(
                    "the step number is {step}, more than the largest whole number of the \
                     script language, 9223372036854775807"
                ),
                "no run has that many steps; the step number comes from the caller of the \
                 script, which has to stay below 2^63",
            ))
        })
    }}
    host_fn! { engine, link, "param_name", | | -> Result<String, Stop> {
        match link.context().param {
            Some((name, _)) => Ok(name),
            None => Err(not_here("param_name", "the `step` of an optimizer")),
        }
    }}
    host_fn! { engine, link, "param_group", | | -> Result<String, Stop> {
        match link.context().param {
            Some((_, group)) => Ok(group_name(group).to_owned()),
            None => Err(not_here("param_group", "the `step` of an optimizer")),
        }
    }}
    host_fn! { engine, link, "training", | | -> Result<bool, Stop> {
        link.context().training.ok_or_else(|| not_here("training", "the `forward` of a layer"))
    }}
    host_fn! { engine, link, "reevaluate", |values: Array| -> Result<Map, Stop> {
        reevaluate(&link, &values)
    }}
}

/// The name of a group of trainable tensors in scripts.
pub(crate) fn group_name(group: ParamGroup) -> &'static str {
    match group {
        ParamGroup::Weight => "weight",
        ParamGroup::Bias => "bias",
        ParamGroup::Gain => "gain",
        ParamGroup::Embedding => "embedding",
    }
}

/// The halt for a function called where its value does not exist.
fn not_here(function: &str, place: &str) -> Stop {
    stop(Halt::new(
        Fault::NotAvailable,
        format!("`{function}()` is available only in {place}"),
        "move the call into that function, or pass the value on as an input",
    ))
}

/// The key under which `key` is kept. Inside the `step` of an optimizer the state belongs
/// to the tensor being changed, so every tensor has its own.
fn own_key(link: &Link, key: &str) -> Result<String, Stop> {
    check_key(link, key)?;
    Ok(match link.context().param {
        Some((name, _)) => format!("{name}/{key}"),
        None => key.to_owned(),
    })
}

/// The key under which `key` is kept for the tensor called `name`.
fn tensor_key(link: &Link, name: &str, key: &str) -> Result<String, Stop> {
    check_key(link, key)?;
    if name.is_empty() {
        return Err(stop(Halt::new(
            Fault::WrongArguments,
            "the name of the tensor is empty",
            "pass the `name` of an entry of `params`",
        )));
    }
    Ok(format!("{name}/{key}"))
}

/// A key is a name: no `/`, so that the key of one tensor never equals that of another.
fn check_key(link: &Link, key: &str) -> Result<(), Stop> {
    easylabs_ir::check_identifier(key, link.limits().max_string_bytes).map_err(|fault| {
        stop(Halt::new(
            Fault::WrongArguments,
            format!("\"{key}\" cannot be a state key: {fault}"),
            "use a short name of letters, digits and `_`, such as \"velocity\"",
        ))
    })
}

fn read_state(link: &Link, key: String) -> Result<Dynamic, Stop> {
    match link.ask(Request::State(key))? {
        Reply::MaybeTensor(Some(tensor)) => Ok(Dynamic::from(ScriptTensor(tensor))),
        Reply::MaybeTensor(None) => Ok(Dynamic::UNIT),
        other => Err(unexpected_reply(&other)),
    }
}

fn write_state(link: &Link, key: String, value: ScriptTensor) -> Result<(), Stop> {
    match link.ask(Request::SetState(key, value.0))? {
        Reply::Unit => Ok(()),
        other => Err(unexpected_reply(&other)),
    }
}

/// The loss and its gradients at `values`, one tensor per trainable tensor, as the map
/// `#{ loss, gradients }`.
fn reevaluate(link: &Link, values: &Array) -> Result<Map, Stop> {
    if !link.context().reevaluate {
        return Err(not_here("reevaluate", "`step_all` of an optimizer"));
    }
    let tensors = values
        .iter()
        .map(|value| {
            value
                .clone()
                .try_cast::<ScriptTensor>()
                .map(|tensor| tensor.0)
                .ok_or_else(|| wrong_value("reevaluate", "a list of tensors", value))
        })
        .collect::<Result<Vec<_>, _>>()?;
    match link.ask(Request::Reevaluate(tensors))? {
        Reply::Evaluation(loss, gradients) => {
            let gradients: Array = gradients
                .into_iter()
                .map(|gradient| Dynamic::from(ScriptTensor(gradient)))
                .collect();
            let mut map = Map::new();
            map.insert("loss".into(), Dynamic::from(ScriptTensor(loss)));
            map.insert("gradients".into(), Dynamic::from_array(gradients));
            Ok(map)
        }
        other => Err(unexpected_reply(&other)),
    }
}
