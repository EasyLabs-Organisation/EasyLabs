//! The bound a safety profile sets for the adapter (LoRA) of a recipe. That the adapter is
//! well formed is checked with the recipe, that it fits the model by the worker.

use super::TrainingKindError;
use easylabs_ir::{LoraSpec, SafetyProfile};

/// Refuses an adapter of a higher rank than `profile` allows.
pub(super) fn allow(profile: SafetyProfile, adapter: &LoraSpec) -> Result<(), TrainingKindError> {
    let limit = profile.beginner_bounds().max_adapter_rank;
    if adapter.rank > limit {
        return Err(TrainingKindError::RankTooHigh {
            rank: adapter.rank,
            limit,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::allow;
    use easylabs_ir::{LoraSpec, SafetyProfile};

    #[test]
    fn the_learning_profile_bounds_the_rank_and_the_others_do_not() {
        let adapter = |rank| LoraSpec {
            rank,
            alpha: 1.0,
            targets: Vec::new(),
        };
        let learning = SafetyProfile::Learning;
        let limit = learning.beginner_bounds().max_adapter_rank;
        assert!(allow(learning, &adapter(limit)).is_ok());
        let refused = allow(learning, &adapter(limit + 1)).unwrap_err();
        assert_eq!(refused.code(), "EL-CORE-149");
        assert!(refused.to_string().contains("at most 16"), "{refused}");
        assert!(allow(SafetyProfile::Standard, &adapter(limit + 1)).is_ok());
    }
}
