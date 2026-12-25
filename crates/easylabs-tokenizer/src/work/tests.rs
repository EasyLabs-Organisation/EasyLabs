//! Encoding and training do at most about twice the work for twice the input.
//!
//! Each case runs the same operation on an input and on one twice as large and compares the
//! steps the inner loops counted (see the parent module). A loop that goes over the rest of
//! the input at each place would show up as four times the work.

use super::take;
use crate::{
    BpeConfig, BpeTokenizer, HfLimits, HfTokenizer, SpecialTokenText, Tokenizer, TokenizerLimits,
};
use serde_json::{Value, json};
use std::ops::ControlFlow;

const QWEN35: &str = r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?[\p{L}\p{M}]+|\p{N}| ?[^\s\p{L}\p{M}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+";

fn limits() -> HfLimits {
    HfLimits {
        max_file_bytes: 64 << 20,
        max_vocab_size: 400_000,
        max_merges: 400_000,
        max_vocabulary_bytes: 64 << 20,
        max_token_bytes: 1 << 20,
        max_components: 1_000_000,
        max_pattern_bytes: 4_096,
        max_text_bytes: 64 << 20,
        max_decoded_bytes: 64 << 20,
    }
}

/// The byte-level character of a byte, as GPT-2 defines it (written here apart from the
/// crate's own table).
fn byte_char(byte: u8) -> char {
    let printable = |b: u8| (b'!'..=b'~').contains(&b) || (0xA1..=0xAC).contains(&b) || b >= 0xAE;
    if printable(byte) {
        return char::from(byte);
    }
    let rank = (0..byte).filter(|&b| !printable(b)).count() as u32;
    char::from_u32(0x100 + rank).unwrap_or('\0')
}

fn byte_level() -> Value {
    json!({"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": false,
        "use_regex": false})
}

fn gpt2_steps() -> Vec<Value> {
    vec![
        json!({"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": true,
        "use_regex": true}),
    ]
}

fn qwen_steps() -> Vec<Value> {
    vec![
        json!({"type": "Split", "pattern": {"Regex": QWEN35}, "behavior": "Isolated",
            "invert": false}),
        byte_level(),
    ]
}

/// A `tokenizer.json` with the 256 byte tokens, the merges (in byte-level form, each
/// making the next id) and the added tokens.
fn tokenizer(steps: Vec<Value>, merges: &[(&str, &str)], added: Vec<Value>) -> HfTokenizer {
    try_tokenizer(steps, merges, added).unwrap_or_else(|error| panic!("{error}"))
}

/// [`tokenizer`], or why the file is refused.
fn try_tokenizer(
    steps: Vec<Value>,
    merges: &[(&str, &str)],
    added: Vec<Value>,
) -> Result<HfTokenizer, crate::TokenizerError> {
    let mut vocab = serde_json::Map::new();
    for byte in 0..=255u8 {
        vocab.insert(byte_char(byte).to_string(), json!(byte));
    }
    for (rank, (left, right)) in merges.iter().enumerate() {
        vocab.insert(format!("{left}{right}"), json!(256 + rank));
    }
    let lines: Vec<String> = merges.iter().map(|(l, r)| format!("{l} {r}")).collect();
    let file = json!({
        "version": "1.0", "truncation": null, "padding": null,
        "added_tokens": added,
        "normalizer": null,
        "pre_tokenizer": {"type": "Sequence", "pretokenizers": steps},
        "post_processor": null,
        "decoder": {"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": false,
            "use_regex": false},
        "model": {"type": "BPE", "dropout": null, "unk_token": null,
            "continuing_subword_prefix": null, "end_of_word_suffix": null, "fuse_unk": false,
            "byte_fallback": false, "ignore_merges": false, "vocab": vocab, "merges": lines}
    });
    HfTokenizer::from_json(&serde_json::to_vec(&file).unwrap_or_default(), &limits())
}

fn added(id: usize, content: &str, lstrip: bool, rstrip: bool, special: bool) -> Value {
    json!({"id": id, "content": content, "single_word": false, "lstrip": lstrip,
        "rstrip": rstrip, "normalized": false, "special": special})
}

/// The steps `run` takes.
fn work(run: impl FnOnce()) -> u64 {
    take();
    run();
    take()
}

/// Encodes `small` and `large` (about twice as long) and checks the work.
fn encodes_linearly(name: &str, tokenizer: &HfTokenizer, small: &str, large: &str) {
    let encode = |text: &str| {
        work(|| {
            tokenizer
                .encode(text, SpecialTokenText::Recognize)
                .unwrap_or_else(|error| panic!("{error}"));
        })
    };
    at_most_twice(name, encode(small), encode(large));
}

fn at_most_twice(name: &str, small: u64, large: u64) {
    assert!(small > 0, "{name}: nothing was counted");
    assert!(
        large * 4 <= small * 9 + 256,
        "{name}: {small} steps for the input, {large} for twice the input"
    );
}

#[test]
fn a_long_word_without_spaces() {
    let tokenizer = tokenizer(gpt2_steps(), &[("a", "b"), ("ab", "ab")], Vec::new());
    encodes_linearly(
        "one word",
        &tokenizer,
        &"ab".repeat(4_000),
        &"ab".repeat(8_000),
    );
}

#[test]
fn long_runs_of_white_space_and_line_ends() {
    let tokenizer = tokenizer(qwen_steps(), &[("Ġ", "Ġ")], Vec::new());
    let mixed = |n: usize| "x \t\n  \r\n ".repeat(n);
    encodes_linearly("mixed", &tokenizer, &mixed(1_000), &mixed(2_000));
    let run = |n: usize| format!("x{}y", " ".repeat(n));
    encodes_linearly("one run", &tokenizer, &run(5_000), &run(10_000));
    let lines = |n: usize| format!("x{}y", " \n".repeat(n));
    encodes_linearly("lines", &tokenizer, &lines(5_000), &lines(10_000));
    let gpt2 = self::tokenizer(gpt2_steps(), &[], Vec::new());
    encodes_linearly("gpt-2 run", &gpt2, &run(5_000), &run(10_000));
}

#[test]
fn many_special_tokens() {
    let tokenizer = tokenizer(
        gpt2_steps(),
        &[],
        vec![
            added(256, "<|s|>", false, false, true),
            added(257, "<|e|>", true, true, true),
        ],
    );
    let text = |n: usize| "<|s|>a <|e|> ".repeat(n);
    encodes_linearly("specials", &tokenizer, &text(2_000), &text(4_000));
}

#[test]
fn a_long_added_token_that_almost_matches_everywhere() {
    // The token is k letters a and a b; the text is 2k letters a. At each place the token
    // matches up to the end of the text, then fails.
    let case = |k: usize| {
        let token = format!("{}b", "a".repeat(k));
        let tokenizer = tokenizer(
            gpt2_steps(),
            &[],
            vec![added(256, &token, false, false, true)],
        );
        let text = "a".repeat(2 * k);
        work(|| {
            tokenizer
                .encode(&text, SpecialTokenText::Recognize)
                .unwrap_or_else(|error| panic!("{error}"));
        })
    };
    at_most_twice("long added token", case(1_000), case(2_000));
}

#[test]
fn a_token_that_takes_the_white_space_on_its_right() {
    // A space as added token with rstrip: every space is a match, and each match would take
    // all the spaces after it.
    let tokenizer = tokenizer(gpt2_steps(), &[], vec![added(256, " ", false, true, false)]);
    let spaces = |n: usize| format!("a{}b", " ".repeat(n));
    encodes_linearly("rstrip", &tokenizer, &spaces(2_000), &spaces(4_000));
    let left = self::tokenizer(gpt2_steps(), &[], vec![added(256, " ", true, false, false)]);
    encodes_linearly("lstrip", &left, &spaces(2_000), &spaces(4_000));
}

#[test]
fn many_steps_of_the_pre_tokenizer_are_not_a_deep_recursion() {
    // A flat list of many steps: each is applied to all pieces in turn, not by one call per
    // step inside the other, so a long list cannot exhaust the stack.
    let mut steps = vec![json!({"type": "Digits", "individual_digits": false}); 100_000];
    steps.push(byte_level());
    let tokenizer = tokenizer(steps, &[], Vec::new());
    let handle = std::thread::Builder::new()
        .stack_size(256 << 10)
        .spawn(move || tokenizer.encode("a1b22", SpecialTokenText::Recognize));
    let ids = handle
        .map(|thread| thread.join())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        ids.ok().and_then(Result::ok),
        Some(vec![97, 49, 98, 50, 50])
    );
}

