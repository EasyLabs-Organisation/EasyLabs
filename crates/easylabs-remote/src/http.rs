//! Requests over HTTPS.
//!
//! Every request goes through one of two agents of ureq: one for the API and the sign-in,
//! bounded by [`RemoteLimits::request_timeout`] as a whole, and one for file transfers,
//! bounded by [`RemoteLimits::transfer_stall_timeout`] between two bytes. Both verify
//! certificates with the store of the system, follow no redirect (a redirect could carry a
//! token header elsewhere) and refuse plain HTTP unless the test exception of
//! [`endpoint`](crate::endpoint) is compiled in. Status codes are answers, not errors: the
//! callers decide what a 401 or a 404 means.

use crate::{RemoteError, RemoteLimits, Secret, endpoint::PLAIN_LOOPBACK};
use std::{io::Read, time::Duration};
use ureq::{
    Agent,
    http::{self, HeaderMap},
    tls::{RootCerts, TlsConfig, TlsProvider},
};
use zeroize::Zeroize;

/// The method of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Get,
    Post,
    Put,
    Delete,
}

/// A request. Header values may hold tokens; they go only into the request itself.
pub(crate) struct Request<'a> {
    pub(crate) method: Method,
    pub(crate) url: String,
    pub(crate) headers: Vec<(&'static str, &'a str)>,
    /// The content type and the bytes of the body.
    pub(crate) body: Option<(&'static str, Vec<u8>)>,
    /// The secrets the request carries (tokens in headers, codes and secrets in a form).
    /// An answer that repeats one gets it replaced by `<hidden>` before anyone reads it.
    pub(crate) hidden: Vec<&'a str>,
}

impl<'a> Request<'a> {
    pub(crate) fn new(method: Method, url: String) -> Self {
        Self {
            method,
            url,
            headers: Vec::new(),
            body: None,
            hidden: Vec::new(),
        }
    }

    /// Adds a header. The value of `authorization` (without `Bearer `) and of
    /// `x-colab-runtime-proxy-token` counts as secret.
    pub(crate) fn header(mut self, name: &'static str, value: &'a str) -> Self {
        self.headers.push((name, value));
        match name {
            "authorization" => self
                .hidden
                .push(value.strip_prefix("Bearer ").unwrap_or(value)),
            "x-colab-runtime-proxy-token" => self.hidden.push(value),
            _ => {}
        }
        self
    }

    /// Names a secret the body of the request carries.
    pub(crate) fn hiding(mut self, secret: &'a str) -> Self {
        self.hidden.push(secret);
        self
    }

    pub(crate) fn json(mut self, value: &serde_json::Value) -> Self {
        self.body = Some(("application/json", value.to_string().into_bytes()));
        self
    }

    pub(crate) fn form(mut self, form: String) -> Self {
        self.body = Some(("application/x-www-form-urlencoded", form.into_bytes()));
        self
    }
}

/// A complete answer. Its body, which may hold a token, is wiped when the answer goes, and
/// its debug output gives only its length.
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) body: Vec<u8>,
    /// The pause the server asked for with `Retry-After` (seconds only).
    pub(crate) retry_after: Option<Duration>,
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.body.zeroize();
    }
}

impl std::fmt::Debug for Answer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Answer")
            .field("status", &self.status)
            .field("body", &format_args!("<{} bytes>", self.body.len()))
            .field("retry_after", &self.retry_after)
            .finish()
    }
}

impl Answer {
    pub(crate) fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The body as JSON. The text of a parse error is not passed on, because the body
    /// may hold a token.
    pub(crate) fn json(&self) -> Result<serde_json::Value, RemoteError> {
        serde_json::from_slice(&self.body)
            .map_err(|_| RemoteError::protocol("an answer of the server is not JSON"))
    }
}

/// An answer whose body is read piece by piece.
pub(crate) struct Stream {
    pub(crate) status: u16,
    pub(crate) headers: HeaderMap,
    pub(crate) body: ureq::BodyReader<'static>,
}

