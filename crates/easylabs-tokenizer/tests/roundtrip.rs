//! `decode(encode(text)) == text` for both tokenizers and every kind of text.

mod common;

use common::{Rng, never_cancel, roomy_limits};
use easylabs_tokenizer::{
    BpeConfig, BpeTokenizer, ByteTokenizer, DecodeOptions, InvalidUtf8, Tokenizer,
};

const SAMPLES: &[(&str, &str)] = &[
    (
        "ascii",
        "The quick brown fox jumps over the lazy dog. 0123456789 !?",
    ),
    ("umlauts", "Größenänderung: Äpfel, Öl, Übung, ß, é, ñ, ç"),
    ("emoji", "Hello 😀 world 🚀🚀 family 👨‍👩‍👧‍👦 flag 🇩🇪"),
    ("empty", ""),
    ("single character", "x"),
    (
        "newlines and tabs",
        "line one\r\nline two\n\n\tindented\u{0}nul",
    ),
    (
        "other scripts",
        "日本語のテキスト, 한국어, العربية, ελληνικά, русский",
    ),
    ("combining marks", "e\u{301} a\u{308} \u{200b}zero width"),
    ("special-looking text", "<bos> hello <eos> <pad> <unk>"),
];

fn byte_tokenizer() -> ByteTokenizer {
    ByteTokenizer::new(&["<bos>", "<eos>", "<pad>", "<unk>"], &roomy_limits()).unwrap()
}

fn bpe_tokenizer() -> BpeTokenizer {
    let corpus: Vec<&str> = SAMPLES.iter().map(|(_, text)| *text).collect();
    let config = BpeConfig {
        vocab_size: 400,
        special_tokens: ["<bos>", "<eos>", "<pad>", "<unk>"]
            .map(String::from)
            .to_vec(),
        min_pair_count: 1,
    };
    BpeTokenizer::train(corpus, &config, &roomy_limits(), &mut never_cancel()).unwrap()
}

fn assert_round_trip(tokenizer: &dyn Tokenizer, name: &str, text: &str) {
    let ids = tokenizer.encode(text);
    assert!(
        ids.iter().all(|&id| !tokenizer.specials().contains_id(id)),
        "{name}: encode must not produce special ids"
    );
    assert!(
        ids.iter()
            .all(|&id| usize::try_from(id).unwrap() < tokenizer.vocab_size()),
        "{name}: every id is inside the vocabulary"
    );
    assert_eq!(tokenizer.decode(&ids).unwrap(), text, "{name}");
}

#[test]
fn byte_tokenizer_round_trips_every_sample() {
    let tokenizer = byte_tokenizer();
    for (name, text) in SAMPLES {
        assert_round_trip(&tokenizer, name, text);
    }
}

#[test]
fn bpe_tokenizer_round_trips_every_sample() {
    let tokenizer = bpe_tokenizer();
    assert!(
        tokenizer.vocab_size() > 260,
        "the training must have merged"
    );
    for (name, text) in SAMPLES {
        assert_round_trip(&tokenizer, name, text);
    }
}

#[test]
fn byte_tokenizer_gives_one_token_per_byte() {
    let tokenizer = byte_tokenizer();
    assert_eq!(tokenizer.vocab_size(), 260);
    assert_eq!(tokenizer.encode("aé"), [97, 0xC3, 0xA9]);
    assert!(tokenizer.encode("").is_empty());
}

#[test]
fn a_very_long_word_round_trips_and_compresses() {
    let long_word = "abracadabra".repeat(20_000);
    let tokenizer = bpe_tokenizer();
    assert_round_trip(&tokenizer, "long word", &long_word);

    let trained = BpeTokenizer::train(
        [long_word.as_str()],
        &BpeConfig {
            vocab_size: 300,
            special_tokens: Vec::new(),
            min_pair_count: 2,
        },
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap();
    let ids = trained.encode(&long_word);
    assert_eq!(trained.decode(&ids).unwrap(), long_word);
    assert!(
        ids.len() * 8 < long_word.len(),
        "{} tokens for {} bytes",
        ids.len(),
        long_word.len()
    );
}

#[test]
fn one_long_run_of_one_character_round_trips() {
    let run = "a".repeat(100_000);
    let trained = BpeTokenizer::train(
        [run.as_str()],
        &BpeConfig {
            vocab_size: 300,
            special_tokens: Vec::new(),
            min_pair_count: 1,
        },
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap();
    let ids = trained.encode(&run);
    assert_eq!(trained.decode(&ids).unwrap(), run);
}

#[test]
fn a_text_the_tokenizer_never_saw_round_trips() {
    let tokenizer = bpe_tokenizer();
    let mut rng = Rng(7);
    let text = rng.text(500);
    assert_round_trip(&tokenizer, "unseen", &text);
}

#[test]
fn byte_tokenizer_reports_or_replaces_a_broken_byte_sequence() {
    let tokenizer = byte_tokenizer();
    // A lone first byte of a two-byte character, in the middle of text.
    let ids = [u32::from(b'a'), 0xC3, u32::from(b'b')];
    let error = tokenizer.decode(&ids).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-008");
    assert!(error.to_string().contains("valid UTF-8"), "{error}");

    let replace = DecodeOptions {
        invalid_utf8: InvalidUtf8::Replace,
        ..DecodeOptions::default()
    };
    assert_eq!(tokenizer.decode_with(&ids, &replace).unwrap(), "a\u{FFFD}b");
    assert_eq!(tokenizer.decode_lossy(&ids).unwrap(), "a\u{FFFD}b");
}

#[test]
fn bpe_tokenizer_reports_or_replaces_a_broken_byte_sequence() {
    let tokenizer = bpe_tokenizer();
    // The first half of "é" only: the id of a single byte, then a different character.
    let ids = [0xC3, u32::from(b'x')];
    assert_eq!(tokenizer.decode(&ids).unwrap_err().code(), "EL-TOK-008");
    assert_eq!(tokenizer.decode_lossy(&ids).unwrap(), "\u{FFFD}x");
}

#[test]
fn an_id_outside_the_vocabulary_is_an_error_for_both_tokenizers() {
    for tokenizer in [
        Box::new(byte_tokenizer()) as Box<dyn Tokenizer>,
        Box::new(bpe_tokenizer()),
    ] {
        let outside = u32::try_from(tokenizer.vocab_size()).unwrap();
        let error = tokenizer.decode(&[97, outside]).unwrap_err();
        assert_eq!(error.code(), "EL-TOK-007");
        assert!(error.to_string().contains(&outside.to_string()), "{error}");
        assert_eq!(
            tokenizer.decode_lossy(&[u32::MAX]).unwrap_err().code(),
            "EL-TOK-007"
        );
    }
}
