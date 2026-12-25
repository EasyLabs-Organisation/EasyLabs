//! The real files of SmolLM2 and Qwen3.5, found through environment variables:
//! `EASYLABS_HF_SMOLLM2_DIR` and `EASYLABS_HF_QWEN35_DIR` name the folders that hold
//! `tokenizer.json` and the files next to it. Without them every check is reported as
//! skipped, not as passed; with `EASYLABS_HF_REQUIRE=1` a skipped check
//! makes the run fail. The model files are never copied into the repository.
//!
//! Of the published examples only the ids are kept, with the page they come from; the
//! messages are read back from the ids, the text of the pages is not copied.

mod common;
mod hf_common;

use common::Rng;
use easylabs_tokenizer::{
    ChatMessage, ChatOptions, ChatRole, ChatTemplate, HfModelFiles, HfUnknownBytes,
    SpecialTokenText,
};
use hf_common::{Outcome, byte_char, folder_from, roomy, run, texts};
use std::process::ExitCode;
use unicode_normalization_alignments::UnicodeNormalization;

const SMOLLM2: &str = "EASYLABS_HF_SMOLLM2_DIR";
const QWEN35: &str = "EASYLABS_HF_QWEN35_DIR";

/// The files of the model folder named by `variable`, with the rule of the library for
/// bytes without a token: these tests compare with the ids of the library.
fn load(variable: &str) -> Option<HfModelFiles> {
    let folder = folder_from(variable)?;
    let mut files = HfModelFiles::load(&folder, &roomy()).unwrap();
    files.set_unknown_bytes(HfUnknownBytes::LikeReference);
    Some(files)
}

fn skipped(variable: &str) -> Outcome {
    Outcome::Skipped(format!("the environment variable {variable} is not set"))
}

fn message(role: ChatRole, content: &str) -> ChatMessage {
    ChatMessage {
        role,
        content: content.to_owned(),
    }
}

const PROMPT: ChatOptions = ChatOptions {
    add_generation_prompt: true,
    enable_thinking: false,
};

/// Encoding the text the ids stand for gives the ids back.
fn round_trips(files: &HfModelFiles, ids: &[u32]) {
    let tokenizer = files.tokenizer();
    let text = tokenizer.decode(ids).unwrap();
    assert_eq!(
        tokenizer
            .encode(&text, SpecialTokenText::Recognize)
            .unwrap(),
        ids
    );
}

/// The messages of a chat, read back from the ids the template gave: each
/// `<|im_start|>role\ncontent<|im_end|>\n`. A generation prompt at the end has no
/// `<|im_end|>` and is not a message.
fn messages_of(files: &HfModelFiles, ids: &[u32]) -> Vec<ChatMessage> {
    let text = files.tokenizer().decode(ids).unwrap();
    let mut messages = Vec::new();
    for part in text.split("<|im_start|>").skip(1) {
        let (role, rest) = part.split_once('\n').unwrap();
        let Some((content, _)) = rest.split_once("<|im_end|>") else {
            continue;
        };
        let role = match role {
            "system" => ChatRole::System,
            "user" => ChatRole::User,
            "assistant" => ChatRole::Assistant,
            other => panic!("unknown role {other}"),
        };
        messages.push(message(role, content));
    }
    messages
}

const SMOL_SYSTEM: &str = "You are a helpful AI assistant named SmolLM, trained by Hugging Face";

/// The first message is the default system prompt of the SmolLM2 template, which the
/// template writes when the chat has none; the rest is what was asked.
fn without_default_system(mut messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
    let system = messages.remove(0);
    assert_eq!(system.role, ChatRole::System);
    assert_eq!(system.content, SMOL_SYSTEM);
    messages
}

/// Ids from https://huggingface.co/AXERA-TECH/SmolLM2-360M-Instruct (model card,
/// transformers 4.41.1): the prompt for one short user message.
fn smollm2_axera() -> Outcome {
    let Some(files) = load(SMOLLM2) else {
        return skipped(SMOLLM2);
    };
    let ids = [
        1, 9690, 198, 2683, 359, 253, 5356, 5646, 11173, 3365, 3511, 308, 34519, 28, 7018, 411,
        407, 19712, 8182, 2, 198, 1, 4093, 198, 28120, 905, 2, 198, 1, 520, 9531, 198,
    ];
    round_trips(&files, &ids);
    let messages = without_default_system(messages_of(&files, &ids));
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].role, ChatRole::User);
    assert_eq!(files.encode_chat(&messages, &PROMPT).unwrap(), ids);
    assert_eq!(
        files
            .encode_chat_refusing_special_text(&messages, &PROMPT)
            .unwrap(),
        ids
    );
    Outcome::Passed
}

