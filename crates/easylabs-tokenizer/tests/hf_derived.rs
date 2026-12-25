//! Cases worked out by hand from the source of the library `tokenizers` 0.23.2 and from the
//! text of the two chat templates. Each case names the place it is derived from:
//!
//! - the GPT-2 pattern `'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+`
//!   of `src/pre_tokenizers/byte_level.rs`, tried alternative by alternative at each place;
//! - the Qwen3.5 split pattern of its `tokenizer.json` (`QWEN35_PATTERN` in `hf_common`);
//! - `AddedVocabulary::find_matches` of `src/tokenizer/added_vocabulary.rs`: matches are
//!   found leftmost first, then longest; `lstrip` moves the start left over white space but
//!   never before the end of the previous match, `rstrip` moves the end right over white
//!   space; tokens with `normalized: false` are found in the raw text first, the others in
//!   the normalized rest;
//! - `Word::merge_all` of `src/models/bpe/word.rs`: the pair of the lowest rank is merged
//!   first, at equal rank the leftmost; a queued pair whose symbols have changed is skipped.
//!
//! The fixtures have the 256 byte tokens as ids 0 to 255 (id = byte) and no merges unless
//! a case adds them; the ids of merged and added tokens follow from 256 on.

mod hf_common;

use easylabs_tokenizer::{
    ChatMessage, ChatOptions, ChatRole, ChatTemplate, HfTokenizer,
    SpecialTokenText::{AsText, Recognize},
};
use hf_common::{Fixture, roomy};
use serde_json::{Value, json};

fn load(fixture: &Fixture) -> HfTokenizer {
    HfTokenizer::from_json(&fixture.bytes(), &roomy()).unwrap()
}

fn encode(tokenizer: &HfTokenizer, text: &str) -> Vec<u32> {
    tokenizer.encode(text, Recognize).unwrap()
}

/// An added token with all four flags as given.
fn token(id: u32, content: &str, special: bool, flags: [bool; 4]) -> Value {
    let [single_word, lstrip, rstrip, normalized] = flags;
    json!({"id": id, "content": content, "special": special, "single_word": single_word,
        "lstrip": lstrip, "rstrip": rstrip, "normalized": normalized})
}

const PLAIN: [bool; 4] = [false, false, false, false];
const LSTRIP: [bool; 4] = [false, true, false, false];
const RSTRIP: [bool; 4] = [false, false, true, false];
const BOTH: [bool; 4] = [false, true, true, false];

fn with_tokens(mut fixture: Fixture, tokens: Vec<Value>) -> HfTokenizer {
    fixture.added = tokens;
    load(&fixture)
}

#[test]
fn white_space_at_the_ends_and_in_runs_follows_the_gpt2_pattern() {
    // Merge "Ġa" = 256 (Ġ is the byte-level character of the space).
    let tokenizer = load(&Fixture::gpt2().merge("Ġ", "a"));
    // "  a  ": at 0 no alternative before `\s+(?!\S)` fits; it takes "  ", sees "a" after
    // it and gives back one space: " ". At 1 ` ?\p{L}+` takes " a". At 3 `\s+(?!\S)` takes
    // "  " up to the end.
    assert_eq!(encode(&tokenizer, "  a  "), [32, 256, 32, 32]);
    // "b   a": "b", then `\s+(?!\S)` gives "  " (the third space stays for " a"), then " a".
    assert_eq!(encode(&tokenizer, "b   a"), [98, 32, 32, 256]);
    assert_eq!(encode(&tokenizer, " a"), [256]);
    assert_eq!(encode(&tokenizer, "a "), [97, 32]);
    // A tab is no ASCII space: ` ?\p{L}+` does not take it, `\s+` alone does.
    assert_eq!(encode(&tokenizer, "\ta"), [9, 97]);
}

