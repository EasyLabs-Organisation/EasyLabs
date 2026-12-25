//! The signature check of the operating system, held against published examples: those of
//! RFC 6979, appendix A.2.5 (curve P-256, SHA-256, the messages "sample" and "test").

use easylabs_caps::signature::verify_p256_sha256;

/// The public key of the examples: x, then y.
const KEY: &str = "60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6\
                   7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299";

/// The SHA-256 checksum of "sample", and its signature: r, then s.
const SAMPLE: (&str, &str) = (
    "af2bdbe1aa9b6ec1e2ade1d694f41fc71a831d0268e9891562113d8a62add1bf",
    "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716\
     f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8",
);

/// The SHA-256 checksum of "test", and its signature.
const TEST: (&str, &str) = (
    "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
    "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367\
     019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083",
);

/// The bytes written as the hex digits `text`.
fn bytes<const COUNT: usize>(text: &str) -> [u8; COUNT] {
    assert_eq!(text.len(), 2 * COUNT);
    std::array::from_fn(|index| u8::from_str_radix(&text[2 * index..2 * index + 2], 16).unwrap())
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn the_published_examples_are_valid() {
    for (checksum, signature) in [SAMPLE, TEST] {
        let valid = verify_p256_sha256(&bytes(KEY), &bytes(checksum), &bytes(signature));
        assert!(valid.unwrap(), "{checksum}");
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_signature_stands_for_one_text_only() {
    let valid = verify_p256_sha256(&bytes(KEY), &bytes(TEST.0), &bytes(SAMPLE.1));
    assert!(!valid.unwrap());
}

/// Every single bit counts: of the checksum, of the signature and of the key.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn one_changed_bit_makes_it_invalid() {
    let (key, checksum, signature) = (bytes(KEY), bytes(SAMPLE.0), bytes(SAMPLE.1));
    for bit in 0..8 * 32 {
        let mut changed: [u8; 32] = checksum;
        changed[bit / 8] ^= 1 << (bit % 8);
        let valid = verify_p256_sha256(&key, &changed, &signature);
        assert!(!matches!(valid, Ok(true)), "bit {bit} of the checksum");
    }
    for bit in 0..8 * 64 {
        let mut changed: [u8; 64] = signature;
        changed[bit / 8] ^= 1 << (bit % 8);
        let valid = verify_p256_sha256(&key, &checksum, &changed);
        assert!(!matches!(valid, Ok(true)), "bit {bit} of the signature");
        let mut changed: [u8; 64] = key;
        changed[bit / 8] ^= 1 << (bit % 8);
        let valid = verify_p256_sha256(&changed, &checksum, &signature);
        assert!(!matches!(valid, Ok(true)), "bit {bit} of the key");
    }
}

/// Numbers no signature has: a check that took them for valid would accept every text.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn empty_and_overlong_numbers_are_no_signature() {
    for filled in [0x00, 0xff] {
        let valid = verify_p256_sha256(&bytes(KEY), &bytes(SAMPLE.0), &[filled; 64]);
        assert!(!matches!(valid, Ok(true)), "{filled:#x}");
    }
    let mut no_r: [u8; 64] = bytes(SAMPLE.1);
    no_r[..32].fill(0);
    let mut no_s: [u8; 64] = bytes(SAMPLE.1);
    no_s[32..].fill(0);
    for signature in [no_r, no_s] {
        let valid = verify_p256_sha256(&bytes(KEY), &bytes(SAMPLE.0), &signature);
        assert!(!matches!(valid, Ok(true)));
    }
}

/// Windows says that such a key is none. On a Mac it is enough that no signature is valid for it.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_key_that_is_no_point_of_the_curve_has_no_signature() {
    let mut beside: [u8; 64] = bytes(KEY);
    beside[63] ^= 1;
    for key in [beside, [0; 64], [0xff; 64]] {
        let answer = verify_p256_sha256(&key, &bytes(SAMPLE.0), &bytes(SAMPLE.1));
        assert!(!matches!(answer, Ok(true)));
        assert!(answer.is_err() || cfg!(target_os = "macos"));
    }
}

/// Where the system brings no check of signatures, none is valid.
#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn other_systems_say_that_they_cannot_check() {
    for (checksum, signature) in [SAMPLE, TEST] {
        let answer = verify_p256_sha256(&bytes(KEY), &bytes(checksum), &bytes(signature));
        assert_eq!(answer.unwrap_err().kind(), std::io::ErrorKind::Unsupported);
    }
}
