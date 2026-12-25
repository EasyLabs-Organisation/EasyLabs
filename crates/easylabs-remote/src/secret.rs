//! A text that must not show: tokens and the client secret.

use std::fmt;
use zeroize::Zeroize;

/// A secret text: an access token, a refresh token, a machine token or a client secret.
///
/// Its debug output hides the value, it has no `Display`, and its memory is overwritten
/// when it is dropped. The value is read only through [`Secret::expose`], at the one place
/// where it goes into a request.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a secret text.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The secret text, for the request that needs it.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Whether the text is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(<hidden>)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
