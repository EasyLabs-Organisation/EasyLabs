//! What a run on preference pairs (DPO) needs of its dataset, and the bounds a safety profile
//! sets for it. That the recipe names weights to start from is checked with the recipe, that
//! every pair fits the model by the worker, which reads them.

use super::TrainingKindError;
use crate::{CoreError, Project, start};
use easylabs_data::DATA_FOLDER;
use easylabs_ir::{DatasetFormat, DatasetManifest, PreferenceSpec, SafetyProfile, StartWeights};

/// The names of the numbers a run on preference pairs records beside its loss: four of every
/// step, and two over the pairs that were held out ([`HELD_OUT`]) before the first step and
/// where a checkpoint is due.
pub(crate) const MEASURES: [&str; 6] = [
    "chosen_share",
    "mean_margin",
    "reference_share",
    "reference_margin",
    "held_out_chosen_share",
    "held_out_mean_margin",
];

/// How the names of the numbers over the pairs that were held out begin.
pub(crate) const HELD_OUT: &str = "held_out_";

/// Refuses what `profile` does not allow: a `beta` outside its bounds, and training the whole
/// model where only an adapter may train.
pub(super) fn allow(
    profile: SafetyProfile,
    preference: &PreferenceSpec,
    adapted: bool,
) -> Result<(), TrainingKindError> {
    let bounds = profile.beginner_bounds();
    if preference.beta < bounds.beta_min || preference.beta > bounds.beta_max {
        return Err(TrainingKindError::BetaOutside {
            beta: preference.beta,
            min: bounds.beta_min,
            max: bounds.beta_max,
        });
    }
    if bounds.preference_needs_adapter && !adapted {
        return Err(TrainingKindError::NeedsAdapter);
    }
    Ok(())
}

/// Refuses a dataset a run on pairs cannot learn from, for a model that starts from `start`:
/// plain text, a manifest at another place than the one the pairs are read by, and pairs for
/// a model that does not read bytes: the pairs would reach it byte by byte. Such a model has a
/// tokenizer of its own, or it or a run before it learned token ids.
pub(crate) fn check_data(
    project: &Project,
    start: Option<&StartWeights>,
    dataset: &DatasetManifest,
    file: &str,
) -> Result<(), CoreError> {
    let name = &dataset.name;
    if dataset.format != DatasetFormat::JsonLines {
        return Err(TrainingKindError::NotPairs {
            dataset: name.clone(),
        }
        .into());
    }
    let expected = format!("{DATA_FOLDER}/{name}.json");
    if file != expected {
        return Err(TrainingKindError::PlaceOfPairs {
            file: file.to_owned(),
            expected,
        }
        .into());
    }
    let ancestry = start::ancestry(project, start)?;
    if let Some((run, learned)) = ancestry.token_ids {
        return Err(TrainingKindError::PairsForTokenIds {
            run,
            learned,
            dataset: name.clone(),
        }
        .into());
    }
    match ancestry.tokenizer {
        Some(model) => Err(TrainingKindError::PairsForTokenizer {
            model,
            dataset: name.clone(),
        }
        .into()),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::allow;
    use easylabs_ir::{PreferenceSpec, SafetyProfile};

    #[test]
    fn the_learning_profile_bounds_beta_and_asks_for_an_adapter() {
        let learning = SafetyProfile::Learning;
        let of = |profile, beta, adapted| {
            allow(profile, &PreferenceSpec { beta }, adapted).map_err(|error| error.code())
        };
        for beta in [0.05, 0.1, 2.0] {
            assert_eq!(of(learning, beta, true), Ok(()));
        }
        for beta in [0.049, 2.001] {
            assert_eq!(of(learning, beta, true), Err("EL-CORE-151"));
        }
        assert_eq!(of(learning, 0.1, false), Err("EL-CORE-152"));
        for beta in [0.001, 0.1, 50.0] {
            assert_eq!(of(SafetyProfile::Standard, beta, false), Ok(()));
        }
    }
}
