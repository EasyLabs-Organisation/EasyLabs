//! The kinds of training a recipe can ask for beside the plain one, an adapter and preference
//! pairs: what each needs, and what a safety profile allows of it.

mod lora;
pub(crate) mod preference;

use crate::{CoreError, Project, start};
use easylabs_ir::{DatasetManifest, Recipe, SafetyProfile};

/// Why a run of a recipe is not computed. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TrainingKindError {
    /// The adapter of the recipe has a higher rank than the safety profile allows.
    #[error(
        "the adapter has the rank {rank}, the safety profile allows at most {limit}; a higher \
         rank trains more numbers and rarely helps a small model"
    )]
    RankTooHigh {
        /// The rank in the recipe.
        rank: u32,
        /// The highest rank the profile allows.
        limit: u32,
    },
    /// The recipe trains on preference pairs, and its dataset holds none.
    #[error(
        "the dataset \"{dataset}\" is plain text and holds no preference pairs; a run on pairs \
         needs a JSON Lines file with the fields prompt, chosen and rejected"
    )]
    NotPairs {
        /// The dataset.
        dataset: String,
    },
    /// The `beta` of the recipe is outside what the safety profile allows.
    #[error("beta is {beta}, the safety profile allows values from {min} to {max}")]
    BetaOutside {
        /// The value in the recipe.
        beta: f64,
        /// The smallest value the profile allows.
        min: f64,
        /// The largest value the profile allows.
        max: f64,
    },
    /// The safety profile allows training on preference pairs only with an adapter.
    #[error(
        "the recipe trains the whole model on preference pairs; the safety profile allows that \
         with an adapter only, which leaves the model it starts from as it is"
    )]
    NeedsAdapter,
    /// The manifest of the pairs is not where the pairs are read by.
    #[error(
        "the preference pairs are read by the manifest \"{expected}\", but the recipe names \
         \"{file}\""
    )]
    PlaceOfPairs {
        /// The manifest the recipe names.
        file: String,
        /// Where it belongs.
        expected: String,
    },
    /// The model reads pieces of words of its own, and pairs are plain text.
    #[error(
        "the model \"{model}\" reads pieces of words from a tokenizer of its own, but the pairs \
         of the dataset \"{dataset}\" would reach it byte by byte, as numbers that mean \
         something else to it"
    )]
    PairsForTokenizer {
        /// The model.
        model: String,
        /// The dataset.
        dataset: String,
    },
    /// The model learned token ids, and pairs are plain text.
    #[error(
        "the run \"{run}\", which the model comes from, learned the token ids of the dataset \
         \"{learned}\", but the pairs of the dataset \"{dataset}\" would reach the model byte by \
         byte, as numbers that mean something else to it; a run that was trained on plain text, \
         like every run before it, works as a start"
    )]
    PairsForTokenIds {
        /// The run that learned token ids: the start, or a run before it.
        run: String,
        /// Its dataset.
        learned: String,
        /// The dataset of the pairs.
        dataset: String,
    },
}

impl TrainingKindError {
    /// The stable code of the kind.
    pub fn code(&self) -> &'static str {
        match self {
            Self::RankTooHigh { .. } => "EL-CORE-149",
            Self::NotPairs { .. } => "EL-CORE-150",
            Self::BetaOutside { .. } => "EL-CORE-151",
            Self::NeedsAdapter => "EL-CORE-152",
            Self::PlaceOfPairs { .. } => "EL-CORE-153",
            Self::PairsForTokenizer { .. } => "EL-CORE-154",
            Self::PairsForTokenIds { .. } => "EL-CORE-155",
        }
    }

    /// Every text of the error that may hold a path.
    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::NotPairs { dataset } => vec![dataset],
            Self::PlaceOfPairs { file, expected } => vec![file, expected],
            Self::PairsForTokenizer { model, dataset } => vec![model, dataset],
            Self::PairsForTokenIds {
                run,
                learned,
                dataset,
            } => vec![run, learned, dataset],
            Self::RankTooHigh { .. } | Self::BetaOutside { .. } | Self::NeedsAdapter => Vec::new(),
        }
    }
}

/// Refuses a recipe that asks for more than `profile` allows of its kind of training.
pub(crate) fn allow(profile: SafetyProfile, recipe: &Recipe) -> Result<(), TrainingKindError> {
    if let Some(adapter) = &recipe.adapter {
        lora::allow(profile, adapter)?;
    }
    if let Some(preference) = &recipe.preference {
        preference::allow(profile, preference, recipe.adapter.is_some())?;
    }
    Ok(())
}

/// Refuses data the model of `recipe` cannot learn from in the way the recipe asks for.
pub(crate) fn check_data(
    project: &Project,
    recipe: &Recipe,
    dataset: &DatasetManifest,
) -> Result<(), CoreError> {
    let start = recipe.start.as_ref();
    match recipe.preference {
        Some(_) => preference::check_data(project, start, dataset, &recipe.data),
        None => start::check_data(project, start, dataset),
    }
}
