//! What a release says about its package: only a text the owner of the project signed counts,
//! and only what it says about this system and a newer version.

mod support;

use easylabs_update::{
    Keys, MAX_STATEMENT_BYTES, Signatures, Statement, StatementFault, System, Version,
};
use support::TestSignatures;

/// Two public keys, made for this file and thrown away.
const KEY: &str = "3b29c90820860237634e0287198988970ce308ac8d7656f3a187f3ad62690dde\
                   5fb247798df44a8820e5033b8d6bc0b06e90665488874397b786beea17125c7e";
const SPARE_KEY: &str = "e61df90f071d03d301e89635a20b71c423507ed701fc46f8c387498e4a224cc5\
                         e6500d1ef97c80e570daef03e00d9cff348e9179355d3819c4dc529c606ba97e";

/// The text both keys signed.
const TEXT: &str = "EasyLabs update 1\nversion 0.1.0-alpha.3\nsystem windows-x86_64\n\
                    bytes 31234567\n\
                    sha256 af2bdbe1aa9b6ec1e2ade1d694f41fc71a831d0268e9891562113d8a62add1bf\n\n\
                    - The window starts faster.\n- A project called Café opens again.\n";

/// The signatures of [`TEXT`], by [`KEY`] and by [`SPARE_KEY`].
const BY_KEY: &str = "db9a6db2f4efff179ea65a14d46617ecf5984e92958a27a0eb0d6472c95c4b8e\
                      e8100968396040bdc7d3d48235ebb984a2aa4b801b5b716f1fe4e85f5518de9f";
const BY_SPARE_KEY: &str = "b70fa2628c1635ea36d786c60ed745ee61c6b6d67992d62f2782c5f8329c4931\
                            d3a1e6fcfded858335f1b679f26adc66d9b2b98d575abc3cf612e843ce1fdfa0";

fn file(signature: &str, text: &str) -> Vec<u8> {
    format!("signature {signature}\n{text}").into_bytes()
}

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// `text` as a file whose signature the keys of the tests accept.
fn signed(text: &str) -> Vec<u8> {
    TestSignatures::OURS.sign(text)
}

fn read(bytes: &[u8]) -> Result<Statement, StatementFault> {
    Statement::read(bytes, &TestSignatures::OURS)
}

/// The text of a release with the given lines.
fn text(version: &str, system: &str, bytes: &str, sha256: &str) -> String {
    format!(
        "EasyLabs update 1\nversion {version}\nsystem {system}\nbytes {bytes}\n\
         sha256 {sha256}\n\nWhat changed.\n"
    )
}

const SHA256: &str = "af2bdbe1aa9b6ec1e2ade1d694f41fc71a831d0268e9891562113d8a62add1bf";

#[test]
fn a_text_signed_with_one_of_our_keys_is_read() {
    let keys = Keys::of([KEY, SPARE_KEY]).unwrap();
    for signature in [BY_KEY, BY_SPARE_KEY] {
        let statement = Statement::read(&file(signature, TEXT), &keys).unwrap();
        assert_eq!(statement.version, version("0.1.0-alpha.3"));
        assert_eq!(statement.system, "windows-x86_64");
        assert_eq!(statement.bytes, 31_234_567);
        assert_eq!(statement.sha256, SHA256);
        assert_eq!(
            statement.changes,
            "- The window starts faster.\n- A project called Café opens again."
        );
        assert!(!statement.changes_cut);
    }
}

#[test]
fn a_key_that_is_not_ours_counts_for_nothing() {
    let ours = Keys::of([KEY]).unwrap();
    let refused = Statement::read(&file(BY_SPARE_KEY, TEXT), &ours);
    assert_eq!(refused.unwrap_err(), StatementFault::NotSigned);
    // Without a key of the project no text counts at all.
    let none = Keys::of([]).unwrap();
    assert!(!none.are_set_up());
    let refused = Statement::read(&file(BY_KEY, TEXT), &none);
    assert_eq!(refused.unwrap_err(), StatementFault::NotSigned);
}

/// Whoever changes one letter of the text, or cuts or adds to it, has no signature for it.
#[test]
fn every_byte_of_the_text_is_signed() {
    let keys = Keys::of([KEY]).unwrap();
    let whole = file(BY_KEY, TEXT);
    let first = whole.iter().position(|byte| *byte == b'\n').unwrap() + 1;
    for index in first..whole.len() {
        let mut changed = whole.clone();
        changed[index] ^= 1;
        let refused = Statement::read(&changed, &keys);
        assert_eq!(refused.unwrap_err(), StatementFault::NotSigned, "{index}");
    }
    let mut shorter = whole.clone();
    shorter.pop();
    let mut longer = whole.clone();
    longer.push(b'\n');
    for changed in [shorter, longer] {
        let refused = Statement::read(&changed, &keys);
        assert_eq!(refused.unwrap_err(), StatementFault::NotSigned);
    }
}

