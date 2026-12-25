//! Addresses this crate talks to, and the rule that keeps them encrypted.
//!
//! Every address has to be `https://`. The only exception is plain HTTP to 127.0.0.1, which
//! the tests of this crate need for their own server; it exists only with the feature
//! `plain-loopback-for-tests`, and that feature does not compile in a build without debug
//! assertions, so no release build can reach it. The sign-in receiver on 127.0.0.1 is not
//! an address this crate sends to, see `oauth::loopback`.

use crate::RemoteError;
use std::fmt;

#[cfg(all(feature = "plain-loopback-for-tests", not(debug_assertions)))]
compile_error!(
    "the feature `plain-loopback-for-tests` lets the crate talk unencrypted HTTP; it is only for its tests and refused in builds without debug assertions"
);

/// Whether plain HTTP to 127.0.0.1 is allowed in this build.
pub(crate) const PLAIN_LOOPBACK: bool = cfg!(feature = "plain-loopback-for-tests");

/// An absolute `https://` address without a query, without a trailing `/`.
#[derive(Clone, PartialEq, Eq)]
pub struct Endpoint(String);

impl Endpoint {
    /// Checks an address: `https://`, a host, no user name or password, no query, no
    /// fragment, nothing but visible ASCII characters (no spaces, no control characters,
    /// none that changes the direction of text). A trailing `/` is removed.
    pub fn parse(url: &str) -> Result<Self, RemoteError> {
        check(url, PLAIN_LOOPBACK).map(Self)
    }

    /// The address.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The address with `path` behind it; `path` is put in as it is, after one `/`.
    pub fn join(&self, path: &str) -> String {
        format!("{}/{}", self.0, path.trim_start_matches('/'))
    }

    /// The same address for a WebSocket: `wss://` (or `ws://` for the test server).
    pub(crate) fn websocket(&self, path: &str) -> String {
        let joined = self.join(path);
        match joined.strip_prefix("https://") {
            Some(rest) => format!("wss://{rest}"),
            None => joined.replacen("http://", "ws://", 1),
        }
    }

    /// The host and port, for a connection of our own.
    pub(crate) fn host_and_port(&self) -> (String, u16) {
        let (rest, default) = match self.0.strip_prefix("https://") {
            Some(rest) => (rest, 443),
            None => (self.0.trim_start_matches("http://"), 80),
        };
        let authority = rest.split('/').next().unwrap_or(rest);
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
                (host, port.parse().unwrap_or(default))
            }
            _ => (authority, default),
        };
        (host.trim_matches(['[', ']']).to_owned(), port)
    }
}

/// The debug output leaves the address out, like every debug output of this crate that
/// could hold one.
impl fmt::Debug for Endpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Endpoint(..)")
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The rule behind [`Endpoint::parse`], with the exception for the test server as an
/// argument so that both cases can be tested.
fn check(url: &str, plain_loopback: bool) -> Result<String, RemoteError> {
    let refused = |reason| RemoteError::Insecure { reason };
    if !url.chars().all(|c| c.is_ascii_graphic()) {
        return Err(refused(
            "it holds a space, a control character or a character that is not ASCII",
        ));
    }
    let not_https = "it is not an https address";
    let rest = match url.strip_prefix("https://") {
        Some(rest) => rest,
        None => match url.strip_prefix("http://127.0.0.1:") {
            Some(rest) if plain_loopback => {
                let port: String = rest.chars().take_while(char::is_ascii_digit).collect();
                if port.is_empty() || !matches!(rest[port.len()..].chars().next(), None | Some('/'))
                {
                    return Err(refused(not_https));
                }
                rest
            }
            _ => return Err(refused(not_https)),
        },
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || url.contains(['?', '#']) {
        return Err(refused(
            "it has no host, or it has a user name, a query or a fragment",
        ));
    }
    Ok(url.trim_end_matches('/').to_owned())
}

/// Percent-encodes everything but the unreserved characters of RFC 3986.
pub(crate) fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A form or query: `name=value&...`, both percent-encoded.
pub(crate) fn encode_form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| format!("{}={}", encode_component(name), encode_component(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Reads a query (`a=1&b=x%20y`) into pairs; `+` counts as a space.
pub(crate) fn decode_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode_component(name), decode_component(value))
        })
        .collect()
}

fn decode_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = bytes
            .get(index + 1..index + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[index], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                index += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                index += 1;
            }
            (byte, _) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{Endpoint, check, decode_query, encode_form};

    #[test]
    fn only_https_passes_and_plain_loopback_only_with_the_test_exception() {
        assert_eq!(
            check("https://colaboratory.googleapis.com/", false).as_deref(),
            Ok("https://colaboratory.googleapis.com")
        );
        for refused in [
            "http://colaboratory.googleapis.com",
            "http://127.0.0.1:8080",
            "ftp://example.invalid",
            "https://",
            "https://user:pass@example.invalid",
            "https://example.invalid/a?b=c",
            "https://example.invalid/a#b",
            "https://example.invalid/a b",
            "HTTPS://example.invalid",
            "ws://127.0.0.1:1",
            "https://example.invalid/\u{202e}fdp.exe",
            "https://exa\u{200b}mple.invalid",
            "https://exämple.invalid",
            "https://example.invalid/a\u{2066}b",
        ] {
            assert!(check(refused, false).is_err(), "{refused}");
            let error = check(refused, false).expect_err(refused);
            assert!(!format!("{error} {error:?}").contains("example"), "{error}");
        }
        assert!(check("http://127.0.0.1:8080/rt/1", true).is_ok());
        for refused in [
            "http://127.0.0.1",
            "http://127.0.0.1:",
            "http://127.0.0.1:80x",
            "http://127.0.0.1.example.invalid:80",
            "http://localhost:8080",
            "http://10.0.0.1:8080",
        ] {
            assert!(check(refused, true).is_err(), "{refused}");
        }
    }

    #[test]
    fn addresses_are_joined_and_split() {
        let endpoint = Endpoint(String::from("https://host.example.invalid/base"));
        assert_eq!(
            endpoint.join("/v1/x"),
            "https://host.example.invalid/base/v1/x"
        );
        assert_eq!(
            endpoint.websocket("api"),
            "wss://host.example.invalid/base/api"
        );
        assert_eq!(
            endpoint.host_and_port(),
            ("host.example.invalid".to_owned(), 443)
        );
        let local = Endpoint(String::from("http://127.0.0.1:5000/rt/a"));
        assert_eq!(local.websocket("api"), "ws://127.0.0.1:5000/rt/a/api");
        assert_eq!(local.host_and_port(), ("127.0.0.1".to_owned(), 5000));
    }

    #[test]
    fn forms_and_queries_survive_the_round_trip() {
        let form = encode_form(&[("a b", "x/y?z=1&"), ("plain", "Az09-._~")]);
        assert_eq!(form, "a%20b=x%2Fy%3Fz%3D1%26&plain=Az09-._~");
        assert_eq!(
            decode_query(&form),
            vec![
                ("a b".to_owned(), "x/y?z=1&".to_owned()),
                ("plain".to_owned(), "Az09-._~".to_owned())
            ]
        );
        assert_eq!(
            decode_query("x=%zz+1"),
            vec![("x".to_owned(), "%zz 1".to_owned())]
        );
    }
}
