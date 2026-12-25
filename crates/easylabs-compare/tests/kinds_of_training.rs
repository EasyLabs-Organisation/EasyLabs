//! Runs that start from other weights, train an adapter or learn from preference pairs: a
//! comparison names each of these differences, and it never sets two losses against each
//! other that measure different things.

mod common;

use common::*;
use easylabs_compare::{
    BlockReason, DiffArea, DiffOptions, ReportOptions, Variant, diff_recipes, diff_runs,
};
use easylabs_ir::{
    BlockId, LoraSpec, LoraTarget, PreferenceSpec, Recipe, StartRecord, StartWeights,
};

/// The checkpoint of another run, named by its step or as the last one.
fn first_run(step: Option<u64>) -> StartWeights {
    StartWeights::Run {
        run: "first".into(),
        step,
    }
}

/// The recipe of the other tests, started from another run.
fn started_recipe() -> Recipe {
    let mut recipe = recipe();
    recipe.batch = 4;
    recipe.start = Some(first_run(Some(3)));
    recipe
}

fn start_record(step: u64, sha256: &str) -> StartRecord {
    StartRecord {
        source: first_run(Some(step)),
        sha256: sha256.into(),
    }
}

/// The loss of a run on preference pairs whose model moved by `margin` towards the preferred
/// answers: `-log sigmoid(beta * margin)`.
fn preference_loss(beta: f64, margin: f64) -> f64 {
    (-beta * margin).exp().ln_1p()
}

/// Runs on the same pairs that moved the model by the same `margins`, one per seed.
fn preferring(label: &str, beta: f64, margins: &[f64]) -> Variant {
    let runs = margins
        .iter()
        .enumerate()
        .map(|(index, margin)| {
            let mut recipe = started_recipe();
            recipe.seed = index as u64 + 1;
            recipe.preference = Some(PreferenceSpec { beta });
            let losses = [0.0, margin / 2.0, *margin].map(|moved| preference_loss(beta, moved));
            record_with(
                &format!("{label}-{}", recipe.seed),
                &recipe,
                &graph(),
                &losses,
                |manifest| manifest.start = Some(start_record(3, SHA_A)),
            )
        })
        .collect();
    Variant {
        label: label.into(),
        runs,
    }
}

/// The loss on preference pairs holds `beta` as a factor. Models that judge the pairs alike
/// have another loss with another `beta`, so the lower one says nothing.
#[test]
fn runs_on_pairs_with_another_beta_do_not_measure_the_same_loss() {
    let margins = [1.0, 1.1, 0.9];
    let comparison = compare_independent(&[
        preferring("A", 0.1, &margins),
        preferring("B", 0.5, &margins),
    ]);
    assert!(
        comparison.results.is_none(),
        "numbers for losses of two kinds: {:?}",
        comparison.results.map(|results| results.verdicts)
    );
    let [blocker] = comparison.blockers.as_slice() else {
        panic!("{:?}", comparison.blockers);
    };
    let BlockReason::DifferentLoss {
        change: None,
        source: None,
        preference: Some(change),
    } = &blocker.reason
    else {
        panic!("{:?}", blocker.reason);
    };
    assert_eq!(
        (change.old.as_str(), change.new.as_str()),
        ("beta 0.1", "beta 0.5")
    );
}

/// Pairs and the loss of a recipe are two measures. Between two runs on pairs the loss block
/// of the recipes says nothing, since neither run uses it.
#[test]
fn a_run_on_pairs_is_held_to_its_pairs_and_not_to_the_loss_of_its_recipe() {
    let margins = [1.0, 1.1, 0.9];
    let on_pairs = preferring("A", 0.1, &margins);
    let mut on_loss = preferring("B", 0.1, &margins);
    let plain = |run: &easylabs_compare::RunRecord, edit: &dyn Fn(&mut Recipe)| {
        let mut recipe = run.recipe().clone();
        edit(&mut recipe);
        record_with(
            run.run_id(),
            &recipe,
            &graph(),
            &[3.0, 2.0, 1.0],
            |manifest| {
                manifest.start = Some(start_record(3, SHA_A));
            },
        )
    };
    let same_pairs = on_loss.clone();
    on_loss.runs = same_pairs
        .runs
        .iter()
        .map(|run| plain(run, &|recipe| recipe.preference = None))
        .collect();
    let comparison = compare_independent(&[on_pairs.clone(), on_loss]);
    assert!(comparison.results.is_none());
    assert!(matches!(
        comparison.blockers[0].reason,
        BlockReason::DifferentLoss {
            preference: Some(_),
            ..
        }
    ));

    let mut other_block = same_pairs;
    other_block.runs = other_block
        .runs
        .iter()
        .map(|run| plain(run, &|recipe| recipe.loss.id = BlockId::new("my.loss")))
        .collect();
    let comparison = compare_independent(&[on_pairs, other_block]);
    assert!(comparison.blockers.is_empty(), "{:?}", comparison.blockers);
}

