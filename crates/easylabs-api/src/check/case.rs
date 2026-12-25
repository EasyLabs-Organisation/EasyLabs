//! The example use of a block that the acceptance check runs.

use easylabs_ir::{ParamValue, TensorType};
use std::collections::BTreeMap;

/// One tensor of an example: its type and the range its probe values are drawn from.
#[derive(Debug, Clone, PartialEq)]
pub struct ExampleInput {
    /// The type of the tensor. Named lengths get their value from [`CheckCase::sizes`].
    pub tensor_type: TensorType,
    /// The smallest probe value.
    pub low: f32,
    /// The bound above every probe value. Whole-number tensors, such as token ids, get
    /// whole numbers from `low` up to, but not including, `high`; the check also runs the
    /// first and the last of them.
    pub high: f32,
}

/// An example use of a block: enough to build it and to call it with probe tensors.
///
/// Which entries a block needs depends on its kind:
///
/// | Kind | `inputs` | Other fields |
/// |---|---|---|
/// | layer | one entry per input of the block | |
/// | loss, metric | [`PREDICTION`](crate::PREDICTION) and [`TARGET`](crate::TARGET) | |
/// | optimizer | [`PARAMETER`](crate::PARAMETER) | `steps`, `learning_rate` |
/// | schedule | none | `steps` |
/// | sampler | [`LOGITS`](crate::LOGITS) | |
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CheckCase {
    /// The parameter values the block is built with; defaults apply to the rest.
    pub params: BTreeMap<String, ParamValue>,
    /// The tensors the block is called with, by name.
    pub inputs: BTreeMap<String, ExampleInput>,
    /// The value of every named length the types use, for example `batch` and `seq`.
    pub sizes: BTreeMap<String, usize>,
    /// How many steps an optimizer or a schedule is run for.
    pub steps: u64,
    /// The learning rate an optimizer is called with.
    pub learning_rate: f32,
}
