//! The [`Transport`] of a program: one `GET` over HTTPS with ureq, with the TLS and the
//! trust store of the operating system.
//!
//! What it does, and what it never does:
//!
//! - Only `https`. The certificate of every server is checked against the trust store of
//!   the system. There is no setting that switches the check off; the TLS configuration is
//!   built here and nowhere else.
//! - No redirect is followed. A 3xx answer comes back as it is, with its `Location`; the
//!   library checks the new address against the hosts of the entry and only then asks
//!   again (see [`super::net`]).
//! - No cookies (the cookie store of ureq is not built in), no `Authorization` header, no
//!   user name or password in an address (refused by [`super::HttpsUrl`]).
//! - The `User-Agent` names the program and its version, nothing about the person or the
//!   computer.
//! - `Accept-Encoding: identity`: the body is the file as it is. An answer that is packed
//!   anyway is refused, because its length would not be the length of the file.
//! - Waiting is bounded: for the connection, for the head of the answer, and between two
//!   blocks of the body. There is no bound on the whole transfer, so that a large file on
//!   a slow line still arrives.
//! - The body is bounded: reading beyond [`HttpsSettings::max_body_bytes`] fails.
//! - `Range: bytes=<n>-` is sent exactly when the request asks for it; whether the server
//!   really answered with that part is checked by the library.

use super::net::{HttpRequest, HttpResponse, Transport, TransportError};
use std::{
    io::{self, Read},
    time::Duration,
};
use ureq::{
    Agent,
    config::AutoHeaderValue,
    http,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

#[cfg(all(feature = "plain-loopback-for-tests", not(debug_assertions)))]
compile_error!(
    "the feature `plain-loopback-for-tests` of easylabs-components is for its tests only; \
     a build without debug assertions must not contain it"
);

/// The `User-Agent` of every request: the program and its version.
pub const USER_AGENT: &str = concat!("EasyLabs/", env!("CARGO_PKG_VERSION"));

/// The bounds of the transport. There are no built-in values: the program sets them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpsSettings {
    /// The longest wait for the name lookup and for the connection with its TLS handshake.
    pub connect_timeout: Duration,
    /// The longest wait for the head of an answer once the request is sent.
    pub answer_timeout: Duration,
    /// The longest silence while the body arrives: no byte for this long ends the transfer.
    pub stall_timeout: Duration,
    /// The most bytes of one body that are read; one more fails.
    pub max_body_bytes: u64,
}

/// Where the requests go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// To the host of the address, over HTTPS.
    Internet,
    /// Plain HTTP to a test server on 127.0.0.1 at this port; the host becomes the first
    /// part of the path.
    #[cfg(feature = "plain-loopback-for-tests")]
    Loopback(u16),
}

/// One `GET` over HTTPS through ureq; see the module documentation for what it promises.
#[derive(Debug)]
pub struct HttpsTransport {
    agent: Agent,
    max_body_bytes: u64,
    target: Target,
}

impl HttpsTransport {
    /// The transport of a program: HTTPS only, certificates checked by the system.
    pub fn new(settings: HttpsSettings) -> Self {
        Self {
            agent: agent(&settings, true),
            max_body_bytes: settings.max_body_bytes,
            target: Target::Internet,
        }
    }

    /// The same transport, but every request goes over plain HTTP to a test server on
    /// `127.0.0.1:port`, as `http://127.0.0.1:port/<host><path>`. Only for the tests of
    /// this crate; no proxy of the environment is used.
    #[cfg(feature = "plain-loopback-for-tests")]
    pub fn loopback_for_tests(settings: HttpsSettings, port: u16) -> Self {
        Self {
            agent: agent(&settings, false),
            max_body_bytes: settings.max_body_bytes,
            target: Target::Loopback(port),
        }
    }

    /// The configuration in force, for checks.
    pub fn config(&self) -> &ureq::config::Config {
        self.agent.config()
    }

    fn address(&self, request: &HttpRequest) -> String {
        match self.target {
            Target::Internet => request.url.to_string(),
            #[cfg(feature = "plain-loopback-for-tests")]
            Target::Loopback(port) => format!(
                "http://127.0.0.1:{port}/{}{}",
                request.url.host(),
                request.url.path()
            ),
        }
    }
}

/// The agent: TLS of the system with its trust store, `https` only (`https_only` is false
/// only for the loopback of the tests), no redirect, no automatic `Accept-Encoding`.
fn agent(settings: &HttpsSettings, https_only: bool) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let builder = Agent::config_builder()
        .tls_config(tls)
        .https_only(https_only)
        .http_status_as_error(false)
        .max_redirects(0)
        .save_redirect_history(false)
        .user_agent(USER_AGENT)
        .accept_encoding(AutoHeaderValue::None)
        .timeout_resolve(Some(settings.connect_timeout))
        .timeout_connect(Some(settings.connect_timeout))
        .timeout_send_request(Some(settings.answer_timeout))
        .timeout_recv_response(Some(settings.answer_timeout))
        .timeout_per_read(Some(settings.stall_timeout))
        .timeout_per_write(Some(settings.stall_timeout));
    // The test server on 127.0.0.1 is never reached through a proxy of the environment.
    let builder = if https_only {
        builder
    } else {
        builder.proxy(None)
    };
    builder.build().new_agent()
}

