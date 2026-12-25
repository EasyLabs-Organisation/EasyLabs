//! The identity of a request, which a checkpoint has to match.
//!
//! It covers what decides the computation: the graph, the batch types, the uses of the
//! recipe blocks, the seed, and every block the graph and the recipe use as the registry
//! describes it, with its parameters and their defaults, its ports and the text of a
//! formula or a script. So a checkpoint continues only the code that wrote it, not merely
//! blocks of the same ids.

use crate::{
    checkpoint,
    session::{AdaptedModel, preference_identity, run_identity},
};
use easylabs_api::{
    BlockSpec, CompileRequest, EngineError, InputSource, ParamKind, PortTypes, Source,
};
use easylabs_ir::{LoraSpec, PreferenceSpec, fingerprint_json};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

/// The revision of the computations of the standard blocks. It is raised whenever one of
/// them computes differently, even only in the last bit or only for values out of range, so
/// that a checkpoint of the old computation is not continued with the new one. It is raised
/// by hand: a change of the code that does not raise it is not noticed.
pub const STANDARD_BLOCKS_REVISION: u32 = 4;

/// The identity of a request or of a model, as a checkpoint, an adapter file or a reference
/// has to match it, and as those of the same request or model written by earlier revisions
/// of the standard blocks carry it.
#[derive(Debug, Clone)]
pub(crate) struct RequestIdentity {
    /// The identity with the revision of this version.
    pub current: String,
    /// The identity with each earlier revision, from 1 on.
    pub earlier: Vec<(u32, String)>,
}

/// What decides how a block computes, as its description states it. Titles, summaries
/// and form hints are left out: they do not change a result.
fn block_identity(spec: &BlockSpec) -> Value {
    let params: Vec<Value> = spec
        .params
        .iter()
        .map(|param| {
            json!({
                "name": param.name,
                "kind": kind_name(param.kind),
                "default": param.default,
            })
        })
        .collect();
    let inputs: Vec<Value> = spec
        .inputs
        .iter()
        .map(|input| json!({ "name": input.name, "batch": input.source == InputSource::Batch }))
        .collect();
    let outputs: Vec<&str> = spec
        .outputs
        .iter()
        .map(|output| output.name.as_str())
        .collect();
    let source = match &spec.source {
        Source::Native => json!({ "native": null }),
        Source::Formula(text) => json!({ "formula": text }),
        Source::Script(text) => json!({ "script": text }),
    };
    json!({
        "kind": spec.kind.to_string(),
        "params": params,
        "inputs": inputs,
        "outputs": outputs,
        "source": source,
        "origin": spec.origin,
    })
}

/// The identity of `request` with every revision of the standard blocks; see
/// [`request_fingerprint`].
pub(crate) fn request_identity(
    request: &CompileRequest<'_>,
) -> Result<RequestIdentity, EngineError> {
    let earlier = (1..STANDARD_BLOCKS_REVISION)
        .map(|revision| Ok((revision, request_fingerprint(request, revision)?)))
        .collect::<Result<Vec<_>, EngineError>>()?;
    Ok(RequestIdentity {
        current: request_fingerprint(request, STANDARD_BLOCKS_REVISION)?,
        earlier,
    })
}

/// The identity of `request` with the standard blocks of `revision`. The device is left
/// out, so a run can move to another device. The number of steps is left out as well; the
/// checkpoint states it on its own, so that a run of another length is refused with a
/// sentence that says so.
fn request_fingerprint(request: &CompileRequest<'_>, revision: u32) -> Result<String, EngineError> {
    Ok(fingerprint_json(&request_description(request, revision)?))
}

/// The identity a checkpoint of the run `request` describes carries if the standard blocks of
/// `revision` computed it: of a plain run, without frozen tensors, an adapter or preference
/// pairs. `request` has the batch types of the run.
pub fn checkpoint_identity(
    request: &CompileRequest<'_>,
    revision: u32,
) -> Result<String, EngineError> {
    request_fingerprint(request, revision)
}

/// What the header of a checkpoint says about how it was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointOrigin {
    /// The training steps done when it was written.
    pub steps_done: u64,
    /// The revision of the standard blocks that wrote it, at most
    /// [`STANDARD_BLOCKS_REVISION`]. None if it cannot be told: a later revision wrote it, or
    /// it does not belong to a run of the request, plain ([`checkpoint_identity`]) or of the
    /// kind asked for.
    pub revision: Option<u32>,
}

/// What a run trained other than its whole model on its data in the plain way.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunKind<'a> {
    /// The adapter it trained alone.
    pub adapter: Option<&'a LoraSpec>,
    /// The preference pairs it trained on, with the identity of the model it started with:
    /// the one its reference file states ([`reference_start`](crate::reference_start)).
    pub preference: Option<(&'a PreferenceSpec, &'a str)>,
}

