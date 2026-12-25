//! A sampler is held to its vocabulary at every probe point, not only at the first.

mod common;

use common::{reference_ops, sampler_example};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckSettings, Ops, Sampler,
    TensorHandle, check_block,
};
use std::sync::atomic::{AtomicU32, Ordering};

/// Chooses [0, 0, 0], except in the third and fourth call, the run and the repeated run
/// of the second probe point, where it chooses [0, 5, 0]: deterministic for every seed,
/// but 5 lies outside a vocabulary of 5.
struct LateBeyond(&'static AtomicU32);

impl Sampler for LateBeyond {
    fn sample(
        &mut self,
        ops: &mut dyn Ops,
        _logits: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        let call = self.0.fetch_add(1, Ordering::Relaxed);
        let middle = if (2..4).contains(&call) { 5 } else { 0 };
        Ok(ops.tensor_i64(&[3], &[0, middle, 0])?)
    }
}

#[test]
fn a_token_outside_the_vocabulary_at_a_later_probe_point_is_refused() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    let block = Block {
        spec: BlockSpec::native(
            "test.late_beyond",
            BlockKind::Sampler,
            "Late beyond",
            "Chooses a token outside the vocabulary at the second point.",
        ),
        example: sampler_example(),
        factory: BlockFactory::sampler(|_| Ok(Box::new(LateBeyond(&CALLS)))),
    };

    let error = check_block(&block, &mut reference_ops, &CheckSettings::default()).unwrap_err();

    assert_eq!(error.code(), "EL-API-303", "{error}");
    assert!(
        error
            .to_string()
            .ends_with("it chose the token 5, the vocabulary has 5 entries"),
        "{error}"
    );
}