/// The proxy the environment names (`HTTPS_PROXY` and its relatives, without the hosts of
/// `NO_PROXY`), read as ureq reads it: every connection of this crate takes the same way out,
/// the WebSocket of a kernel too. The test server on 127.0.0.1 is never reached through one.
pub(crate) fn proxy() -> Option<ureq::Proxy> {
    if PLAIN_LOOPBACK {
        None
    } else {
        ureq::Proxy::try_from_env()
    }
}

/// The two agents.
pub(crate) struct Http {
    api: Agent,
    transfer: Agent,
    max_response_bytes: u64,
}

impl Http {
    pub(crate) fn new(limits: &RemoteLimits) -> Self {
        Self::with(limits, PLAIN_LOOPBACK)
    }

    /// The two agents; `plain_loopback` allows plain HTTP to the test server.
    fn with(limits: &RemoteLimits, plain_loopback: bool) -> Self {
        let api = base(limits, plain_loopback)
            .timeout_global(Some(limits.request_timeout))
            .build()
            .new_agent();
        let transfer = base(limits, plain_loopback)
            .timeout_recv_response(Some(limits.request_timeout))
            .timeout_per_read(Some(limits.transfer_stall_timeout))
            .timeout_per_write(Some(limits.transfer_stall_timeout))
            .build()
            .new_agent();
        Self {
            api,
            transfer,
            max_response_bytes: limits.max_response_bytes,
        }
    }

    /// Sends a request of the API or the sign-in and reads the whole answer.
    pub(crate) fn send(&self, request: Request<'_>) -> Result<Answer, RemoteError> {
        self.complete(&self.api, request)
    }

    /// Sends a request that carries a piece of a file and reads the whole answer.
    pub(crate) fn send_piece(&self, request: Request<'_>) -> Result<Answer, RemoteError> {
        self.complete(&self.transfer, request)
    }

    /// Sends a request whose answer is a file and returns the answer unread.
    pub(crate) fn open(&self, request: Request<'_>) -> Result<Stream, RemoteError> {
        let response = run(&self.transfer, request)?;
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        Ok(Stream {
            status,
            headers,
            body: response.into_body().into_reader(),
        })
    }

    fn complete(&self, agent: &Agent, request: Request<'_>) -> Result<Answer, RemoteError> {
        let hidden: Vec<Secret> = request
            .hidden
            .iter()
            .map(|secret| Secret::new(*secret))
            .collect();
        let response = run(agent, request)?;
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        let mut raw = response
            .into_body()
            .into_with_config()
            .limit(self.max_response_bytes)
            .read_to_vec()
            .map_err(|error| map_error(&error))?;
        let body = without_secrets(&raw, &hidden);
        raw.zeroize();
        Ok(Answer {
            status,
            body,
            retry_after,
        })
    }
}

/// `body` with every secret of `hidden` replaced by `<hidden>`, in any form a server may
/// write it in (see `redact.rs`), so that no error made from an answer can repeat one.
pub(crate) fn without_secrets(body: &[u8], hidden: &[Secret]) -> Vec<u8> {
    let secrets: Vec<&str> = hidden.iter().map(Secret::expose).collect();
    crate::redact::without_secrets_in_bytes(body, &secrets)
}

fn base(
    limits: &RemoteLimits,
    plain_loopback: bool,
) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let builder = Agent::config_builder()
        .tls_config(tls)
        .https_only(!plain_loopback)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(limits.connect_timeout));
    if plain_loopback {
        builder.proxy(None)
    } else {
        builder.proxy(ureq::Proxy::try_from_env())
    }
}

fn run(agent: &Agent, request: Request<'_>) -> Result<http::Response<ureq::Body>, RemoteError> {
    let method = match request.method {
        Method::Get => http::Method::GET,
        Method::Post => http::Method::POST,
        Method::Put => http::Method::PUT,
        Method::Delete => http::Method::DELETE,
    };
    let mut builder = http::Request::builder().method(method).uri(&request.url);
    for (name, value) in &request.headers {
        builder = builder.header(*name, *value);
    }
    // The text of a builder error could quote a header value, which may be a token.
    let invalid =
        |_| RemoteError::protocol("a request could not be built (invalid address or header)");
    let result = match request.body {
        Some((content_type, mut bytes)) => {
            // The body is lent, not given, so that it can be wiped after the request: a
            // form of the sign-in holds a code, a refresh token or the client secret.
            let sent = builder
                .header("content-type", content_type)
                .body(bytes.as_slice())
                .map_err(invalid)
                .and_then(|request| agent.run(request).map_err(|error| map_error(&error)));
            bytes.zeroize();
            return sent;
        }
        None => agent.run(builder.body(()).map_err(invalid)?),
    };
    result.map_err(|error| map_error(&error))
}

