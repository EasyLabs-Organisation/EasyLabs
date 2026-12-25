//! Encoding and decoding with hand-made files of the Hugging Face library `tokenizers`: the
//! rules of byte-level BPE, the added tokens, and the structure every tokenizer must have.

mod common;
mod hf_common;

use common::Rng;
use easylabs_tokenizer::{HfDecodeOptions, HfTokenizer, InvalidUtf8, SpecialTokenText};
use hf_common::{Fixture, byte_level, roomy, texts};

const RECOGNIZE: SpecialTokenText = SpecialTokenText::Recognize;
const AS_TEXT: SpecialTokenText = SpecialTokenText::AsText;

fn load(fixture: &Fixture) -> HfTokenizer {
    HfTokenizer::from_json(&fixture.bytes(), &roomy()).unwrap()
}

fn bytes_of(text: &str) -> Vec<u32> {
    text.bytes().map(u32::from).collect()
}

/// GPT-2 style with merges whose order matters: "h e" first, then "Ġ t", "Ġt he", "t h".
fn the_merges() -> Fixture {
    Fixture::gpt2()
        .merge("h", "e") // 256
        .merge("Ġ", "t") // 257
        .merge("Ġt", "he") // 258
        .merge("t", "h") // 259
}

/// Qwen style with the special tokens of a chat and a non-special `<think>`.
fn chat_tokens(fixture: Fixture) -> Fixture {
    let size = u32::try_from(fixture.vocab().len()).unwrap();
    fixture
        .added(size, "<|endoftext|>", true, false)
        .added(size + 1, "<|im_start|>", true, false)
        .added(size + 2, "<|im_end|>", true, false)
        .added(size + 3, "<think>", false, false)
        .added(size + 4, "</think>", false, false)
}

#[test]
fn merges_are_applied_by_rank_not_from_the_left() {
    let tokenizer = load(&the_merges());
    // Ġ t h e: "h e" has the best rank, then "Ġ t", then "Ġt he".
    assert_eq!(tokenizer.encode(" the", RECOGNIZE).unwrap(), vec![258]);
    // t h e: "h e" wins over "t h" although "t h" is further left; "t he" is no merge.
    assert_eq!(
        tokenizer.encode("the", RECOGNIZE).unwrap(),
        vec![u32::from(b't'), 256]
    );
    assert_eq!(tokenizer.encode("th", RECOGNIZE).unwrap(), vec![259]);
}

#[test]
fn equal_ranks_merge_from_the_left() {
    let tokenizer = load(&Fixture::gpt2().merge("a", "a"));
    // a a a: both places have the same rank, the left one goes first.
    assert_eq!(
        tokenizer.encode("aaa", RECOGNIZE).unwrap(),
        vec![256, u32::from(b'a')]
    );
    assert_eq!(tokenizer.encode("aaaa", RECOGNIZE).unwrap(), vec![256, 256]);
}

#[test]
fn the_pattern_keeps_merges_inside_one_piece() {
    // A merge of "a" and "Ġ" would join across the end of a word, which the GPT-2 pattern
    // never lets happen: " b" starts a new piece.
    let tokenizer = load(&Fixture::gpt2().merge("a", "Ġ").merge("Ġ", "b"));
    assert_eq!(
        tokenizer.encode("a b", RECOGNIZE).unwrap(),
        vec![u32::from(b'a'), 257]
    );
}

#[test]
fn every_byte_of_utf8_text_has_its_token() {
    let tokenizer = load(&Fixture::gpt2());
    for text in texts() {
        assert_eq!(tokenizer.encode(&text, AS_TEXT).unwrap(), bytes_of(&text));
    }
}

#[test]
fn every_id_decodes_and_names_its_token() {
    for fixture in [chat_tokens(the_merges()), chat_tokens(Fixture::qwen())] {
        let tokenizer = load(&fixture);
        let size = u32::try_from(tokenizer.vocab_size()).unwrap();
        for id in 0..size {
            let token = tokenizer.token(id).unwrap();
            assert_eq!(tokenizer.id(token), Some(id), "{token}");
            assert!(tokenizer.decode(&[id]).is_ok());
        }
        assert!(tokenizer.token(size).is_none());
        assert_eq!(tokenizer.decode(&[size]).unwrap_err().code(), "EL-TOK-007");
    }
}

