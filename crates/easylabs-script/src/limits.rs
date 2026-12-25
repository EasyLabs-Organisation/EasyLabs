//! The limits a script runs under. The caller fills them, usually from the safety profile
//! of the project; this crate has no built-in values.

use crate::error::{Fault, Report, ScriptError};
use serde::{Deserialize, Serialize};

/// The stack a call level of the script language may need, in bytes.
///
/// Rhai recurses on the native stack. Its own defaults for an unoptimized build allow 8
/// call levels on a 1 MiB stack, that is 128 KiB per level; a script whose limits allow
/// more levels than its stack can hold would end the whole program instead of failing
/// with an error. [`ScriptLimits::check`] therefore refuses a stack smaller than this
/// per allowed level (plus one level for the call from the host).
pub const STACK_BYTES_PER_CALL_LEVEL: usize = 128 * 1024;

/// How much one script may do. Every count applies to one call into the script: loading
/// it, or one call of a block method, however many functions of the script that call runs
/// (an optimizer with only `step` runs it once per trainable tensor within one call of
/// `step_all`, and all of them share the limits). `max_source_bytes` and
/// `max_state_values` are the exceptions. Loading includes compiling the source: its time
/// counts, and nothing the script computes is worked out before the limits hold.
///
/// No field has a default: the caller decides. A value of 0 is refused, because the script
/// language reads 0 as "no limit".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptLimits {
    /// The largest length of the source text in bytes.
    pub max_source_bytes: usize,
    /// The largest number of operations of the script language in one call. An endless
    /// loop ends here.
    pub max_operations: u64,
    /// The deepest nesting of function calls. An endless recursion ends here.
    pub max_call_depth: usize,
    /// The deepest nesting of expressions and statements, at the top level and in
    /// functions.
    pub max_expression_depth: usize,
    /// The longest text in bytes.
    pub max_string_bytes: usize,
    /// The most elements of a list, counted with the elements of nested lists.
    pub max_array_length: usize,
    /// The most entries of a map.
    pub max_map_entries: usize,
    /// The most variables alive at the same time.
    pub max_variables: usize,
    /// The most functions a script may define.
    pub max_functions: usize,
    /// The most tensor values the script may create in one call, summed over every tensor
    /// an operation returns and every intermediate result of a composite operation such
    /// as `norm` or `layer_norm`, and over every copy of a state the script writes or
    /// reads back (a state written twice in one call counts twice). Each operation is
    /// checked against it before it runs, from the shapes of its inputs, so an operation
    /// that does not fit makes nothing. A count beyond `u64` never fits, not even the
    /// limit `u64::MAX`. Reading back a state, also one the caller put there, is counted
    /// from its size before the copy is made, if `Ops::state_shape` tells the size without
    /// a copy (as the reference operations do). Tensor operations that cannot tell it
    /// refuse that question; the state is then read once and counted after the copy, so a
    /// copy that does not fit is refused only once it is made, and stays outside the count.
    /// This bounds the tensors a script can claim on the device; it does not bound the
    /// scratch memory inside one operation. Its work is bounded by `max_tensor_work`.
    ///
    /// The trainable tensors a layer declares in `params` may hold this many values
    /// together, counted on their own: the layer does not make them, but whoever uses it
    /// fills them as declared.
    pub max_tensor_values: u64,
    /// The most work the tensor operations of one call may do, summed over the operations.
    /// The work of an operation counts, for every step it takes and every tensor the step
    /// reads or makes, the product of its lengths with every length of 0 counted as 1, and
    /// for a matrix product the multiplications, again with every 0 counted as 1. The steps
    /// of a composite operation are those `Ops` composes it from, with their actual shapes,
    /// broadcasting included; reading the values of an input to check its sums, and copying
    /// a state, written or read back, are steps too. A second look at the loss
    /// (`reevaluate`) counts as reading each tensor it is given and making the loss and
    /// each gradient; the work the host does to evaluate the loss is its own and is not
    /// counted. It is checked before the operation
    /// runs, from the shapes of its inputs, so an operation on tensors with no values but
    /// huge lengths, which makes no values but may still walk over its lengths, is bounded
    /// as well. A count beyond `u64` never fits, not even the limit `u64::MAX`.
    pub max_tensor_work: u64,
    /// The most tensor values the states a script keeps may hold together, from call to
    /// call: each state counts with its values plus one, so the number of states is bounded
    /// too. States the caller put there are not counted. A call that would go beyond it
    /// fails and keeps nothing. Each write is checked against a running sum, in a number of
    /// steps that grows with the logarithm of the number of states.
    pub max_state_values: u64,
    /// The longest time one call may take in milliseconds, or `None` for no time limit.
    ///
    /// The operation count bounds the work but not the time, because a single operation
    /// on a large list can be slow. A tensor operation cannot be stopped while it runs: no
    /// operation starts once the time is up, no state is kept after it either, and a call
    /// that ends after it gives no result but the error for the time limit. The states of a
    /// call are kept one after the other once it ends; if the time runs out (or the tensor
    /// operations refuse) after the first one is kept, the ones kept cannot be taken back,
    /// so the call ends with `EL-SCRIPT-026` and the script refuses every further call. A
    /// time limit makes a run depend on the speed of the machine, so a run that has to
    /// repeat exactly may leave it out.
    pub max_call_millis: Option<u64>,
    /// The size of the stack of the thread that runs the script, in bytes. It has to hold
    /// [`STACK_BYTES_PER_CALL_LEVEL`] for every allowed call level and one more.
    pub stack_bytes: usize,
}

