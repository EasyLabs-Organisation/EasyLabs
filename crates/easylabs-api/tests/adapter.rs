//! A session that has no low-rank adapters says so, and a count of trainable numbers adds
//! up without overflowing.

use easylabs_api::{
    Batch, EngineError, EvalReport, ParameterCount, Session, StepReport, WeightMap,
};
use easylabs_ir::{LoraSpec, LoraTarget, VerifiedFile, Written, fingerprint, verify_file};
use std::{fs, path::Path};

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

fn unsupported(result: Result<impl std::fmt::Debug, EngineError>, words: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), "EL-API-406", "{error}");
    assert!(error.to_string().contains(words), "{error}");
}

#[test]
fn a_session_without_adapters_refuses_them_as_unsupported() {
    let spec = LoraSpec {
        rank: 1,
        alpha: 1.0,
        targets: vec![LoraTarget {
            tensor: "*".to_owned(),
            block: None,
        }],
    };
    let folder = std::env::temp_dir().join(format!("easylabs-api-adapter-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("adapter");
    fs::write(&file, b"x").unwrap();
    let verified = verify_file(&file, &fingerprint(b"x"), None, u64::MAX).unwrap();

    unsupported(Plain.parameter_count(), "counting");
    unsupported(Plain.adapt(&spec), "low-rank adapters");
    unsupported(
        Plain.adapt_with(&spec, &mut WeightMap::new()),
        "low-rank adapters",
    );
    unsupported(Plain.save_adapter(&file), "low-rank adapters");
    unsupported(Plain.load_adapter(verified, &spec), "low-rank adapters");
    unsupported(Plain.merged_weights(), "low-rank adapters");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_count_adds_both_kinds_and_saturates() {
    let count = ParameterCount {
        trainable: 12,
        frozen: 30,
    };
    assert_eq!(count.total(), 42);
    let huge = ParameterCount {
        trainable: u64::MAX,
        frozen: 1,
    };
    assert_eq!(huge.total(), u64::MAX);
    assert_eq!(ParameterCount::default().total(), 0);
}
