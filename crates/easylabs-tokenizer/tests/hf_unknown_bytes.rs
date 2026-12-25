//! A byte whose byte-level character has no token in the vocabulary.
//!
//! The expected ids are worked out by hand from `BPE::merge_word` in
//! `src/models/bpe/model.rs` of the crate `tokenizers` 0.23.2 (the code the Python library
//! runs) and from its tests `test_unk_not_fused`, `test_unk_get_fused` and
//! `test_bpe_byte_fallback`. For each character of a piece, in order:
//!
//! 1. if the character is a token, a pending `unk_token` is written, then the token;
//! 2. else, with `byte_fallback`, if every byte of the UTF-8 of the character has a token
//!    `<0xNN>`, those tokens are written (a pending `unk_token` stays pending);
//! 3. else, with an `unk_token`: with `fuse_unk` and an `unk_token` pending, nothing more;
//!    otherwise a pending one is written and the `unk_token` becomes pending (if it is not in
//!    the vocabulary, encoding fails);
//! 4. else the character is left out.
//!
//! At the end a pending `unk_token` is written; then the merges are applied to what was
//! written, so the neighbours of a left-out character can merge.
//!
//! All cases use the GPT-2 pattern, for which `!`, U+0004, U+0006 and `!` in a row are one
//! piece (`[^\s\p{L}\p{N}]+`: U+0004 and U+0006 are neither white space, letters nor
//! numbers). The byte-level character of 0x04 is U+0104 (UTF-8 C4 84), that of 0x06 is
//! U+0106 (UTF-8 C4 86).

mod hf_common;

use easylabs_tokenizer::{HfModelFiles, HfTokenizer, HfUnknownBytes, SpecialTokenText};
use hf_common::{Fixture, roomy};
use serde_json::{Value, json};

const RECOGNIZE: SpecialTokenText = SpecialTokenText::Recognize;

/// The GPT-2 fixture with the merge `!` `!` (id 256) and the extra tokens 257 to 259, where
/// the tokens of the bytes 0x04 and 0x06 are replaced by `<unk>` (id 4) and `<other>` (id 6),
/// and the model settings are set by `settings`.
fn file(settings: impl FnOnce(&mut Value)) -> Vec<u8> {
    let fixture = Fixture::gpt2()
        .merge("!", "!")
        .vocab_token("<0xC4>")
        .vocab_token("<0x86>")
        .vocab_token("<0x84>");
    let mut value = fixture.value();
    let vocab = value["model"]["vocab"].as_object_mut().unwrap();
    assert_eq!(vocab.remove("\u{104}"), Some(json!(4)));
    assert_eq!(vocab.remove("\u{106}"), Some(json!(6)));
    vocab.insert("<unk>".to_owned(), json!(4));
    vocab.insert("<other>".to_owned(), json!(6));
    settings(&mut value["model"]);
    serde_json::to_vec(&value).unwrap()
}

/// The tokenizer of [`file`], with the rule of the library chosen: the cases here are what
/// the library does. (By default such a text is refused; see the last test.)
fn load(settings: impl FnOnce(&mut Value)) -> HfTokenizer {
    let mut tokenizer = HfTokenizer::from_json(&file(settings), &roomy()).unwrap();
    tokenizer.set_unknown_bytes(HfUnknownBytes::LikeReference);
    tokenizer
}

/// Removes one of the extra tokens 257 to 259 again, keeping the ids without a gap: the
/// last one takes the place of the removed one.
fn without(model: &mut Value, token: &str) {
    let vocab = model["vocab"].as_object_mut().unwrap();
    let id = vocab.remove(token).unwrap();
    if id != json!(259) {
        let last = vocab
            .iter()
            .find(|(_, value)| **value == json!(259))
            .map(|(key, _)| key.clone())
            .unwrap();
        vocab.insert(last, id);
    }
}

#[test]
fn without_unk_token_the_byte_is_left_out_and_its_neighbours_merge() {
    let tokenizer = load(|_| {});
    assert_eq!(tokenizer.missing_bytes(), [0x04, 0x06]);
    assert_eq!(tokenizer.unknown_bytes(), HfUnknownBytes::LikeReference);
    // [!, U+0104, !]: U+0104 is left out (step 4), [33, 33] merge to 256.
    let ids = tokenizer.encode("!\u{4}!", RECOGNIZE).unwrap();
    assert_eq!(ids, [256]);
    assert_eq!(tokenizer.decode(&ids).unwrap(), "!!");
    // Alone, the character gives no id at all.
    assert_eq!(
        tokenizer.encode("\u{4}", RECOGNIZE).unwrap(),
        [] as [u32; 0]
    );
}

