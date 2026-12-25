//! How reports are worded and how much of an untrusted text they show.

use serde::{Deserialize, Serialize};

/// Settings for the sentences and the Markdown report. Like every bound, they come from the
/// caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportOptions {
    /// The most characters shown of a name, a message or a value that came from a file.
    /// Longer texts are cut and end in `...`.
    pub max_text_chars: usize,
    /// The most differences a sentence lists; the rest is counted ("and 4 more").
    pub max_listed_differences: usize,
    /// The names of parameters that are a learning rate. A change of such a parameter of
    /// the optimizer or the schedule is worded as a change of "the learning rate".
    pub learning_rate_names: Vec<String>,
}

impl ReportOptions {
    /// 120 characters per text, 5 differences per sentence, and the parameter names `lr`,
    /// `learning_rate`, `learning-rate` and `base_lr`.
    pub fn standard() -> Self {
        Self {
            max_text_chars: 120,
            max_listed_differences: 5,
            learning_rate_names: ["lr", "learning_rate", "learning-rate", "base_lr"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
        }
    }
}