#[test]
fn line_ends_follow_each_pattern() {
    // Ċ is the character of \n (byte 10), č of \r (byte 13), Ġ of the space.
    let merges = |fixture: Fixture| {
        fixture
            .merge("Ċ", "Ċ") // 256
            .merge("č", "Ċ") // 257
            .merge("Ġ", "Ċ") // 258
    };
    let gpt2 = load(&merges(Fixture::gpt2()));
    // "a\n\nb": `\s+(?!\S)` takes "\n\n", sees "b", gives one back: "\n"; the second "\n"
    // is followed by "b", so only `\s+` takes it. The two never meet in one piece.
    assert_eq!(encode(&gpt2, "a\n\nb"), [97, 10, 10, 98]);
    assert_eq!(encode(&gpt2, "a\n\n"), [97, 256]);
    assert_eq!(encode(&gpt2, "a\r\nb"), [97, 13, 10, 98]);
    assert_eq!(encode(&gpt2, "a\r\n"), [97, 257]);
    // "a \n b": `\s+(?!\S)` takes " \n " and gives back the last space: " \n", then " b".
    assert_eq!(encode(&gpt2, "a \n b"), [97, 258, 32, 98]);

    let qwen = load(&merges(Fixture::qwen()));
    // `\s*[\r\n]+` takes "\r\n" and "\n\n" whole, even before a letter.
    assert_eq!(encode(&qwen, "a\r\nb"), [97, 257, 98]);
    assert_eq!(encode(&qwen, "a\n\nb"), [97, 256, 98]);
    // "a \n b": `\s*[\r\n]+` takes " \n" (the last space is no line end), then
    // `[^\r\n\p{L}\p{N}]?[\p{L}\p{M}]+` takes " b".
    assert_eq!(encode(&qwen, "a \n b"), [97, 258, 32, 98]);
}

#[test]
fn a_special_token_in_the_middle_and_at_word_ends() {
    let plain = with_tokens(Fixture::gpt2(), vec![token(256, "<m>", true, PLAIN)]);
    // Without strip flags the spaces stay: "a " gives "a" and " ", then " b".
    assert_eq!(encode(&plain, "a <m> b"), [97, 32, 256, 32, 98]);
    // Inside a word the token still cuts: a match needs no word boundary.
    assert_eq!(encode(&plain, "x<m>y"), [120, 256, 121]);
    assert_eq!(encode(&plain, "<m><m>"), [256, 256]);
    // As text, the same characters are bytes and no special id comes out.
    assert_eq!(plain.encode("a<m>", AsText).unwrap(), [97, 60, 109, 62]);

    let left = with_tokens(Fixture::gpt2(), vec![token(256, "<m>", true, LSTRIP)]);
    assert_eq!(encode(&left, "a <m> b"), [97, 256, 32, 98]);
    let right = with_tokens(Fixture::gpt2(), vec![token(256, "<m>", true, RSTRIP)]);
    assert_eq!(encode(&right, "a <m> b"), [97, 32, 256, 98]);
    let both = with_tokens(Fixture::gpt2(), vec![token(256, "<m>", true, BOTH)]);
    // lstrip takes both spaces before, rstrip "\n " after.
    assert_eq!(encode(&both, "a  <m>\n b"), [97, 256, 98]);
    assert_eq!(encode(&both, "  <m>  "), [256]);
}

#[test]
fn lstrip_never_reaches_into_the_previous_match() {
    // "<m> " ends with a space; "<n>" strips to the left. In "<m> <n>" the first match
    // ends at 4, so the start of "<n>" moves to max(3, 4) = 4: the space stays in "<m> ".
    let tokenizer = with_tokens(
        Fixture::gpt2(),
        vec![
            token(256, "<m> ", true, PLAIN),
            token(257, "<n>", true, LSTRIP),
        ],
    );
    assert_eq!(encode(&tokenizer, "<m> <n>"), [256, 257]);
    assert_eq!(encode(&tokenizer, "<m>  <n>"), [256, 257]);
    assert_eq!(encode(&tokenizer, "a <n>"), [97, 257]);
}