#[test]
fn another_start_an_adapter_and_learning_from_pairs_are_differences_of_a_recipe() {
    let plain = started_recipe();
    let mut from_nothing = plain.clone();
    from_nothing.start = None;
    let mut adapted = plain.clone();
    adapted.adapter = Some(LoraSpec {
        rank: 4,
        alpha: 8.0,
        targets: vec![LoraTarget {
            tensor: "*/weight".into(),
            block: None,
        }],
    });
    let mut preferring = plain.clone();
    preferring.preference = Some(PreferenceSpec { beta: 0.1 });
    let options = DiffOptions { ignore_seed: true };
    let unseen: Vec<&str> = [
        ("start", &from_nothing),
        ("adapter", &adapted),
        ("preference", &preferring),
    ]
    .into_iter()
    .filter(|(_, other)| diff_recipes(&plain, other, &options).is_empty())
    .map(|(name, _)| name)
    .collect();
    assert!(unseen.is_empty(), "said to be the same recipe: {unseen:?}");

    // In words, as the copied report has them.
    let words = |other: &Recipe| {
        let old = record_with("old", &plain, &graph(), &[2.0, 1.0], |_| {});
        let new = record_with("new", other, &graph(), &[2.0, 1.0], |_| {});
        let diff = diff_runs(&old, &new, &options, &compare_limits()).unwrap();
        let listed = diff.differences(&ReportOptions::standard());
        let [only] = listed.as_slice() else {
            panic!("{listed:?}");
        };
        (only.area, only.text())
    };
    assert_eq!(
        words(&from_nothing),
        (
            DiffArea::Training,
            "the start weights (run first, step 3 against none)".to_owned()
        )
    );
    assert_eq!(
        words(&adapted),
        (
            DiffArea::Training,
            "the adapter (LoRA) (none against rank 4, alpha 8.0, */weight)".to_owned()
        )
    );
    assert_eq!(
        words(&preferring),
        (
            DiffArea::Loss,
            "the training on preference pairs (DPO) (none against beta 0.1)".to_owned()
        )
    );
}

/// Two adapters whose descriptions read alike are still two adapters.
#[test]
fn adapters_are_compared_by_what_they_are_and_not_by_how_they_read() {
    let adapter = |targets: &[&str]| {
        let mut recipe = started_recipe();
        recipe.adapter = Some(LoraSpec {
            rank: 4,
            alpha: 8.0,
            targets: targets
                .iter()
                .map(|tensor| LoraTarget {
                    tensor: (*tensor).to_owned(),
                    block: None,
                })
                .collect(),
        });
        recipe
    };
    let options = DiffOptions { ignore_seed: true };
    let diff = diff_recipes(&adapter(&["a", "b"]), &adapter(&["a, b"]), &options);
    assert_eq!(diff.settings.len(), 1, "{:?}", diff.settings);
}

/// A recipe may start from the last checkpoint of a run. Once that run went on, the same
/// recipe starts from other weights: two such runs are no repeats that differ in their seed.
#[test]
fn the_same_recipe_with_other_start_weights_is_another_variant() {
    let mut recipe = started_recipe();
    recipe.start = Some(first_run(None));
    let losses = [4.0, 3.0, 2.0];
    let run = |name: &str, step: u64, sha256: &str| {
        record_with(name, &recipe, &graph(), &losses, |manifest| {
            manifest.start = Some(start_record(step, sha256));
        })
    };
    let (before, after) = (run("before", 3, SHA_A), run("after", 6, SHA_B));
    let options = DiffOptions { ignore_seed: true };
    let diff = diff_runs(&before, &after, &options, &compare_limits()).unwrap();
    assert!(
        !diff.is_empty(),
        "the start weights differ, the runs do not"
    );
    let variant = Variant {
        label: "A".into(),
        runs: vec![before, after],
    };
    let mut other = recipe;
    other.start = None;
    let comparison = compare_independent(&[variant, single("B", &other, &losses)]);
    assert!(
        comparison.blockers.iter().any(|blocker| matches!(
            &blocker.reason,
            BlockReason::InconsistentVariant { diff, .. }
                if diff
                    .environment
                    .settings
                    .iter()
                    .any(|change| change.name == "start_sha256")
        )),
        "{:?}",
        comparison.blockers
    );
}
