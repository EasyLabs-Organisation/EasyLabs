//! A model folder with `tokenizer.json`, `tokenizer_config.json`, `special_tokens_map.json`
//! and `chat_template.jinja`, made by hand.

mod common;
mod hf_common;

use common::scratch_folder;
use easylabs_tokenizer::{
    ChatMessage, ChatOptions, ChatRole, HfModelFiles, HfTokenizer, SpecialTokenText,
    TokenizerConfig,
};
use hf_common::{Fixture, roomy};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

/// The vocabulary has 256 bytes; the file adds three special tokens with ids 256 to 258.
fn fixture() -> Fixture {
    Fixture::gpt2()
        .added(256, "<|endoftext|>", true, false)
        .added(257, "<|im_start|>", true, false)
        .added(258, "<|im_end|>", true, false)
}

fn entry(content: &str, special: bool) -> Value {
    json!({"content": content, "lstrip": false, "normalized": false, "rstrip": false,
        "single_word": false, "special": special})
}

/// A config that repeats the three tokens and adds `<think>` as 259.
fn config() -> Value {
    json!({
        "add_prefix_space": false,
        "added_tokens_decoder": {
            "256": entry("<|endoftext|>", true),
            "257": entry("<|im_start|>", true),
            "258": entry("<|im_end|>", true),
            "259": entry("<think>", false)
        },
        "bos_token": null,
        "eos_token": "<|im_end|>",
        "pad_token": "<|endoftext|>",
        "unk_token": null,
        "clean_up_tokenization_spaces": false,
        "model_max_length": 8192,
        "tokenizer_class": "Qwen2Tokenizer",
        "chat_template": "{{ messages }}"
    })
}

fn model_folder(name: &str, config: Option<&Value>, map: Option<&Value>) -> PathBuf {
    let folder = scratch_folder(name);
    fs::write(folder.join("tokenizer.json"), fixture().bytes()).unwrap();
    if let Some(config) = config {
        fs::write(
            folder.join("tokenizer_config.json"),
            serde_json::to_vec(config).unwrap(),
        )
        .unwrap();
    }
    if let Some(map) = map {
        fs::write(
            folder.join("special_tokens_map.json"),
            serde_json::to_vec(map).unwrap(),
        )
        .unwrap();
    }
    folder
}

fn refused(config: &Value) -> &'static str {
    let folder = model_folder("hf-refused", Some(config), None);
    let error = HfModelFiles::load(&folder, &roomy())
        .map(|_| ())
        .unwrap_err();
    fs::remove_dir_all(&folder).unwrap();
    error.code()
}

