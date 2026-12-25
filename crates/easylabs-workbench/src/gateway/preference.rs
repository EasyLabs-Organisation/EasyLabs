//! Datasets of preference pairs: a prompt, the answer preferred, the answer not preferred.

pub use easylabs_data::{LengthSummary, PreferenceDescription};

/// What is in a dataset of preference pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreferenceInfo {
    /// The name of the dataset.
    pub dataset: String,
    /// The description of each split, in the order of the manifest: pairs, repeated pairs,
    /// lengths, and how often the preferred answer is the longer one.
    pub splits: Vec<PreferenceDescription>,
}

impl PreferenceInfo {
    /// The description of the split `name`.
    pub fn split(&self, name: &str) -> Option<&PreferenceDescription> {
        self.splits.iter().find(|split| split.split == name)
    }
}

/// The share of the pairs of `split` whose preferred answer is the longer one, from 0 to 1;
/// none without pairs. A high share can teach a model that longer is better.
pub fn chosen_longer_share(split: &PreferenceDescription) -> Option<f64> {
    (split.pairs > 0).then(|| split.chosen_longer as f64 / split.pairs as f64)
}
