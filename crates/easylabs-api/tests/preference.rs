//! A session that cannot train on preference pairs says so; a pair has an identity that
//! changes with every token and every border between its parts, and a reference can be cut
//! into the parts a step works on.

use easylabs_api::{
    Batch, EngineError, EvalReport, PairReference, PreferencePair, PreferenceReference, Session,
    StepReport,
};
use easylabs_ir::{PreferenceSpec, VerifiedFile, Written};
use std::{collections::BTreeSet, path::Path};

/// A session that implements only what every session has to.
struct Plain;

impl Session for Plain {
    fn steps_done(&self) -> u64 {
        0
    }

    fn train_step(&mut self, _batch: &Batch) -> Result<StepReport, EngineError> {
        unreachable!("not called")
    }

    fn eval(&mut self, _batch: &Batch) -> Result<EvalReport, EngineError> {
        unreachable!("not called")
    }

    fn save(&self, _path: &Path) -> Result<Written, EngineError> {
        unreachable!("not called")
    }

    fn load(&mut self, _checkpoint: VerifiedFile) -> Result<(), EngineError> {
        unreachable!("not called")
    }
}

fn unsupported(result: Result<impl std::fmt::Debug, EngineError>) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), "EL-API-406", "{error}");
    assert!(
        error.to_string().contains("training on preference pairs"),
        "{error}"
    );
}

fn pair(prompt: &[i64], chosen: &[i64], rejected: &[i64]) -> PreferencePair {
    PreferencePair {
        prompt: prompt.to_vec(),
        chosen: chosen.to_vec(),
        rejected: rejected.to_vec(),
    }
}

#[test]
fn a_session_without_preference_pairs_refuses_them_as_unsupported() {
    let pairs = [pair(&[1], &[2], &[3])];
    let reference = PreferenceReference {
        model: "m".to_owned(),
        pairs: Vec::new(),
    };
    unsupported(Plain.prefer(&PreferenceSpec { beta: 0.1 }));
    unsupported(Plain.preference_reference(&pairs));
    unsupported(Plain.train_preferences(&pairs, &reference));
    unsupported(Plain.eval_preferences(&pairs, None));
    unsupported(Plain.eval_preferences(&pairs, Some(&reference)));
    let folder =
        std::env::temp_dir().join(format!("easylabs-api-reference-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("reference");
    std::fs::write(&file, b"x").unwrap();
    let verified =
        easylabs_ir::verify_file(&file, &easylabs_ir::fingerprint(b"x"), None, u64::MAX).unwrap();
    unsupported(Plain.save_preference_reference(&reference, &file));
    unsupported(Plain.load_preference_reference(verified));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_identity_of_a_pair_changes_with_every_token_and_every_border() {
    let pairs = [
        pair(&[1, 2], &[3], &[4]),
        pair(&[1], &[2, 3], &[4]),
        pair(&[1], &[2], &[3, 4]),
        pair(&[1, 2, 3], &[], &[4]),
        pair(&[1, 2], &[4], &[3]),
        pair(&[1, 2], &[3], &[5]),
        pair(&[2, 2], &[3], &[4]),
        pair(&[1, 2], &[3], &[4, 0]),
        pair(&[1, 2], &[3, 0], &[4]),
        pair(&[-1, 2], &[3], &[4]),
        pair(&[1 << 40, 2], &[3], &[4]),
    ];
    let identities: BTreeSet<String> = pairs.iter().map(PreferencePair::identity).collect();
    assert_eq!(identities.len(), pairs.len());
    assert_eq!(pairs[0].identity(), pair(&[1, 2], &[3], &[4]).identity());
    assert_eq!(pairs[0].identity().len(), 64);
}

#[test]
fn a_reference_is_cut_into_the_pairs_of_a_step_in_their_order() {
    let entry = |pair: &str, chosen: f32| PairReference {
        pair: pair.to_owned(),
        chosen,
        rejected: -chosen,
    };
    let reference = PreferenceReference {
        model: "m".to_owned(),
        pairs: vec![entry("a", 1.0), entry("b", 2.0), entry("c", 3.0)],
    };
    let part = reference.select(&[2, 0, 2]).unwrap();
    assert_eq!(part.model, "m");
    assert_eq!(
        part.pairs,
        vec![entry("c", 3.0), entry("a", 1.0), entry("c", 3.0)]
    );
    assert_eq!(reference.select(&[]).unwrap().pairs, Vec::new());
    assert_eq!(reference.select(&[1, 3]), None);
}