#[test]
fn a_text_without_a_proper_signature_line_is_not_signed() {
    let short = &BY_KEY[2..];
    let with_other_digits = BY_KEY.replace('f', "g");
    for bytes in [
        Vec::new(),
        b"signature".to_vec(),
        TEXT.as_bytes().to_vec(),
        file("", TEXT),
        file(short, TEXT),
        file(&format!("{BY_KEY}00"), TEXT),
        file(&with_other_digits, TEXT),
        format!("Signature {BY_KEY}\n{TEXT}").into_bytes(),
        format!("signature {BY_KEY}\r\n{TEXT}").into_bytes(),
        vec![0; MAX_STATEMENT_BYTES],
        vec![0xff; 300],
    ] {
        assert_eq!(read(&bytes).unwrap_err(), StatementFault::NotSigned);
    }
}

/// A file larger than any we write is not looked at, whoever signed it.
#[test]
fn a_file_that_is_too_large_is_refused() {
    let mut long = text("0.2.0", "windows-x86_64", "1", SHA256);
    long.push_str(&"x".repeat(MAX_STATEMENT_BYTES));
    assert_eq!(read(&signed(&long)).unwrap_err(), StatementFault::NotSigned);
}

/// A later version of EasyLabs may write another form. It is ours, so the person is not
/// warned of it; this version only cannot use it.
#[test]
fn a_signed_text_of_another_form_is_told_from_a_foreign_one() {
    for text in [
        "EasyLabs update 2\nanything\n".to_owned(),
        String::new(),
        text("0.2", "windows-x86_64", "1", SHA256),
        text("0.2.0", "", "1", SHA256),
        text("0.2.0", "windows x86", "1", SHA256),
        text("0.2.0", "windows-x86_64", "", SHA256),
        text("0.2.0", "windows-x86_64", "0", SHA256),
        text("0.2.0", "windows-x86_64", "+1", SHA256),
        text("0.2.0", "windows-x86_64", "01", SHA256),
        text("0.2.0", "windows-x86_64", "99999999999999999999", SHA256),
        text("0.2.0", "windows-x86_64", "1", &SHA256[1..]),
        text("0.2.0", "windows-x86_64", "1", &SHA256.to_uppercase()),
        text("0.2.0", "windows-x86_64", "1", SHA256).replace("bytes", "size"),
        text("0.2.0", "windows-x86_64", "1", SHA256).replace("\n\n", "\n"),
    ] {
        let refused = read(&signed(&text));
        assert_eq!(refused.unwrap_err(), StatementFault::OtherForm, "{text:?}");
    }
    let not_text = TestSignatures::OURS.sign_bytes(b"EasyLabs update 1\nversion \xff\n");
    assert_eq!(read(&not_text).unwrap_err(), StatementFault::OtherForm);
}

/// The changes are shown as they are: what a reader cannot see is taken out all the same.
#[test]
fn the_changes_are_plain_text() {
    let mut text = text("0.2.0", "windows-x86_64", "1", SHA256);
    text.push_str("a\u{202e}b\u{200b}c\n");
    let statement = read(&signed(&text)).unwrap();
    assert_eq!(statement.changes, "What changed.\nabc");
}

#[test]
fn only_a_newer_version_for_this_system_fits() {
    let system = System::WINDOWS;
    let current = version("0.1.0-alpha.2");
    let asked = version("0.1.0-alpha.3");
    let of =
        |version: &str, system: &str| read(&signed(&text(version, system, "1", SHA256))).unwrap();
    let right = of("0.1.0-alpha.3", "windows-x86_64");
    assert_eq!(right.fits(&asked, &current, &system), Ok(()));
    // An old release that carries the name of a new one keeps its own version inside.
    for old in ["0.1.0-alpha.1", "0.1.0-alpha.2", "0.1.0-alpha.4", "0.1.0"] {
        assert_eq!(
            of(old, "windows-x86_64").fits(&asked, &current, &system),
            Err(StatementFault::OtherVersion),
            "{old}"
        );
    }
    assert_eq!(
        of("0.1.0-alpha.3", "linux-x86_64").fits(&asked, &current, &system),
        Err(StatementFault::OtherSystem)
    );
    // Never back: also not when the list of releases names the old version itself.
    for current in ["0.1.0-alpha.3", "0.1.0-alpha.4", "0.1.0"] {
        assert_eq!(
            right.fits(&asked, &version(current), &system),
            Err(StatementFault::NotNewer),
            "{current}"
        );
    }
}

