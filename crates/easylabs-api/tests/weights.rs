//! A session that cannot load weights or freeze tensors says so, and the error for a
//! refused import has its own code.

use easylabs_api::{
    Batch, EngineError, EvalReport, Session, StepReport, WeightBinding, WeightLayout, WeightMap,
    WeightPlan,
};
use easylabs_ir::{VerifiedFile, Written};
use std::path::Path;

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

#[test]
fn a_session_without_imports_refuses_them_as_unsupported() {
    let mut weights = WeightMap::new();
    weights.insert_f32("w", &[1], &[1.0]).unwrap();
    let plan = WeightPlan {
        bindings: vec![WeightBinding::new("w", "n/w", WeightLayout::Model)],
        keep_initial: Vec::new(),
    };
    let error = Plain.load_weights(&mut weights, &plan).unwrap_err();
    assert_eq!(error.code(), "EL-API-406");
    assert!(error.to_string().contains("loading weights"), "{error}");
    let error = Plain.freeze(&["n/w".to_owned()]).unwrap_err();
    assert_eq!(error.code(), "EL-API-406");
    assert!(error.to_string().contains("freezing"), "{error}");
}

#[test]
fn a_refused_import_has_its_own_code_and_says_nothing_changed() {
    let error = EngineError::Parameters {
        reason: "the source holds no tensor \"w\"".to_owned(),
        cause: None,
    };
    assert_eq!(error.code(), "EL-API-408");
    assert_eq!(
        error.to_string(),
        "the trainable tensors were left as they were: the source holds no tensor \"w\""
    );
    assert!(!error.can_fall_back_to_cpu());
}
