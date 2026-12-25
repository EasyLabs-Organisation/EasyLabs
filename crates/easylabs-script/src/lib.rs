//! The script stage of EasyLabs: blocks written in [Rhai](https://rhai.rs), run in a
//! sandbox against the tensor operations of [`easylabs_api`].
//!
//! [`compile`] turns a source into a [`ScriptBlock`] of one [`BlockKind`](easylabs_api::BlockKind);
//! [`ScriptBlock::into_block`] makes a registry [`Block`](easylabs_api::Block) with
//! [`Source::Script`](easylabs_api::Source::Script) from it, which passes the same
//! acceptance check as any other block. Every use builds a [`ScriptInstance`] that
//! implements the block traits.
//!
//! # What a script defines
//!
//! | Kind | Functions | Returns |
//! |---|---|---|
//! | loss | `fn loss(prediction, target)` | the loss, a tensor without axes |
//! | metric | `fn measure(prediction, target)` | the metric, a tensor without axes |
//! | optimizer | `fn step(param, grad, lr)` | the new values of one tensor |
//! | | and/or `fn step_all(params, lr)` | a list of new values, one per entry of `params` |
//! | schedule | `fn learning_rate(step, total_steps)` | a number |
//! | sampler | `fn sample(logits)` | whole-number token ids, the shape of `logits` without its last axis |
//! | layer | `fn infer(inputs)` and `fn forward(inputs, params)` | types by output name, tensors by output name |
//!
//! Optional: a loss or metric may define `fn accepts(prediction, target)`, which gets two
//! types and returns `true` or a text that says why they do not fit; without it, both
//! have to hold `f32` and their shapes have to broadcast. A layer may define
//! `fn params(inputs)`, which returns its trainable tensors as a list of maps
//! (`#{ name, shape, init, group }` with `value`, `bound` or `deviation` for the `init`
//! `"constant"`, `"uniform"` or `"normal"`).
//!
//! In `step_all`, every entry of `params` is a map `#{ name, group, value, gradient }`, and
//! `reevaluate(values)` gives `#{ loss, gradients }` at other values. Types, as `infer` and
//! `accepts` see them, are maps `#{ dtype: "f32", shape: ["batch", 4] }`.
//!
//! # What the acceptance check compares a script with
//!
//! The check needs a reference for every loss, metric and schedule: a second computation
//! of its number. A script has one without its author writing anything: the script itself,
//! computed again on tensors in `f64` with a bound for how far the computation in `f32`
//! may lie from them. It finds a script whose result hangs on a rounding or on a number
//! outside the range of `f32` ([`ScriptError::Undetermined`]), and refuses one that draws
//! random numbers ([`ScriptError::Unrepeatable`]). It does not find a script that computes
//! something else than its author means, because both computations read the same text; the
//! report says so ([`ValueCheck::Recomputed`](easylabs_api::ValueCheck::Recomputed)).
//!
//! For that a loss or metric may define `fn reference(prediction, target)`, which gets both
//! tensors as nested lists of plain numbers (`prediction[row][column]`), and a schedule
//! `fn reference(step, total_steps)`. It returns the same number, computed in a way of its
//! own; tensor functions are not available in it. The check then holds the script to both,
//! and the report says [`ValueCheck::Reference`](easylabs_api::ValueCheck::Reference). The
//! same mistake in both functions stays hidden, and so does one the example never reaches.
//! [`examples::COMMENTED`] shows one of each kind.
//!
//! A layer is computed again as well, unless it draws random numbers. An optimizer and a
//! sampler are not: the check holds them to the rules of their kinds.
//!
//! # What a script can do
//!
//! Scripts work on whole tensors only, through the functions listed in
//! [`SCRIPT_FUNCTIONS`]; the numbers stay with the tensor operations. State that lasts from
//! step to step is kept with `state(key)` and `set_state(key, tensor)`; inside `step` of
//! an optimizer the keys belong to the tensor being changed. The number of a loss, a metric
//! or a schedule must not depend on a state: the check refuses it. The settings of a block
//! are read with `setting(name)`.
//!
//! A script cannot reach files, the network, programs or the clock, and has no random
//! numbers except `random_uniform` and `random_normal`, which come from the seeded
//! generator of the tensor operations. Every call runs under [`ScriptLimits`], which the
//! caller provides.
//!
//! A function is defined with a name (`fn double(x) { x * 2 }`) and called by it. Its name
//! is also a value, for `list.map(double)` and the like; functions without a name (`|x| ...`),
//! `Fn` and `curry` are not part of the language, because what such a function value holds
//! would not count towards the limits. `list + value` appends the value, as `list += value`
//! does; a list plus a text is refused, because it could also mean the list written as text.
//!
//! # Numbers
//!
//! Plain numbers are whole numbers (`i64`) and numbers with a point (`f64`); tensors hold
//! `f32` values. Comparisons of numbers are exact. A whole number meets a number with a
//! point only where it converts exactly, and a number enters a tensor only where `f32`
//! holds it up to rounding. Where an operator means something else for numbers than for
//! tensors or depends on a convention, the side where it differs is refused: a tensor in
//! a comparison, a division of whole numbers with a remainder, `%` of a negative value,
//! `^` of whole numbers, `max` of a tensor and a number. [`NUMBER_RULES`] lists the rules.
//!
//! # Errors
//!
//! Every error is a [`ScriptError`] with a code `EL-SCRIPT-<NNN>` and a [`Report`] with
//! line, column, the line of source, what happened and what to do. Where Rhai names the
//! wrong cause, the report names the right one.
//!
//! Each instance runs the script on a thread of its own and does every tensor operation on
//! the thread of its caller. The instances of one factory that follow each other share the
//! thread and the compiled script, and nothing else.

mod block;
mod catalog;
mod contract;
mod dispatch;
mod error;
mod exact;
pub mod examples;
mod explain;
mod host;
mod instance;
mod limits;
mod number_rules;
mod protocol;
mod recompute;
mod similar;
mod types;
mod value;
mod worker;

pub use block::{ScriptBlock, compile};
pub use catalog::{FunctionDoc, SCRIPT_FUNCTIONS};
pub use error::{Report, ScriptError};
pub use instance::ScriptInstance;
pub use limits::{STACK_BYTES_PER_CALL_LEVEL, ScriptLimits};
pub use number_rules::{NUMBER_RULES, NumberRule};
