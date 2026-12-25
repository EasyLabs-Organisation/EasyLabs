//! Random values from the operating system: PKCE verifiers, states, request ids.

use crate::RemoteError;
use base64::Engine;

/// `count` random bytes from the operating system.
pub(crate) fn bytes(count: usize) -> Result<Vec<u8>, RemoteError> {
    let mut buffer = vec![0u8; count];
    getrandom::fill(&mut buffer).map_err(|_| RemoteError::SignInFailed {
        reason: "the system gave no random numbers",
        code: None,
    })?;
    Ok(buffer)
}

/// A random text of URL-safe characters carrying `count` random bytes.
pub(crate) fn token(count: usize) -> Result<String, RemoteError> {
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes(count)?))
}

/// A random UUID of version 4 in lower case, as AIP-155 asks for request ids.
pub(crate) fn uuid4() -> Result<String, RemoteError> {
    let mut raw = bytes(16)?;
    raw[6] = (raw[6] & 0x0f) | 0x40;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    let hex: String = raw.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn uuids_have_version_four_and_differ() {
        let first = super::uuid4().expect("uuid");
        let second = super::uuid4().expect("uuid");
        assert_ne!(first, second);
        assert_eq!(first.len(), 36);
        assert_eq!(&first[14..15], "4");
        assert!(matches!(&first[19..20], "8" | "9" | "a" | "b"));
        assert_eq!(super::token(32).expect("token").len(), 43);
    }
}