#[test]
fn repeated_digit_steps_are_done_once() {
    // Cutting out digits again cuts nothing more, so a run of equal steps is one step.
    let digits = json!({"type": "Digits", "individual_digits": true});
    let one = tokenizer(vec![digits.clone(), byte_level()], &[], Vec::new());
    let mut steps = vec![digits; 50];
    steps.push(byte_level());
    let many = tokenizer(steps, &[], Vec::new());
    let text = "12 ab 345 c".repeat(200);
    let encode = |tokenizer: &HfTokenizer| {
        let mut ids = Vec::new();
        let steps = work(|| {
            ids = tokenizer
                .encode(&text, SpecialTokenText::Recognize)
                .unwrap_or_else(|error| panic!("{error}"));
        });
        (ids, steps)
    };
    let (ids_one, work_one) = encode(&one);
    let (ids_many, work_many) = encode(&many);
    assert_eq!(ids_one, ids_many);
    assert_eq!(work_one, work_many);
}

/// The steps of a pipeline with the Qwen3.5 split repeated `times` times.
fn repeated(step: &Value, times: usize) -> Vec<Value> {
    let mut steps = vec![step.clone(); times];
    steps.push(byte_level());
    steps
}

#[test]
fn no_accepted_pre_tokenizer_costs_more_than_a_fixed_number_of_passes() {
    let text = "a1b2 c3 456 def\n".repeat(400);
    let digits = |individual: bool| json!({"type": "Digits", "individual_digits": individual});
    let split = |pattern: &str| {
        json!({"type": "Split", "pattern": {"Regex": pattern}, "behavior": "Isolated",
            "invert": false})
    };
    let gpt2 = r"'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+";
    // One pass of the most costly step there is.
    let single = tokenizer(repeated(&split(QWEN35), 1), &[], Vec::new());
    let one_pass = work(|| {
        let _ = single.encode(&text, SpecialTokenText::Recognize);
    });
    let alternating_digits: Vec<Value> = (0..1_000)
        .map(|at| digits(at % 2 == 1))
        .chain([byte_level()])
        .collect();
    let mixed: Vec<Value> = (0..600)
        .map(|at| match at % 3 {
            0 => split(QWEN35),
            1 => digits(at % 2 == 0),
            _ => split(gpt2),
        })
        .chain([byte_level()])
        .collect();
    let cases = [
        ("alternating digits", alternating_digits),
        ("repeated split", repeated(&split(QWEN35), 500)),
        ("repeated gpt2 split", repeated(&split(gpt2), 500)),
        ("mixed", mixed),
        ("seventeen splits", repeated(&split(QWEN35), 17)),
    ];
    let mut refused = 0;
    for (name, steps) in cases {
        match try_tokenizer(steps, &[], Vec::new()) {
            Ok(tokenizer) => {
                let mut ids = Vec::new();
                let cost = work(|| {
                    ids = tokenizer
                        .encode(&text, SpecialTokenText::Recognize)
                        .unwrap_or_else(|error| panic!("{error}"));
                });
                assert!(
                    cost <= one_pass * 17,
                    "{name}: {cost} steps, one pass takes {one_pass}"
                );
            }
            Err(error) => {
                refused += 1;
                assert_eq!(error.code(), "EL-TOK-202", "{name}: {error}");
            }
        }
    }
    assert!(refused > 0);
}

