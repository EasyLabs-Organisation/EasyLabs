//! Damaged, hostile and unsupported files of the library `tokenizers`: each is refused with a
//! code, and the bounds of the caller are checked while the file is read.

mod common;
mod hf_common;

use common::scratch_folder;
use easylabs_tokenizer::{HfLimits, HfTokenizer, TokenizerError};
use hf_common::{Fixture, GPT2_PATTERN, roomy};
use serde_json::{Value, json};
use std::fs;

fn refused_with(value: &Value, limits: &HfLimits) -> TokenizerError {
    let bytes = serde_json::to_vec(value).unwrap();
    HfTokenizer::from_json(&bytes, limits)
        .map(|_| ())
        .unwrap_err()
}

fn refused(value: &Value) -> TokenizerError {
    refused_with(value, &roomy())
}

fn code(value: &Value) -> &'static str {
    refused(value).code()
}

/// The fixture with one change made to its JSON.
fn changed(change: impl FnOnce(&mut Value)) -> Value {
    let mut value = Fixture::gpt2().merge("a", "b").value();
    change(&mut value);
    value
}

#[test]
fn the_fixture_itself_loads() {
    let value = changed(|_| {});
    assert!(HfTokenizer::from_json(&serde_json::to_vec(&value).unwrap(), &roomy()).is_ok());
}

