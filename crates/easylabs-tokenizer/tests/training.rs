//! Training a BPE tokenizer: determinism, the rule for ties, stopping, cancelling, bounds.

mod common;

use common::{Rng, never_cancel, roomy_limits};
use easylabs_tokenizer::{
    BpeConfig, BpeTokenizer, Tokenizer, TokenizerLimits, TrainProgress, TrainStage,
};
use std::ops::ControlFlow;

fn config(vocab_size: usize, min_pair_count: u32) -> BpeConfig {
    BpeConfig {
        vocab_size,
        special_tokens: Vec::new(),
        min_pair_count,
    }
}

fn train(texts: &[&str], config: &BpeConfig) -> BpeTokenizer {
    BpeTokenizer::train(
        texts.iter().copied(),
        config,
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap()
}

#[test]
fn two_runs_give_the_same_merges_and_the_same_fingerprint() {
    let mut rng = Rng(11);
    let text = rng.prose(4_000, 300, 20_000);
    let first = train(&[&text], &config(600, 2));
    let second = train(&[&text], &config(600, 2));
    assert_eq!(first.merges(), second.merges());
    assert_eq!(first.fingerprint(), second.fingerprint());
    assert_eq!(first.fingerprint().len(), 64);
    assert_eq!(first.vocab_size(), 600);
}

#[test]
fn the_fingerprint_follows_the_content() {
    let mut rng = Rng(12);
    let text = rng.prose(2_000, 200, 10_000);
    let small = train(&[&text], &config(300, 2));
    let large = train(&[&text], &config(301, 2));
    assert_ne!(small.fingerprint(), large.fingerprint());
}

#[test]
fn the_most_frequent_pair_is_merged_first() {
    let tokenizer = train(&["ab ab ab cd"], &config(257, 1));
    assert_eq!(tokenizer.merges(), [[97, 98]]);
}

#[test]
fn a_tie_goes_to_the_smaller_left_id_and_then_the_smaller_right_id() {
    // Every pair of "abcd" occurs once. (a,b) has the smallest left id; then, with "ab" as
    // a new token (id 256, larger than every byte), (c,d) is the smaller of what is left.
    let tokenizer = train(&["abcd"], &config(258, 1));
    assert_eq!(tokenizer.merges(), [[97, 98], [99, 100]]);

    // "xa xb": the pairs (x,a) and (x,b) differ only in the right id; (a,' ') and others
    // have a larger left id than ' ' (32). The smallest left id is ' ' with right id 'x'.
    let tokenizer = train(&["xa xb"], &config(257, 1));
    assert_eq!(tokenizer.merges(), [[32, 120]]);
    let tokenizer = train(&["xa"], &config(257, 1));
    assert_eq!(tokenizer.merges(), [[120, 97]]);
}

#[test]
fn a_tie_does_not_depend_on_the_order_of_the_text() {
    // The pairs (x,y) and (a,b) occur once each, whichever comes first.
    let first = train(&["xy", "ab"], &config(257, 1));
    let second = train(&["ab", "xy"], &config(257, 1));
    assert_eq!(first.merges(), [[97, 98]]);
    assert_eq!(second.merges(), [[97, 98]]);

    // The same texts in another order give the same tokenizer, all the way.
    let one = train(&["ab ab", "cd cd", "ef ef ef"], &config(280, 1));
    let two = train(&["ef ef ef", "ab ab", "cd cd"], &config(280, 1));
    assert_eq!(one.merges(), two.merges());
    assert_eq!(one.fingerprint(), two.fingerprint());
}

#[test]
fn overlapping_occurrences_count_separately_and_merge_from_the_left() {
    // "aaaa" has the pair (a,a) at three places; merging from the left gives "aa" "aa".
    let tokenizer = train(&["aaaa"], &config(258, 1));
    assert_eq!(tokenizer.merges(), [[97, 97], [256, 256]]);
    assert_eq!(tokenizer.encode("aaaa"), [257]);
    assert_eq!(tokenizer.encode("aaa"), [256, 97]);
    assert_eq!(tokenizer.encode("aaaaa"), [257, 97]);
}

#[test]
fn pairs_below_the_minimum_count_are_not_merged() {
    let tokenizer = train(&["abcd"], &config(300, 2));
    assert!(tokenizer.merges().is_empty());
    assert_eq!(tokenizer.vocab_size(), 256);

    let tokenizer = train(&["ab ab cd"], &config(300, 2));
    // (a,b) occurs twice. After it is merged, ("ab",' ') occurs twice as well; nothing else
    // occurs twice.
    assert_eq!(tokenizer.merges(), [[97, 98], [256, 32]]);
}

#[test]
fn training_stops_early_when_no_pair_is_left() {
    let tokenizer = train(&["abab"], &config(1_000, 1));
    assert!(tokenizer.vocab_size() < 1_000);
    assert_eq!(tokenizer.encode("abab"), [257]);
}

#[test]
fn an_empty_corpus_gives_a_tokenizer_without_merges() {
    let tokenizer = train(&[], &config(500, 1));
    assert_eq!(tokenizer.vocab_size(), 256);
    let tokenizer = train(&["", ""], &config(500, 1));
    assert_eq!(tokenizer.vocab_size(), 256);
}

#[test]
fn merges_do_not_cross_the_border_between_texts() {
    let tokenizer = train(&["a", "b", "a", "b"], &config(300, 1));
    assert!(tokenizer.merges().is_empty());
    let joined = train(&["abab"], &config(300, 1));
    assert!(!joined.merges().is_empty());
}

#[test]
fn the_target_size_counts_bytes_special_tokens_and_merges() {
    let mut rng = Rng(5);
    let text = rng.prose(3_000, 200, 10_000);
    let mut with_specials = config(300, 1);
    with_specials.special_tokens = vec!["<bos>".into(), "<eos>".into()];
    let tokenizer = train(&[&text], &with_specials);
    assert_eq!(tokenizer.vocab_size(), 300);
    assert_eq!(tokenizer.merges().len(), 300 - 258);
    assert_eq!(tokenizer.specials().len(), 2);
    assert_eq!(tokenizer.special_id("<eos>"), Some(257));
}

#[test]
fn a_target_below_bytes_plus_special_tokens_is_refused() {
    let mut small = config(257, 1);
    small.special_tokens = vec!["<a>".into(), "<b>".into()];
    let error =
        BpeTokenizer::train(["x"], &small, &roomy_limits(), &mut never_cancel()).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-003");
}

#[test]
fn bounds_come_from_the_caller() {
    let limits = TokenizerLimits {
        max_text_bytes: 10,
        max_vocab_size: 300,
        ..roomy_limits()
    };
    let too_much_text = BpeTokenizer::train(
        ["0123456789a"],
        &config(260, 1),
        &limits,
        &mut never_cancel(),
    )
    .unwrap_err();
    assert_eq!(too_much_text.code(), "EL-TOK-001");

    let across_texts = BpeTokenizer::train(
        ["012345", "6789a"],
        &config(260, 1),
        &limits,
        &mut never_cancel(),
    )
    .unwrap_err();
    assert_eq!(across_texts.code(), "EL-TOK-001");

    let too_large_vocabulary =
        BpeTokenizer::train(["x"], &config(301, 1), &limits, &mut never_cancel()).unwrap_err();
    assert_eq!(too_large_vocabulary.code(), "EL-TOK-002");

    // Exactly at the bound is fine.
    BpeTokenizer::train(
        ["0123456789"],
        &config(300, 1),
        &limits,
        &mut never_cancel(),
    )
    .unwrap();
}

#[test]
fn no_token_grows_beyond_the_byte_limit_of_the_caller() {
    let limits = TokenizerLimits {
        max_token_bytes: 4,
        ..roomy_limits()
    };
    let text = "abcdefgh".repeat(500);
    let tokenizer = BpeTokenizer::train(
        [text.as_str()],
        &config(400, 1),
        &limits,
        &mut never_cancel(),
    )
    .unwrap();
    let longest = (0..tokenizer.vocab_size())
        .filter_map(|id| tokenizer.token_bytes(u32::try_from(id).unwrap()))
        .map(<[u8]>::len)
        .max()
        .unwrap();
    assert_eq!(longest, 4);
    assert_eq!(tokenizer.decode(&tokenizer.encode(&text)).unwrap(), text);
}

#[test]
fn progress_is_reported_and_training_can_be_cancelled() {
    let mut rng = Rng(3);
    let text = rng.prose(2_000, 150, 8_000);
    let mut seen: Vec<(TrainStage, usize)> = Vec::new();
    let mut observer = |progress: &TrainProgress| {
        seen.push((progress.stage, progress.merges_done));
        assert_eq!(progress.merges_wanted, 100);
        ControlFlow::Continue(())
    };
    let tokenizer = BpeTokenizer::train(
        [text.as_str()],
        &config(356, 1),
        &roomy_limits(),
        &mut observer,
    )
    .unwrap();
    assert_eq!(tokenizer.merges().len(), 100);
    assert_eq!(seen.first(), Some(&(TrainStage::Reading, 0)));
    assert!(seen.contains(&(TrainStage::Counting, 0)));
    let merging: Vec<usize> = seen
        .iter()
        .filter(|(stage, _)| *stage == TrainStage::Merging)
        .map(|(_, done)| *done)
        .collect();
    assert_eq!(merging, (0..100).collect::<Vec<_>>());

    let mut calls = 0;
    let mut cancel_after_three_merges = |progress: &TrainProgress| {
        calls += 1;
        if progress.merges_done >= 3 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let error = BpeTokenizer::train(
        [text.as_str()],
        &config(356, 1),
        &roomy_limits(),
        &mut cancel_after_three_merges,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-TOK-010");
    assert!(error.to_string().contains('3'), "{error}");
    assert!(
        calls < 20,
        "cancelling must stop the work, saw {calls} calls"
    );
}

#[test]
fn training_can_be_cancelled_before_it_reads_anything() {
    let error = BpeTokenizer::train(
        ["some text"],
        &config(300, 1),
        &roomy_limits(),
        &mut |_: &TrainProgress| ControlFlow::Break(()),
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-TOK-010");
}

#[test]
fn special_token_names_are_checked_before_training() {
    for (names, code) in [
        (vec![String::new()], "EL-TOK-004"),
        (vec!["<a>".to_owned(), "<a>".to_owned()], "EL-TOK-005"),
        (vec!["x".repeat(65)], "EL-TOK-006"),
    ] {
        let mut bad = config(300, 1);
        bad.special_tokens = names;
        let error =
            BpeTokenizer::train(["abab"], &bad, &roomy_limits(), &mut never_cancel()).unwrap_err();
        assert_eq!(error.code(), code, "{error}");
    }
}
