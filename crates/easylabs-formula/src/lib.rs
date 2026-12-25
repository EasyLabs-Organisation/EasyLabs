//! The formula language of EasyLabs: blocks written as one expression.
//!
//! A formula describes a block without code. It can only compute: it has no loops, no
//! names beyond its inputs and parameters, and no way to reach a file or the network. That
//! is why a formula of a project someone else made may run without a question.
//!
//! [`compile`] reads a formula for one kind of block and returns a [`FormulaBlock`], which
//! implements the trait of that kind from `easylabs-api` and becomes a block of a registry
//! with [`FormulaBlock::into_block`]. From there on a formula is a block like any other; in
//! particular it has to pass the same acceptance check
//! ([`check_block`](easylabs_api::check_block)).
//!
//! # The language
//!
//! | Kind of block | Inputs | Result |
//! |---|---|---|
//! | layer (an activation) | `x` | a tensor in the shape of `x` |
//! | loss, metric | `pred`, `target` | one number |
//! | schedule | `step`, `total_steps`, `lr` | the learning rate of the step |
//!
//! - **Numbers**: `2`, `0.5`, `1.5e-3`.
//! - **Operators**: `+ - * /`, signs and brackets, with the usual precedence.
//! - **Functions**, element by element: `relu tanh sigmoid abs square exp log sqrt`, and
//!   with two arguments `min max`.
//! - **Reductions**: `mean` and `sum` fold a tensor into one number.
//! - **Functions of a loss or metric**, along the last axis, which holds one value for every
//!   possible answer: `log_softmax(values)` gives for each value the logarithm of the share
//!   its exponential has among those of its position, and `pick(values, target)` takes at
//!   every position the one value whose number `target` holds, counted from 0.
//! - **Parameters**: `param slope = 0.2` declares a number that a graph or recipe can
//!   state under that name. Declarations stand before the expression, one per line; a
//!   comment after one is the sentence a form shows for it.
//! - **Comments** start with `#` and run to the end of the line.
//!
//! In a schedule, `step` counts from 0, `total_steps` is the length of the run, and `lr`
//! is the base learning rate, a parameter without default that the recipe states.
//!
//! # What `target` holds
//!
//! The formula itself says how it reads `target`:
//!
//! - With `pick`, `target` holds **numbers of answers** (`i64`): one for every position of
//!   the prediction, in the shape of `pred` without its last axis. That is what a language
//!   model is given: the number of the right next token.
//! - Without `pick`, the formula computes with the **values** of `target` (`f32`), which has
//!   the shape of `pred` or one that is broadcast to it.
//!
//! The two exclude each other: a formula that gives `target` to `pick` and computes with it
//! elsewhere is refused when it is read ([`FormulaError::TargetReadTwoWays`]). Which one a
//! formula needs is known before a run ([`FormulaBlock::picks`]).
//!
//! The cross entropy that language models are trained with is
//! `-mean(pick(log_softmax(pred), target))`: the logarithm of the share the model gave the
//! right answer, with the sign turned, as the mean over all positions. It takes the same
//! steps as the built-in loss and gives the same number.
//!
//! The result of `pick` keeps the last axis with length 1. So `pred - pick(pred, target)`
//! takes from every value of a position the value of its right answer.
//!
//! `log_softmax(x)` is the logarithm of a softmax, computed in one step: the largest value of
//! a position is taken out first, so that no exponential leaves the range of `f32`. Values
//! of a thousand, or two that are nearly equal, are no problem for it.
//!
//! ```
//! use easylabs_api::BlockKind;
//! use easylabs_formula::compile;
//! use easylabs_ir::{Hardware, SafetyProfile};
//!
//! let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 8_192 }).formula;
//!
//! let loss = compile("mean(square(pred - target))", BlockKind::Loss, &limits)?;
//! let block = loss.into_block("my.mse", "Mean squared error", "The mean of the squared differences.");
//! assert_eq!(block.spec.kind, BlockKind::Loss);
//!
//! let leaky = "param slope = 0.2  # The slope for negative inputs.\n\
//!              relu(x) - slope * relu(-x)";
//! let layer = compile(leaky, BlockKind::Layer, &limits)?;
//! assert_eq!(layer.params()[0].name, "slope");
//!
//! let cross_entropy = "-mean(pick(log_softmax(pred), target))";
//! assert!(compile(cross_entropy, BlockKind::Loss, &limits)?.picks());
//!
//! let error = compile("mean(pred - target", BlockKind::Loss, &limits).unwrap_err();
//! assert_eq!(error.code(), "EL-FORMULA-024");
//! assert_eq!(
//!     error.to_string(),
//!     "line 1, column 5: this `(` is never closed; it needs a `)`"
//! );
//! # Ok::<(), easylabs_formula::FormulaError>(())
//! ```
//!
//! # Rules
//!
//! The rules keep a formula from giving values that are not finite, as far as that can be
//! known without running it:
//!
//! - A formula divides only by numbers, parameters and, in a schedule, the step counts,
//!   never by something that depends on a tensor.
//! - A number in the source and the value of a parameter are at most
//!   [`FormulaLimits::max_constant`] away from zero, and a divisor is at least the
//!   reciprocal of that away from zero.
//! - A part made of numbers alone has to be finite, and where it meets a tensor or leaves
//!   a schedule as the learning rate, a part that is not 0 must not become 0 as an `f32`.
//!   A part made of numbers in the source alone is refused for that when the formula is
//!   read ([`FormulaError::Vanishes`]); one that depends on a parameter or a step count,
//!   when it is computed.
//! - A number of the source that is not 0 must not be read as 0 or lose digits below the
//!   smallest normal `f64`, and a part made of numbers must not fall below it
//!   ([`FormulaError::Underflow`] when the formula is read, at its part when it is
//!   computed).
//! - Where such a part becomes an `f32`, the `f32` also has to hold it exactly or round it
//!   to a normal number; otherwise it is refused at its part when it is computed, rather
//!   than lose digits. A script passes numbers into tensors by the same rule.
//! - A schedule is given step counts up to
//!   [`SchedulePoint::MAX_COUNT`](easylabs_api::SchedulePoint::MAX_COUNT) (`2^63 - 1`) and
//!   refuses larger ones, as a script does. It computes with the counts it reads up to
//!   2^53, which `f64` holds exactly, and refuses a larger one it reads.
//! - A layer formula uses `x`, a loss or metric formula uses `pred`, and a loss or metric
//!   is one number: its expression ends in `mean` or `sum`.
//! - `pick` and `log_softmax` exist in a loss or metric only. The second argument of `pick`
//!   is `target` alone, and the argument both work on has a value for every possible
//!   answer: neither a single number, such as `mean(pred)`, nor the result of `pick`.
//! - A number in `target` that is not one of the last axis is refused with the place of
//!   `pick` in the source, never read as another one.
//! - A parameter may be called `pick` or `log_softmax`, as formulas written before these
//!   functions may do; in such a formula the name means the parameter.
//! - A layer computes each position from that position alone. In a layer formula, `mean`
//!   and `sum` take only numbers and parameters, never `x`: they fold every number of
//!   the tensor, of all positions and sequences, so that in a causal model an earlier
//!   position would depend on a later one.
//! - The length of the source and the number of parts of the expression are bounded by
//!   [`FormulaLimits`].
//!
//! What the rules cannot know, such as `log(x)` for a negative `x`, the acceptance check
//! finds by running the example of the block. Every formula block states a reference for
//! it: the expression computed again in `f64`, element by element, with a bound for the
//! rounding of `f32`. It comes from the same source as the block
//! ([`Basis::Recomputed`](easylabs_api::Basis::Recomputed)): it shows that the block computes
//! what its source says, not that the source is the right one.
//!
//! A step in between that leaves the range of `f32`, such as `exp(pred + 100)`, is refused at
//! its place in the source, even where a later step such as `tanh` would hide it in the
//! result; so is a result that a value below the smallest normal `f32` on the way leaves
//! without its digits.
//!
//! # Where numbers are rounded
//!
//! A part made of numbers, parameters and the step counts of a schedule is computed in
//! `f64`. It is rounded to `f32` once, where it meets a tensor or leaves a schedule as the
//! learning rate. Every part that depends on a tensor is computed by
//! [`Ops`](easylabs_api::Ops) in `f32`, step by step. The place of the first tensor in an
//! expression therefore matters: with `x = 1`, `x * ((16777216 + 1) - 16777216)` is 1,
//! because the numbers alone give 1 in `f64`, while `((x * 16777216) + 1) - 16777216` is
//! 0, because `f32` has no 16777217. A schedule made of numbers alone stays in `f64` up to
//! its result.
//!
//! # Error codes
//!
//! A formula that cannot be read is refused with a [`FormulaError`], code
//! `EL-FORMULA-001` to `EL-FORMULA-025`, and the line and column of the fault. A fault
//! while a block is built or run is a [`BlockError`](easylabs_api::BlockError) with the
//! codes of `easylabs-api`; where it belongs to a place in the source it is
//! [`BlockError::Source`](easylabs_api::BlockError::Source) and states line and column.

mod analysis;
mod block;
mod error;
mod evaluate;
mod host;
mod language;
mod lexer;
mod parser;
mod position;
mod program;
mod shadow;

pub use block::{FormulaBlock, language_example};
pub use error::FormulaError;
pub use position::Position;

use easylabs_api::BlockKind;
use easylabs_ir::FormulaLimits;

/// Reads `source` as a formula for a block of `kind` and checks it against the rules of
/// the language and the `limits` of the project.
///
/// Formulas describe layers, losses, metrics and schedules; every other kind is refused
/// with [`FormulaError::UnsupportedKind`].
pub fn compile(
    source: &str,
    kind: BlockKind,
    limits: &FormulaLimits,
) -> Result<FormulaBlock, FormulaError> {
    FormulaBlock::read(source, kind, limits)
}