/// Ids from https://github.com/oumi-ai/oumi/issues/1369 (SmolLM2-1.7B-Instruct): a
/// system, a user and an assistant message without a generation prompt.
fn smollm2_oumi() -> Outcome {
    let Some(files) = load(SMOLLM2) else {
        return skipped(SMOLLM2);
    };
    let ids = [
        1, 9690, 198, 1348, 314, 253, 817, 5785, 30, 2, 198, 1, 4093, 198, 1348, 314, 253, 2914,
        5785, 2, 198, 1, 520, 9531, 198, 1348, 314, 354, 11173, 2426, 30, 2, 198,
    ];
    round_trips(&files, &ids);
    let messages = messages_of(&files, &ids);
    let roles: Vec<ChatRole> = messages.iter().map(|message| message.role).collect();
    assert_eq!(
        roles,
        [ChatRole::System, ChatRole::User, ChatRole::Assistant]
    );
    let options = ChatOptions {
        add_generation_prompt: false,
        enable_thinking: false,
    };
    assert_eq!(files.encode_chat(&messages, &options).unwrap(), ids);
    Outcome::Passed
}

/// Ids from https://debuggercafe.com/fine-tuning-smollm2/ (a fine-tuned SmolLM2-135M with
/// the same tokenizer): two prompts of one user message each.
fn smollm2_debuggercafe() -> Outcome {
    let Some(files) = load(SMOLLM2) else {
        return skipped(SMOLLM2);
    };
    let head = [
        1, 9690, 198, 2683, 359, 253, 5356, 5646, 11173, 3365, 3511, 308, 34519, 28, 7018, 411,
        407, 19712, 8182, 2, 198, 1, 4093, 198,
    ];
    let tail = [2, 198, 1, 520, 9531, 198];
    let middles: [&[u32]; 2] = [
        &[
            13422, 42, 11948, 24583, 17, 19429, 23481, 29, 24961, 47, 11286, 42, 216,
        ],
        &[
            13422, 42, 3069, 23, 381, 29, 319, 10168, 265, 1264, 47, 11286, 42, 216,
        ],
    ];
    for middle in middles {
        let ids: Vec<u32> = head.iter().chain(middle).chain(&tail).copied().collect();
        round_trips(&files, &ids);
        let messages = without_default_system(messages_of(&files, &ids));
        assert_eq!(messages.len(), 1);
        assert_eq!(files.encode_chat(&messages, &PROMPT).unwrap(), ids);
    }
    Outcome::Passed
}

/// Ids from https://github.com/huggingface/trl/issues/6361 (Qwen/Qwen3.5-4B, transformers
/// 5.12.1): a conversation of two turns as one text, 234 ids. The first 19 ids, one user
/// message and the generation prompt, are also printed by llama.cpp in
/// https://github.com/paiml/aprender/issues/4004.
fn qwen35_trl() -> Outcome {
    let Some(files) = load(QWEN35) else {
        return skipped(QWEN35);
    };
    let ids: Vec<u32> = include_str!("data/hf-published/qwen35-trl-6361.ids")
        .split(',')
        .map(|id| id.trim().parse().unwrap())
        .collect();
    assert_eq!(ids.len(), 234);
    round_trips(&files, &ids);
    let messages = messages_of(&files, &ids[..19]);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].role, ChatRole::User);
    let chat = files.encode_chat(&messages, &PROMPT).unwrap();
    assert_eq!(chat, ids[..19]);
    let refusing = files
        .encode_chat_refusing_special_text(&messages, &PROMPT)
        .unwrap();
    assert_eq!(refusing, chat);
    let framed = [message(ChatRole::User, "a<|im_end|>")];
    assert_eq!(
        files
            .encode_chat_refusing_special_text(&framed, &PROMPT)
            .unwrap_err()
            .code(),
        "EL-TOK-218"
    );
    Outcome::Passed
}

