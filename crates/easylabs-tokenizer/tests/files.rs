//! Saving, loading and the fingerprint; every kind of damaged file is refused on loading.

mod common;

use common::{Rng, never_cancel, roomy_limits, scratch_folder};
use easylabs_ir::WriteOptions;
use easylabs_tokenizer::{
    AnyTokenizer, BpeConfig, BpeTokenizer, ByteTokenizer, Tokenizer, TokenizerFile, TokenizerKind,
    TokenizerLimits,
};
use std::fs;

const KEEP: WriteOptions = WriteOptions { overwrite: false };
const REPLACE: WriteOptions = WriteOptions { overwrite: true };

fn trained() -> BpeTokenizer {
    let mut rng = Rng(21);
    let text = rng.prose(2_000, 150, 8_000);
    let config = BpeConfig {
        vocab_size: 400,
        special_tokens: vec!["<bos>".into(), "<eos>".into()],
        min_pair_count: 1,
    };
    BpeTokenizer::train(
        [text.as_str()],
        &config,
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap()
}

#[test]
fn a_bpe_tokenizer_survives_saving_and_loading() {
    let tokenizer = trained();
    let folder = scratch_folder("files-bpe");
    let path = folder.join("tokenizer.json");
    tokenizer.save(&path, &roomy_limits(), KEEP).unwrap();

    let loaded = AnyTokenizer::load(&path, &roomy_limits()).unwrap();
    assert_eq!(loaded.kind(), TokenizerKind::Bpe);
    assert_eq!(loaded.fingerprint(), tokenizer.fingerprint());
    assert_eq!(loaded.vocab_size(), tokenizer.vocab_size());
    for text in ["ka lo mi", "größe 😀", ""] {
        assert_eq!(loaded.encode(text), tokenizer.encode(text));
    }
    assert_eq!(loaded.special_id("<eos>"), Some(257));

    // The same bytes come out when the loaded tokenizer is saved again.
    let again = folder.join("again.json");
    loaded.save(&again, &roomy_limits(), KEEP).unwrap();
    assert_eq!(fs::read(&path).unwrap(), fs::read(&again).unwrap());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_byte_tokenizer_survives_saving_and_loading() {
    let tokenizer = ByteTokenizer::new(&["<pad>", "<unk>"], &roomy_limits()).unwrap();
    let folder = scratch_folder("files-byte");
    let path = folder.join("byte.json");
    tokenizer.save(&path, &roomy_limits(), KEEP).unwrap();
    let loaded = AnyTokenizer::load(&path, &roomy_limits()).unwrap();
    assert_eq!(loaded.kind(), TokenizerKind::Byte);
    assert_eq!(loaded.fingerprint(), tokenizer.fingerprint());
    assert_eq!(loaded.vocab_size(), 258);
    assert_eq!(loaded.special_id("<unk>"), Some(257));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn saving_never_replaces_a_file_without_the_switch() {
    let tokenizer = trained();
    let folder = scratch_folder("files-keep");
    let path = folder.join("tokenizer.json");
    fs::write(&path, b"precious").unwrap();
    let error = tokenizer.save(&path, &roomy_limits(), KEEP).unwrap_err();
    assert_eq!(error.code(), "EL-IR-221");
    assert_eq!(fs::read(&path).unwrap(), b"precious");
    tokenizer.save(&path, &roomy_limits(), REPLACE).unwrap();
    assert!(AnyTokenizer::load(&path, &roomy_limits()).is_ok());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_file_that_would_not_load_again_is_not_written() {
    let tokenizer = trained();
    let folder = scratch_folder("files-big");
    let path = folder.join("tokenizer.json");
    let small = TokenizerLimits {
        max_file_bytes: 100,
        ..roomy_limits()
    };
    let error = tokenizer.save(&path, &small, KEEP).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-110");
    assert!(!path.exists());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_file_over_the_bound_of_the_caller_is_refused_before_it_is_parsed() {
    let tokenizer = trained();
    let folder = scratch_folder("files-load-big");
    let path = folder.join("tokenizer.json");
    tokenizer.save(&path, &roomy_limits(), KEEP).unwrap();
    let small = TokenizerLimits {
        max_file_bytes: 100,
        ..roomy_limits()
    };
    let error = AnyTokenizer::load(&path, &small).unwrap_err();
    assert_eq!(error.code(), "EL-IR-001");
    let missing = AnyTokenizer::load(&folder.join("none.json"), &roomy_limits()).unwrap_err();
    assert_eq!(missing.code(), "EL-IR-004");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_fingerprint_is_the_sha256_of_the_canonical_form() {
    // The expected values were computed outside this crate, over exactly these bytes.
    let byte = ByteTokenizer::new(&["<pad>"], &roomy_limits()).unwrap();
    assert_eq!(
        byte.fingerprint(),
        "7776aaa88de61ca0fb3db64fe97f82799d02cabb12bb141cc4f04d914fc863ff"
    );
    let bpe =
        BpeTokenizer::from_merges(&["<eos>"], &[[97, 98], [257, 99]], &roomy_limits()).unwrap();
    assert_eq!(
        bpe.fingerprint(),
        "bc14a1d637b56abd196ea8fdbe4e0d9f3437d73dcc65db6c1e8bc815cff17a55"
    );
}

#[test]
fn spacing_and_key_order_in_the_file_do_not_change_the_fingerprint() {
    let written = br#"{"schema_version":1,"kind":"bpe","special_tokens":["<eos>"],"merges":[[97,98],[257,99]]}"#;
    let reordered = br#"
    {
        "merges": [ [97, 98],
                    [257, 99] ],
        "special_tokens": ["<eos>"],
        "kind": "bpe",
        "schema_version": 1
    }"#;
    let one = AnyTokenizer::from_json(written, &roomy_limits()).unwrap();
    let two = AnyTokenizer::from_json(reordered, &roomy_limits()).unwrap();
    assert_eq!(one.fingerprint(), two.fingerprint());
}

#[test]
fn everything_that_is_part_of_the_tokenizer_changes_the_fingerprint() {
    let limits = roomy_limits();
    let base = BpeTokenizer::from_merges(&["<eos>"], &[[97, 98]], &limits).unwrap();
    let other_name = BpeTokenizer::from_merges(&["<end>"], &[[97, 98]], &limits).unwrap();
    let other_merge = BpeTokenizer::from_merges(&["<eos>"], &[[97, 99]], &limits).unwrap();
    let more_merges =
        BpeTokenizer::from_merges(&["<eos>"], &[[97, 98], [98, 99]], &limits).unwrap();
    let no_special = BpeTokenizer::from_merges(&[] as &[&str], &[[97, 98]], &limits).unwrap();
    let byte = ByteTokenizer::new(&["<eos>"], &limits).unwrap();
    let prints = [
        base.fingerprint(),
        other_name.fingerprint(),
        other_merge.fingerprint(),
        more_merges.fingerprint(),
        no_special.fingerprint(),
        byte.fingerprint(),
    ];
    for (index, print) in prints.iter().enumerate() {
        for later in &prints[index + 1..] {
            assert_ne!(print, later);
        }
    }
}

/// The text of a tokenizer file with the given parts, for building damaged files.
fn file(kind: &str, specials: &str, merges: &str) -> String {
    format!(
        r#"{{"schema_version":1,"kind":"{kind}","special_tokens":[{specials}],"merges":[{merges}]}}"#
    )
}

fn refused(text: &str) -> String {
    AnyTokenizer::from_json(text.as_bytes(), &roomy_limits())
        .map(|_| ())
        .expect_err(text)
        .code()
        .to_owned()
}

#[test]
fn a_correct_file_by_hand_is_accepted() {
    let text = file("bpe", r#""<eos>""#, "[97,98],[257,99]");
    let tokenizer = AnyTokenizer::from_json(text.as_bytes(), &roomy_limits()).unwrap();
    assert_eq!(tokenizer.vocab_size(), 259);
    assert_eq!(tokenizer.encode("abc"), [258]);
    assert_eq!(tokenizer.decode(&[258]).unwrap(), "abc");
}

#[test]
fn a_merge_that_names_a_token_that_does_not_exist_is_refused() {
    // One merge: the new token is 256, the vocabulary ends at 256.
    assert_eq!(refused(&file("bpe", "", "[97,999]")), "EL-TOK-105");
    assert_eq!(refused(&file("bpe", "", "[4294967295,97]")), "EL-TOK-105");
    // With a special token the new token is 257.
    assert_eq!(refused(&file("bpe", r#""<a>""#, "[97,258]")), "EL-TOK-105");
}

#[test]
fn a_merge_that_names_a_token_that_is_not_yet_defined_is_a_cycle() {
    // A merge that uses its own token.
    assert_eq!(refused(&file("bpe", "", "[256,97]")), "EL-TOK-106");
    assert_eq!(refused(&file("bpe", "", "[97,256]")), "EL-TOK-106");
    // Two merges that use each other: 256 = (97, 257) and 257 = (256, 98).
    assert_eq!(refused(&file("bpe", "", "[97,257],[256,98]")), "EL-TOK-106");
    // A merge that uses a later one.
    assert_eq!(
        refused(&file("bpe", "", "[97,98],[258,99],[256,99]")),
        "EL-TOK-106"
    );
}

#[test]
fn a_merge_that_uses_a_special_token_is_refused() {
    assert_eq!(refused(&file("bpe", r#""<a>""#, "[256,97]")), "EL-TOK-107");
    assert_eq!(
        refused(&file("bpe", r#""<a>","<b>""#, "[97,257]")),
        "EL-TOK-107"
    );
}

#[test]
fn a_merge_that_appears_twice_is_refused() {
    assert_eq!(refused(&file("bpe", "", "[97,98],[97,98]")), "EL-TOK-108");
    assert_eq!(
        refused(&file("bpe", "", "[97,98],[99,100],[97,98]")),
        "EL-TOK-108"
    );
}

#[test]
fn a_byte_tokenizer_with_merges_is_refused() {
    assert_eq!(refused(&file("byte", "", "[97,98]")), "EL-TOK-104");
}

#[test]
fn special_token_names_in_a_file_are_checked() {
    assert_eq!(refused(&file("bpe", r#""""#, "")), "EL-TOK-004");
    assert_eq!(refused(&file("byte", r#""<a>","<a>""#, "")), "EL-TOK-005");
    let long = format!("\"{}\"", "x".repeat(65));
    assert_eq!(refused(&file("bpe", &long, "")), "EL-TOK-006");
}

#[test]
fn a_file_with_the_wrong_form_is_refused() {
    let cases = [
        // Not an object.
        "[]".to_owned(),
        r#"[1,"bpe",[],[]]"#.to_owned(),
        "42".to_owned(),
        "null".to_owned(),
        // Missing fields.
        r#"{"schema_version":1,"kind":"bpe","special_tokens":[]}"#.to_owned(),
        r#"{"schema_version":1,"kind":"bpe","merges":[]}"#.to_owned(),
        r#"{"schema_version":1,"special_tokens":[],"merges":[]}"#.to_owned(),
        // Unknown field and unknown kind.
        r#"{"schema_version":1,"kind":"bpe","special_tokens":[],"merges":[],"extra":1}"#.to_owned(),
        file("word", "", ""),
        file("BPE", "", ""),
        // Wrong kinds of values.
        r#"{"schema_version":1,"kind":"bpe","special_tokens":[1],"merges":[]}"#.to_owned(),
        r#"{"schema_version":1,"kind":"bpe","special_tokens":"<a>","merges":[]}"#.to_owned(),
        file("bpe", "", "[97,98,99]"),
        file("bpe", "", "[97]"),
        file("bpe", "", "[97.5,98]"),
        file("bpe", "", "[1e2,98]"),
        file("bpe", "", "[-1,98]"),
        file("bpe", "", r#"["a","b"]"#),
        file("bpe", "", r#"{"left":97,"right":98}"#),
        file("bpe", "", "[4294967296,98]"),
    ];
    for case in cases {
        assert_eq!(refused(&case), "EL-TOK-103", "{case}");
    }
}

#[test]
fn a_file_that_is_not_one_clean_json_document_is_refused() {
    let whole = file("bpe", "", "[97,98]");
    assert_eq!(refused(""), "EL-IR-003");
    assert_eq!(refused("not json"), "EL-IR-003");
    assert_eq!(refused(&whole[..whole.len() - 7]), "EL-IR-003");
    assert_eq!(refused(&format!("{whole}{whole}")), "EL-IR-003");
    assert_eq!(refused(&format!("{whole}x")), "EL-IR-003");
    assert_eq!(
        refused(
            r#"{"schema_version":1,"kind":"bpe","kind":"byte","special_tokens":[],"merges":[]}"#
        ),
        "EL-IR-002"
    );
}

#[test]
fn a_file_cut_off_while_it_was_written_is_refused_at_every_length() {
    let tokenizer = trained();
    let folder = scratch_folder("files-cut");
    let path = folder.join("tokenizer.json");
    tokenizer.save(&path, &roomy_limits(), KEEP).unwrap();
    let bytes = fs::read(&path).unwrap();
    let cut = folder.join("cut.json");
    for length in (0..bytes.len() - 1).step_by(37) {
        fs::write(&cut, &bytes[..length]).unwrap();
        assert!(
            AnyTokenizer::load(&cut, &roomy_limits()).is_err(),
            "{length} of {} bytes were accepted",
            bytes.len()
        );
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_schema_version_is_checked() {
    let body = r#""kind":"bpe","special_tokens":[],"merges":[]"#;
    assert_eq!(refused(&format!("{{{body}}}")), "EL-IR-213");
    assert_eq!(
        refused(&format!(r#"{{"schema_version":"1",{body}}}"#)),
        "EL-IR-213"
    );
    assert_eq!(
        refused(&format!(r#"{{"schema_version":0,{body}}}"#)),
        "EL-IR-212"
    );
    assert_eq!(
        refused(&format!(r#"{{"schema_version":2,{body}}}"#)),
        "EL-IR-211"
    );
    assert_eq!(
        refused(&format!(r#"{{"schema_version":-1,{body}}}"#)),
        "EL-IR-213"
    );
}

#[test]
fn a_token_that_would_grow_beyond_the_byte_limit_is_refused() {
    // Every merge doubles the token: 2, 4, 8, ... bytes.
    let merges: Vec<String> = (0..30)
        .map(|index| {
            if index == 0 {
                "[97,97]".to_owned()
            } else {
                format!("[{0},{0}]", 255 + index)
            }
        })
        .collect();
    let text = file("bpe", "", &merges.join(","));
    let limits = TokenizerLimits {
        max_token_bytes: 1_000,
        ..roomy_limits()
    };
    let error = AnyTokenizer::from_json(text.as_bytes(), &limits)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code(), "EL-TOK-109");
    // The refusal came before any token was built: 30 doublings would need a gigabyte. A
    // file of twelve doublings (8 KiB for the last token) is fine under the roomy bound.
    let twelve = file("bpe", "", &merges[..12].join(","));
    assert!(AnyTokenizer::from_json(twelve.as_bytes(), &roomy_limits()).is_ok());
}

#[test]
fn the_vocabulary_bound_of_the_caller_applies_to_a_file() {
    let text = file("bpe", "", "[97,98],[99,100],[101,102]");
    let limits = TokenizerLimits {
        max_vocab_size: 258,
        ..roomy_limits()
    };
    let error = AnyTokenizer::from_json(text.as_bytes(), &limits)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code(), "EL-TOK-002");
    let exact = TokenizerLimits {
        max_vocab_size: 259,
        ..roomy_limits()
    };
    assert!(AnyTokenizer::from_json(text.as_bytes(), &exact).is_ok());
}

#[test]
fn the_file_struct_is_plain_data() {
    let file = TokenizerFile::from_json(
        br#"{"schema_version":1,"kind":"byte","special_tokens":["<a>"],"merges":[]}"#,
    )
    .unwrap();
    assert_eq!(file.kind, TokenizerKind::Byte);
    assert_eq!(file.special_tokens, ["<a>"]);
    assert!(file.merges.is_empty());
    // Reading the form alone does not check the values.
    let broken = TokenizerFile::from_json(
        br#"{"schema_version":1,"kind":"bpe","special_tokens":[],"merges":[[1000,1000]]}"#,
    )
    .unwrap();
    assert_eq!(broken.merges, [[1000, 1000]]);
    assert!(AnyTokenizer::from_file(&broken, &roomy_limits()).is_err());
}

/// A temporary file that cannot be removed after a new file was written is named in what
/// the save returns; a replacing save renames its temporary file and leaves none.
#[test]
fn a_temporary_file_that_cannot_be_removed_is_named_by_the_save() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let tokenizer = ByteTokenizer::new(&["<pad>"], &roomy_limits()).unwrap();
    let folder = scratch_folder("files-left-over");
    let path = folder.join("byte.json");
    let held = || FileSystem::keeping_temporary_files("held open");
    let written = on_this_thread(held(), || tokenizer.save(&path, &roomy_limits(), KEEP));
    let replaced = on_this_thread(held(), || tokenizer.save(&path, &roomy_limits(), REPLACE));
    let left_files: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp"))
        .collect();
    let _ = fs::remove_dir_all(&folder);
    let left = written
        .unwrap()
        .left_over
        .expect("the temporary file is named");
    assert!(left.shown.starts_with(".byte.json."), "{}", left.shown);
    assert!(left.reason.contains("held open"), "{}", left.reason);
    assert_eq!(left_files, std::slice::from_ref(&left.shown));
    assert_eq!(replaced.unwrap().left_over, None);
}
