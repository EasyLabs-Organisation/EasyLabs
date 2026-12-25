//! A session of an engine as the model of the generation loop: the batch it is given and
//! what it has to answer.

mod common;

use common::{EOS, block_use, byte_tokenizer, settings, spelling_model};
use easylabs_api::{Batch, EngineError, EvalReport, HostTensor, HostValues, Session, StepReport};
use easylabs_decode::{BigramModel, Decoder, NextTokenModel, SessionModel, block_ids};
use easylabs_ir::VerifiedFile;
use std::{cell::RefCell, path::Path, rc::Rc};

/// A session that evaluates a bigram model at every position of the field `ids`, the way
/// a language model graph does: the output has the shape `[1, positions, vocabulary]`.
struct BigramSession {
    model: BigramModel,
    batches: Rc<RefCell<Vec<Vec<i64>>>>,
    flat: bool,
}

impl Session for BigramSession {
    fn steps_done(&self) -> u64 {
        0
    }

    fn train_step(&mut self, _batch: &Batch) -> Result<StepReport, EngineError> {
        Err(EngineError::Unsupported {
            what: "training".to_owned(),
        })
    }

    fn eval(&mut self, batch: &Batch) -> Result<EvalReport, EngineError> {
        let ids = batch.get("ids").ok_or_else(|| EngineError::Batch {
            field: "ids".to_owned(),
            reason: "is missing".to_owned(),
        })?;
        let HostValues::I64(values) = ids.values() else {
            return Err(EngineError::Batch {
                field: "ids".to_owned(),
                reason: "holds no whole numbers".to_owned(),
            });
        };
        assert_eq!(ids.shape(), [1, values.len()]);
        self.batches.borrow_mut().push(values.clone());
        let vocab = self.model.vocab_size();
        let mut logits = Vec::new();
        for end in 1..=values.len() {
            let context: Vec<u32> = values[..end].iter().map(|id| *id as u32).collect();
            let row = self
                .model
                .next_logits(&context)
                .map_err(|error| EngineError::Backend {
                    reason: error.to_string(),
                })?;
            logits.extend(row);
        }
        let shape = if self.flat {
            vec![values.len(), vocab]
        } else {
            vec![1, values.len(), vocab]
        };
        Ok(EvalReport {
            loss: None,
            outputs: vec![HostTensor::f32(shape, logits).unwrap()],
        })
    }

    fn save(&self, _path: &Path) -> Result<easylabs_ir::Written, EngineError> {
        Err(EngineError::Unsupported {
            what: "checkpoints".to_owned(),
        })
    }

    fn load(&mut self, _checkpoint: VerifiedFile) -> Result<(), EngineError> {
        Err(EngineError::Unsupported {
            what: "checkpoints".to_owned(),
        })
    }
}

#[test]
fn a_session_serves_as_the_model_of_the_generation_loop() {
    for flat in [false, true] {
        let batches = Rc::new(RefCell::new(Vec::new()));
        let session = BigramSession {
            model: spelling_model(&[0x42, 0xC3, 0xA4], 16),
            batches: batches.clone(),
            flat,
        };
        let mut model = SessionModel::new(Box::new(session), "ids", 0, 257, 4).unwrap();
        let tokenizer = byte_tokenizer();
        let registry = common::registry();
        let generated = Decoder::new(&mut model, &tokenizer, &registry)
            .generate(
                "xyB",
                &settings(block_use(block_ids::GREEDY, &[]), 0),
                &mut |_| {},
            )
            .unwrap();
        assert_eq!(generated.ids(), [0xC3, 0xA4, EOS]);
        assert_eq!(generated.text, "ä");
        // The session sees the last four tokens at most, as one batch row.
        let seen = batches.borrow();
        assert_eq!(seen[0], [0x78, 0x79, 0x42]);
        assert_eq!(seen[1], [0x78, 0x79, 0x42, 0xC3]);
        assert_eq!(seen[2], [0x79, 0x42, 0xC3, 0xA4]);
    }
}

#[test]
fn a_session_whose_answer_does_not_fit_is_reported() {
    let session = BigramSession {
        model: spelling_model(&[0x42, 0x43], 16),
        batches: Rc::default(),
        flat: false,
    };
    // The session has one output; asking for the second one cannot work.
    let mut model = SessionModel::new(Box::new(session), "ids", 1, 257, 4).unwrap();
    let error = model.next_logits(&[0x42]).unwrap_err();
    assert_eq!(error.code(), "EL-DECODE-301");

    let session = BigramSession {
        model: spelling_model(&[0x42, 0x43], 16),
        batches: Rc::default(),
        flat: false,
    };
    // A vocabulary of 300 does not match the 257 logits per position.
    let mut model = SessionModel::new(Box::new(session), "ids", 0, 300, 4).unwrap();
    assert_eq!(
        model.next_logits(&[0x42]).unwrap_err().code(),
        "EL-DECODE-301"
    );
    assert!(
        SessionModel::new(
            Box::new(BigramSession {
                model: spelling_model(&[0x42], 16),
                batches: Rc::default(),
                flat: false,
            }),
            "ids",
            0,
            257,
            0,
        )
        .is_err()
    );
}
