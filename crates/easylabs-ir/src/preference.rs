//! Training on preference pairs with Direct Preference Optimization (DPO).
//!
//! A preference pair is a prompt `x` with a chosen answer `y+` and a rejected answer `y-`.
//! The model learns to give the chosen answer more of its belief than the rejected one,
//! measured against a frozen copy of itself as it was when the run started, the reference:
//!
//! `loss = -log sigmoid(beta * ((log p(y+|x) - log p_ref(y+|x)) - (log p(y-|x) - log p_ref(y-|x))))`
//!
//! averaged over the pairs, where `log p(y|x)` is the sum of the log-probabilities of the
//! tokens of the answer, given the prompt and the answer before them.

use crate::{FileKind, FormatError, checks::Checker};
use serde::{Deserialize, Serialize};

/// Training on preference pairs, as a recipe asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreferenceSpec {
    /// How far the model may move away from the reference to follow the preferences, `beta`,
    /// a finite number above 0. A small `beta` (such as 0.1) lets it move far; a large one
    /// keeps it close.
    pub beta: f64,
}

impl PreferenceSpec {
    /// Checks what can be checked without the model: `beta` has to be a finite number above
    /// 0. Whether it is one a 32-bit number can hold is known to the engine.
    pub fn check(&self, file: FileKind, field: &str) -> Result<(), FormatError> {
        if self.beta.is_finite() && self.beta > 0.0 {
            Ok(())
        } else {
            Err(Checker::new(file).invalid(
                &format!("{field}.beta"),
                format!("it is {}, a finite number above 0 is needed", self.beta),
            ))
        }
    }
}
