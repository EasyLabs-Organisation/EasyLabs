//! Helpers for the tests of the reader for the files of the Hugging Face library `tokenizers`:
//! small hand-made `tokenizer.json` files, the texts every test runs on, and a small runner
//! for the tests that need files from outside the repository.

#![allow(dead_code)]

use easylabs_tokenizer::HfLimits;
use serde_json::{Value, json};
use std::{
    env,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    process::ExitCode,
};

/// The patterns the reader knows, as they stand in the files.
pub const GPT2_PATTERN: &str =
    r"'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+";
pub const QWEN35_PATTERN: &str = r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?[\p{L}\p{M}]+|\p{N}| ?[^\s\p{L}\p{M}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+";

/// Limits that no test comes near.
pub fn roomy() -> HfLimits {
    HfLimits {
        max_file_bytes: 64 << 20,
        max_vocab_size: 400_000,
        max_merges: 400_000,
        max_vocabulary_bytes: 64 << 20,
        max_token_bytes: 4_096,
        max_components: 1_000,
        max_pattern_bytes: 4_096,
        max_text_bytes: 16 << 20,
        max_decoded_bytes: 64 << 20,
    }
}

/// The character GPT-2 writes for a byte: the printable bytes stand for themselves, the other
/// 68 bytes are numbered in order from U+0100 on. Written here from the description, apart
/// from the crate.
pub fn byte_char(byte: u8) -> char {
    let printable = |b: u8| (b'!'..=b'~').contains(&b) || (0xA1..=0xAC).contains(&b) || b >= 0xAE;
    if printable(byte) {
        return char::from(byte);
    }
    let rank = (0..byte).filter(|&b| !printable(b)).count();
    char::from_u32(0x100 + u32::try_from(rank).unwrap()).unwrap()
}

/// The byte-level form of a text.
pub fn byte_level(text: &str) -> String {
    text.bytes().map(byte_char).collect()
}

/// A hand-made `tokenizer.json`. The vocabulary starts with the 256 byte tokens in byte
/// order (id = byte), then come the merged tokens in the order of the merges.
pub struct Fixture {
    pub normalizer: Value,
    pub pre_tokenizer: Value,
    pub post_processor: Value,
    pub decoder: Value,
    pub added: Vec<Value>,
    pub merges: Vec<(String, String)>,
    pub extra_vocab: Vec<String>,
}

impl Fixture {
    /// GPT-2 style: no normalizer, the byte-level step with its own pattern.
    pub fn gpt2() -> Self {
        Self {
            normalizer: Value::Null,
            pre_tokenizer: json!({"type": "ByteLevel", "add_prefix_space": false,
                "trim_offsets": true, "use_regex": true}),
            post_processor: Value::Null,
            decoder: json!({"type": "ByteLevel", "add_prefix_space": true,
                "trim_offsets": true, "use_regex": true}),
            added: Vec::new(),
            merges: Vec::new(),
            extra_vocab: Vec::new(),
        }
    }

    /// Qwen3.5 style: NFC, a split by the Qwen pattern, then bytes without a pattern.
    pub fn qwen() -> Self {
        Self {
            normalizer: json!({"type": "NFC"}),
            pre_tokenizer: json!({"type": "Sequence", "pretokenizers": [
                {"type": "Split", "pattern": {"Regex": QWEN35_PATTERN},
                    "behavior": "Isolated", "invert": false},
                {"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": false,
                    "use_regex": false}]}),
            post_processor: json!({"type": "ByteLevel", "add_prefix_space": false,
                "trim_offsets": false, "use_regex": false}),
            decoder: json!({"type": "ByteLevel", "add_prefix_space": false,
                "trim_offsets": false, "use_regex": false}),
            ..Self::gpt2()
        }
    }

    /// Adds a merge of two tokens written in byte-level form; the merged token gets the
    /// next id.
    pub fn merge(mut self, left: &str, right: &str) -> Self {
        self.merges.push((left.to_owned(), right.to_owned()));
        self
    }

    /// Adds an added token with the given id and flags.
    pub fn added(mut self, id: u32, content: &str, special: bool, normalized: bool) -> Self {
        self.added
            .push(json!({"id": id, "content": content, "single_word": false,
            "lstrip": false, "rstrip": false, "normalized": normalized, "special": special}));
        self
    }

    /// Adds a token to the vocabulary after the merged tokens.
    pub fn vocab_token(mut self, token: &str) -> Self {
        self.extra_vocab.push(token.to_owned());
        self
    }

    /// The vocabulary, in id order.
    pub fn vocab(&self) -> Vec<String> {
        let mut vocab: Vec<String> = (0..=255u8).map(|b| byte_char(b).to_string()).collect();
        for (left, right) in &self.merges {
            vocab.push(format!("{left}{right}"));
        }
        vocab.extend(self.extra_vocab.iter().cloned());
        vocab
    }

    /// The file as a JSON value.
    pub fn value(&self) -> Value {
        let vocab: serde_json::Map<String, Value> = self
            .vocab()
            .into_iter()
            .enumerate()
            .map(|(id, token)| (token, json!(id)))
            .collect();
        let merges: Vec<String> = self
            .merges
            .iter()
            .map(|(left, right)| format!("{left} {right}"))
            .collect();
        json!({
            "version": "1.0",
            "truncation": null,
            "padding": null,
            "added_tokens": self.added,
            "normalizer": self.normalizer,
            "pre_tokenizer": self.pre_tokenizer,
            "post_processor": self.post_processor,
            "decoder": self.decoder,
            "model": {
                "type": "BPE", "dropout": null, "unk_token": null,
                "continuing_subword_prefix": null, "end_of_word_suffix": null,
                "fuse_unk": false, "byte_fallback": false, "ignore_merges": false,
                "vocab": vocab, "merges": merges
            }
        })
    }

    /// The file as bytes.
    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(&self.value()).unwrap()
    }
}

