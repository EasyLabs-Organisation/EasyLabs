//! The token endpoint: a code becomes tokens, a refresh token a new access token, and a
//! token can be withdrawn.

use crate::{
    Clock, OAuthClient, PlainCode, RemoteError, Secret,
    endpoint::encode_form,
    http::{Http, Method, Request},
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use zeroize::Zeroize;

/// When an access token that lasts `seconds` from `now` runs out.
fn expiry(now: Instant, seconds: u64) -> Instant {
    now.checked_add(Duration::from_secs(seconds)).unwrap_or(now)
}

/// A short-lived token for the API and the moment it runs out.
#[derive(Clone)]
pub(crate) struct AccessToken {
    pub(crate) token: Secret,
    pub(crate) expires_at: Instant,
}

/// The long-lived sign-in: the refresh token, as it is kept in the token store.
pub(crate) struct Grant {
    pub(crate) refresh_token: Secret,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredGrant {
    schema_version: u32,
    refresh_token: String,
}

/// The version of the stored form of a grant.
const GRANT_SCHEMA_VERSION: u32 = 1;

impl Grant {
    /// The stored form: `{"schema_version":1,"refresh_token":"..."}`.
    pub(crate) fn to_stored(&self) -> Result<Secret, RemoteError> {
        let stored = StoredGrant {
            schema_version: GRANT_SCHEMA_VERSION,
            refresh_token: self.refresh_token.expose().to_owned(),
        };
        serde_json::to_string(&stored)
            .map(Secret::new)
            .map_err(|_| RemoteError::TokenStore {
                reason: "the sign-in could not be written",
            })
    }

    /// Reads the stored form. The text of a parse error is not passed on: it could quote
    /// the token.
    pub(crate) fn from_stored(stored: &Secret) -> Result<Self, RemoteError> {
        let unreadable = || RemoteError::TokenStore {
            reason: "the stored sign-in is not readable; sign in again",
        };
        let mut parsed: StoredGrant =
            serde_json::from_str(stored.expose()).map_err(|_| unreadable())?;
        if parsed.schema_version != GRANT_SCHEMA_VERSION || parsed.refresh_token.is_empty() {
            return Err(unreadable());
        }
        Ok(Self {
            refresh_token: Secret::new(std::mem::take(&mut parsed.refresh_token)),
        })
    }
}

/// What the token endpoint gave for a code.
pub(crate) struct TokenAnswer {
    pub(crate) access: AccessToken,
    pub(crate) refresh_token: Option<Secret>,
}

#[derive(Deserialize)]
struct TokenBody {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
}

// The forms of tokens between the answer and a `Secret` are wiped when they go.
impl Drop for StoredGrant {
    fn drop(&mut self) {
        self.refresh_token.zeroize();
    }
}

impl Drop for TokenBody {
    fn drop(&mut self) {
        self.access_token.zeroize();
        if let Some(token) = &mut self.refresh_token {
            token.zeroize();
        }
    }
}

#[derive(Deserialize)]
struct ErrorBody {
    error: String,
}

/// The token endpoint of a client.
pub(crate) struct TokenEndpoint<'a> {
    pub(crate) client: &'a OAuthClient,
    pub(crate) http: &'a Http,
    /// The clock the life of an access token is measured on.
    pub(crate) clock: &'a dyn Clock,
}

impl TokenEndpoint<'_> {
    /// Exchanges an authorization code (with its PKCE verifier) for tokens.
    pub(crate) fn exchange(
        &self,
        code: &Secret,
        verifier: &Secret,
        redirect_uri: &str,
    ) -> Result<TokenAnswer, RemoteError> {
        let mut pairs = vec![
            ("grant_type", "authorization_code"),
            ("code", code.expose()),
            ("code_verifier", verifier.expose()),
            ("redirect_uri", redirect_uri),
            ("client_id", self.client.client_id.as_str()),
        ];
        if let Some(secret) = &self.client.client_secret {
            pairs.push(("client_secret", secret.expose()));
        }
        let body =
            self.post(&pairs)?
                .map_err(|code| match code.as_ref().map(PlainCode::as_str) {
                    Some("access_denied") => RemoteError::ConsentDenied,
                    _ => RemoteError::SignInFailed {
                        reason: "Google refused the code",
                        code,
                    },
                })?;
        Ok(TokenAnswer {
            access: access(&body, self.clock.now()),
            refresh_token: body
                .refresh_token
                .as_deref()
                .filter(|token| !token.is_empty())
                .map(Secret::new),
        })
    }

    /// Gets a new access token for a grant. A grant Google no longer accepts is
    /// [`RemoteError::SignInExpired`].
    pub(crate) fn refresh(&self, grant: &Grant) -> Result<AccessToken, RemoteError> {
        let mut pairs = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", grant.refresh_token.expose()),
            ("client_id", self.client.client_id.as_str()),
        ];
        if let Some(secret) = &self.client.client_secret {
            pairs.push(("client_secret", secret.expose()));
        }
        let body =
            self.post(&pairs)?
                .map_err(|code| match code.as_ref().map(PlainCode::as_str) {
                    Some("invalid_grant") => RemoteError::SignInExpired,
                    Some("invalid_client" | "unauthorized_client") => {
                        RemoteError::ClientNotConfigured {
                            reason: "Google does not accept the client",
                        }
                    }
                    _ => RemoteError::SignInFailed {
                        reason: "Google refused to renew the sign-in",
                        code,
                    },
                })?;
        Ok(access(&body, self.clock.now()))
    }

    /// Withdraws a token at Google. A token Google does not know any more (status 400 with
    /// `invalid_token`) is withdrawn already; any other refusal is an error.
    pub(crate) fn revoke(&self, token: &Secret) -> Result<(), RemoteError> {
        let request = Request::new(Method::Post, self.client.revoke_uri.as_str().to_owned())
            .form(encode_form(&[("token", token.expose())]))
            .hiding(token.expose());
        let answer = self.http.send(request)?;
        let unknown = answer.status == 400
            && serde_json::from_slice::<ErrorBody>(&answer.body)
                .is_ok_and(|body| body.error == "invalid_token");
        if answer.is_success() || unknown {
            return Ok(());
        }
        Err(RemoteError::SignInFailed {
            reason: "Google did not withdraw the sign-in",
            code: None,
        })
    }

    /// Posts a form; a refusal gives the `error` field of Google's answer if it is a plain
    /// code that holds none of the secrets of the form (`None` otherwise).
    fn post(
        &self,
        pairs: &[(&str, &str)],
    ) -> Result<Result<TokenBody, Option<PlainCode>>, RemoteError> {
        let mut request = Request::new(Method::Post, self.client.token_uri.as_str().to_owned())
            .form(encode_form(pairs));
        let secrets: Vec<&str> = pairs
            .iter()
            .filter(|(name, _)| {
                matches!(
                    *name,
                    "code" | "code_verifier" | "refresh_token" | "client_secret"
                )
            })
            .map(|(_, value)| *value)
            .collect();
        for secret in &secrets {
            request = request.hiding(secret);
        }
        let answer = self.http.send(request)?;
        if answer.is_success() {
            // The text of a parse error could quote a token, so it is not passed on.
            return serde_json::from_slice(&answer.body).map(Ok).map_err(|_| {
                RemoteError::SignInFailed {
                    reason: "the answer of the token endpoint is not understood",
                    code: None,
                }
            });
        }
        let code = serde_json::from_slice::<ErrorBody>(&answer.body)
            .ok()
            .and_then(|body| PlainCode::without_secrets(&body.error, &secrets));
        Ok(Err(code))
    }
}

fn access(body: &TokenBody, now: Instant) -> AccessToken {
    AccessToken {
        token: Secret::new(body.access_token.as_str()),
        expires_at: expiry(now, body.expires_in),
    }
}

#[cfg(test)]
mod tests {
    use super::Grant;
    use crate::Secret;

    #[test]
    fn a_grant_survives_the_store_and_bad_forms_do_not_show() {
        let grant = Grant {
            refresh_token: Secret::new("refresh-placeholder"),
        };
        let stored = grant.to_stored().expect("stored");
        let again = Grant::from_stored(&stored).expect("read");
        assert_eq!(again.refresh_token.expose(), "refresh-placeholder");
        for bad in [
            "refresh-placeholder",
            r#"{"schema_version":2,"refresh_token":"refresh-placeholder"}"#,
            r#"{"schema_version":1,"refresh_token":"refresh-placeholder","x":1}"#,
        ] {
            let error = Grant::from_stored(&Secret::new(bad))
                .err()
                .map(|e| e.to_string());
            let error = error.unwrap_or_default();
            assert!(!error.is_empty());
            assert!(!error.contains("refresh-placeholder"), "{error}");
        }
    }
}