#[test]
fn a_normalized_token_is_found_in_the_normalized_text_only() {
    // Qwen normalizes with NFC: "e" + U+0301 becomes "é" (U+00E9, bytes C3 A9).
    let normalized = with_tokens(
        Fixture::qwen(),
        vec![token(256, "Café", false, [false, false, false, true])],
    );
    assert_eq!(encode(&normalized, "Cafe\u{301}!"), [256, 33]);
    assert_eq!(encode(&normalized, "Café!"), [256, 33]);
    // With normalized: false the token is looked for in the raw text, which holds
    // "e" + U+0301; the normalized rest is plain text: "Café" as one piece of bytes.
    let raw = with_tokens(Fixture::qwen(), vec![token(256, "Café", false, PLAIN)]);
    assert_eq!(encode(&raw, "Cafe\u{301}"), [67, 97, 102, 195, 169]);
    assert_eq!(encode(&raw, "Café"), [256]);
}

#[test]
fn single_word_is_refused_on_loading() {
    let mut fixture = Fixture::gpt2();
    fixture.added = vec![token(256, "<m>", true, [true, false, false, false])];
    let error = HfTokenizer::from_json(&fixture.bytes(), &roomy()).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-202");
}

#[test]
fn overlapping_tokens_leftmost_first_then_longest() {
    let tokenizer = with_tokens(
        Fixture::gpt2(),
        vec![
            token(256, "<a>", true, PLAIN),
            token(257, "a><b", true, PLAIN),
            token(258, "<a><b>", true, PLAIN),
        ],
    );
    // "<a>" starts at 1, "a><b" at 2: the leftmost wins although it is shorter.
    assert_eq!(encode(&tokenizer, "x<a><b"), [120, 256, 60, 98]);
    // At the same start the longest wins: "<a><b>" over "<a>".
    assert_eq!(encode(&tokenizer, "<a><b>"), [258]);
}

#[test]
fn characters_beyond_the_bmp_and_nfc() {
    let gpt2 = load(&Fixture::gpt2());
    // U+1F600 is F0 9F 98 80 in UTF-8; GPT-2 does not normalize.
    assert_eq!(encode(&gpt2, "😀"), [240, 159, 152, 128]);
    // U+212B ANGSTROM SIGN is E2 84 AB.
    assert_eq!(encode(&gpt2, "\u{212B}"), [226, 132, 171]);
    let qwen = load(&Fixture::qwen());
    // NFC: U+212B decomposes to U+00C5 (a singleton), "A" + U+030A composes to U+00C5;
    // both are C3 85.
    assert_eq!(encode(&qwen, "\u{212B}"), [195, 133]);
    assert_eq!(encode(&qwen, "A\u{30A}"), [195, 133]);
    // U+1D15E decomposes to U+1D157 U+1D165 and is excluded from composition, so NFC keeps
    // the two: F0 9D 85 97 and F0 9D 85 A5.
    assert_eq!(
        encode(&qwen, "\u{1D15E}"),
        [240, 157, 133, 151, 240, 157, 133, 165]
    );
    // U+1D538 has no decomposition: F0 9D 94 B8.
    assert_eq!(encode(&qwen, "\u{1D538}"), [240, 157, 148, 184]);
}

#[test]
fn ties_and_the_order_of_merges() {
    // "a a" = 256 (rank 0), "aa a" = 257 (rank 1).
    let tokenizer = load(&Fixture::gpt2().merge("a", "a").merge("aa", "a"));
    // aaa: both pairs have rank 0, the left one first: [aa, a], then "aa a".
    assert_eq!(encode(&tokenizer, "aaa"), [257]);
    // aaaa: [aa, a, a] -> the pair (a, a) of rank 0 beats (aa, a) of rank 1 -> [aa, aa].
    assert_eq!(encode(&tokenizer, "aaaa"), [256, 256]);
    // aaaaa: [aa, a, a, a] -> [aa, aa, a]; the queued (aa, a) at 0 now sees aa on its right
    // and is skipped; (aa, a) at 2 is merged -> [aa, aaa].
    assert_eq!(encode(&tokenizer, "aaaaa"), [256, 257]);
}

