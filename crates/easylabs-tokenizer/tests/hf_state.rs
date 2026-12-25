//! A call that fails leaves the tokenizer exactly as it was: the same ids, the same lookups,
//! the same fingerprint, and the same ids for every text as a tokenizer on which the failed
//! call was never made. A call that fails after part of its work must not keep that part.

mod common;
mod hf_common;

use common::{Rng, never_cancel, roomy_limits};
use easylabs_tokenizer::{
    BpeConfig, BpeTokenizer, HfAddedToken, HfLimits, HfTokenizer, SpecialTokenText, Tokenizer,
    TokenizerConfig, TokenizerError,
};
use hf_common::{Fixture, roomy};
use std::ops::ControlFlow;

fn token(id: u32, content: &str) -> HfAddedToken {
    HfAddedToken {
        id,
        content: content.to_owned(),
        single_word: false,
        lstrip: false,
        rstrip: false,
        normalized: false,
        special: true,
    }
}

fn config(tokens: Vec<HfAddedToken>) -> TokenizerConfig {
    let mut config = TokenizerConfig::default();
    config.added_tokens = tokens;
    config
}

/// The texts every snapshot encodes: the contents of all tokens the cases add, alone, next
/// to each other and inside words, and text that NFC changes.
const PROBES: &[&str] = &[
    "",
    "<x>",
    "<y>",
    "<z>",
    "<w>",
    "a<x>b<y>c<z>d",
    "<x><x> <y>",
    "e\u{301} \u{e9} <x>\u{e9} k\u{301} \u{1e31}",
    "plain text, 123",
    "<|old|> and <|old|>x",
];

/// Everything a caller can observe of a tokenizer.
#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    size: usize,
    fingerprint: String,
    added: Vec<HfAddedToken>,
    ids: Vec<(Option<String>, Option<u32>, bool, String)>,
    lookups: Vec<Option<u32>>,
    encoded: Vec<(Vec<u32>, Vec<u32>)>,
}

fn snapshot(tokenizer: &HfTokenizer) -> Snapshot {
    let size = tokenizer.vocab_size();
    // Two ids beyond the end, to see that no id appeared there.
    let ids = (0..u32::try_from(size).unwrap() + 2)
        .map(|id| {
            let text = tokenizer.token(id).map(str::to_owned);
            let back = text.as_deref().and_then(|text| tokenizer.id(text));
            let decoded = tokenizer
                .decode(&[id])
                .unwrap_or_else(|error| error.code().to_owned());
            (text, back, tokenizer.is_special(id), decoded)
        })
        .collect();
    let lookups = [
        "<x>", "<y>", "<z>", "<w>", "k\u{301}", "\u{1e31}", "<|old|>",
    ]
    .into_iter()
    .map(|text| tokenizer.id(text))
    .collect();
    let encoded = PROBES
        .iter()
        .map(|text| {
            (
                tokenizer.encode(text, SpecialTokenText::Recognize).unwrap(),
                tokenizer.encode(text, SpecialTokenText::AsText).unwrap(),
            )
        })
        .collect();
    Snapshot {
        size,
        fingerprint: tokenizer.fingerprint().to_owned(),
        added: tokenizer.added_tokens().to_vec(),
        ids,
        lookups,
        encoded,
    }
}

/// A GPT-2 style tokenizer with the 256 bytes and one added token from the file.
fn gpt2_fixture() -> Fixture {
    Fixture::gpt2().added(256, "<|old|>", true, false)
}

/// The same with NFC as normalizer.
fn nfc_fixture() -> Fixture {
    Fixture::qwen().added(256, "<|old|>", true, false)
}

/// Runs `failing` on a fresh tokenizer, checks that it fails with `code` and changes
/// nothing, then checks that `good` afterwards gives what `good` gives on a fresh tokenizer.
fn check(
    fixture: &Fixture,
    limits: &HfLimits,
    failing: &TokenizerConfig,
    code: &str,
    good: &TokenizerConfig,
) {
    let bytes = fixture.bytes();
    let mut tokenizer = HfTokenizer::from_json(&bytes, limits).unwrap();
    let before = snapshot(&tokenizer);
    let error: TokenizerError = tokenizer.add_config_tokens(failing).unwrap_err();
    assert_eq!(error.code(), code, "{error}");
    assert_eq!(
        snapshot(&tokenizer),
        before,
        "the failed call ({error}) changed the tokenizer"
    );
    tokenizer.add_config_tokens(good).unwrap();
    let mut fresh = HfTokenizer::from_json(&bytes, limits).unwrap();
    fresh.add_config_tokens(good).unwrap();
    assert_eq!(snapshot(&tokenizer), snapshot(&fresh));
}

#[test]
fn a_wrong_id_after_a_good_token_changes_nothing() {
    // <x> would be 257 and is stated so; <y> would be 258 but states 259.
    let failing = config(vec![token(257, "<x>"), token(259, "<y>")]);
    let good = config(vec![token(257, "<x>")]);
    check(&gpt2_fixture(), &roomy(), &failing, "EL-TOK-211", &good);
}

#[test]
fn other_flags_for_a_known_token_after_a_good_token_change_nothing() {
    let mut other = token(256, "<|old|>");
    other.lstrip = true;
    let failing = config(vec![token(257, "<x>"), other]);
    let good = config(vec![token(257, "<x>")]);
    check(&gpt2_fixture(), &roomy(), &failing, "EL-TOK-202", &good);
}

