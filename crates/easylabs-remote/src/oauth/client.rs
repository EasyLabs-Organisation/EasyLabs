//! The sign-in client: the identity of the program towards Google.

use crate::{Endpoint, RemoteError, Secret, endpoint::PLAIN_LOOPBACK};
use serde::Deserialize;
use std::{fmt, path::Path};

/// Google's address for withdrawing a token. The client file of the console does not
/// name it.
pub(crate) const GOOGLE_REVOKE_URI: &str = "https://oauth2.googleapis.com/revoke";

/// The addresses of Google's sign-in page, as client files of the console name them.
const GOOGLE_AUTH_URIS: &[&str] = &[
    "https://accounts.google.com/o/oauth2/auth",
    "https://accounts.google.com/o/oauth2/v2/auth",
];

/// The addresses of Google's token endpoint, as client files of the console name them; the
/// first is the one of today, the others are those of older files.
const GOOGLE_TOKEN_URIS: &[&str] = &[
    "https://oauth2.googleapis.com/token",
    "https://accounts.google.com/o/oauth2/token",
    "https://www.googleapis.com/oauth2/v3/token",
    "https://www.googleapis.com/oauth2/v4/token",
];

/// The address `url` of a client file, if it is one of Google's own. The code of the
/// sign-in, the client secret and the lasting token go there, so a file from somewhere else
/// must not be able to choose the place.
fn official(url: &str, known: &[&str]) -> Result<Endpoint, RemoteError> {
    let endpoint = Endpoint::parse(url)?;
    let of_a_test = PLAIN_LOOPBACK && endpoint.as_str().starts_with("http://127.0.0.1:");
    if known.contains(&endpoint.as_str()) || of_a_test {
        return Ok(endpoint);
    }
    Err(RemoteError::ClientNotConfigured {
        reason: "the client file names another address than Google's own for the sign-in; download it again from the Google Cloud console",
    })
}

/// A sign-in client of type "Desktop app" from the Google Cloud console.
///
/// It is not built into the program: the person creates one in their own Cloud project and
/// gives EasyLabs the JSON file the console offers for download. Google treats the secret of
/// a desktop client as not secret; it is still kept out of every output.
#[derive(Clone)]
pub struct OAuthClient {
    /// The client id (`....apps.googleusercontent.com`).
    pub client_id: String,
    /// The client secret, if the file has one.
    pub client_secret: Option<Secret>,
    /// Google's sign-in page.
    pub auth_uri: Endpoint,
    /// Google's token endpoint.
    pub token_uri: Endpoint,
    /// Google's endpoint for withdrawing a token.
    pub revoke_uri: Endpoint,
}

#[derive(Deserialize)]
struct ClientFile {
    installed: Option<Installed>,
    web: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Installed {
    client_id: String,
    client_secret: Option<String>,
    auth_uri: String,
    token_uri: String,
}

impl OAuthClient {
    /// Reads the client file the Google Cloud console offers for a "Desktop app" client
    /// (`{"installed": {"client_id": ..., "client_secret": ..., "auth_uri": ...,
    /// "token_uri": ..., ...}}`). Other fields of the file are ignored, because Google may
    /// add some. A file of another client type is refused, and so is one that names another
    /// address than Google's own for the sign-in page or the token endpoint.
    pub fn from_google_json(bytes: &[u8]) -> Result<Self, RemoteError> {
        let missing = |reason| RemoteError::ClientNotConfigured { reason };
        // The text of a parse error could quote the secret, so it is not passed on.
        let file: ClientFile = serde_json::from_slice(bytes)
            .map_err(|_| missing("the client file is not the JSON file of a Google client"))?;
        let Some(installed) = file.installed else {
            return Err(match file.web {
                Some(_) => missing(
                    "the client is of type \"Web application\"; it has to be \"Desktop app\"",
                ),
                None => missing("the client file has no \"installed\" client"),
            });
        };
        if installed.client_id.trim().is_empty() {
            return Err(missing("the client file has no client id"));
        }
        Ok(Self {
            client_id: installed.client_id,
            client_secret: installed
                .client_secret
                .filter(|secret| !secret.is_empty())
                .map(Secret::new),
            auth_uri: official(&installed.auth_uri, GOOGLE_AUTH_URIS)?,
            token_uri: official(&installed.token_uri, GOOGLE_TOKEN_URIS)?,
            revoke_uri: Endpoint::parse(GOOGLE_REVOKE_URI)?,
        })
    }

    /// Reads the client file at `path`, at most `max_bytes` long.
    pub fn load(path: &Path, max_bytes: u64) -> Result<Self, RemoteError> {
        let bytes = easylabs_ir::read_bounded(path, max_bytes).map_err(|_| {
            RemoteError::ClientNotConfigured {
                reason: "the client file could not be read, or it is larger than allowed",
            }
        })?;
        Self::from_google_json(&bytes)
    }
}

/// The debug output leaves out the client id: it names the Google project of the person.
impl fmt::Debug for OAuthClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OAuthClient")
            .field("client_id", &"<hidden>")
            .field("client_secret", &self.client_secret)
            .field("auth_uri", &self.auth_uri)
            .field("token_uri", &self.token_uri)
            .field("revoke_uri", &self.revoke_uri)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::{GOOGLE_AUTH_URIS, GOOGLE_TOKEN_URIS, official};

    #[test]
    fn only_the_exact_addresses_of_google_pass() {
        for known in [GOOGLE_AUTH_URIS, GOOGLE_TOKEN_URIS] {
            for url in known {
                assert_eq!(official(url, known).expect(url).as_str(), *url);
            }
            for other in [
                "https://oauth2.googleapis.com",
                "https://oauth2.googleapis.com:444/token",
                "https://oauth2.googleapis.com/token/../elsewhere",
                "https://OAUTH2.googleapis.com/token",
                "https://oauth2.googleapis.com.example.invalid/token",
                "https://example.invalid/oauth2.googleapis.com/token",
                "https://storage.googleapis.com/token",
                "https://accounts.google.com/o/oauth2/other",
                "http://oauth2.googleapis.com/token",
                "",
            ] {
                assert!(official(other, known).is_err(), "{other}");
            }
        }
        // One address does not stand for the other.
        assert!(official(GOOGLE_AUTH_URIS[0], GOOGLE_TOKEN_URIS).is_err());
        assert!(official(GOOGLE_TOKEN_URIS[0], GOOGLE_AUTH_URIS).is_err());
    }
}