#[test]
fn a_folder_with_only_tokenizer_json_loads() {
    let folder = model_folder("hf-only", None, None);
    let files = HfModelFiles::load(&folder, &roomy()).unwrap();
    assert_eq!(files.tokenizer().vocab_size(), 259);
    assert_eq!(files.eos_id(), None);
    assert_eq!(files.chat_template().unwrap_err().code(), "EL-TOK-215");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_config_adds_its_tokens_and_names_the_special_ones() {
    let folder = model_folder("hf-config", Some(&config()), None);
    let files = HfModelFiles::load(&folder, &roomy()).unwrap();
    let tokenizer = files.tokenizer();
    assert_eq!(tokenizer.vocab_size(), 260);
    assert_eq!(tokenizer.id("<think>"), Some(259));
    assert!(!tokenizer.is_special(259));
    assert_eq!(
        tokenizer
            .encode("a<think>", SpecialTokenText::Recognize)
            .unwrap(),
        vec![97, 259]
    );
    assert_eq!(files.eos_id(), Some(258));
    assert_eq!(files.pad_id(), Some(256));
    assert_eq!(files.bos_id(), None);
    assert_eq!(files.unk_id(), None);
    assert_eq!(files.model_max_length(), Some(8192));
    // The template is not one the crate knows: raw text only.
    let error = files
        .encode_chat(
            &[ChatMessage {
                role: ChatRole::User,
                content: "hi".to_owned(),
            }],
            &ChatOptions {
                add_generation_prompt: true,
                enable_thinking: false,
            },
        )
        .unwrap_err();
    assert_eq!(error.code(), "EL-TOK-215");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn adding_tokens_changes_the_fingerprint() {
    let bytes = fixture().bytes();
    let mut tokenizer = HfTokenizer::from_json(&bytes, &roomy()).unwrap();
    let file_print = easylabs_ir::fingerprint(&bytes);
    assert_eq!(tokenizer.fingerprint(), file_print);
    let mut same = config();
    same["added_tokens_decoder"]
        .as_object_mut()
        .unwrap()
        .remove("259");
    let same = TokenizerConfig::from_json(&serde_json::to_vec(&same).unwrap(), &roomy()).unwrap();
    tokenizer.add_config_tokens(&same).unwrap();
    assert_eq!(tokenizer.fingerprint(), file_print);
    let more =
        TokenizerConfig::from_json(&serde_json::to_vec(&config()).unwrap(), &roomy()).unwrap();
    tokenizer.add_config_tokens(&more).unwrap();
    assert_ne!(tokenizer.fingerprint(), file_print);
}

#[test]
fn config_tokens_must_get_the_id_they_state() {
    let mut wrong = config();
    wrong["added_tokens_decoder"] = json!({"300": entry("<think>", false)});
    assert_eq!(refused(&wrong), "EL-TOK-211");
    let mut changed = config();
    changed["added_tokens_decoder"]["258"]["lstrip"] = json!(true);
    assert_eq!(refused(&changed), "EL-TOK-202");
}

#[test]
fn config_settings_that_would_change_the_ids_are_refused() {
    for (key, value) in [
        ("add_bos_token", json!(true)),
        ("add_eos_token", json!(true)),
        ("split_special_tokens", json!(true)),
        ("clean_up_tokenization_spaces", json!(true)),
        ("add_prefix_space", json!(true)),
        ("pretokenize_regex", json!("\\s+")),
        ("auto_map", json!({"AutoTokenizer": ["x.py", null]})),
        ("eos_token", json!("<|missing|>")),
    ] {
        let mut changed = config();
        changed[key] = value;
        assert_eq!(refused(&changed), "EL-TOK-202", "{key}");
    }
    let mut harmless = config();
    harmless["add_bos_token"] = json!(false);
    harmless["errors"] = json!("replace");
    let folder = model_folder("hf-harmless", Some(&harmless), None);
    assert!(HfModelFiles::load(&folder, &roomy()).is_ok());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_special_tokens_map_must_agree_with_the_config() {
    let map = json!({"eos_token": {"content": "<|im_end|>", "lstrip": false,
        "normalized": false, "rstrip": false, "single_word": false},
        "additional_special_tokens": ["<|im_start|>", "<|im_end|>"]});
    let folder = model_folder("hf-map", Some(&config()), Some(&map));
    let files = HfModelFiles::load(&folder, &roomy()).unwrap();
    assert_eq!(files.eos_id(), Some(258));
    fs::remove_dir_all(&folder).unwrap();
    let other = json!({"eos_token": "<|endoftext|>"});
    let folder = model_folder("hf-map-other", Some(&config()), Some(&other));
    let error = HfModelFiles::load(&folder, &roomy())
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code(), "EL-TOK-202");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_jinja_file_wins_over_the_template_in_the_config() {
    let folder = model_folder("hf-jinja", Some(&config()), None);
    fs::write(folder.join("chat_template.jinja"), "{{ a }}\r\n{{ b }}\r\n").unwrap();
    let files = HfModelFiles::load(&folder, &roomy()).unwrap();
    let error = files.chat_template().unwrap_err();
    assert_eq!(error.code(), "EL-TOK-215");
    let print = easylabs_ir::fingerprint(b"{{ a }}\n{{ b }}\n");
    assert!(error.to_string().contains(&print), "{error}");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_config_is_bounded_like_the_tokenizer_file() {
    let small = easylabs_tokenizer::HfLimits {
        max_file_bytes: 50,
        ..roomy()
    };
    let bytes = serde_json::to_vec(&config()).unwrap();
    let error = TokenizerConfig::from_json(&bytes, &small)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-001");
    let few = easylabs_tokenizer::HfLimits {
        max_vocab_size: 3,
        ..roomy()
    };
    let error = TokenizerConfig::from_json(&bytes, &few)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code(), "EL-TOK-204");
}

/// Every key of the config is held to `max_pattern_bytes` before it is copied, as the
/// strings of the descriptions are: a long unknown key is refused as too long, not read
/// whole and refused as unknown afterwards. Known keys still load.
#[test]
fn a_long_key_of_the_config_is_refused_by_its_bound() {
    let limits = easylabs_tokenizer::HfLimits {
        max_pattern_bytes: 64,
        ..roomy()
    };
    for length in [65, 1_000, 100_000] {
        let key = "k".repeat(length);
        let bytes = serde_json::to_vec(&json!({ key: true })).unwrap();
        let error = TokenizerConfig::from_json(&bytes, &limits)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(error.code(), "EL-TOK-213", "{length}: {error}");
        assert!(error.to_string().contains(&length.to_string()), "{error}");
    }
    let unknown = serde_json::to_vec(&json!({ "k".repeat(64): true })).unwrap();
    let error = TokenizerConfig::from_json(&unknown, &limits)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(
        error.code(),
        "EL-TOK-202",
        "a key within the bound is judged by its name"
    );
    let known = serde_json::to_vec(&config()).unwrap();
    TokenizerConfig::from_json(&known, &limits).unwrap();
}