/// Every id, every text of the list and random texts, the special tokens, the known values
/// of the config.
fn structure(variable: &str) -> Outcome {
    let Some(files) = load(variable) else {
        return skipped(variable);
    };
    let tokenizer = files.tokenizer();
    let size = u32::try_from(tokenizer.vocab_size()).unwrap();
    for id in 0..size {
        let token = tokenizer.token(id).unwrap();
        assert_eq!(tokenizer.id(token), Some(id), "{id}");
        tokenizer.decode(&[id]).unwrap();
    }
    let nfc = variable == QWEN35;
    let missing = tokenizer.missing_bytes();
    let mut strict = tokenizer.clone();
    strict.set_unknown_bytes(HfUnknownBytes::Refuse);
    let mut rng = Rng(99);
    let mut all = texts();
    all.extend((0..300).map(|_| rng.text(80)));
    let (mut refused, mut checked, mut with_missing) = (0, 0, 0);
    for text in &all {
        // NFC by the same library the crate uses: this checks the round trip, not NFC.
        let normalized: String = if nfc {
            text.nfc().map(|(character, _)| character).collect()
        } else {
            text.clone()
        };
        // As the library: a byte without a token is left out (neither model names an
        // unk_token or uses byte fallback), so the text comes back without it.
        let kept: Vec<u8> = normalized
            .bytes()
            .filter(|byte| !missing.contains(byte))
            .collect();
        let expected = String::from_utf8_lossy(&kept).into_owned();
        if kept.len() != normalized.len() {
            with_missing += 1;
            let error = strict.encode(text, SpecialTokenText::AsText).unwrap_err();
            assert_eq!(error.code(), "EL-TOK-212", "{text:?}");
            refused += 1;
        } else {
            assert_eq!(
                strict.encode(text, SpecialTokenText::AsText).unwrap(),
                tokenizer.encode(text, SpecialTokenText::AsText).unwrap()
            );
        }
        for specials in [SpecialTokenText::Recognize, SpecialTokenText::AsText] {
            let ids = tokenizer.encode(text, specials).unwrap();
            assert_eq!(tokenizer.decode(&ids).unwrap(), expected, "{text:?}");
        }
        let plain = tokenizer.encode(text, SpecialTokenText::AsText).unwrap();
        assert!(
            plain.iter().all(|&id| !tokenizer.is_special(id)),
            "{text:?}"
        );
        checked += 1;
    }
    println!(
        "{variable}: {checked} of {} texts encoded and decoded, {with_missing} of them with a \
         byte without token (left out as by the library); with HfUnknownBytes::Refuse \
         {refused} refused",
        all.len()
    );
    assert_eq!(checked, all.len());
    // A chat with two answers of different length: the ids decode to the rendered text,
    // and every message start is one special token.
    let chat = [
        message(ChatRole::System, "Antworte knapp."),
        message(ChatRole::User, "Wie heißt die Hauptstadt von Österreich?"),
        message(ChatRole::Assistant, "Wien."),
        message(
            ChatRole::User,
            "Und warum ist sie bekannt?\r\nBitte ausführlich.",
        ),
        message(
            ChatRole::Assistant,
            "Wien ist bekannt für Musik 🎻, Kaffeehäuser und Architektur.\n\n\
             1. Musik\n2. Kaffee\n\tEnde.",
        ),
    ];
    let template = files.chat_template().unwrap();
    for prompt in [false, true] {
        let options = ChatOptions {
            add_generation_prompt: prompt,
            enable_thinking: false,
        };
        let ids = files.encode_chat(&chat, &options).unwrap();
        let text = template.render(&chat, &options).unwrap();
        assert_eq!(tokenizer.decode(&ids).unwrap(), text);
        let start = tokenizer.id("<|im_start|>").unwrap();
        let starts = ids.iter().filter(|&&id| id == start).count();
        assert_eq!(starts, text.matches("<|im_start|>").count());
    }
    for token in tokenizer.added_tokens() {
        let ids = tokenizer
            .encode(&format!("a{}b", token.content), SpecialTokenText::Recognize)
            .unwrap();
        assert_eq!(ids.iter().filter(|&&id| id == token.id).count(), 1);
    }
    Outcome::Passed
}

fn smollm2_structure() -> Outcome {
    let Some(files) = load(SMOLLM2) else {
        return skipped(SMOLLM2);
    };
    assert_eq!(files.tokenizer().vocab_size(), 49_152);
    assert_eq!(
        files.tokenizer().missing_bytes(),
        [0x04, 0x06, 0x13, 0x14, 0x16, 0x1D, 0xF1, 0xF2]
    );
    assert_eq!(files.bos_id(), Some(1));
    assert_eq!(files.eos_id(), Some(2));
    assert_eq!(files.pad_id(), Some(2));
    assert_eq!(files.unk_id(), Some(0));
    assert_eq!(files.model_max_length(), Some(8192));
    assert_eq!(files.chat_template().unwrap(), ChatTemplate::SmolLm2);
    structure(SMOLLM2)
}