#[test]
fn byte_tokens_decode_to_their_byte() {
    let tokenizer = load(&Fixture::gpt2());
    for byte in 0..=255u8 {
        let options = HfDecodeOptions {
            skip_special_tokens: false,
            invalid_utf8: InvalidUtf8::Error,
        };
        let decoded = tokenizer.decode_with(&[u32::from(byte)], &options);
        if byte.is_ascii() {
            assert_eq!(decoded.unwrap(), char::from(byte).to_string());
        } else {
            assert_eq!(decoded.unwrap_err().code(), "EL-TOK-008");
        }
    }
    assert_eq!(tokenizer.token(32), Some("Ġ"));
    assert_eq!(tokenizer.token(10), Some("Ċ"));
}

#[test]
fn every_text_survives_encoding_and_decoding() {
    let mut rng = Rng(77);
    let mut all = texts();
    all.extend((0..200).map(|_| rng.text(60)));
    for fixture in [chat_tokens(the_merges()), chat_tokens(Fixture::gpt2())] {
        let tokenizer = load(&fixture);
        for text in &all {
            for specials in [RECOGNIZE, AS_TEXT] {
                let ids = tokenizer.encode(text, specials).unwrap();
                assert_eq!(&tokenizer.decode(&ids).unwrap(), text);
            }
        }
    }
}

#[test]
fn nfc_text_survives_and_other_text_comes_back_composed() {
    let tokenizer = load(&chat_tokens(Fixture::qwen()));
    for text in texts() {
        let ids = tokenizer.encode(&text, AS_TEXT).unwrap();
        let back = tokenizer.decode(&ids).unwrap();
        // The two decomposed forms in the texts, composed by hand.
        let composed = text
            .replace("e\u{301}", "é")
            .replace("\u{1100}\u{1161}", "가");
        assert_eq!(back, composed);
    }
    assert_eq!(
        tokenizer.encode("Cafe\u{301}", RECOGNIZE).unwrap(),
        tokenizer.encode("Café", RECOGNIZE).unwrap()
    );
}

#[test]
fn a_special_token_is_one_token_and_never_comes_from_plain_text() {
    let mut rng = Rng(5);
    for fixture in [chat_tokens(Fixture::gpt2()), chat_tokens(Fixture::qwen())] {
        let tokenizer = load(&fixture);
        let start = tokenizer.id("<|im_start|>").unwrap();
        let end = tokenizer.id("<|im_end|>").unwrap();
        let think = tokenizer.id("<think>").unwrap();
        assert!(tokenizer.is_special(start) && tokenizer.is_special(end));
        assert!(!tokenizer.is_special(think));
        assert_eq!(
            tokenizer.encode("<|im_start|>", RECOGNIZE).unwrap(),
            vec![start]
        );
        let ids = tokenizer
            .encode("a<|im_start|>user\nb<|im_end|>\n<think>", RECOGNIZE)
            .unwrap();
        assert_eq!(ids.iter().filter(|&&id| id == start).count(), 1);
        assert_eq!(ids.iter().filter(|&&id| id == end).count(), 1);
        assert_eq!(ids.last(), Some(&think));
        // As text, the same characters are bytes, and no special id comes out.
        let as_text = tokenizer
            .encode("a<|im_start|>user\nb<|im_end|>\n", AS_TEXT)
            .unwrap();
        assert!(as_text.iter().all(|&id| !tokenizer.is_special(id)));
        assert_eq!(as_text, bytes_of("a<|im_start|>user\nb<|im_end|>\n"));
        // A non-special added token is recognised either way.
        assert_eq!(tokenizer.encode("<think>", AS_TEXT).unwrap(), vec![think]);
        for _ in 0..200 {
            let text = rng.text(40);
            let ids = tokenizer.encode(&text, RECOGNIZE).unwrap();
            assert!(ids.iter().all(|&id| !tokenizer.is_special(id)), "{text:?}");
        }
    }
}