#[test]
fn digit_steps_after_an_equal_or_stronger_one_change_nothing_and_are_dropped() {
    let digits = |individual: bool| json!({"type": "Digits", "individual_digits": individual});
    let split = json!({"type": "Split", "pattern": {"Regex": QWEN35}, "behavior": "Isolated",
        "invert": false});
    let text = "12 ab 345 c 6789x".repeat(100);
    for (steps, kept) in [
        (
            vec![digits(false), digits(true), digits(false), digits(true)],
            vec![digits(false), digits(true)],
        ),
        (
            vec![digits(true), digits(false), digits(true)],
            vec![digits(true)],
        ),
        (
            vec![digits(false), split.clone(), digits(false), split.clone()],
            vec![digits(false), split.clone(), split.clone()],
        ),
        (
            vec![split.clone(), digits(true), split.clone(), digits(false)],
            vec![split.clone(), digits(true), split.clone()],
        ),
    ] {
        let many = tokenizer(
            steps.into_iter().chain([byte_level()]).collect(),
            &[],
            Vec::new(),
        );
        let few = tokenizer(
            kept.into_iter().chain([byte_level()]).collect(),
            &[],
            Vec::new(),
        );
        let encode = |tokenizer: &HfTokenizer| {
            let mut ids = Vec::new();
            let cost = work(|| {
                ids = tokenizer
                    .encode(&text, SpecialTokenText::Recognize)
                    .unwrap_or_else(|error| panic!("{error}"));
            });
            (ids, cost)
        };
        assert_eq!(encode(&many), encode(&few));
    }
}

