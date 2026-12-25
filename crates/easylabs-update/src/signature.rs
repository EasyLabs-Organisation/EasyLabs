//! Checking a signature with what the connections of EasyLabs go through: on Windows and macOS the
//! operating system does it, as [`easylabs_caps::signature`] describes, and on Linux OpenSSL.
//!
//! OpenSSL is asked here and not in `easylabs-caps`: every program depends on that crate, also the
//! worker, which starts on machines without OpenSSL.

#[cfg(not(target_os = "linux"))]
pub(crate) use easylabs_caps::signature::verify_p256_sha256;

#[cfg(target_os = "linux")]
pub(crate) use linux::verify_p256_sha256;

#[cfg(target_os = "linux")]
mod linux {
    use easylabs_caps::signature::{P256_KEY_BYTES, P256_SIGNATURE_BYTES};
    use openssl::{
        bn::BigNum,
        ec::{EcGroup, EcKey},
        ecdsa::EcdsaSig,
        error::ErrorStack,
        nid::Nid,
    };
    use std::io;

    /// Whether `signature` is the signature of the owner of `key` for the text with the SHA-256
    /// checksum `checksum`. Only `Ok(true)` says so.
    ///
    /// # Errors
    ///
    /// What OpenSSL answers for a key that is no point of the curve: nothing was checked then.
    pub(crate) fn verify_p256_sha256(
        key: &[u8; P256_KEY_BYTES],
        checksum: &[u8; 32],
        signature: &[u8; P256_SIGNATURE_BYTES],
    ) -> io::Result<bool> {
        let answer = verify(key, checksum, signature);
        // A signature that is none can leave a note behind, which the next connection on this
        // thread would take for its own.
        let _ = ErrorStack::get();
        Ok(answer?)
    }

    fn verify(key: &[u8], checksum: &[u8], signature: &[u8]) -> Result<bool, ErrorStack> {
        let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1)?;
        let (x, y) = key.split_at(P256_KEY_BYTES / 2);
        let (x, y) = (BigNum::from_slice(x)?, BigNum::from_slice(y)?);
        // Fails for a point beside the curve.
        let key = EcKey::from_public_key_affine_coordinates(&group, &x, &y)?;
        let (r, s) = signature.split_at(P256_SIGNATURE_BYTES / 2);
        let (r, s) = (BigNum::from_slice(r)?, BigNum::from_slice(s)?);
        EcdsaSig::from_private_components(r, s)?.verify(checksum, &key)
    }
}
