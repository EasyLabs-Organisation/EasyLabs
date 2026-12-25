//! Proof Key for Code Exchange (RFC 7636) with the method S256.

use crate::{RemoteError, Secret, random};
use base64::Engine;
use sha2::{Digest, Sha256};

/// The verifier of one sign-in and its challenge.
pub(crate) struct Pkce {
    /// 43 characters from 32 random bytes; it stays in the program until the code exchange.
    pub(crate) verifier: Secret,
    /// `BASE64URL(SHA256(verifier))`, sent with the sign-in address.
    pub(crate) challenge: String,
}

impl Pkce {
    pub(crate) fn new() -> Result<Self, RemoteError> {
        let verifier = random::token(32)?;
        Ok(Self {
            challenge: challenge(&verifier),
            verifier: Secret::new(verifier),
        })
    }
}

fn challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_challenge_matches_the_example_of_rfc_7636() {
        assert_eq!(
            super::challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let pkce = super::Pkce::new().expect("pkce");
        assert_eq!(pkce.verifier.expose().len(), 43);
        assert_eq!(pkce.challenge, super::challenge(pkce.verifier.expose()));
    }
}