fn native_limits() -> TokenizerLimits {
    TokenizerLimits {
        max_text_bytes: 64 << 20,
        max_vocab_size: 100_000,
        max_token_bytes: 1 << 20,
        max_vocabulary_bytes: 64 << 20,
        max_special_name_bytes: 64,
        max_file_bytes: 8 << 20,
    }
}

#[test]
fn training_and_native_encoding() {
    // Twice the texts: the same text given twice. Merges never cross from one text into
    // the next, so every count doubles and the same merges are made in the same order.
    let words = ["kalo", "mira", "tune", "sovi", "depa", "gezu", "ka", "lomi"];
    let text: String = (0..4_000)
        .map(|i| words[(i * 7 + i / 3) % words.len()])
        .collect::<Vec<_>>()
        .join(" ");
    let config = BpeConfig {
        vocab_size: 256 + 60,
        special_tokens: Vec::new(),
        // With a threshold above 1, a pair seen once would pass it in the doubled texts.
        min_pair_count: 1,
    };
    let train = |texts: &[&str]| {
        let mut result = None;
        let steps = work(|| {
            result = BpeTokenizer::train(
                texts.iter().copied(),
                &config,
                &native_limits(),
                &mut |_| ControlFlow::Continue(()),
            )
            .ok();
        });
        (result, steps)
    };
    let (once, work_once) = train(&[&text]);
    let (twice, work_twice) = train(&[&text, &text]);
    let (once, twice) = (
        once.unwrap_or_else(|| panic!()),
        twice.unwrap_or_else(|| panic!()),
    );
    assert_eq!(once.merges(), twice.merges());
    at_most_twice("training", work_once, work_twice);
    let long = text.repeat(2);
    let encode = |text: &str| work(|| drop(once.encode(text)));
    at_most_twice("native encoding", encode(&text), encode(&long));
    let word = |n: usize| "kalomira".repeat(n);
    at_most_twice(
        "native long word",
        encode(&word(2_000)),
        encode(&word(4_000)),
    );
}
