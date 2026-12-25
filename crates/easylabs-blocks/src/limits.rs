//! The bounds the blocks of a project are read and run under. They come from the caller;
//! the crate has no values of its own.

use easylabs_ir::{FormulaLimits, Limits};
use easylabs_script::ScriptLimits;

/// The bytes one step of the work of a comparison keeps at most: one position.
const STEP_BYTES: u64 = std::mem::size_of::<isize>() as u64;

/// The bounds for the blocks of a project.
///
/// [`BlockLimits::new`] takes them from the [`Limits`] of the project and the
/// [`ScriptLimits`] the caller chose; every field is public, so a caller can set them
/// one by one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockLimits {
    /// The most block descriptions the folder `blocks` may hold.
    pub max_blocks: usize,
    /// The largest size in bytes of a description or a source file.
    pub max_file_bytes: u64,
    /// The most bytes one load of a project reads, all descriptions and sources together.
    pub max_load_bytes: u64,
    /// The most work one comparison of two sources does, in steps of its search: one step
    /// for each position it keeps and each pair of lines it compares. Beyond it the
    /// comparison shows the changed part whole (see [`crate::SourceDiff::coarse`]).
    pub max_diff_work: u64,
    /// The longest id, parameter, port or file name in bytes.
    pub max_identifier_bytes: usize,
    /// The longest text for people (title, summary, version) in bytes.
    pub max_text_bytes: usize,
    /// The most parameters of one block.
    pub max_params: usize,
    /// The most inputs and the most outputs of one layer.
    pub max_ports: usize,
    /// The most steps the example of one block may ask its acceptance check to run (an
    /// optimizer or a schedule runs that many).
    pub max_check_steps: u64,
    /// The most values the tensors of the example of one block may hold together, every
    /// named length resolved by the sizes of the example.
    pub max_check_values: u64,
    /// The most work the acceptance checks of one load do together, in values read: every
    /// call of a block counts the values of the tensors it is given, at least 1.
    ///
    /// Before a block is compiled, [`BlockLimits::RUNS_PER_CHECK`] runs of its example are
    /// set aside for its check: that many times the steps of the example (at least 1) times
    /// the values of its tensors (at least 1). A block that needs more than is left is not
    /// checked and is rejected ([`crate::BlocksError::CheckBudget`]). While a check runs,
    /// its calls are counted, and one that needs more than was set aside for it, because it
    /// runs the block more often or because a layer declares many trainable values, takes
    /// it from what is left, or is rejected in the same way.
    pub max_load_check_work: u64,
    /// The longest one load of a project may take, in milliseconds. A script has a bound of
    /// its own for one call ([`ScriptLimits::max_call_millis`]), but a check makes thousands
    /// of calls and a project has many blocks. When the time is over, the load finishes the
    /// run it is in, and the blocks that are not checked by then are read, but rejected
    /// ([`crate::BlocksError::LoadTime`]).
    pub max_load_millis: u64,
    /// How large a formula may be.
    pub formula: FormulaLimits,
    /// What a script may do.
    pub script: ScriptLimits,
}

impl BlockLimits {
    /// How many runs of its example are set aside for the acceptance check of one block.
    ///
    /// How often a check runs a block is for `easylabs-api` to decide; it is not a promise of
    /// that crate. The check moves every value of a layer, a loss or a metric on its own, up
    /// to 256 of them. For a layer with 12 input values 1924 runs were measured, about 160
    /// for each value; for 256 values that comes to about 41 000. The check of a schedule
    /// asks about 9 300 times, however few steps its example has. The number is above all of
    /// these, so that a block that is written can still be loaded.
    pub const RUNS_PER_CHECK: u64 = 65_536;

    /// The bounds that follow from the limits of a project: the file limits for the folder
    /// and its files, the graph limits for names, texts, parameters and ports, and the
    /// formula limits; scripts run under `script`. One load takes at most `max_load_millis`,
    /// which no limit of a project says.
    ///
    /// Loading and comparing get the memory the profile gives the worker: a load reads at
    /// most that many bytes, and a comparison keeps at most that many bytes of positions,
    /// the size of one position for each step of its work.
    ///
    /// The acceptance check of one block runs at most as many steps as a training of the
    /// profile, on tensors that hold at most as many values as a script may make; all
    /// checks of one load together do at most the work that is set aside for one such check.
    pub fn new(limits: &Limits, script: ScriptLimits, max_load_millis: u64) -> Self {
        let memory = u64::from(limits.worker.memory_mib).saturating_mul(1 << 20);
        Self {
            max_blocks: limits.files.max_entries,
            max_file_bytes: limits.files.max_file_bytes,
            max_load_bytes: memory,
            max_diff_work: memory / STEP_BYTES,
            max_identifier_bytes: limits.graph.max_identifier_bytes,
            max_text_bytes: limits.graph.max_text_bytes,
            max_params: limits.graph.max_params_per_node,
            max_ports: limits
                .graph
                .max_inputs_per_node
                .max(limits.graph.max_outputs),
            max_check_steps: limits.training.max_steps,
            max_check_values: script.max_tensor_values,
            max_load_check_work: limits
                .training
                .max_steps
                .saturating_mul(script.max_tensor_values)
                .saturating_mul(Self::RUNS_PER_CHECK),
            max_load_millis,
            formula: limits.formula,
            script,
        }
    }
}
