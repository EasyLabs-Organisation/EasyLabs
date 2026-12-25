//! The public keys of the project: whose signature makes a release one of ours.
//!
//! There are two. The main key signs every release. The spare one is kept elsewhere and signs
//! nothing as long as the main key is there. If that is lost or stolen, the spare key takes its
//! place for good, and a new one becomes the spare. Both never change at once: a version that is
//! out knows the two keys of its own source and refuses whatever another one signed.
//!
//! The private parts belong to the owner of the project alone, and no server has them (see
//! `tools/package/new-update-keys.ps1`).

use crate::signature::verify_p256_sha256;
use easylabs_caps::signature::{P256_KEY_BYTES, P256_SIGNATURE_BYTES};
use sha2::{Digest, Sha256};

/// The main key, as `new-update-keys.ps1` prints it: 128 hex digits. As long as it is empty
/// EasyLabs takes no release for ours and offers its download page only.
// One line whatever its length, so that another key changes this line and nothing else.
#[rustfmt::skip]
const MAIN_KEY: &str = "8107bba60645ad0fc0cae4d414ae6d9d311a42e05f3e5df5e46ba7ade887d2503f282d4a5f0f964a0939439b9dd21de63d54246debc45b5ceb539173dd2b1ce6";

/// The spare key, in the same form.
#[rustfmt::skip]
const SPARE_KEY: &str = "1cdc78006f776b4678df153e61bf54c52bce8d7745b164af1b5e1ac01eab5ebb39e65339a4fae0feec6a1969e3e4b60bf07c103c61db6a4d374fe34c9e7169bc";

/// Decides whose signature counts.
pub trait Signatures: Send + Sync {
    /// Whether `signature` is one of ours for `text`.
    fn are_ours(&self, text: &[u8], signature: &[u8; P256_SIGNATURE_BYTES]) -> bool;
}

/// Public keys (ECDSA on the curve P-256) whose signatures count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys(Vec<[u8; P256_KEY_BYTES]>);

impl Keys {
    /// The keys of the project; none as long as the owner has made none.
    pub fn project() -> Self {
        Self::of([MAIN_KEY, SPARE_KEY]).unwrap_or(Self(Vec::new()))
    }

    /// The keys written as 128 hex digits each.
    ///
    /// # Errors
    ///
    /// Says which text is no key, or that a key is there twice.
    pub fn of<const COUNT: usize>(texts: [&str; COUNT]) -> Result<Self, String> {
        let mut keys = Vec::with_capacity(COUNT);
        for text in texts {
            let Some(key) = from_hex(text) else {
                return Err(format!("\"{text}\" is not a key of 128 hex digits"));
            };
            if keys.contains(&key) {
                return Err(format!("the key \"{text}\" is there twice"));
            }
            keys.push(key);
        }
        Ok(Self(keys))
    }

    /// How many keys there are.
    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// Whether there is a key at all.
    pub fn are_set_up(&self) -> bool {
        !self.0.is_empty()
    }

    /// Checks that the system can check a signature with each of the keys.
    ///
    /// # Errors
    ///
    /// Says why it cannot: a key is no point of the curve, or the system offers no check.
    pub fn check(&self) -> Result<(), String> {
        for key in &self.0 {
            verify_p256_sha256(key, &[0; 32], &[1; P256_SIGNATURE_BYTES])
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

impl Signatures for Keys {
    fn are_ours(&self, text: &[u8], signature: &[u8; P256_SIGNATURE_BYTES]) -> bool {
        let checksum: [u8; 32] = Sha256::digest(text).into();
        // A check that failed says nothing about the text, so it does not count for it.
        self.0
            .iter()
            .any(|key| matches!(verify_p256_sha256(key, &checksum, signature), Ok(true)))
    }
}

/// The bytes written as lower-case hex digits in `text`, if it has exactly `COUNT` of them.
pub(crate) fn from_hex<const COUNT: usize>(text: &str) -> Option<[u8; COUNT]> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let (pairs, single) = text.as_bytes().as_chunks::<2>();
    if pairs.len() != COUNT || !single.is_empty() {
        return None;
    }
    let mut bytes = [0; COUNT];
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        *byte = (digit(*high)? << 4) | digit(*low)?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::{Keys, MAIN_KEY, SPARE_KEY, from_hex};

    /// A mistake in a key would leave the program without any, and nobody would notice.
    #[test]
    fn the_two_keys_are_both_empty_or_both_right() {
        let lengths = [MAIN_KEY, SPARE_KEY].map(str::len);
        assert!([[0, 0], [128, 128]].contains(&lengths), "{lengths:?}");
        if lengths == [0, 0] {
            assert!(!Keys::project().are_set_up());
        } else {
            assert_eq!(Keys::of([MAIN_KEY, SPARE_KEY]).unwrap(), Keys::project());
        }
    }

    #[test]
    fn hex_digits_are_read_strictly() {
        assert_eq!(from_hex("00ff1a"), Some([0x00, 0xff, 0x1a]));
        for wrong in [
            "", "00ff1", "00ff1a0", "00FF1A", "00ff1g", " 0ff1a", "+0ff1a",
        ] {
            assert_eq!(from_hex::<3>(wrong), None, "{wrong:?}");
        }
        assert_eq!(from_hex::<1>("é"), None);
    }
}
