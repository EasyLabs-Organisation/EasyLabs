//! What a generation run is asked to do, and the clock it is timed with.

use easylabs_ir::BlockUse;
use std::time::{Duration, Instant};

/// The bounds of one generation run. There are no built-in values: the caller sets them,
/// normally from the safety profile of the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenerateLimits {
    /// The most tokens the run adds to the prompt.
    pub max_new_tokens: usize,
    /// The time after which no further token is started. A token whose computation began
    /// before is kept.
    pub time_limit: Duration,
    /// The longest prompt, in bytes of UTF-8. A longer prompt is refused, not cut.
    pub max_prompt_bytes: usize,
}

/// Everything that decides the outcome of a generation run, so that the run can be
/// repeated: with the same model, tokenizer, prompt and settings, the tokens are the same.
#[derive(Debug, Clone, PartialEq)]
pub struct GenerateSettings {
    /// The sampler block and its parameters, built from the registry.
    pub sampler: BlockUse,
    /// The seed of the random numbers of the sampler.
    pub seed: u64,
    /// The bounds of the run.
    pub limits: GenerateLimits,
    /// The name of a special token put before the prompt, for example a start token.
    pub start_token: Option<String>,
    /// The names of the special tokens that end the run when they are chosen. Only special
    /// tokens: a text that ends the run (a stop sequence) is not offered.
    pub end_tokens: Vec<String>,
    /// How many of the most likely tokens are kept per position, for the question "why
    /// this word".
    pub alternatives: usize,
}

impl GenerateSettings {
    /// The same settings with another seed.
    pub fn with_seed(&self, seed: u64) -> Self {
        Self {
            seed,
            ..self.clone()
        }
    }
}

/// The time a generation run is measured with.
pub trait Clock {
    /// The time since a fixed, arbitrary origin. It never goes back.
    fn now(&self) -> Duration;
}

/// The monotonic clock of the operating system.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// A clock whose origin is now.
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }
}
