//! Text generation for EasyLabs: choosing tokens, generating text token by token, and
//! evaluating what came out.
//!
//! # The parts
//!
//! - **Samplers.** [`SamplerSettings`] is a chain of filters in a fixed order (repetition
//!   penalty, temperature, top-k, top-p, min-p), computed in log-probabilities.
//!   [`ChainSampler`] applies it as an [`easylabs_api::Sampler`]; [`sampler_blocks`] and
//!   [`register_samplers`] make blocks of it, with parameters, ranges ([`ParamRange`]) and
//!   an example that passes [`easylabs_api::check_block`].
//! - **Models.** [`NextTokenModel`] is the one thing the loop needs from a model: the logits
//!   of the next position. [`SessionModel`] gets them from a session of an engine,
//!   [`BigramModel`] from a table given by hand, for tests.
//! - **Generation.** [`Decoder::generate`] encodes a prompt, keeps it within the context of
//!   the model, and adds tokens until an end token, a limit ([`GenerateLimits`]) or a
//!   cancellation; each token goes to a callback at once. Characters spread over several
//!   tokens are held back until they are whole ([`Utf8Stream`]). The result
//!   ([`Generated`]) carries the settings, the seed, every token with its probability and
//!   alternatives, and the reason it ended.
//!   [`generate_ids`] runs the same loop on token ids, for a model without a tokenizer.
//! - **Evaluation.** [`Decoder::score`] measures how well the model predicts a text;
//!   [`Decoder::compare`] runs a prompt with several settings or seeds and compares the
//!   runs, as data and as a Markdown report ([`Comparison::to_markdown`]).
//!
//! # Error codes
//!
//! Every error has a stable code `EL-DECODE-<NNN>` through a method `code`: [`DecodeError`]
//! 001 to 006 for one choice, 101 to 110 for a run, 201 to 203 for an evaluation;
//! [`ModelError`] 301 to 303. An error that wraps one of another crate reports its code.

#![warn(missing_docs)]

mod blocks;
mod distribution;
mod error;
mod evaluate;
mod fixed;
mod generate;
mod model;
mod range;
mod report;
mod result;
mod sampler;
mod settings;
mod stream;
mod sum;
mod top_p;

#[cfg(test)]
#[path = "../tests/reference/mod.rs"]
mod reference;

pub use blocks::{block_ids, register_samplers, sampler_blocks};
pub use distribution::{Candidate, SamplerSettings, TokenDistribution, log_softmax};
pub use error::{DecodeError, ModelError};
pub use evaluate::{
    CompareOptions, Comparison, PairComparison, RunSummary, TextScore, Variant, edit_distance,
    repetition_rate,
};
pub use generate::{Decoder, generate_ids};
pub use model::{BigramModel, NextTokenModel, SessionModel};
pub use range::ParamRange;
pub use result::{Alternative, FinishReason, Generated, GeneratedIds, GeneratedToken, Truncation};
pub use sampler::{ChainSampler, HISTORY_KEY};
pub use settings::{Clock, GenerateLimits, GenerateSettings, SystemClock};
pub use stream::{TokenBytes, Utf8Stream};
