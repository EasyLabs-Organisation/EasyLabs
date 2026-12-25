//! The bound on the bytes of the whole vocabulary:
//! a small file must not be able to make the vocabulary take gigabytes.

mod common;

use common::{never_cancel, roomy_limits};
use easylabs_tokenizer::{AnyTokenizer, BpeConfig, BpeTokenizer, TokenizerLimits};

/// Merge 0 joins `a` with `a`; every further merge doubles the token before it.
fn doublings(count: u32) -> Vec<[u32; 2]> {
    (0..count)
        .map(|index| {
            if index == 0 {
                [97, 97]
            } else {
                [255 + index, 255 + index]
            }
        })
        .collect()
}

/// Limits that refuse nothing the types can hold, so that a test can set the one bound it is
/// about. (`easylabs-tokenizer` has no such value; the caller decides.)
fn no_bounds() -> TokenizerLimits {
    TokenizerLimits {
        max_text_bytes: usize::MAX,
        max_vocab_size: usize::MAX,
        max_token_bytes: usize::MAX,
        max_vocabulary_bytes: usize::MAX,
        max_special_name_bytes: usize::MAX,
        max_file_bytes: u64::MAX,
    }
}

fn the_bytes_of_all_tokens(tokenizer: &BpeTokenizer) -> usize {
    (0..u32::try_from(256 + tokenizer.merges().len()).unwrap())
        .map(|id| tokenizer.token_bytes(id).map_or(0, <[u8]>::len))
        .sum()
}

#[test]
fn many_tokens_under_the_token_bound_are_refused_by_the_vocabulary_bound() {
    // The smaller form of such a file: every token stays under 1 MiB, but
    // together they would take far more than 16 MiB.
    let mut merges = doublings(19); // ids 256..=274; 273 has 256 KiB, 274 has 512 KiB
    merges.extend((0..256).map(|byte| [273, byte])); // ids 275..=530
    merges.extend((0..256).map(|byte| [274, byte])); // ids 531..=786
    merges.extend((0..100).map(|index| [275 + index % 10, 531 + index / 10]));
    let limits = TokenizerLimits {
        max_token_bytes: 1 << 20,
        max_vocabulary_bytes: 16 << 20,
        ..roomy_limits()
    };
    let error = BpeTokenizer::from_merges(&[] as &[&str], &merges, &limits).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-201");
    assert!(error.to_string().contains(&(16_usize << 20).to_string()));
}

#[test]
fn unbounded_limits_with_a_vocabulary_bound_give_an_error_instead_of_an_abort() {
    // 45 doublings would ask for a token of 2^46 bytes (64 TiB).
    let limits = TokenizerLimits {
        max_vocabulary_bytes: 64 << 20,
        ..no_bounds()
    };
    let error = BpeTokenizer::from_merges(&[] as &[&str], &doublings(45), &limits).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-201");
}

#[test]
fn the_bound_counts_the_byte_tokens_and_every_merged_token() {
    // 256 bytes, then "ab" (2) and "abc" (3): 261 bytes in all.
    let merges = [[97, 98], [256, 99]];
    let exact = TokenizerLimits {
        max_vocabulary_bytes: 261,
        ..roomy_limits()
    };
    let tokenizer = BpeTokenizer::from_merges(&[] as &[&str], &merges, &exact).unwrap();
    assert_eq!(the_bytes_of_all_tokens(&tokenizer), 261);
    let one_less = TokenizerLimits {
        max_vocabulary_bytes: 260,
        ..roomy_limits()
    };
    let error = BpeTokenizer::from_merges(&[] as &[&str], &merges, &one_less).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-201");
    let below_the_bytes = TokenizerLimits {
        max_vocabulary_bytes: 255,
        ..roomy_limits()
    };
    let error = BpeTokenizer::from_merges(&[] as &[&str], &[], &below_the_bytes).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-201");
}

#[test]
fn a_file_is_held_to_the_vocabulary_bound() {
    let text = br#"{"schema_version":1,"kind":"bpe","special_tokens":[],"merges":[[97,97],[256,256],[257,257]]}"#;
    let roomy = AnyTokenizer::from_json(text, &roomy_limits());
    assert!(roomy.is_ok());
    let tight = TokenizerLimits {
        max_vocabulary_bytes: 256 + 2 + 4,
        ..roomy_limits()
    };
    let error = AnyTokenizer::from_json(text, &tight)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code(), "EL-TOK-201");
}

#[test]
fn training_stops_merging_at_the_vocabulary_bound() {
    let text = "abcdefgh ".repeat(400);
    let config = BpeConfig {
        vocab_size: 300,
        special_tokens: Vec::new(),
        min_pair_count: 1,
    };
    let limits = TokenizerLimits {
        max_vocabulary_bytes: 256 + 12,
        ..roomy_limits()
    };
    let tokenizer =
        BpeTokenizer::train([text.as_str()], &config, &limits, &mut never_cancel()).unwrap();
    assert!(!tokenizer.merges().is_empty());
    assert!(the_bytes_of_all_tokens(&tokenizer) <= 256 + 12);
    // Without the bound, the same training goes on.
    let free = BpeTokenizer::train(
        [text.as_str()],
        &config,
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap();
    assert!(the_bytes_of_all_tokens(&free) > 256 + 12);
}