#[test]
fn refusing_is_a_setting_that_never_changes_ids() {
    let mut tokenizer = load(|_| {});
    let before = tokenizer.encode("!! a", RECOGNIZE).unwrap();
    tokenizer.set_unknown_bytes(HfUnknownBytes::Refuse);
    let error = tokenizer.encode("!\u{4}!", RECOGNIZE).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-212");
    assert!(error.to_string().contains('4'), "{error}");
    assert_eq!(tokenizer.encode("!! a", RECOGNIZE).unwrap(), before);
    // The same with an unk_token and with byte fallback: refused, not replaced.
    let mut with_unk = load(|model| model["unk_token"] = json!("<unk>"));
    with_unk.set_unknown_bytes(HfUnknownBytes::Refuse);
    assert_eq!(
        with_unk.encode("!\u{4}!", RECOGNIZE).unwrap_err().code(),
        "EL-TOK-212"
    );
}

#[test]
fn the_unk_token_stands_for_each_character_without_a_token() {
    let tokenizer = load(|model| model["unk_token"] = json!("<unk>"));
    // [!, U+0104, U+0104, !]: each U+0104 is an unk (step 3, not fused): [33, 4, 4, 33].
    // No merge joins 33 and 4.
    assert_eq!(
        tokenizer.encode("!\u{4}\u{4}!", RECOGNIZE).unwrap(),
        [33, 4, 4, 33]
    );
    // [!, U+0104, U+0106, !]: two different characters without a token, two unks.
    assert_eq!(
        tokenizer.encode("!\u{4}\u{6}!", RECOGNIZE).unwrap(),
        [33, 4, 4, 33]
    );
}

#[test]
fn with_fuse_unk_a_run_of_such_characters_is_one_unk_token() {
    let tokenizer = load(|model| {
        model["unk_token"] = json!("<unk>");
        model["fuse_unk"] = json!(true);
    });
    assert_eq!(
        tokenizer.encode("!\u{4}\u{4}\u{6}!", RECOGNIZE).unwrap(),
        [33, 4, 33]
    );
    assert_eq!(
        tokenizer.encode("!\u{4}!\u{4}", RECOGNIZE).unwrap(),
        [33, 4, 33, 4]
    );
}

#[test]
fn an_unk_token_outside_the_vocabulary_fails_only_where_it_is_needed() {
    let tokenizer = load(|model| model["unk_token"] = json!("<nope>"));
    assert_eq!(tokenizer.encode("!!", RECOGNIZE).unwrap(), [256]);
    let error = tokenizer.encode("!\u{4}!", RECOGNIZE).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-217");
    assert!(error.to_string().contains("<nope>"), "{error}");
}

#[test]
fn byte_fallback_writes_the_bytes_of_the_byte_level_character() {
    let tokenizer = load(|model| {
        model["unk_token"] = json!("<unk>");
        model["byte_fallback"] = json!(true);
    });
    // U+0104 is C4 84 in UTF-8: <0xC4> = 257, <0x84> = 259 (step 2).
    assert_eq!(
        tokenizer.encode("!\u{4}!", RECOGNIZE).unwrap(),
        [33, 257, 259, 33]
    );
    // U+0106 is C4 86: <0xC4> = 257, <0x86> = 258.
    assert_eq!(
        tokenizer.encode("!\u{6}!", RECOGNIZE).unwrap(),
        [33, 257, 258, 33]
    );
}

#[test]
fn a_pending_unk_token_is_written_after_fallback_tokens_that_follow_it() {
    // Without <0x84>, U+0104 has no complete fallback and becomes the pending unk; U+0106
    // then writes <0xC4> <0x86> at once; the pending unk follows before the last `!`.
    let tokenizer = load(|model| {
        without(model, "<0x84>");
        model["unk_token"] = json!("<unk>");
        model["byte_fallback"] = json!(true);
    });
    assert_eq!(tokenizer.id("<0xC4>"), Some(257));
    assert_eq!(tokenizer.id("<0x86>"), Some(258));
    assert_eq!(
        tokenizer.encode("!\u{4}\u{6}!", RECOGNIZE).unwrap(),
        [33, 257, 258, 4, 33]
    );
    // Without an unk_token, U+0104 is left out and U+0106 still falls back.
    let no_unk = load(|model| {
        without(model, "<0x84>");
        model["byte_fallback"] = json!(true);
    });
    assert_eq!(
        no_unk.encode("!\u{4}\u{6}!", RECOGNIZE).unwrap(),
        [33, 257, 258, 33]
    );
}