#[test]
fn a_very_long_word_is_one_piece() {
    let tokenizer = load(&Fixture::gpt2().merge("a", "a"));
    let mut expected = vec![256; 5_000];
    assert_eq!(encode(&tokenizer, &"a".repeat(10_000)), expected);
    expected.push(97);
    assert_eq!(encode(&tokenizer, &"a".repeat(10_001)), expected);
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
const NO_PROMPT: ChatOptions = ChatOptions {
    add_generation_prompt: false,
    enable_thinking: false,
};
const THINKING: ChatOptions = ChatOptions {
    add_generation_prompt: true,
    enable_thinking: true,
};
const SMOL_SYSTEM: &str = "You are a helpful AI assistant named SmolLM, trained by Hugging Face";

#[test]
fn smollm2_chats_without_system_with_empty_messages_and_both_prompt_settings() {
    // The template: `{% if loop.first and messages[0]['role'] != 'system' %}` writes its
    // system prompt, every message is `<|im_start|>role\ncontent<|im_end|>\n` with the
    // content as it is, and `add_generation_prompt` adds `<|im_start|>assistant\n`.
    let smol = ChatTemplate::SmolLm2;
    let empty_user = [message(ChatRole::User, "")];
    assert_eq!(
        smol.render(&empty_user, &NO_PROMPT).unwrap(),
        format!("<|im_start|>system\n{SMOL_SYSTEM}<|im_end|>\n<|im_start|>user\n<|im_end|>\n")
    );
    assert_eq!(
        smol.render(&empty_user, &PROMPT).unwrap(),
        format!(
            "<|im_start|>system\n{SMOL_SYSTEM}<|im_end|>\n<|im_start|>user\n<|im_end|>\n\
             <|im_start|>assistant\n"
        )
    );
    // An empty system message is still a system message: no default prompt.
    let empty_system = [message(ChatRole::System, ""), message(ChatRole::User, "x")];
    assert_eq!(
        smol.render(&empty_system, &PROMPT).unwrap(),
        "<|im_start|>system\n<|im_end|>\n<|im_start|>user\nx<|im_end|>\n<|im_start|>assistant\n"
    );
    assert_eq!(smol.render(&[], &NO_PROMPT).unwrap(), "");
}

#[test]
fn qwen_chats_without_system_with_empty_messages_and_both_prompt_settings() {
    // The template: a user message is `<|im_start|>user\n` + content|trim + `<|im_end|>\n`;
    // an answer after the last question gets `<think>\n` + thought + `\n</think>\n\n`; the
    // generation prompt is `<|im_start|>assistant\n` and then `<think>\n` if
    // `enable_thinking is defined and enable_thinking is true`, else
    // `<think>\n\n</think>\n\n`.
    let qwen = ChatTemplate::Qwen35;
    let empty_user = [message(ChatRole::User, "")];
    assert_eq!(
        qwen.render(&empty_user, &PROMPT).unwrap(),
        "<|im_start|>user\n<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
    );
    assert_eq!(
        qwen.render(&empty_user, &THINKING).unwrap(),
        "<|im_start|>user\n<|im_end|>\n<|im_start|>assistant\n<think>\n"
    );
    assert_eq!(
        qwen.render(&[message(ChatRole::User, "  Hallo \n")], &NO_PROMPT)
            .unwrap(),
        "<|im_start|>user\nHallo<|im_end|>\n"
    );
    // An empty answer after the question: an empty thought, an empty answer.
    let answered = [
        message(ChatRole::User, "Frage"),
        message(ChatRole::Assistant, ""),
    ];
    assert_eq!(
        qwen.render(&answered, &NO_PROMPT).unwrap(),
        "<|im_start|>user\nFrage<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n\
         <|im_end|>\n"
    );
    // Only a system message: the template raises "No user query found in messages."
    assert_eq!(
        qwen.render(&[message(ChatRole::System, "s")], &PROMPT)
            .unwrap_err()
            .code(),
        "EL-TOK-216"
    );
}