#[test]
fn the_names_of_the_files_come_from_the_version_and_the_system() {
    let version = version("0.1.0-alpha.3");
    assert_eq!(
        System::WINDOWS.package_name(&version),
        "EasyLabs-0.1.0-alpha.3-windows-x86_64.zip"
    );
    assert_eq!(
        System::WINDOWS.statement_name(&version),
        "EasyLabs-0.1.0-alpha.3-windows-x86_64.zip.signed"
    );
    assert_eq!(
        System::LINUX.package_name(&version),
        "EasyLabs-0.1.0-alpha.3-linux-x86_64.tar.gz"
    );
    assert_eq!(
        System::LINUX.statement_name(&version),
        "EasyLabs-0.1.0-alpha.3-linux-x86_64.tar.gz.signed"
    );
    assert_eq!(
        System::MACOS.package_name(&version),
        "EasyLabs-0.1.0-alpha.3-macos-arm64.dmg"
    );
    assert_eq!(
        System::MACOS.statement_name(&version),
        "EasyLabs-0.1.0-alpha.3-macos-arm64.dmg.signed"
    );
}

/// The keys in the program: none before the owner has made them, then both.
#[test]
fn the_keys_of_the_project_are_none_or_two_that_can_check() {
    let keys = Keys::project();
    assert!(
        keys.count() == 0 || keys.count() == 2,
        "{} keys: the main key and the spare one belong together",
        keys.count()
    );
    assert_eq!(keys.are_set_up(), keys.count() == 2);
    // A key with a digit wrong would refuse every release.
    keys.check().unwrap();
}

/// The bytes written as the hex digits `text`.
fn bytes<const COUNT: usize>(text: &str) -> [u8; COUNT] {
    assert_eq!(text.len(), 2 * COUNT);
    std::array::from_fn(|index| u8::from_str_radix(&text[2 * index..2 * index + 2], 16).unwrap())
}

/// The examples of RFC 6979, appendix A.2.5 (curve P-256, SHA-256): whatever this system checks
/// signatures with, it comes to the same answers as everybody else.
#[test]
fn this_system_checks_signatures_like_everybody_else() {
    let key = "60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6\
               7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299";
    let keys = Keys::of([key]).unwrap();
    keys.check().unwrap();
    let of_sample: [u8; 64] = bytes(
        "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716\
         f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8",
    );
    let of_test: [u8; 64] = bytes(
        "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367\
         019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083",
    );
    assert!(keys.are_ours(b"sample", &of_sample));
    assert!(keys.are_ours(b"test", &of_test));
    assert!(!keys.are_ours(b"sample", &of_test));
    assert!(!keys.are_ours(b"Sample", &of_sample));
    // Every single bit of the signature counts, and of the key.
    for bit in 0..8 * 64 {
        let mut changed = of_sample;
        changed[bit / 8] ^= 1 << (bit % 8);
        assert!(!keys.are_ours(b"sample", &changed), "bit {bit}");
        let mut other: [u8; 64] = bytes(key);
        other[bit / 8] ^= 1 << (bit % 8);
        let digits: String = other.iter().map(|byte| format!("{byte:02x}")).collect();
        let others = Keys::of([digits.as_str()]).unwrap();
        assert!(
            !others.are_ours(b"sample", &of_sample),
            "bit {bit} of the key"
        );
        // One bit away from a point of the curve is none. A Mac does not tell that apart from a
        // signature by somebody else.
        let is_no_key = others.check().is_err() || cfg!(target_os = "macos");
        assert!(is_no_key, "bit {bit} of the key");
    }
    // Numbers no signature has: a check that took them for valid would accept every text.
    let (mut no_r, mut no_s) = (of_sample, of_sample);
    no_r[..32].fill(0);
    no_s[32..].fill(0);
    for nothing in [[0; 64], [0xff; 64], no_r, no_s] {
        assert!(!keys.are_ours(b"sample", &nothing));
    }
    // And after all of that a right one is still right.
    assert!(keys.are_ours(b"sample", &of_sample));
}

#[test]
fn a_key_is_128_hex_digits_and_none_is_there_twice() {
    assert!(Keys::of([KEY, SPARE_KEY]).is_ok());
    for wrong in ["", "00", &KEY[1..], &KEY.replace('2', "x")] {
        assert!(Keys::of([wrong]).is_err(), "{wrong:?}");
    }
    assert!(Keys::of([KEY, KEY]).is_err());
}

/// The signatures of the tests are no way around the keys: a text they accept has none of
/// ours, and the other way round.
#[test]
fn the_signatures_of_the_tests_stand_for_nothing_outside() {
    let text = TestSignatures::OURS.sign("text");
    let refused = Statement::read(&text, &Keys::project());
    assert_eq!(refused.unwrap_err(), StatementFault::NotSigned);
    assert!(!TestSignatures::OURS.are_ours(b"text", &[0; 64]));
    let theirs = TestSignatures::THEIRS.sign(&self::text("0.2.0", "windows-x86_64", "1", SHA256));
    assert_eq!(read(&theirs).unwrap_err(), StatementFault::NotSigned);
}