/// Turns an error of ureq into an error of this crate. It takes over the kind of the error
/// only, never its text: the text may hold an address or a header value.
pub(crate) fn map_error(error: &ureq::Error) -> RemoteError {
    let network = |reason| RemoteError::Network { reason, kind: None };
    match error {
        ureq::Error::Timeout(_) => RemoteError::TimedOut { what: "a request" },
        ureq::Error::Io(inner) if inner.kind() == std::io::ErrorKind::TimedOut => {
            RemoteError::TimedOut { what: "a request" }
        }
        ureq::Error::Io(inner) => RemoteError::Network {
            reason: "reading or writing on the connection failed",
            kind: Some(inner.kind()),
        },
        ureq::Error::RequireHttpsOnly(_) | ureq::Error::TlsRequired => RemoteError::Insecure {
            reason: "it is not an https address",
        },
        ureq::Error::BadUri(_) => RemoteError::Insecure {
            reason: "it is not a valid address",
        },
        ureq::Error::BodyExceedsLimit(_) => {
            RemoteError::protocol("an answer is longer than the limit max_response_bytes")
        }
        ureq::Error::HostNotFound => network("the name of the server was not found"),
        ureq::Error::ConnectionFailed => network("the server could not be reached"),
        ureq::Error::Tls(_)
        | ureq::Error::Pem(_)
        | ureq::Error::NativeTls(_)
        | ureq::Error::Der(_) => network("the secure connection (TLS) could not be made"),
        ureq::Error::Protocol(_) | ureq::Error::LargeResponseHeader(..) => {
            RemoteError::protocol("an answer does not follow HTTP")
        }
        _ => network("the request failed"),
    }
}