#[test]
fn single_word_after_a_good_token_changes_nothing() {
    let mut word = token(258, "<y>");
    word.single_word = true;
    let failing = config(vec![token(257, "<x>"), word]);
    let good = config(vec![token(257, "<x>")]);
    check(&gpt2_fixture(), &roomy(), &failing, "EL-TOK-202", &good);
}

#[test]
fn too_many_ids_after_a_good_token_change_nothing() {
    let limits = HfLimits {
        max_vocab_size: 258,
        ..roomy()
    };
    let failing = config(vec![token(257, "<x>"), token(258, "<y>")]);
    let good = config(vec![token(257, "<x>")]);
    check(&gpt2_fixture(), &limits, &failing, "EL-TOK-204", &good);
}

#[test]
fn an_empty_token_after_a_good_token_changes_nothing() {
    let failing = config(vec![token(257, "<x>"), token(258, "")]);
    let good = config(vec![token(257, "<x>")]);
    check(&gpt2_fixture(), &roomy(), &failing, "EL-TOK-203", &good);
}

#[test]
fn the_bytes_of_all_tokens_stay_within_the_bound() {
    // The 256 byte tokens take 418 bytes in UTF-8, "<|old|>" 7 more: the bound leaves
    // room for "<x>" (3 bytes) but not for "<y>" as well.
    let fixture = gpt2_fixture();
    let exact: usize = fixture.vocab().iter().map(String::len).sum::<usize>() + 7;
    assert_eq!(exact, 425);
    let limits = HfLimits {
        max_vocabulary_bytes: exact + 3,
        ..roomy()
    };
    let failing = config(vec![token(257, "<x>"), token(258, "<y>")]);
    let good = config(vec![token(257, "<x>")]);
    check(&fixture, &limits, &failing, "EL-TOK-201", &good);
}

#[test]
fn a_token_longer_than_the_bound_changes_nothing() {
    let limits = HfLimits {
        max_token_bytes: 7,
        ..roomy()
    };
    let failing = config(vec![token(257, "<x>"), token(258, "<toolong>")]);
    let good = config(vec![token(257, "<x>")]);
    check(&gpt2_fixture(), &limits, &failing, "EL-TOK-205", &good);
}

#[test]
fn two_tokens_that_normalize_to_the_same_text_change_nothing() {
    // With NFC, "k" + U+0301 and U+1E31 are looked for as the same text, so the second
    // cannot be added; this is found only after the ids were given out. (U+00E9 would not
    // do: it is the byte-level token of the byte 0xE9 and keeps its id in the model.)
    let normalized = |id, content: &str| HfAddedToken {
        normalized: true,
        special: false,
        ..token(id, content)
    };
    let failing = config(vec![
        token(257, "<x>"),
        normalized(258, "k\u{301}"),
        normalized(259, "\u{1e31}"),
    ]);
    let good = config(vec![token(257, "<x>"), normalized(258, "k\u{301}")]);
    check(&nfc_fixture(), &roomy(), &failing, "EL-TOK-206", &good);
}

#[test]
fn a_failed_call_on_a_tokenizer_with_config_tokens_changes_nothing() {
    // The same, one step later: the tokenizer already holds tokens of a config.
    let bytes = gpt2_fixture().bytes();
    let first = config(vec![token(257, "<x>")]);
    let mut tokenizer = HfTokenizer::from_json(&bytes, &roomy()).unwrap();
    tokenizer.add_config_tokens(&first).unwrap();
    let before = snapshot(&tokenizer);
    let failing = config(vec![token(258, "<y>"), token(260, "<z>")]);
    assert_eq!(
        tokenizer.add_config_tokens(&failing).unwrap_err().code(),
        "EL-TOK-211"
    );
    assert_eq!(snapshot(&tokenizer), before);
    let second = config(vec![token(258, "<y>"), token(259, "<z>")]);
    tokenizer.add_config_tokens(&second).unwrap();
    let mut fresh = HfTokenizer::from_json(&bytes, &roomy()).unwrap();
    fresh.add_config_tokens(&first).unwrap();
    fresh.add_config_tokens(&second).unwrap();
    assert_eq!(snapshot(&tokenizer), snapshot(&fresh));
}

#[test]
fn a_cancelled_or_refused_training_leaves_nothing_behind() {
    // Training builds a new tokenizer and holds no state between calls: after a training
    // that was cancelled and one that was refused, the same training gives the same
    // tokenizer, bit for bit.
    let text = Rng(7).prose(400, 60, 6_000);
    let config = BpeConfig {
        vocab_size: 256 + 40,
        special_tokens: vec!["<eos>".to_owned()],
        min_pair_count: 2,
    };
    let limits = roomy_limits();
    let direct =
        BpeTokenizer::train([text.as_str()], &config, &limits, &mut never_cancel()).unwrap();
    let mut calls = 0;
    let cancelled = BpeTokenizer::train([text.as_str()], &config, &limits, &mut |_| {
        calls += 1;
        if calls > 3 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    assert_eq!(cancelled.unwrap_err().code(), "EL-TOK-010");
    let tight = easylabs_tokenizer::TokenizerLimits {
        max_text_bytes: 10,
        ..limits
    };
    let refused = BpeTokenizer::train([text.as_str()], &config, &tight, &mut never_cancel());
    assert_eq!(refused.unwrap_err().code(), "EL-TOK-001");
    let again =
        BpeTokenizer::train([text.as_str()], &config, &limits, &mut never_cancel()).unwrap();
    assert_eq!(again.merges(), direct.merges());
    assert_eq!(again.fingerprint(), direct.fingerprint());
    assert_eq!(again.encode(&text), direct.encode(&text));
}