/// The texts every structural test runs on: umlauts and ß, runs of spaces and tabs, both
/// kinds of line end, emoji and combined characters, numbers, source code, a very long word,
/// the empty text, and special tokens inside text.
pub fn texts() -> Vec<String> {
    vec![
        String::new(),
        "Grüße aus Köln: Äpfel, Öl und Übermaß – ß bleibt ß.".to_owned(),
        "zwei  Leerzeichen,   drei, \tTab\t\tzwei Tabs  \t gemischt   ".to_owned(),
        "Zeile eins\nZeile zwei\r\nZeile drei\n\n\r\n\r\nEnde\r".to_owned(),
        "Emoji 😀👍🏽 Familie 👨‍👩‍👧‍👦 Flagge 🇩🇪 und e\u{301} statt é, \u{1100}\u{1161} Hangul".to_owned(),
        "Zahlen 0 12 345 6789 3.14159 1,000,000 ²³ ½ ٣ 四 -42 +7e10".to_owned(),
        "fn main() {\n    let x: Vec<u32> = vec![1, 2, 3];\n\tprintln!(\"{x:?}\"); // ok\n}\n"
            .to_owned(),
        format!(
            "{} {}",
            "Donaudampfschifffahrt".repeat(40),
            "x".repeat(3_000)
        ),
        "Text<|im_start|>mitten<|im_end|>drin <|endoftext|> und <think>denken</think>".to_owned(),
        "It's, they'll, we'd, I'M, DON'T, 'S, 'ſ – contractions".to_owned(),
        "   führende und folgende Leerzeichen   ".to_owned(),
        "\u{0}\u{1}\u{7f} Steuerzeichen \u{85}\u{a0}\u{2028}\u{3000} Unicode-Leerzeichen"
            .to_owned(),
    ]
}

/// The folder an environment variable names, or `None` when it is not set.
pub fn folder_from(variable: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// A check with its name, for `run`.
pub type Check<'n> = (&'n str, fn() -> Outcome);

/// What one check of a runner without the standard harness ended with.
pub enum Outcome {
    /// The check ran and held.
    Passed,
    /// The check could not run; the text says why.
    Skipped(String),
}

/// Set to `1`, every skipped check makes the run fail: for a run that has to show that the
/// checks ran, for example before a release.
pub const REQUIRE: &str = "EASYLABS_HF_REQUIRE";

/// Runs the checks one after the other and prints one line per check. A skipped check is
/// reported as skipped, never as passed, and the last lines say that it proves nothing; a
/// panic is a failure and makes the exit code 1. With [`REQUIRE`] set to `1`, a skipped
/// check makes the exit code 1 as well. See [`summary`] for the last lines.
pub fn run(checks: &[Check]) -> ExitCode {
    let (mut passed, mut skipped, mut failed) = (0, 0, 0);
    for (name, check) in checks {
        match catch_unwind(AssertUnwindSafe(check)) {
            Ok(Outcome::Passed) => {
                passed += 1;
                println!("test {name} ... ok");
            }
            Ok(Outcome::Skipped(reason)) => {
                skipped += 1;
                println!("test {name} ... skipped: {reason}");
            }
            Err(_) => {
                failed += 1;
                println!("test {name} ... FAILED");
            }
        }
    }
    let required = env::var(REQUIRE).is_ok_and(|value| value == "1");
    let (lines, success) = summary(passed, failed, skipped, required);
    for line in lines {
        println!("{line}");
    }
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The last lines of a run and whether it succeeds.
///
/// - A skipped check never counts as passed: the counts name it apart, and a line starting
///   with `NOT CHECKED` says how many checks did not run.
/// - A run in which no check ran at all ends with a block of its own, framed by lines of
///   `=`, that says that the run proves nothing, so that it is not taken for a run with
///   some checks that did not apply.
/// - Without [`REQUIRE`], skipped checks do not fail the run, so that a machine without the
///   files can run the other tests; with it set to `1`, they do.
/// - A failed check always fails the run.
pub fn summary(
    passed: usize,
    failed: usize,
    skipped: usize,
    required: bool,
) -> (Vec<String>, bool) {
    let total = passed + failed + skipped;
    let mut lines = vec![format!(
        "result: {passed} passed; {failed} failed; {skipped} skipped"
    )];
    if skipped > 0 {
        lines.push(format!(
            "NOT CHECKED: {skipped} of {total} checks did not run; this run proves nothing about them."
        ));
        if required {
            lines.push(format!(
                "{REQUIRE}=1 requires every check to run: the run fails."
            ));
        } else {
            lines.push(format!(
                "With {REQUIRE}=1, a run with skipped checks fails."
            ));
        }
    }
    if skipped > 0 && skipped == total {
        let rule = "=".repeat(78);
        lines.push(rule.clone());
        lines.push(format!(
            "NO CHECK RAN: all {total} checks were skipped. This run proves nothing; it is not a \
             passed test."
        ));
        lines.push(rule);
    }
    let success = failed == 0 && !(required && skipped > 0);
    (lines, success)
}
