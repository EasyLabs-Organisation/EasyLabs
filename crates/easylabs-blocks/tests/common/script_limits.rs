//! The script limits of the tests of this crate, in one place: the integration tests and
//! the unit tests of saving both read them from here.

use easylabs_script::{STACK_BYTES_PER_CALL_LEVEL, ScriptLimits};

/// The time one load may take in tests that are not about it: longer than any of them needs,
/// also on a busy machine.
pub const MAX_LOAD_MILLIS: u64 = 600_000;

/// Limits every test script fits in.
pub fn script_limits() -> ScriptLimits {
    ScriptLimits {
        max_source_bytes: 16_384,
        max_operations: 200_000,
        max_call_depth: 24,
        max_expression_depth: 64,
        max_string_bytes: 4_096,
        max_array_length: 1_000,
        max_map_entries: 256,
        max_variables: 256,
        max_functions: 64,
        max_tensor_values: 1_000_000,
        max_tensor_work: 100_000_000,
        max_state_values: 1_000_000,
        max_call_millis: Some(10_000),
        stack_bytes: 128 * STACK_BYTES_PER_CALL_LEVEL,
    }
}
