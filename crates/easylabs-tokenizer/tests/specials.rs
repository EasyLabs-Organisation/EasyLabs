//! Special tokens: data chosen by the user, never produced by encoding text.

mod common;

use common::{never_cancel, roomy_limits};
use easylabs_tokenizer::{
    BpeConfig, BpeTokenizer, ByteTokenizer, DecodeOptions, SpecialDecoding, Specials, Tokenizer,
    TokenizerLimits,
};

const NAMES: [&str; 4] = ["<bos>", "<eos>", "<pad>", "<unk>"];

fn trained(vocab_size: usize) -> BpeTokenizer {
    let text = "<bos> the cat <eos> <pad> the <unk> hat <bos> the cat <eos> ".repeat(20);
    let config = BpeConfig {
        vocab_size,
        special_tokens: NAMES.map(String::from).to_vec(),
        min_pair_count: 1,
    };
    BpeTokenizer::train(
        [text.as_str()],
        &config,
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap()
}

#[test]
fn special_tokens_follow_the_bytes_in_the_order_given() {
    let tokenizer = ByteTokenizer::new(&NAMES, &roomy_limits()).unwrap();
    assert_eq!(tokenizer.vocab_size(), 260);
    assert_eq!(tokenizer.special_id("<bos>"), Some(256));
    assert_eq!(tokenizer.special_id("<unk>"), Some(259));
    assert_eq!(tokenizer.special_id("<other>"), None);
    assert_eq!(tokenizer.specials().name(258), Some("<pad>"));
    assert_eq!(tokenizer.specials().name(255), None);
    assert_eq!(tokenizer.specials().name(260), None);
    assert!(tokenizer.specials().contains_id(257));
    assert!(!tokenizer.specials().contains_id(97));
    let listed: Vec<(u32, &str)> = tokenizer.specials().iter().collect();
    assert_eq!(listed[0], (256, "<bos>"));
    assert_eq!(listed.len(), 4);
}

#[test]
fn the_names_are_the_choice_of_the_user() {
    let tokenizer =
        ByteTokenizer::new(&["<|endoftext|>", "[PAD]", "ünï"], &roomy_limits()).unwrap();
    assert_eq!(tokenizer.special_id("[PAD]"), Some(257));
    assert_eq!(tokenizer.special_id("ünï"), Some(258));
    let none: [&str; 0] = [];
    let plain = ByteTokenizer::new(&none, &roomy_limits()).unwrap();
    assert_eq!(plain.vocab_size(), 256);
    assert!(plain.specials().is_empty());
}

#[test]
fn text_that_looks_like_a_special_token_stays_plain_text() {
    let byte = ByteTokenizer::new(&NAMES, &roomy_limits()).unwrap();
    let bpe = trained(330);
    for tokenizer in [&byte as &dyn Tokenizer, &bpe] {
        for text in ["<bos>", "<eos><eos>", "a <pad> b", "<unk"] {
            let ids = tokenizer.encode(text);
            assert!(
                ids.iter().all(|&id| !tokenizer.specials().contains_id(id)),
                "{text:?} -> {ids:?}"
            );
            assert_eq!(tokenizer.decode(&ids).unwrap(), text);
        }
    }
}

#[test]
fn no_merge_ever_involves_a_special_token() {
    let tokenizer = trained(400);
    for pair in tokenizer.merges() {
        for token in pair {
            assert!(!tokenizer.specials().contains_id(*token), "{pair:?}");
        }
    }
}

#[test]
fn special_ids_do_not_move_when_the_vocabulary_grows() {
    let small = trained(300);
    let large = trained(400);
    for name in NAMES {
        assert_eq!(small.special_id(name), large.special_id(name), "{name}");
    }
    assert_eq!(small.special_id("<bos>"), Some(256));
    // The first merged token comes right after the special tokens.
    assert_eq!(small.token_bytes(260).map(<[u8]>::len), Some(2));
}

#[test]
fn decoding_skips_special_tokens_or_reports_them() {
    let tokenizer = trained(330);
    let bos = tokenizer.special_id("<bos>").unwrap();
    let eos = tokenizer.special_id("<eos>").unwrap();
    let mut ids = vec![bos];
    ids.extend(tokenizer.encode("the cat"));
    ids.push(eos);
    assert_eq!(tokenizer.decode(&ids).unwrap(), "the cat");

    let strict = DecodeOptions {
        specials: SpecialDecoding::Error,
        ..DecodeOptions::default()
    };
    let error = tokenizer.decode_with(&ids, &strict).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-009");
    assert!(error.to_string().contains(&bos.to_string()), "{error}");
    // Without special ids the strict option decodes as usual.
    let plain = tokenizer.encode("the hat");
    assert_eq!(tokenizer.decode_with(&plain, &strict).unwrap(), "the hat");
}

#[test]
fn a_skipped_special_token_does_not_split_a_character() {
    let tokenizer = ByteTokenizer::new(&["<x>"], &roomy_limits()).unwrap();
    let ids = [0xC3, 256, 0xA9];
    assert_eq!(tokenizer.decode(&ids).unwrap(), "é");
}

#[test]
fn bad_special_token_names_are_refused() {
    let limits = roomy_limits();
    assert_eq!(
        Specials::new(&["a", ""], &limits).unwrap_err().code(),
        "EL-TOK-004"
    );
    assert_eq!(
        Specials::new(&["a", "b", "a"], &limits).unwrap_err().code(),
        "EL-TOK-005"
    );
    let long = "x".repeat(limits.max_special_name_bytes + 1);
    assert_eq!(
        Specials::new(&[long.as_str()], &limits).unwrap_err().code(),
        "EL-TOK-006"
    );
    assert!(Specials::new(&[&long[1..]], &limits).is_ok());
    assert_eq!(
        ByteTokenizer::new(&["a", "a"], &limits).unwrap_err().code(),
        "EL-TOK-005"
    );
}

#[test]
fn too_many_special_tokens_for_the_vocabulary_bound_are_refused() {
    let limits = TokenizerLimits {
        max_vocab_size: 258,
        ..roomy_limits()
    };
    assert!(ByteTokenizer::new(&["a", "b"], &limits).is_ok());
    let error = ByteTokenizer::new(&["a", "b", "c"], &limits).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-002");
}

#[test]
fn text_is_bounded_by_the_caller_when_encoding_within_limits() {
    let limits = TokenizerLimits {
        max_text_bytes: 5,
        ..roomy_limits()
    };
    let tokenizer = ByteTokenizer::new(&NAMES, &limits).unwrap();
    assert_eq!(tokenizer.encode_within("abcde", &limits).unwrap().len(), 5);
    let error = tokenizer.encode_within("abcdef", &limits).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-001");
}

#[test]
fn a_special_token_listed_twice_is_shown_shortened_and_without_hidden_characters() {
    let name = format!("\u{1b}[2J{}", "x".repeat(200));
    let names = [name.as_str(), name.as_str()];
    let limits = TokenizerLimits {
        max_special_name_bytes: 1_000,
        ..roomy_limits()
    };
    let error = Specials::new(&names, &limits).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-005");
    let message = error.to_string();
    assert!(!message.contains('\u{1b}'), "{message:?}");
    assert!(message.len() < 200, "{message}");
}