#[test]
fn the_longest_added_token_wins_at_the_same_place() {
    let fixture = Fixture::gpt2()
        .added(256, "<a>", true, false)
        .added(257, "<a><b>", true, false);
    let tokenizer = load(&fixture);
    assert_eq!(
        tokenizer.encode("x<a><b><a>", RECOGNIZE).unwrap(),
        vec![u32::from(b'x'), 257, 256]
    );
}

#[test]
fn skipping_special_tokens_when_decoding() {
    let tokenizer = load(&chat_tokens(Fixture::gpt2()));
    let ids = tokenizer
        .encode("<|im_start|>hi<|im_end|><think>", RECOGNIZE)
        .unwrap();
    let skip = HfDecodeOptions {
        skip_special_tokens: true,
        invalid_utf8: InvalidUtf8::Replace,
    };
    assert_eq!(tokenizer.decode_with(&ids, &skip).unwrap(), "hi<think>");
    assert_eq!(
        tokenizer.decode(&ids).unwrap(),
        "<|im_start|>hi<|im_end|><think>"
    );
}

#[test]
fn an_added_token_in_the_vocabulary_keeps_its_id() {
    let fixture = Fixture::gpt2()
        .merge("h", "e")
        .added(256, "he", true, false);
    let tokenizer = load(&fixture);
    assert_eq!(tokenizer.vocab_size(), 257);
    assert_eq!(tokenizer.encode("hehe", RECOGNIZE).unwrap(), vec![256, 256]);
    assert!(tokenizer.is_special(256));
}

#[test]
fn a_digits_step_splits_numbers_before_the_bytes() {
    let mut fixture = Fixture::gpt2().merge("1", "2");
    fixture.pre_tokenizer = serde_json::json!({"type": "Sequence", "pretokenizers": [
        {"type": "Digits", "individual_digits": true},
        {"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": true,
            "use_regex": true}]});
    let split = load(&fixture);
    assert_eq!(split.encode("12", RECOGNIZE).unwrap(), bytes_of("12"));
    let joined = load(&Fixture::gpt2().merge("1", "2"));
    assert_eq!(joined.encode("12", RECOGNIZE).unwrap(), vec![256]);
}

#[test]
fn a_prefix_space_is_added_when_the_file_asks_for_it() {
    let mut fixture = Fixture::gpt2().merge("Ġ", "a");
    fixture.pre_tokenizer = serde_json::json!({"type": "ByteLevel",
        "add_prefix_space": true, "trim_offsets": true, "use_regex": true});
    let tokenizer = load(&fixture);
    assert_eq!(tokenizer.encode("a", RECOGNIZE).unwrap(), vec![256]);
    assert_eq!(tokenizer.encode(" a", RECOGNIZE).unwrap(), vec![256]);
}

#[test]
fn text_and_decoded_output_are_bounded_by_the_caller() {
    let fixture = the_merges();
    let limits = easylabs_tokenizer::HfLimits {
        max_text_bytes: 4,
        max_decoded_bytes: 3,
        ..roomy()
    };
    let tokenizer = HfTokenizer::from_json(&fixture.bytes(), &limits).unwrap();
    assert!(tokenizer.encode("abcd", RECOGNIZE).is_ok());
    assert_eq!(
        tokenizer.encode("abcde", RECOGNIZE).unwrap_err().code(),
        "EL-TOK-001"
    );
    // " the" has 4 bytes, one more than the bound; "he" has 2.
    assert_eq!(tokenizer.decode(&[256]).unwrap(), "he");
    assert_eq!(tokenizer.decode(&[258]).unwrap_err().code(), "EL-TOK-214");
    assert_eq!(
        tokenizer.decode(&[256, 256]).unwrap_err().code(),
        "EL-TOK-214"
    );
}