impl ScriptLimits {
    /// Refuses limits the script host cannot enforce.
    ///
    /// # Errors
    ///
    /// [`ScriptError::InvalidLimits`] for a limit of 0 and for a stack too small for the
    /// call depth.
    pub fn check(&self) -> Result<(), ScriptError> {
        let counts = [
            ("max_source_bytes", self.max_source_bytes as u64),
            ("max_operations", self.max_operations),
            ("max_call_depth", self.max_call_depth as u64),
            ("max_expression_depth", self.max_expression_depth as u64),
            ("max_string_bytes", self.max_string_bytes as u64),
            ("max_array_length", self.max_array_length as u64),
            ("max_map_entries", self.max_map_entries as u64),
            ("max_variables", self.max_variables as u64),
            ("max_functions", self.max_functions as u64),
            ("max_tensor_values", self.max_tensor_values),
            ("max_tensor_work", self.max_tensor_work),
            ("max_state_values", self.max_state_values),
            ("max_call_millis", self.max_call_millis.unwrap_or(1)),
        ];
        if let Some((name, _)) = counts.iter().find(|(_, value)| *value == 0) {
            return Err(invalid(format!("the limit `{name}` is 0")));
        }
        let needed = self
            .max_call_depth
            .checked_add(1)
            .and_then(|levels| levels.checked_mul(STACK_BYTES_PER_CALL_LEVEL));
        match needed {
            Some(needed) if self.stack_bytes >= needed => Ok(()),
            Some(needed) => Err(invalid(format!(
                "the stack of {} bytes cannot hold {} call levels; at least {needed} bytes are needed",
                self.stack_bytes, self.max_call_depth
            ))),
            None => Err(invalid(format!(
                "{} call levels need more stack than this machine can address",
                self.max_call_depth
            ))),
        }
    }
}

fn invalid(what: String) -> ScriptError {
    Fault::InvalidLimits.with(Report::new(
        what,
        "every limit has to be at least 1, and the stack has to grow with the call depth; \
         the limits come from the safety profile of the project",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> ScriptLimits {
        ScriptLimits {
            max_source_bytes: 1,
            max_operations: 1,
            max_call_depth: 2,
            max_expression_depth: 1,
            max_string_bytes: 1,
            max_array_length: 1,
            max_map_entries: 1,
            max_variables: 1,
            max_functions: 1,
            max_tensor_values: 1,
            max_tensor_work: 1,
            max_state_values: 1,
            max_call_millis: None,
            stack_bytes: 3 * STACK_BYTES_PER_CALL_LEVEL,
        }
    }

    #[test]
    fn the_smallest_usable_limits_pass() {
        assert_eq!(limits().check(), Ok(()));
    }

    #[test]
    fn zero_and_a_small_stack_are_refused() {
        let zero = ScriptLimits {
            max_operations: 0,
            ..limits()
        };
        let error = zero.check().unwrap_err();
        assert_eq!(error.code(), "EL-SCRIPT-019");
        assert!(error.report().what.contains("max_operations"));
        let no_time = ScriptLimits {
            max_call_millis: Some(0),
            ..limits()
        };
        assert_eq!(no_time.check().unwrap_err().code(), "EL-SCRIPT-019");
        let small = ScriptLimits {
            stack_bytes: 3 * STACK_BYTES_PER_CALL_LEVEL - 1,
            ..limits()
        };
        assert_eq!(small.check().unwrap_err().code(), "EL-SCRIPT-019");
        let huge = ScriptLimits {
            max_call_depth: usize::MAX,
            ..limits()
        };
        assert_eq!(huge.check().unwrap_err().code(), "EL-SCRIPT-019");
    }
}