#[test]
fn a_file_over_the_bound_is_refused_before_it_is_parsed() {
    let bytes = Fixture::gpt2().bytes();
    let small = HfLimits {
        max_file_bytes: 100,
        ..roomy()
    };
    let error = HfTokenizer::from_json(&bytes, &small)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-001");
    let folder = scratch_folder("hf-big");
    let path = folder.join("tokenizer.json");
    fs::write(&path, &bytes).unwrap();
    assert!(HfTokenizer::load(&path, &roomy()).is_ok());
    let error = HfTokenizer::load(&path, &small).map(|_| ()).unwrap_err();
    assert_eq!(error.code(), "EL-IR-001");
    let missing = HfTokenizer::load(&folder.join("none.json"), &roomy()).map(|_| ());
    assert_eq!(missing.unwrap_err().code(), "EL-IR-004");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn not_json_duplicate_keys_and_other_shapes_are_refused() {
    let refuse = |text: &str| {
        HfTokenizer::from_json(text.as_bytes(), &roomy())
            .map(|_| ())
            .unwrap_err()
            .code()
    };
    assert_eq!(refuse("{"), "EL-IR-003");
    assert_eq!(refuse("[]"), "EL-TOK-203");
    assert_eq!(refuse(r#"{"model": 1}"#), "EL-TOK-203");
    assert_eq!(refuse(r#"{"version":"1.0","version":"1.0"}"#), "EL-IR-002");
    let text = serde_json::to_string(&Fixture::gpt2().value()).unwrap();
    let twice = text.replacen("\"vocab\":{", "\"vocab\":{\"a\":97,", 1);
    assert_eq!(refuse(&twice), "EL-TOK-206");
    assert_eq!(
        code(&changed(|v| v["model"] = json!({"type": "BPE"}))),
        "EL-TOK-203"
    );
}

#[test]
fn entry_counts_are_bounded_while_reading() {
    let limits = HfLimits {
        max_vocab_size: 300,
        max_merges: 0,
        ..roomy()
    };
    let error = refused_with(&changed(|_| {}), &limits);
    assert_eq!(error.code(), "EL-TOK-204");
    assert!(error.to_string().contains("merges"));
    let limits = HfLimits {
        max_vocab_size: 256,
        ..roomy()
    };
    let error = refused_with(&changed(|_| {}), &limits);
    assert_eq!(error.code(), "EL-TOK-204");
    assert!(error.to_string().contains("vocab"));
    let many_added = changed(|v| {
        v["added_tokens"] = (0..5)
            .map(|i| {
                json!({"id": 257 + i, "content": format!("<t{i}>"), "single_word": false,
                "lstrip": false, "rstrip": false, "normalized": false, "special": true})
            })
            .collect();
    });
    let limits = HfLimits {
        max_vocab_size: 260,
        ..roomy()
    };
    assert_eq!(refused_with(&many_added, &limits).code(), "EL-TOK-204");
}

/// Every entry of the list of merges counts against its bound, also a `#version` line,
/// which makes no merge: the bound holds for what is read, not for what is kept.
#[test]
fn version_lines_count_against_the_bound_on_merges() {
    let with = |versions: usize| {
        changed(|v| {
            let mut merges: Vec<Value> = vec![json!("#version: 0.2"); versions];
            merges.push(json!("a b"));
            v["model"]["merges"] = Value::Array(merges);
        })
    };
    let limits = HfLimits {
        max_merges: 5,
        ..roomy()
    };
    for versions in [0, 4] {
        let bytes = serde_json::to_vec(&with(versions)).unwrap();
        assert!(
            HfTokenizer::from_json(&bytes, &limits).is_ok(),
            "{versions} version lines and one merge"
        );
    }
    for versions in [5, 50_000] {
        let error = refused_with(&with(versions), &limits);
        assert_eq!(error.code(), "EL-TOK-204", "{versions}: {error}");
        assert!(error.to_string().contains("merges"), "{error}");
    }
}

#[test]
fn the_bytes_of_all_tokens_are_bounded() {
    let limits = HfLimits {
        max_vocabulary_bytes: 300,
        ..roomy()
    };
    // The 256 byte tokens alone take 418 bytes in UTF-8: 94 of one byte, 162 of two.
    assert_eq!(refused_with(&changed(|_| {}), &limits).code(), "EL-TOK-201");
    let limits = HfLimits {
        max_token_bytes: 3,
        ..roomy()
    };
    let long = changed(|v| v["model"]["vocab"]["abcd"] = json!(257));
    assert_eq!(refused_with(&long, &limits).code(), "EL-TOK-205");
}

#[test]
fn ids_must_be_dense_and_unique() {
    assert_eq!(
        code(&changed(|v| v["model"]["vocab"]["ab"] = json!(5))),
        "EL-TOK-207"
    );
    assert_eq!(
        code(&changed(|v| v["model"]["vocab"]["ab"] = json!(300))),
        "EL-TOK-208"
    );
}

#[test]
fn merges_must_name_tokens_of_the_vocabulary_and_not_repeat() {
    assert_eq!(
        code(&changed(|v| v["model"]["merges"] = json!(["a c"]))),
        "EL-TOK-209"
    );
    assert_eq!(
        code(&changed(|v| v["model"]["merges"] = json!(["a zz"]))),
        "EL-TOK-209"
    );
    assert_eq!(
        code(&changed(|v| v["model"]["merges"] = json!(["a b", "a b"]))),
        "EL-TOK-210"
    );
    assert_eq!(
        code(&changed(|v| v["model"]["merges"] = json!(["a b c"]))),
        "EL-TOK-203"
    );
    assert_eq!(
        code(&changed(
            |v| v["model"]["merges"] = json!(["a b", ["a", "b"]])
        )),
        "EL-TOK-203"
    );
    // The pair form and a "#version" line load.
    let pairs = changed(|v| v["model"]["merges"] = json!([["a", "b"]]));
    assert!(HfTokenizer::from_json(&serde_json::to_vec(&pairs).unwrap(), &roomy()).is_ok());
    let version = changed(|v| v["model"]["merges"] = json!(["#version: 0.2", "a b"]));
    assert!(HfTokenizer::from_json(&serde_json::to_vec(&version).unwrap(), &roomy()).is_ok());
}

#[test]
fn a_text_with_a_byte_without_token_is_refused_not_shortened() {
    // SmolLM2 lacks some byte tokens; the library drops such bytes from the ids without a
    // word. Loading works; with the rule `Refuse`, the default, encoding a text with such a
    // byte is an error. (The rule of the library can be chosen, see the test
    // `hf_unknown_bytes`.)
    let missing = changed(|v| {
        let vocab = v["model"]["vocab"].as_object_mut().unwrap();
        vocab.remove("Ġ");
        vocab.insert("Ġ!".to_owned(), json!(32));
        vocab.remove("ÿ");
        vocab.insert("ÿÿ".to_owned(), json!(255));
    });
    let bytes = serde_json::to_vec(&missing).unwrap();
    let mut tokenizer = HfTokenizer::from_json(&bytes, &roomy()).unwrap();
    tokenizer.set_unknown_bytes(easylabs_tokenizer::HfUnknownBytes::Refuse);
    // 0xFF never occurs in UTF-8, so only the space counts as missing.
    assert_eq!(tokenizer.missing_bytes(), vec![32]);
    let special = easylabs_tokenizer::SpecialTokenText::Recognize;
    assert_eq!(tokenizer.encode("ab", special).unwrap(), vec![256]);
    let error = tokenizer.encode("a b", special).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-212");
    assert!(error.to_string().contains("32"));
}

#[test]
fn added_tokens_must_have_the_id_the_library_gives_them() {
    let added = |id: u32, content: &str| {
        changed(|v| {
            v["added_tokens"] = json!([{"id": id, "content": content, "single_word": false,
                "lstrip": false, "rstrip": false, "normalized": false, "special": true}]);
        })
    };
    // The vocabulary has 257 tokens, so a new token gets 257, and "ab" keeps 256.
    assert!(
        HfTokenizer::from_json(&serde_json::to_vec(&added(257, "<s>")).unwrap(), &roomy()).is_ok()
    );
    assert!(
        HfTokenizer::from_json(&serde_json::to_vec(&added(256, "ab")).unwrap(), &roomy()).is_ok()
    );
    assert_eq!(code(&added(300, "<s>")), "EL-TOK-211");
    assert_eq!(code(&added(5, "ab")), "EL-TOK-211");
    assert_eq!(code(&added(257, "")), "EL-TOK-203");
    let twice = changed(|v| {
        let token = json!({"id": 257, "content": "<s>", "single_word": false,
            "lstrip": false, "rstrip": false, "normalized": false, "special": true});
        v["added_tokens"] = json!([token.clone(), token]);
    });
    assert_eq!(code(&twice), "EL-TOK-206");
}

#[test]
fn a_long_pattern_and_too_many_components_are_refused() {
    let pattern = |text: String| {
        changed(|v| {
            v["pre_tokenizer"] = json!({"type": "Sequence", "pretokenizers": [
                {"type": "Split", "pattern": {"Regex": text}, "behavior": "Isolated",
                    "invert": false},
                {"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": true,
                    "use_regex": false}]});
        })
    };
    let limits = HfLimits {
        max_pattern_bytes: 100,
        ..roomy()
    };
    assert_eq!(
        refused_with(&pattern("x".repeat(101)), &limits).code(),
        "EL-TOK-213"
    );
    assert_eq!(
        refused_with(&pattern("x".repeat(100)), &limits).code(),
        "EL-TOK-202"
    );
    let known = serde_json::to_vec(&pattern(GPT2_PATTERN.to_owned())).unwrap();
    assert!(HfTokenizer::from_json(&known, &roomy()).is_ok());
    let limits = HfLimits {
        max_components: 5,
        ..roomy()
    };
    assert_eq!(refused_with(&changed(|_| {}), &limits).code(), "EL-TOK-204");
}

#[test]
fn unsupported_parts_are_named_in_the_error() {
    let cases: Vec<(&str, Value)> = vec![
        (
            "normalizer",
            changed(|v| v["normalizer"] = json!({"type": "Lowercase"})),
        ),
        (
            "pre_tokenizer",
            changed(|v| v["pre_tokenizer"] = json!({"type": "Whitespace"})),
        ),
        (
            "pre_tokenizer",
            changed(|v| v["pre_tokenizer"] = Value::Null),
        ),
        (
            "pre_tokenizer",
            changed(|v| {
                v["pre_tokenizer"] = json!({"type": "Sequence",
            "pretokenizers": [{"type": "Split", "pattern": {"Regex": "\\s+"},
            "behavior": "Isolated", "invert": false}, {"type": "ByteLevel",
            "add_prefix_space": false, "trim_offsets": true, "use_regex": false}]})
            }),
        ),
        (
            "model",
            changed(|v| v["model"]["type"] = json!("WordPiece")),
        ),
        ("model", changed(|v| v["model"]["dropout"] = json!(0.1))),
        (
            "model",
            changed(|v| v["model"]["continuing_subword_prefix"] = json!("##")),
        ),
        (
            "model",
            changed(|v| v["model"]["max_input_chars_per_word"] = json!(100)),
        ),
        (
            "post_processor",
            changed(|v| v["post_processor"] = json!({"type": "TemplateProcessing"})),
        ),
        (
            "decoder",
            changed(|v| v["decoder"] = json!({"type": "Metaspace"})),
        ),
        ("decoder", changed(|v| v["decoder"] = Value::Null)),
        (
            "truncation",
            changed(|v| v["truncation"] = json!({"max_length": 5})),
        ),
        ("padding", changed(|v| v["padding"] = json!({}))),
        ("version", changed(|v| v["version"] = json!("2.0"))),
        (
            "added_tokens",
            changed(|v| {
                v["added_tokens"] = json!([{"id": 257, "content": "<s>",
            "single_word": true, "lstrip": false, "rstrip": false, "normalized": false,
            "special": true}])
            }),
        ),
        ("tokenizer.json", changed(|v| v["extra"] = json!(1))),
    ];
    for (part, value) in cases {
        let error = refused(&value);
        assert_eq!(error.code(), "EL-TOK-202", "{part}: {error}");
        assert!(error.to_string().contains(part), "{part}: {error}");
    }
}

/// Names of a refused file reach the message without the characters that would steer a
/// terminal or turn the text around, and not at any length.
#[test]
fn messages_show_names_of_the_file_shortened_and_without_hidden_characters() {
    let odd = format!("\u{1b}[2J\u{202e}gnp{}", "x".repeat(2_000));
    let mut files = vec![
        changed(|value| value["normalizer"] = json!({"type": odd.as_str()})),
        changed(|value| value["pre_tokenizer"] = json!({"type": odd.as_str()})),
        changed(|value| value["decoder"] = json!({"type": odd.as_str()})),
        changed(|value| value["normalizer"] = json!({"type": "NFC", (odd.as_str()): 1})),
        changed(|value| value[odd.as_str()] = json!(1)),
        changed(|value| value["added_tokens"] = json!(odd.as_str())),
    ];
    let twice = json!({"type": "NFC", "key-a": 1, "key-b": 2});
    files.push(changed(|value| value["normalizer"] = twice));
    for value in &files {
        // The last file gets one key twice, which a JSON value cannot hold.
        let text = serde_json::to_string(value)
            .unwrap()
            .replace("key-a", "\\u001b[2J")
            .replace("key-b", "\\u001b[2J");
        let error = HfTokenizer::from_json(text.as_bytes(), &roomy())
            .map(|_| ())
            .unwrap_err();
        let message = error.to_string();
        assert!(message.len() < 1_000, "{} bytes", message.len());
        assert!(
            !message.contains(['\u{1b}', '\u{202e}']),
            "{:?}",
            &message[..message.len().min(200)]
        );
    }
}