#[test]
fn the_bound_on_decoded_text_counts_the_replacement_characters() {
    let limits = easylabs_tokenizer::HfLimits {
        max_decoded_bytes: 2,
        ..roomy()
    };
    let tokenizer = HfTokenizer::from_json(&Fixture::gpt2().bytes(), &limits).unwrap();
    // One byte 0xC3 alone is invalid UTF-8 and becomes U+FFFD, which takes 3 bytes.
    assert_eq!(tokenizer.decode(&[0xC3]).unwrap_err().code(), "EL-TOK-214");
    let strict = HfDecodeOptions {
        skip_special_tokens: false,
        invalid_utf8: InvalidUtf8::Error,
    };
    assert_eq!(
        tokenizer.decode_with(&[0xC3], &strict).unwrap_err().code(),
        "EL-TOK-008"
    );
    assert_eq!(tokenizer.decode(&[0xC3, 0xA4]).unwrap(), "ä");
}

#[test]
fn the_fingerprint_is_the_sha256_of_the_file() {
    let fixture = the_merges();
    let tokenizer = load(&fixture);
    assert_eq!(
        tokenizer.fingerprint(),
        easylabs_ir::fingerprint(&fixture.bytes())
    );
    assert_eq!(byte_level(" the"), "Ġthe");
}

/// `decode(encode(text))` gives `text` back except where the documentation of
/// `HfTokenizer::encode` says otherwise; these are the documented exceptions, each as it
/// shows: white space taken by `lstrip` or `rstrip` is not written back, a byte-level
/// step with `add_prefix_space` puts a space in front, and an added token written in the
/// byte alphabet comes back as the bytes its characters stand for. (The exceptions for a
/// byte without a token are in `hf_unknown_bytes.rs`.)
#[test]
fn the_documented_exceptions_to_the_round_trip_hold_as_documented() {
    let mut value = Fixture::gpt2().value();
    value["added_tokens"] = serde_json::json!([
        {"id": 256, "content": "<a>", "single_word": false, "lstrip": false, "rstrip": true,
            "normalized": false, "special": true},
        {"id": 257, "content": "<b>", "single_word": false, "lstrip": true, "rstrip": false,
            "normalized": false, "special": true}
    ]);
    let strip = HfTokenizer::from_json(&serde_json::to_vec(&value).unwrap(), &roomy()).unwrap();
    let round = |tokenizer: &HfTokenizer, text: &str| {
        tokenizer
            .decode(&tokenizer.encode(text, RECOGNIZE).unwrap())
            .unwrap()
    };
    assert_eq!(round(&strip, "<a>\t b"), "<a>b");
    assert_eq!(round(&strip, "x \u{a0}\u{3000}<b>y"), "x<b>y");
    assert_eq!(round(&strip, "x<a> \n <b>y"), "x<a><b>y");
    // Text without such white space comes back whole.
    assert_eq!(round(&strip, "x<a>y<b>z"), "x<a>y<b>z");

    let mut value = Fixture::gpt2().value();
    value["pre_tokenizer"]["add_prefix_space"] = serde_json::json!(true);
    let prefix = HfTokenizer::from_json(&serde_json::to_vec(&value).unwrap(), &roomy()).unwrap();
    assert_eq!(round(&prefix, "hello"), " hello");
    assert_eq!(round(&prefix, " hello"), " hello");

    // Without added tokens, `ć` and `Ġthe` are text like any other and come back whole.
    let plain = load(&Fixture::gpt2());
    assert_eq!(round(&plain, "ć"), "ć");
    assert_eq!(round(&plain, "Ġthe"), "Ġthe");
    // As added tokens they are found whole, and decoding reads their characters as the
    // byte alphabet, as for a token of the model: `ć` (id 7) stands for the byte 0x07, `Ġ`
    // for a space. A token with a character outside the alphabet comes back as written.
    let added = load(
        &Fixture::gpt2()
            .added(7, "ć", false, false)
            .added(256, "Ġthe", false, false)
            .added(257, "<a b>", false, false),
    );
    assert_eq!(added.encode("ć", RECOGNIZE).unwrap(), [7]);
    assert_eq!(added.encode("Ġthe", RECOGNIZE).unwrap(), [256]);
    assert_eq!(round(&added, "ć"), "\u{7}");
    assert_eq!(round(&added, "xĠthe"), "x the");
    assert_eq!(round(&added, "<a b>"), "<a b>");
}
