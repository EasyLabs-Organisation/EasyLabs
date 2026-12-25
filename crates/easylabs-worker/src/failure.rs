//! Failures as the worker reports them, and the guard around every call into the engine.

use crate::codes;
use easylabs_api::EngineError;
use easylabs_core::{Failure, clean_text};
use easylabs_ir::{MAX_JSON_BYTES, NodeId};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The longest message the worker sends, so that a failure always fits one line.
const MAX_MESSAGE_BYTES: usize = MAX_JSON_BYTES / 4;

/// A failure with `code` and `message`, the message cleaned and bounded.
pub(crate) fn failure(code: &str, message: impl AsRef<str>) -> Failure {
    Failure::new(code, clean_text(message.as_ref(), true, MAX_MESSAGE_BYTES))
}

/// A failure of another crate, with its code.
pub(crate) fn coded(code: &str, error: &impl std::fmt::Display) -> Failure {
    failure(code, error.to_string())
}

/// The failure for an error of the engine: its most exact code, its message and the node it
/// names.
pub(crate) fn from_engine(error: &EngineError) -> Failure {
    let mut reported = failure(error.cause_code(), error.to_string());
    reported.node = node_of(error);
    reported
}

/// The node an error of the engine concerns, where it names one.
fn node_of(error: &EngineError) -> Option<NodeId> {
    match error {
        EngineError::Plan(plan) => plan.node().cloned(),
        EngineError::Block { place, .. } => place
            .strip_prefix("node \"")
            .and_then(|rest| rest.strip_suffix('"'))
            .map(NodeId::new),
        _ => None,
    }
}

/// Runs `call` and turns a panic into a failure: the engine is a library of many parts, and
/// none of them may take the worker down without a code.
pub(crate) fn guarded<T>(
    what: &str,
    call: impl FnOnce() -> Result<T, Failure>,
) -> Result<T, Failure> {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|payload| {
        let detail = payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        Err(failure(
            codes::PANIC,
            format!("the engine stopped with an internal error while {what}: {detail}"),
        ))
    })
}

/// Runs a call of the engine under [`guarded`], with its error as a failure.
pub(crate) fn engine_call<T>(
    what: &str,
    call: impl FnOnce() -> Result<T, EngineError>,
) -> Result<T, Failure> {
    guarded(what, || call().map_err(|error| from_engine(&error)))
}

/// `failure` with the paths inside the project folder `project` named relative to it: the
/// worker gets the folder as the file system resolved it, and a message never names that.
pub(crate) fn within(failure: Failure, project: &std::path::Path) -> Failure {
    Failure {
        message: easylabs_core::name_folder(&failure.message, project, "."),
        ..failure
    }
}

#[cfg(test)]
mod tests {
    use super::{engine_call, from_engine, guarded};
    use crate::codes;
    use easylabs_api::{BlockError, EngineError, PlanError};
    use easylabs_ir::{GraphError, NodeId};

    #[test]
    fn a_panic_becomes_a_failure_with_a_code() {
        let caught = guarded::<()>("testing", || panic!("boom"));
        let failure = caught.unwrap_err();
        assert_eq!(failure.code, codes::PANIC);
        assert!(failure.message.contains("boom"), "{}", failure.message);
        assert!(
            failure.message.contains("while testing"),
            "{}",
            failure.message
        );
    }

    #[test]
    fn an_error_of_the_structure_of_a_graph_names_its_node() {
        let node = NodeId::new("scale1");
        let error = GraphError::DanglingInput {
            node: node.clone(),
            input: "weights".to_owned(),
            target: "router".to_owned(),
        };
        let failure = from_engine(&EngineError::Plan(PlanError::Graph(error)));
        assert_eq!(failure.code, "EL-IR-109");
        assert_eq!(failure.node, Some(node));
        let cycle = GraphError::Cycle {
            nodes: vec![NodeId::new("a"), NodeId::new("b")],
        };
        let failure = from_engine(&EngineError::Plan(PlanError::Graph(cycle)));
        assert_eq!(failure.node, Some(NodeId::new("a")));
    }

    #[test]
    fn an_engine_error_keeps_its_code_and_names_its_node() {
        let error = EngineError::Block {
            place: "node \"hidden\"".to_owned(),
            source: BlockError::Invalid {
                reason: "x".to_owned(),
            },
        };
        let failure = from_engine(&error);
        assert_eq!(failure.code, "EL-API-403");
        assert_eq!(failure.node.unwrap().as_str(), "hidden");
        let failure = engine_call::<()>("stepping", || Err(error.clone())).unwrap_err();
        assert_eq!(failure.code, "EL-API-403");
    }

    #[test]
    fn a_checkpoint_is_refused_with_the_code_of_the_engine_where_it_has_one() {
        let refused = |cause| {
            from_engine(&EngineError::Checkpoint {
                path: "runs/r1/checkpoints/step2.safetensors".to_owned(),
                reason: "cannot be used".to_owned(),
                cause,
            })
        };
        assert_eq!(refused(Some("EL-ENGINE-029")).code, "EL-ENGINE-029");
        assert_eq!(refused(None).code, "EL-API-405");
    }
}
