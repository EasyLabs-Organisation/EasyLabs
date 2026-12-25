//! A session loads a checkpoint only once its checksum has been checked.

use easylabs_api::{Batch, EngineError, EvalReport, Session, StepReport};
use easylabs_ir::{VerifiedFile, Written, fingerprint, verify_file};
use std::{fs, io::Read, path::Path};

/// A session that keeps the bytes of the checkpoint it was given.
#[derive(Default)]
struct Remembering {
    loaded: Vec<u8>,
}

impl Session for Remembering {
    fn steps_done(&self) -> u64 {
        0
    }

    fn train_step(&mut self, _batch: &Batch) -> Result<StepReport, EngineError> {
        Err(EngineError::Unsupported {
            what: "training".into(),
        })
    }

    fn eval(&mut self, _batch: &Batch) -> Result<EvalReport, EngineError> {
        Err(EngineError::Unsupported {
            what: "evaluation".into(),
        })
    }

    fn save(&self, _path: &Path) -> Result<Written, EngineError> {
        Ok(Written {
            bytes: 0,
            left_over: None,
        })
    }

    fn load(&mut self, mut checkpoint: VerifiedFile) -> Result<(), EngineError> {
        checkpoint
            .read_to_end(&mut self.loaded)
            .map_err(|error| EngineError::Checkpoint {
                path: checkpoint.path().display().to_string(),
                reason: error.to_string(),
                cause: None,
            })?;
        Ok(())
    }
}

#[test]
fn a_session_is_given_the_checked_checkpoint_from_its_start() {
    let folder =
        std::env::temp_dir().join(format!("easylabs-api-checkpoint-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("step-2.bin");
    fs::write(&path, b"weights").unwrap();

    let mut session = Remembering::default();
    let checked = verify_file(&path, &fingerprint(b"weights"), None, 1_024).unwrap();
    session.load(checked).unwrap();
    assert_eq!(session.loaded, b"weights");

    // A checkpoint that was swapped never becomes a `VerifiedFile`, so it cannot be loaded.
    let swapped = verify_file(&path, &fingerprint(b"other"), None, 1_024).unwrap_err();
    assert_eq!(swapped.code(), "EL-IR-314");
    fs::remove_dir_all(&folder).unwrap();
}
