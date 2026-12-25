//! A tokenizer file larger than one megabyte is read and written under the bound of the
//! caller, with the same strictness as a small one.

mod common;

use common::{roomy_limits, scratch_folder};
use easylabs_ir::WriteOptions;
use easylabs_tokenizer::{AnyTokenizer, Tokenizer, TokenizerFile, TokenizerKind, TokenizerLimits};
use std::fs;

const KEEP: WriteOptions = WriteOptions { overwrite: false };

fn limits() -> TokenizerLimits {
    TokenizerLimits {
        max_vocab_size: 200_000,
        ..roomy_limits()
    }
}

/// Every pair of bytes as a merge (ids 256 to 65 791), then a byte joined to such a pair
/// until the vocabulary holds 200 000 tokens. Written compactly, this is about 1.9 MB.
fn big_file() -> TokenizerFile {
    let mut merges = Vec::new();
    for left in 0..256u32 {
        for right in 0..256u32 {
            merges.push([left, right]);
        }
    }
    let pairs = 256 + merges.len() as u32;
    let mut next = 0u32;
    while 256 + merges.len() < 200_000 {
        merges.push([next % 256, 256 + (next / 256) % (pairs - 256)]);
        next += 1;
    }
    TokenizerFile::new(TokenizerKind::Bpe, Vec::new(), merges)
}

#[test]
fn a_file_of_more_than_a_megabyte_is_written_and_read_again() {
    let file = big_file();
    let tokenizer = AnyTokenizer::from_file(&file, &limits()).unwrap();
    let bytes = file.to_json_bytes().unwrap();
    assert!(bytes.len() > 1_500_000, "{} bytes", bytes.len());

    let folder = scratch_folder("large-file");
    let path = folder.join("tokenizer.json");
    tokenizer.save(&path, &limits(), KEEP).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let loaded = AnyTokenizer::load(&path, &limits()).unwrap();
    assert_eq!(loaded.fingerprint(), tokenizer.fingerprint());
    assert_eq!(loaded.encode("ab ba"), tokenizer.encode("ab ba"));
    fs::remove_dir_all(&folder).unwrap();

    let from_bytes = AnyTokenizer::from_json(&bytes, &limits()).unwrap();
    assert_eq!(from_bytes.fingerprint(), tokenizer.fingerprint());
    let max = bytes.len() as u64;
    assert_eq!(TokenizerFile::from_json_within(&bytes, max).unwrap(), file);
}

#[test]
fn the_bound_of_the_caller_still_applies() {
    let file = big_file();
    let bytes = file.to_json_bytes().unwrap();
    let max = bytes.len() as u64 - 1;
    let error = TokenizerFile::from_json_within(&bytes, max).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-110");
    let small = TokenizerLimits {
        max_file_bytes: max,
        ..limits()
    };
    assert_eq!(
        AnyTokenizer::from_json(&bytes, &small).unwrap_err().code(),
        "EL-TOK-110"
    );
    let tokenizer = AnyTokenizer::from_file(&file, &limits()).unwrap();
    let folder = scratch_folder("large-file-small");
    let path = folder.join("tokenizer.json");
    let error = tokenizer.save(&path, &small, KEEP).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-110");
    assert!(!path.exists());
    fs::remove_dir_all(&folder).unwrap();
}

/// A small file made larger than a megabyte with spaces, so that its form decides.
fn padded(text: &str) -> Vec<u8> {
    let mut bytes = Vec::from(text.as_bytes());
    bytes.extend(std::iter::repeat_n(b' ', 1_200_000));
    bytes
}

fn refused(text: &str) -> &'static str {
    let bytes = padded(text);
    let error = TokenizerFile::from_json_within(&bytes, 8 << 20).unwrap_err();
    assert_eq!(
        TokenizerFile::from_json_within(text.as_bytes(), 8 << 20)
            .unwrap_err()
            .code(),
        error.code(),
        "a small file gives another error: {text}"
    );
    error.code()
}

#[test]
fn a_large_file_is_as_strict_as_a_small_one() {
    let good = r#"{"schema_version":1,"kind":"bpe","special_tokens":["<s>"],"merges":[[97,98]]}"#;
    let file = TokenizerFile::from_json_within(&padded(good), 8 << 20).unwrap();
    assert_eq!(file.merges, [[97, 98]]);
    assert_eq!(file.special_tokens, ["<s>"]);

    let body = r#""kind":"bpe","special_tokens":[],"merges":[]"#;
    let twice =
        r#"{"schema_version":1,"kind":"bpe","kind":"byte","special_tokens":[],"merges":[]}"#;
    assert_eq!(refused(twice), "EL-IR-002");
    let version_twice = format!(r#"{{"schema_version":1,"schema_version":1,{body}}}"#);
    assert_eq!(refused(&version_twice), "EL-IR-002");
    assert_eq!(refused(&format!("{good}x")), "EL-IR-003");
    assert_eq!(refused(&format!("{good}{good}")), "EL-IR-003");
    assert_eq!(refused(&good[..good.len() - 3]), "EL-IR-003");
    assert_eq!(refused(r#"[1,"bpe",[],[]]"#), "EL-TOK-103");
    assert_eq!(refused(&format!("{{{body},\"extra\":1}}")), "EL-IR-213");
    let extra = format!(r#"{{"schema_version":1,{body},"extra":1}}"#);
    assert_eq!(refused(&extra), "EL-TOK-103");
    assert_eq!(refused(&format!("{{{body}}}")), "EL-IR-213");
    let text_version = format!(r#"{{"schema_version":"1",{body}}}"#);
    assert_eq!(refused(&text_version), "EL-IR-213");
    let old = format!(r#"{{"schema_version":0,{body}}}"#);
    assert_eq!(refused(&old), "EL-IR-212");
    let new = format!(r#"{{"schema_version":2,{body}}}"#);
    assert_eq!(refused(&new), "EL-IR-211");
    let merge = r#"{"schema_version":1,"kind":"bpe","special_tokens":[],"merges":[[97.5,98]]}"#;
    assert_eq!(refused(merge), "EL-TOK-103");
}