/// Reads into `buffer`, mapping errors of the reader.
pub(crate) fn read_piece(body: &mut impl Read, buffer: &mut [u8]) -> Result<usize, RemoteError> {
    loop {
        match body.read(buffer) {
            Ok(count) => return Ok(count),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                return Err(RemoteError::TimedOut {
                    what: "a transfer (no byte arrived)",
                });
            }
            Err(error) => {
                return Err(RemoteError::Network {
                    reason: "reading a transfer failed",
                    kind: Some(error.kind()),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Http, without_secrets};
    use crate::{RemoteLimits, Secret};
    use ureq::tls::{RootCerts, TlsProvider};

    /// The rules of both agents as a program has them, without the exception for the test
    /// server that the tests of this crate are built with.
    #[test]
    fn both_agents_check_certificates_take_only_https_and_follow_nothing() {
        let limits = RemoteLimits::for_unit_tests();
        let http = Http::with(&limits, false);
        for (name, agent) in [("api", &http.api), ("transfer", &http.transfer)] {
            let config = agent.config();
            let tls = config.tls_config();
            assert!(
                !tls.disable_verification(),
                "{name}: certificates are checked"
            );
            assert!(
                matches!(tls.root_certs(), RootCerts::PlatformVerifier),
                "{name}: against the store of the system"
            );
            assert_eq!(tls.provider(), TlsProvider::NativeTls, "{name}");
            assert!(tls.use_sni(), "{name}");
            assert!(config.https_only(), "{name}: only https");
            assert_eq!(config.max_redirects(), 0, "{name}: no redirect is followed");
            assert!(
                !config.http_status_as_error(),
                "{name}: a status is an answer"
            );
            assert_eq!(
                config.timeouts().connect,
                Some(limits.connect_timeout),
                "{name}"
            );
        }
        // Every wait has an end: the whole request, or the time between two bytes.
        let api = http.api.config().timeouts();
        assert_eq!(api.global, Some(limits.request_timeout));
        let transfer = http.transfer.config().timeouts();
        assert_eq!(transfer.global, None, "large files may take long");
        assert_eq!(transfer.recv_response, Some(limits.request_timeout));
        assert_eq!(
            http.transfer.config().timeout_per_read(),
            Some(limits.transfer_stall_timeout)
        );
        // Only the test server is reached without https.
        assert!(!Http::with(&limits, true).api.config().https_only());
    }

    #[test]
    fn an_answer_loses_every_secret_of_the_request_in_both_forms() {
        // Made up, and written in two parts: whoever scans this file for keys finds none.
        let refresh = concat!("1/", "/0abc/def+ghi");
        let access = concat!("ya", "29.example");
        let hidden = [Secret::new(refresh), Secret::new(access)];
        let body = format!(r#"{{"error":"bad {refresh} and 1%2F%2F0abc%2Fdef%2Bghi, {access}"}}"#);
        let clean = String::from_utf8(without_secrets(body.as_bytes(), &hidden)).expect("text");
        assert!(
            !clean.contains("0abc") && !clean.contains("ya29"),
            "{clean}"
        );
        assert_eq!(clean.matches("<hidden>").count(), 3, "{clean}");
        let short = [Secret::new("abc")];
        assert_eq!(
            without_secrets(b"abc", &short),
            b"abc",
            "too short to look for"
        );
    }

    /// Encodes `text` byte by byte, each byte as `escape` makes it.
    fn each_byte(text: &str, escape: impl Fn(usize, u8) -> String) -> String {
        text.bytes()
            .enumerate()
            .map(|(index, byte)| escape(index, byte))
            .collect()
    }

    /// The forms of a secret a server could write back, made without the code under test.
    fn forms(secret: &str) -> Vec<String> {
        use base64::Engine;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte);
        let percent_reserved = |upper: bool| {
            each_byte(secret, |_, byte| match (plain(byte), upper) {
                (true, _) => char::from(byte).to_string(),
                (false, true) => format!("%{byte:02X}"),
                (false, false) => format!("%{byte:02x}"),
            })
        };
        let half = secret.len() / 2;
        vec![
            secret.to_owned(),
            secret.to_ascii_uppercase(),
            each_byte(secret, |_, byte| format!("%{byte:02X}")),
            each_byte(secret, |_, byte| format!("%{byte:02x}")),
            each_byte(secret, |index, byte| {
                if index % 2 == 0 {
                    format!("%{byte:02x}")
                } else {
                    format!("%{byte:02X}")
                }
            }),
            percent_reserved(true),
            percent_reserved(false),
            percent_reserved(false).replace('%', "%25"),
            secret.replace('/', "\\/"),
            secret.replace('/', "\\\\/"),
            each_byte(secret, |_, byte| format!("\\u{byte:04x}")),
            each_byte(secret, |_, byte| format!("\\u{byte:04X}")),
            each_byte(secret, |_, byte| {
                if plain(byte) {
                    char::from(byte).to_string()
                } else {
                    format!("\\u{byte:04x}")
                }
            }),
            each_byte(secret, |_, byte| format!("&#x{byte:x};")),
            each_byte(secret, |_, byte| format!("&#{byte};")),
            base64::engine::general_purpose::STANDARD.encode(secret),
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret),
            format!(
                "{}{}",
                &secret[..half],
                each_byte(&secret[half..], |_, byte| format!("%{byte:02x}"))
            ),
            format!(
                "{}{}",
                each_byte(&secret[..half], |_, byte| format!("\\u{byte:04x}")),
                secret[half..].replace('/', "\\/")
            ),
        ]
    }

    /// The text read back as a server's client would: percent, JSON and HTML decoding, in
    /// every order, each up to twice.
    fn read_back(text: &str) -> Vec<String> {
        fn percent(text: &str) -> String {
            let bytes = text.as_bytes();
            let mut out = Vec::new();
            let mut index = 0;
            while index < bytes.len() {
                let pair = bytes
                    .get(index + 1..index + 3)
                    .and_then(|pair| std::str::from_utf8(pair).ok())
                    .and_then(|pair| u8::from_str_radix(pair, 16).ok());
                match (bytes[index], pair) {
                    (b'%', Some(byte)) => {
                        out.push(byte);
                        index += 3;
                    }
                    (byte, _) => {
                        out.push(byte);
                        index += 1;
                    }
                }
            }
            String::from_utf8_lossy(&out).into_owned()
        }
        fn json(text: &str) -> String {
            let mut out = String::new();
            let mut rest = text;
            while let Some(at) = rest.find('\\') {
                out.push_str(&rest[..at]);
                let tail = rest[at..].trim_start_matches('\\');
                if let Some(code) = tail.strip_prefix('u').and_then(|code| code.get(..4))
                    && let Some(character) =
                        u32::from_str_radix(code, 16).ok().and_then(char::from_u32)
                {
                    out.push(character);
                    rest = &tail[5..];
                } else if let Some(after) = tail.strip_prefix('/') {
                    out.push('/');
                    rest = after;
                } else {
                    out.push('\\');
                    rest = &rest[at + 1..];
                }
            }
            out.push_str(rest);
            out
        }
        fn html(text: &str) -> String {
            let mut out = String::new();
            let mut rest = text;
            while let Some(at) = rest.find("&#") {
                out.push_str(&rest[..at]);
                let tail = &rest[at + 2..];
                let decoded = tail.find(';').and_then(|end| {
                    let body = &tail[..end];
                    let value = match body.strip_prefix('x') {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => body.parse().ok(),
                    };
                    value.and_then(char::from_u32).map(|c| (c, end))
                });
                match decoded {
                    Some((character, end)) => {
                        out.push(character);
                        rest = &tail[end + 1..];
                    }
                    None => {
                        out.push_str("&#");
                        rest = tail;
                    }
                }
            }
            out.push_str(rest);
            out
        }
        use base64::Engine;
        let decoders: [fn(&str) -> String; 3] = [percent, json, html];
        let mut views = vec![text.to_owned()];
        for _ in 0..2 {
            let mut next = views.clone();
            for view in &views {
                for decode in decoders {
                    next.push(decode(view));
                }
            }
            views = next;
        }
        for engine in [
            base64::engine::general_purpose::STANDARD,
            base64::engine::general_purpose::URL_SAFE_NO_PAD,
        ] {
            let decoded: Vec<String> = text
                .split(|c: char| !(c.is_ascii_alphanumeric() || "+/=-_".contains(c)))
                .filter_map(|run| engine.decode(run).ok())
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .collect();
            views.extend(decoded);
        }
        views
    }

    #[test]
    fn an_answer_loses_every_secret_in_every_encoding_and_mix() {
        let secrets = [
            concat!("1/", "/0abc/def+ghi=jk~l_m.n-OPQ"),
            concat!("ya", "29.Example0_byC/x+y=z"),
            "client secret with spaces",
            "proxy-token-12345",
        ];
        let hidden: Vec<Secret> = secrets.iter().map(|secret| Secret::new(*secret)).collect();
        for secret in secrets {
            for form in forms(secret) {
                for (before, after) in [("", ""), ("{\"error\":\"", "\"}"), ("x=", "&y=1")] {
                    let body = format!("{before}{form}{after}");
                    let clean =
                        String::from_utf8(without_secrets(body.as_bytes(), &hidden)).expect("text");
                    for view in read_back(&clean) {
                        assert!(
                            !view.to_lowercase().contains(&secret.to_lowercase()),
                            "{secret:?} in the form {form:?} came through as {clean:?}"
                        );
                    }
                }
            }
        }
        // Text around a secret stays as it was.
        let body = br#"{"error":"invalid_grant","note":"1%2f%2f0abc%2fdef%2bghi%3djk~l_m.n-OPQ"}"#;
        let clean = String::from_utf8(without_secrets(body, &hidden)).expect("text");
        assert_eq!(clean, r#"{"error":"invalid_grant","note":"<hidden>"}"#);
    }
}