/// Reads from the free entries `entries` of the header of the checkpoint at `path` how it was
/// written, for a run as `request` describes it that trained as `kind` says.
///
/// The batch types of `request` are not looked at: the run had one of `batches`, which are
/// tried in their order, so the likely ones come first.
///
/// [`Session::load`](easylabs_api::Session::load) refuses a checkpoint of another revision or
/// of another request. Taking only its weights by their names does not, so whoever does that
/// asks here and decides. A header that is not that of a checkpoint, and one that states
/// another length of the run or more steps than that, is refused as a session refuses it.
pub fn checkpoint_origin(
    request: &CompileRequest<'_>,
    kind: &RunKind<'_>,
    batches: impl IntoIterator<Item = PortTypes>,
    path: &Path,
    entries: &BTreeMap<String, String>,
) -> Result<CheckpointOrigin, EngineError> {
    let stated = checkpoint::stated(entries).map_err(|error| error.at(path))?;
    stated
        .check_length(request.total_steps)
        .map_err(|error| error.at(path))?;
    let adapted = kind
        .adapter
        .map(|adapter| AdaptedModel::of(request, adapter))
        .transpose()?;
    let preference = kind
        .preference
        .map(|(spec, start)| preference_identity(spec, start))
        .transpose()?;
    let identity = |plain: &str| run_identity(plain, adapted.as_ref(), preference.clone());
    Ok(CheckpointOrigin {
        steps_done: stated.steps_done,
        revision: revision_of(request, &identity, batches, &stated.fingerprint)?,
    })
}

/// The revision of the standard blocks a checkpoint with the identity `identity` was written
/// with, if a session prepared for `request` with one of `batches` in place of its batch types
/// wrote it; none if it belongs to another request. `kind` turns the identity of a request
/// into that of the session.
fn revision_of(
    request: &CompileRequest<'_>,
    kind: &dyn Fn(&str) -> String,
    batches: impl IntoIterator<Item = PortTypes>,
    identity: &str,
) -> Result<Option<u32>, EngineError> {
    let mut description = request_description(request, STANDARD_BLOCKS_REVISION)?;
    for batch in batches {
        description["batch"] = as_json(&batch)?;
        for revision in (1..=STANDARD_BLOCKS_REVISION).rev() {
            description["standard_blocks"] = Value::from(revision);
            if kind(&fingerprint_json(&description)) == identity {
                return Ok(Some(revision));
            }
        }
    }
    Ok(None)
}

/// A part of a request as JSON.
fn as_json(value: &impl Serialize) -> Result<Value, EngineError> {
    serde_json::to_value(value).map_err(|error| EngineError::Backend {
        reason: format!("the request cannot be fingerprinted: {error}"),
    })
}

/// What [`request_fingerprint`] is the fingerprint of.
fn request_description(request: &CompileRequest<'_>, revision: u32) -> Result<Value, EngineError> {
    let graph = request
        .graph
        .fingerprint()
        .map_err(|error| EngineError::Plan(error.into()))?;
    let used = request.graph.nodes.iter().map(|node| &node.block).chain([
        &request.loss.id,
        &request.optimizer.id,
        &request.schedule.id,
    ]);
    let mut blocks = BTreeMap::new();
    for id in used {
        let identity = request
            .registry
            .get(id)
            .map_or(Value::Null, |block| block_identity(&block.spec));
        blocks.insert(id.to_string(), identity);
    }
    Ok(json!({
        "graph": graph,
        "batch": as_json(request.batch)?,
        "loss": as_json(request.loss)?,
        "optimizer": as_json(request.optimizer)?,
        "schedule": as_json(request.schedule)?,
        "seed": request.seed,
        "blocks": blocks,
        "standard_blocks": revision,
    }))
}

/// The identity of the model of `request` with every revision of the standard blocks; see
/// [`model_fingerprint`].
pub(crate) fn model_identity(request: &CompileRequest<'_>) -> Result<RequestIdentity, EngineError> {
    let earlier = (1..STANDARD_BLOCKS_REVISION)
        .map(|revision| Ok((revision, model_fingerprint(request, revision)?)))
        .collect::<Result<Vec<_>, EngineError>>()?;
    Ok(RequestIdentity {
        current: model_fingerprint(request, STANDARD_BLOCKS_REVISION)?,
        earlier,
    })
}

/// The identity of the model of `request` with the standard blocks of `revision`, without
/// its numbers: the graph, as [`Graph::fingerprint`](easylabs_ir::Graph::fingerprint) gives
/// it, and every block the graph uses as the registry describes it. Two models with the
/// same identity and the same numbers compute the same; an adapter and the reference of a
/// run on preference pairs are bound to it, so that the same numbers in another graph
/// (another activation, another number of heads, a formula with another text) are not
/// taken for the same model.
///
/// The recipe, the data and the seed are left out: they do not change what the model
/// computes.
fn model_fingerprint(request: &CompileRequest<'_>, revision: u32) -> Result<String, EngineError> {
    let graph = request
        .graph
        .fingerprint()
        .map_err(|error| EngineError::Plan(error.into()))?;
    let mut blocks = BTreeMap::new();
    for node in &request.graph.nodes {
        let identity = request
            .registry
            .get(&node.block)
            .map_or(Value::Null, |block| block_identity(&block.spec));
        blocks.insert(node.block.to_string(), identity);
    }
    Ok(fingerprint_json(&json!({
        "graph": graph,
        "blocks": blocks,
        "standard_blocks": revision,
    })))
}

/// The name of a kind of parameter value.
fn kind_name(kind: ParamKind) -> &'static str {
    match kind {
        ParamKind::Int => "int",
        ParamKind::Float => "float",
        ParamKind::Bool => "bool",
        ParamKind::Text => "text",
    }
}
