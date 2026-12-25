//! Derivatives: taking a value out of the recording, starting points, and gradients.

use crate::tensor::{Stored, Value};
use easylabs_api::{OpsError, element_count};
use std::collections::HashMap;

/// The error for a derivative that is asked for while nothing is recorded.
pub(super) fn not_recording(operation: &'static str) -> OpsError {
    OpsError::Unsupported {
        operation,
        reason: "derivatives are not recorded while an optimizer or an evaluation runs".to_owned(),
    }
}

/// Which results of the current step can still be recorded on.
///
/// Burn walks a recording back once: a derivation uses up the recording of every result
/// it passes, and a later derivation through one of them ends inside the library. So each
/// result made while derivatives are recorded is noted with the number of derivations
/// before it, and once a further derivation has run, it is refused for every operation
/// that records, with an error that says why. This refuses a little more than Burn
/// would: also a result whose recording the derivation did not pass. Its values can still
/// be read and taken out of the recording, and a starting point from `watch` is never
/// used up.
#[derive(Debug, Default)]
pub(super) struct Recordings {
    /// How many derivations have walked a recording back so far.
    derivations: u64,
    /// For each noted result of the current step: the derivations before it was made.
    made_after: HashMap<u64, u64>,
}

impl Recordings {
    /// Notes the result behind the handle `raw`, if it carries a recording to walk back.
    pub(super) fn note(&mut self, raw: u64, tensor: &Stored) {
        if !tensor.watched && recorded(tensor) {
            self.made_after.insert(raw, self.derivations);
        }
    }

    /// Refuses the result behind the handle `raw` if a derivation used its recording up.
    pub(super) fn check(&self, operation: &'static str, raw: u64) -> Result<(), OpsError> {
        match self.made_after.get(&raw) {
            Some(made_after) if *made_after < self.derivations => Err(OpsError::Unsupported {
                operation,
                reason: "a derivation has used up the recording this tensor was computed \
                         with; compute it again from watched tensors, or ask for every \
                         gradient of one result in a single derivation"
                    .to_owned(),
            }),
            _ => Ok(()),
        }
    }

    /// Counts a derivation of `of`, if it walks a recording back.
    pub(super) fn derive(&mut self, of: &Stored) {
        if recorded(of) {
            self.derivations = self.derivations.saturating_add(1);
        }
    }

    /// Forgets the results of an ended step.
    pub(super) fn clear(&mut self) {
        self.made_after.clear();
    }
}

/// Whether `tensor` takes part in a recording of derivatives.
fn recorded(tensor: &Stored) -> bool {
    matches!(&tensor.value, Value::Float(values) if values.is_tracked())
}

/// Whether derivatives can flow back through `tensor`: it comes from `watch`, or from a
/// tensor that does.
pub(super) fn derivable(tensor: &Stored) -> bool {
    tensor.watched || recorded(tensor)
}

/// The same values as a constant.
pub(super) fn detach(input: &Stored) -> Stored {
    let value = match &input.value {
        Value::Float(tensor) => Value::Float(tensor.clone().inner()),
        other => other.clone(),
    };
    Stored {
        shape: input.shape.clone(),
        value,
        known: input.known.clone(),
        watched: false,
    }
}

/// The same values as a starting point for derivatives.
pub(super) fn watch(input: &Stored) -> Result<Stored, OpsError> {
    let tensor = input.as_float("watch")?.clone();
    Ok(Stored {
        watched: true,
        ..Stored::float(
            input.shape.clone(),
            tensor.inner().autodiff().require_grad(),
        )
    })
}

/// Requires a derivation of `of` with respect to each of `variables` to be one that can
/// run: `of` a single floating point number, every variable a floating point tensor from
/// `watch`. Nothing is walked back, so a refusal here leaves the recording as it was.
pub(super) fn ready(of: &Stored, variables: &[Stored]) -> Result<(), OpsError> {
    const OPERATION: &str = "gradients";
    of.as_float(OPERATION)?;
    if element_count(&of.shape) != Some(1) {
        return Err(OpsError::Shape {
            operation: OPERATION,
            reason: format!(
                "the tensor to derive has shape {:?}, a tensor with a single element is needed",
                of.shape
            ),
        });
    }
    if let Some(position) = variables.iter().position(|variable| !variable.watched) {
        return Err(OpsError::Argument {
            operation: OPERATION,
            reason: format!(
                "tensor {position} of the tensors to derive by does not come from watch"
            ),
        });
    }
    for variable in variables {
        variable.as_float(OPERATION)?;
    }
    Ok(())
}

/// The gradients of `of` with respect to each of `variables`, as constants.
pub(super) fn gradients(of: &Stored, variables: &[Stored]) -> Result<Vec<Stored>, OpsError> {
    const OPERATION: &str = "gradients";
    ready(of, variables)?;
    let result = of.as_float(OPERATION)?;
    // A result that depends on no starting point has no recording to walk back.
    let recorded = result.is_tracked().then(|| result.backward());
    variables
        .iter()
        .map(|variable| {
            let tensor = variable.as_float(OPERATION)?;
            let gradient = recorded
                .as_ref()
                .and_then(|recorded| tensor.grad(recorded))
                .unwrap_or_else(|| tensor.zeros_like());
            Ok(Stored::float(variable.shape.clone(), gradient.inner()))
        })
        .collect()
}
