//! Measures the training time. Run on purpose, with the output shown:
//!
//! `cargo test -p easylabs-tokenizer --test timing -- --ignored --nocapture`
//!
//! Add `--release` for the time that counts: the test profile is not optimised.

mod common;

use common::{Rng, never_cancel, roomy_limits};
use easylabs_tokenizer::{BpeConfig, BpeTokenizer, Tokenizer};
use std::time::Instant;

const MERGES: usize = 1_000;

#[test]
#[ignore = "a measurement, not a check"]
fn time_for_text_of_growing_size_and_one_thousand_merges() {
    for target_bytes in [250_000, 1_000_000, 4_000_000] {
        let mut rng = Rng(2026);
        let text = rng.prose(100_000, 3_000, target_bytes);
        let config = BpeConfig {
            vocab_size: 256 + MERGES,
            special_tokens: Vec::new(),
            min_pair_count: 2,
        };
        let started = Instant::now();
        let tokenizer = BpeTokenizer::train(
            [text.as_str()],
            &config,
            &roomy_limits(),
            &mut never_cancel(),
        )
        .unwrap();
        let training = started.elapsed();
        assert_eq!(tokenizer.merges().len(), MERGES);

        let started = Instant::now();
        let ids = tokenizer.encode(&text);
        let encoding = started.elapsed();
        let started = Instant::now();
        let decoded = tokenizer.decode(&ids).unwrap();
        let decoding = started.elapsed();
        assert_eq!(decoded, text);
        println!(
            "{} bytes, {MERGES} merges: training {training:?}, encode {encoding:?}, decode {decoding:?}, {} tokens",
            text.len(),
            ids.len()
        );
    }
}