impl Transport for HttpsTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut builder = http::Request::builder()
            .method(http::Method::GET)
            .uri(self.address(request))
            .header("accept-encoding", "identity");
        if let Some(from) = request.range_from {
            builder = builder.header("range", format!("bytes={from}-"));
        }
        let built = builder
            .body(())
            .map_err(|_| refused("the request could not be built"))?;
        let response = self.agent.run(built).map_err(|error| describe(&error))?;
        let status = response.status().as_u16();
        let headers = response.headers();
        let text = |name: &str| -> Result<Option<String>, TransportError> {
            match headers.get(name) {
                None => Ok(None),
                Some(value) => value
                    .to_str()
                    .map(|value| Some(value.trim().to_owned()))
                    .map_err(|_| refused(&format!("the header {name} is not readable text"))),
            }
        };
        if let Some(encoding) = text("content-encoding")?
            && !encoding.eq_ignore_ascii_case("identity")
        {
            return Err(refused(
                "the server packed the answer (Content-Encoding), which was not asked for",
            ));
        }
        let content_length = match text("content-length")? {
            None => None,
            Some(value) => Some(
                value
                    .parse::<u64>()
                    .map_err(|_| refused("the announced length is not a number"))?,
            ),
        };
        let content_range = text("content-range")?;
        let location = text("location")?;
        let body = response
            .into_body()
            .into_with_config()
            .limit(self.max_body_bytes)
            .reader();
        Ok(HttpResponse {
            status,
            content_length,
            content_range,
            location,
            body: Box::new(Body(body)),
        })
    }
}

/// The body, with errors of ureq told in plain words.
struct Body(ureq::BodyReader<'static>);

impl Read for Body {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer).map_err(|error| {
            let kind = error.kind();
            let detail = match kind {
                io::ErrorKind::TimedOut => "no byte arrived in time".to_owned(),
                _ => error.to_string(),
            };
            io::Error::new(kind, detail)
        })
    }
}

fn refused(detail: &str) -> TransportError {
    TransportError {
        detail: detail.to_owned(),
    }
}

/// An error of ureq in plain words. No header value is part of it.
fn describe(error: &ureq::Error) -> TransportError {
    let detail = match error {
        ureq::Error::Timeout(which) => format!("no answer in time ({which})"),
        ureq::Error::HostNotFound => "the host was not found".to_owned(),
        ureq::Error::ConnectionFailed => "no connection to the server".to_owned(),
        ureq::Error::RequireHttpsOnly(_) | ureq::Error::BadUri(_) => {
            "the address is not an https address".to_owned()
        }
        ureq::Error::Io(inner) if inner.kind() == io::ErrorKind::TimedOut => {
            "no answer in time".to_owned()
        }
        other => other.to_string(),
    };
    TransportError { detail }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> HttpsSettings {
        HttpsSettings {
            connect_timeout: Duration::from_secs(10),
            answer_timeout: Duration::from_secs(20),
            stall_timeout: Duration::from_secs(30),
            max_body_bytes: 1 << 30,
        }
    }

    #[test]
    fn the_transport_of_a_program_checks_certificates_and_follows_nothing() {
        let transport = HttpsTransport::new(settings());
        let config = transport.config();
        let tls = config.tls_config();
        assert!(!tls.disable_verification(), "certificates are checked");
        assert!(matches!(tls.root_certs(), RootCerts::PlatformVerifier));
        assert_eq!(tls.provider(), TlsProvider::NativeTls);
        assert!(tls.use_sni());
        assert!(config.https_only(), "only https");
        assert_eq!(config.max_redirects(), 0, "no redirect is followed");
        assert!(!config.http_status_as_error(), "a status is an answer");
        assert!(matches!(
            config.user_agent(),
            AutoHeaderValue::Provided(agent) if agent.as_str() == USER_AGENT
        ));
        assert!(matches!(config.accept_encoding(), AutoHeaderValue::None));
        assert_eq!(config.timeout_per_read(), Some(Duration::from_secs(30)));
        assert_eq!(config.timeouts().connect, Some(Duration::from_secs(10)));
        assert_eq!(
            config.timeouts().recv_response,
            Some(Duration::from_secs(20))
        );
        assert_eq!(config.timeouts().global, None, "large files may take long");
    }

    #[test]
    fn the_user_agent_names_only_the_program() {
        // A version such as `0.1.0` or `0.1.0-dev.0`, and nothing else.
        let version = USER_AGENT.strip_prefix("EasyLabs/").unwrap();
        assert_eq!(version, env!("CARGO_PKG_VERSION"));
        assert!(
            version.starts_with(|character: char| character.is_ascii_digit())
                && version.chars().all(|character| {
                    character.is_ascii_alphanumeric() || character == '.' || character == '-'
                }),
            "{USER_AGENT}"
        );
    }
}
