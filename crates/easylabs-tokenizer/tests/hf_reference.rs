//! Agreement with the reference: pairs of input and ids made with the Python library
//! `tokenizers`; `tests/data/hf-reference/README.md` says how the files are made. The files lie
//! at fixed places:
//!
//! - `tests/data/hf-reference/smollm2.jsonl`, checked with the folder in
//!   `EASYLABS_HF_SMOLLM2_DIR`,
//! - `tests/data/hf-reference/qwen35.jsonl`, checked with the folder in
//!   `EASYLABS_HF_QWEN35_DIR`.
//!
//! A missing file prints "skipped: reference file missing" and is not counted as passed;
//! with `EASYLABS_HF_REQUIRE=1` it makes the run fail.
//!
//! One line per pair, either a text or a chat:
//!
//! ```text
//! {"text": "...", "special": "recognize", "ids": [1, 2]}
//! {"chat": [{"role": "user", "content": "..."}], "add_generation_prompt": true,
//!  "enable_thinking": false, "ids": [1, 2]}
//! ```

mod hf_common;

use easylabs_tokenizer::{
    ChatMessage, ChatOptions, ChatRole, HfModelFiles, HfUnknownBytes, SpecialTokenText,
};
use hf_common::{Outcome, folder_from, roomy, run};
use serde_json::Value;
use std::{fs, path::Path, process::ExitCode};

fn role(name: &str) -> ChatRole {
    match name {
        "system" => ChatRole::System,
        "user" => ChatRole::User,
        "assistant" => ChatRole::Assistant,
        other => panic!("unknown role {other}"),
    }
}

fn ids(line: &Value) -> Vec<u32> {
    line["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| u32::try_from(id.as_u64().unwrap()).unwrap())
        .collect()
}

fn check(file: &str, variable: &str) -> Outcome {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/hf-reference")
        .join(file);
    if !path.exists() {
        println!("skipped: reference file missing ({})", path.display());
        return Outcome::Skipped("reference file missing".to_owned());
    }
    let Some(folder) = folder_from(variable) else {
        return Outcome::Skipped(format!("the environment variable {variable} is not set"));
    };
    let mut files = HfModelFiles::load(&folder, &roomy()).unwrap();
    // The pairs were made with the library, which treats a byte without a token in its own
    // way; the default of this crate refuses such a text instead.
    files.set_unknown_bytes(HfUnknownBytes::LikeReference);
    let text = fs::read_to_string(&path).unwrap();
    let mut pairs = 0;
    for (number, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let line: Value = serde_json::from_str(line).unwrap();
        let expected = ids(&line);
        let found = if let Some(text) = line["text"].as_str() {
            let specials = match line["special"].as_str() {
                Some("as_text") => SpecialTokenText::AsText,
                _ => SpecialTokenText::Recognize,
            };
            files.tokenizer().encode(text, specials).unwrap()
        } else {
            let messages: Vec<ChatMessage> = line["chat"]
                .as_array()
                .unwrap()
                .iter()
                .map(|message| ChatMessage {
                    role: role(message["role"].as_str().unwrap()),
                    content: message["content"].as_str().unwrap().to_owned(),
                })
                .collect();
            let options = ChatOptions {
                add_generation_prompt: line["add_generation_prompt"].as_bool().unwrap(),
                enable_thinking: line["enable_thinking"].as_bool().unwrap_or(false),
            };
            files.encode_chat(&messages, &options).unwrap()
        };
        assert_eq!(found, expected, "{file}, line {}", number + 1);
        pairs += 1;
    }
    assert!(pairs > 0, "{file} holds no pair");
    println!("{file}: {pairs} pairs agree");
    Outcome::Passed
}

fn smollm2() -> Outcome {
    check("smollm2.jsonl", "EASYLABS_HF_SMOLLM2_DIR")
}

fn qwen35() -> Outcome {
    check("qwen35.jsonl", "EASYLABS_HF_QWEN35_DIR")
}

fn main() -> ExitCode {
    run(&[("reference_smollm2", smollm2), ("reference_qwen35", qwen35)])
}
