//! A vocabulary of tens of thousands of merges, saved and loaded.

mod common;

use common::scratch_folder;
use easylabs_ir::WriteOptions;
use easylabs_tokenizer::{AnyTokenizer, BpeTokenizer, Tokenizer, TokenizerLimits};
use std::fs;

const KEEP: WriteOptions = WriteOptions { overwrite: false };

/// Limits that refuse nothing the types can hold: these tests are about the size of a
/// vocabulary and of its file, not about the limits a caller sets.
fn no_bounds() -> TokenizerLimits {
    TokenizerLimits {
        max_text_bytes: usize::MAX,
        max_vocab_size: usize::MAX,
        max_token_bytes: usize::MAX,
        max_vocabulary_bytes: usize::MAX,
        max_special_name_bytes: usize::MAX,
        max_file_bytes: u64::MAX,
    }
}

/// `count` distinct merges: every pair of bytes first, then each merge joins an earlier
/// merged token with a byte.
fn many_merges(count: usize) -> Vec<[u32; 2]> {
    (0..count)
        .map(|index| {
            let byte = u32::try_from(index % 256).unwrap();
            if index < 65_536 {
                [u32::try_from(index / 256).unwrap(), byte]
            } else {
                [256 + u32::try_from(index - 65_536).unwrap(), byte]
            }
        })
        .collect()
}

#[test]
fn a_large_vocabulary_survives_saving_and_loading() {
    let limits = no_bounds();
    let merges = many_merges(60_000);
    let tokenizer = BpeTokenizer::from_merges(&["<bos>"], &merges, &limits).unwrap();
    let folder = scratch_folder("files-large");
    let path = folder.join("large.json");
    tokenizer.save(&path, &limits, KEEP).unwrap();
    let size = fs::metadata(&path).unwrap().len();
    println!("60000 merges: {size} bytes in the file");
    assert!(size < 1_000_000, "{size}");
    let loaded = AnyTokenizer::load(&path, &limits).unwrap();
    assert_eq!(loaded.fingerprint(), tokenizer.fingerprint());
    assert_eq!(loaded.vocab_size(), 256 + 1 + 60_000);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_vocabulary_over_the_file_bound_is_not_written_and_one_within_it_loads_again() {
    // A file of more than one megabyte is bounded by the caller only: with room it is
    // written and loads again; with a bound one byte below its size it is not written.
    let limits = no_bounds();
    let merges = many_merges(120_000);
    let tokenizer = BpeTokenizer::from_merges(&[] as &[&str], &merges, &limits).unwrap();
    let folder = scratch_folder("files-too-large");
    let path = folder.join("large.json");
    tokenizer.save(&path, &limits, KEEP).unwrap();
    let size = fs::metadata(&path).unwrap().len();
    println!("120000 merges: {size} bytes in the file");
    assert!(size > 1_000_000, "{size}");
    let loaded = AnyTokenizer::load(&path, &limits).unwrap();
    assert_eq!(loaded.fingerprint(), tokenizer.fingerprint());
    assert_eq!(loaded.vocab_size(), 256 + 120_000);

    let bounded = TokenizerLimits {
        max_file_bytes: size - 1,
        ..limits
    };
    let other = folder.join("bounded.json");
    let error = tokenizer.save(&other, &bounded, KEEP).unwrap_err();
    println!("with a bound of {} bytes: {error}", size - 1);
    assert_eq!(error.code(), "EL-TOK-110");
    assert!(!other.exists());
    assert_eq!(
        AnyTokenizer::load(&path, &bounded).unwrap_err().code(),
        "EL-IR-001"
    );
    fs::remove_dir_all(&folder).unwrap();
}