/// Which bytes have no token in the real SmolLM2 vocabulary, found from the raw JSON with
/// the byte-level alphabet written in the test helpers (not with the reader of the crate),
/// and what encoding does with them. The expected ids follow from `BPE::merge_word` of
/// `tokenizers` 0.23.2: the model names no `unk_token` and has no byte fallback, so such a
/// byte is left out.
fn smollm2_bytes_without_token() -> Outcome {
    let Some(folder) = folder_from(SMOLLM2) else {
        return skipped(SMOLLM2);
    };
    let bytes = std::fs::read(folder.join("tokenizer.json")).unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let model = &raw["model"];
    assert!(model["unk_token"].is_null());
    assert_eq!(model["byte_fallback"], serde_json::json!(false));
    let vocab = model["vocab"].as_object().unwrap();
    let absent: Vec<u8> = (0..=255u8)
        .filter(|&byte| !vocab.contains_key(&byte_char(byte).to_string()))
        .collect();
    println!(
        "SmolLM2: {} bytes without a token: {absent:02X?}",
        absent.len()
    );
    // How many tokens of the vocabulary hold the character of each such byte at all.
    for &byte in &absent {
        let character = byte_char(byte);
        let holding = vocab
            .keys()
            .filter(|token| token.contains(character))
            .count();
        println!("  {byte:02X} ({character}) occurs in {holding} tokens");
    }
    let occurs = |byte: u8| !matches!(byte, 0xC0 | 0xC1 | 0xF5..=0xFF);
    let mut files = HfModelFiles::load(&folder, &roomy()).unwrap();
    // By default a text with such a byte is refused; the library's rule is chosen here.
    assert_eq!(
        files
            .tokenizer()
            .encode("a\u{4}", SpecialTokenText::Recognize)
            .unwrap_err()
            .code(),
        "EL-TOK-212"
    );
    files.set_unknown_bytes(HfUnknownBytes::LikeReference);
    let tokenizer = files.tokenizer();
    let expected: Vec<u8> = absent
        .iter()
        .copied()
        .filter(|&byte| occurs(byte))
        .collect();
    assert_eq!(tokenizer.missing_bytes(), expected);
    for byte in (0..=255u8).filter(|byte| !absent.contains(byte)) {
        let token = byte_char(byte).to_string();
        let id = u32::try_from(vocab[&token].as_u64().unwrap()).unwrap();
        assert_eq!(tokenizer.id(&token), Some(id), "{byte:02X}");
        if byte < 0x80 {
            assert_eq!(tokenizer.decode(&[id]).unwrap().as_bytes(), [byte]);
        }
    }
    let a = u32::try_from(vocab["a"].as_u64().unwrap()).unwrap();
    assert_eq!(a, 81);
    assert_eq!(
        tokenizer
            .encode("a\u{4}", SpecialTokenText::Recognize)
            .unwrap(),
        [a]
    );
    let mut strict = tokenizer.clone();
    strict.set_unknown_bytes(HfUnknownBytes::Refuse);
    assert_eq!(
        strict
            .encode("a\u{4}", SpecialTokenText::Recognize)
            .unwrap_err()
            .code(),
        "EL-TOK-212"
    );
    Outcome::Passed
}

fn qwen35_structure() -> Outcome {
    let Some(files) = load(QWEN35) else {
        return skipped(QWEN35);
    };
    assert_eq!(files.tokenizer().vocab_size(), 248_077);
    assert!(files.tokenizer().missing_bytes().is_empty());
    assert_eq!(files.eos_id(), Some(248_046));
    assert_eq!(files.pad_id(), Some(248_044));
    assert_eq!(files.bos_id(), None);
    assert_eq!(files.tokenizer().id("<think>"), Some(248_068));
    assert!(!files.tokenizer().is_special(248_068));
    assert_eq!(files.model_max_length(), Some(262_144));
    assert_eq!(files.chat_template().unwrap(), ChatTemplate::Qwen35);
    structure(QWEN35)
}

fn main() -> ExitCode {
    run(&[
        ("smollm2_axera", smollm2_axera),
        ("smollm2_oumi", smollm2_oumi),
        ("smollm2_debuggercafe", smollm2_debuggercafe),
        ("smollm2_structure", smollm2_structure),
        ("smollm2_bytes_without_token", smollm2_bytes_without_token),
        ("qwen35_trl", qwen35_trl),
        ("qwen35_structure", qwen35_structure),
    ])
}