/// The exceptions to `decode(encode(text)) == text` that the documentation of
/// `HfTokenizer::encode` names for a byte without a token: the character comes back as the
/// text of the tokens that stand in for it, or not at all.
#[test]
fn a_character_without_a_token_comes_back_as_the_text_that_stands_in_for_it() {
    let round = |tokenizer: &HfTokenizer, text: &str| {
        tokenizer
            .decode(&tokenizer.encode(text, RECOGNIZE).unwrap())
            .unwrap()
    };
    let fallback = load(|model| {
        model["unk_token"] = json!("<unk>");
        model["byte_fallback"] = json!(true);
    });
    assert_eq!(round(&fallback, "a\u{4}b"), "a<0xC4><0x84>b");
    let unk = load(|model| model["unk_token"] = json!("<unk>"));
    assert_eq!(round(&unk, "a\u{4}b"), "a<unk>b");
    let fused = load(|model| {
        model["unk_token"] = json!("<unk>");
        model["fuse_unk"] = json!(true);
    });
    assert_eq!(round(&fused, "a\u{4}\u{6}b"), "a<unk>b");
    let left_out = load(|_| {});
    assert_eq!(round(&left_out, "a\u{4}b"), "ab");
    // Text without such a byte comes back whole from each of them.
    for tokenizer in [&fallback, &unk, &fused, &left_out] {
        assert_eq!(round(tokenizer, "a!b"), "a!b");
    }
}

#[test]
fn the_setting_is_also_reachable_through_the_model_folder() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("hf-unknown-bytes-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("tokenizer.json"), file(|_| {})).unwrap();
    let mut files = HfModelFiles::load(&folder, &roomy()).unwrap();
    assert_eq!(
        files
            .tokenizer()
            .encode("!\u{4}!", RECOGNIZE)
            .unwrap_err()
            .code(),
        "EL-TOK-212"
    );
    files.set_unknown_bytes(HfUnknownBytes::LikeReference);
    assert_eq!(
        files.tokenizer().encode("!\u{4}!", RECOGNIZE).unwrap(),
        [256]
    );
    files.set_unknown_bytes(HfUnknownBytes::Refuse);
    assert_eq!(
        files
            .tokenizer()
            .encode("!\u{4}!", RECOGNIZE)
            .unwrap_err()
            .code(),
        "EL-TOK-212"
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn by_default_no_character_of_a_valid_text_is_lost_unnoticed() {
    // A SmolLM2-like vocabulary: no token for six control characters and for 0xF1 and 0xF2,
    // the first bytes of U+40000 to U+BFFFF; no unk_token, no byte fallback.
    let missing_bytes = [0x04_u8, 0x06, 0x13, 0x14, 0x16, 0x1D, 0xF1, 0xF2];
    let mut value = Fixture::gpt2().merge("a", "b").value();
    let vocab = value["model"]["vocab"].as_object_mut().unwrap();
    let mut kept = serde_json::Map::new();
    let mut next = 0_u32;
    for (token, _) in vocab.iter() {
        let byte_token = token.chars().count() == 1;
        let character = token.chars().next().unwrap();
        let byte = (0..=255_u8).find(|&b| hf_common::byte_char(b) == character);
        if byte_token && byte.is_some_and(|byte| missing_bytes.contains(&byte)) {
            continue;
        }
        kept.insert(token.clone(), json!(next));
        next += 1;
    }
    *vocab = kept;
    let tokenizer = HfTokenizer::from_json(&serde_json::to_vec(&value).unwrap(), &roomy()).unwrap();
    assert_eq!(tokenizer.missing_bytes(), missing_bytes);
    assert_eq!(tokenizer.unknown_bytes(), HfUnknownBytes::Refuse);

    let characters = [
        "\u{4}",
        "\u{6}",
        "\u{13}",
        "\u{14}",
        "\u{16}",
        "\u{1d}",
        "\u{40000}",
        "\u{80000}",
        "\u{bffff}",
    ];
    for character in characters {
        for text in [
            character.to_owned(),
            format!("a{character}b"),
            format!("hello{character}world"),
            format!("{character}{character} x"),
        ] {
            for specials in [SpecialTokenText::Recognize, SpecialTokenText::AsText] {
                let error = tokenizer.encode(&text, specials).unwrap_err();
                assert_eq!(error.code(), "EL-TOK-212", "{text:?}");
            }
        }
    }
    // Every text it accepts comes back whole.
    for text in [
        "ab",
        "a\u{5}b",
        "hello world",
        "\u{3ffff}",
        "\u{c0000}",
        "äöü ß €",
        "\u{1f600}",
    ] {
        let ids = tokenizer.encode(text, SpecialTokenText::AsText).unwrap();
        let strict = easylabs_tokenizer::HfDecodeOptions {
            skip_special_tokens: false,
            invalid_utf8: easylabs_tokenizer::InvalidUtf8::Error,
        };
        assert_eq!(tokenizer.decode_with(&ids, &strict).unwrap(), text);
    }
}
