//! The narrow interface to the network: one `GET` over HTTPS, and the checks every address
//! passes before a request is sent.
//!
//! The library never opens a connection itself. It hands each request to a [`Transport`]
//! that the program supplies; tests supply one that answers from memory. Every address is
//! checked here first: only `https`, no user name or password, no port, a host the entry
//! allows. A transport follows no redirect; the library reads the `Location` of a redirect,
//! checks the new address the same way and only then asks again.

use super::LibraryError;
use std::{fmt, io::Read};

/// The longest address that is accepted.
const MAX_ADDRESS_BYTES: usize = 4096;

/// An `https` address whose host and path have been checked.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HttpsUrl {
    host: String,
    /// The path with its query, starting with `/`.
    path: String,
}

impl HttpsUrl {
    /// Reads an absolute address. Only `https` is accepted, without user name, password or
    /// port; the host is a name of lower-case letters, digits, `-` and `.` (upper case is
    /// lowered); the path is printable ASCII without spaces or `\`. A fragment (`#...`) is
    /// dropped. The reason of a refusal quotes nothing of `text`, which can come from a
    /// server.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_ADDRESS_BYTES {
            return Err(format!(
                "the address is longer than {MAX_ADDRESS_BYTES} bytes"
            ));
        }
        let Some(scheme_end) = text.find("://") else {
            return Err("it is not an absolute address".to_owned());
        };
        if !text[..scheme_end].eq_ignore_ascii_case("https") {
            return Err("only https is allowed".to_owned());
        }
        let rest = &text[scheme_end + 3..];
        let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(split);
        if authority.contains('@') {
            return Err("an address with a user name or password is not allowed".to_owned());
        }
        if authority.contains(':') {
            return Err("an address with a port is not allowed".to_owned());
        }
        let host = authority.to_ascii_lowercase();
        check_host(&host)?;
        let tail = tail.split('#').next().unwrap_or_default();
        let path = if tail.starts_with('/') {
            tail.to_owned()
        } else {
            format!("/{tail}")
        };
        check_path(&path)?;
        Ok(Self { host, path })
    }

    /// The address a redirect points to: an absolute `https` address, or a path on the same
    /// host that starts with `/`.
    pub fn follow(&self, location: &str) -> Result<Self, String> {
        if location.starts_with("//") {
            return Err("an address without a scheme is not allowed".to_owned());
        }
        if location.starts_with('/') {
            let path = location.split('#').next().unwrap_or_default().to_owned();
            check_path(&path)?;
            return Ok(Self {
                host: self.host.clone(),
                path,
            });
        }
        Self::parse(location)
    }

    /// The host, in lower case.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The path with its query, starting with `/`.
    pub fn path(&self) -> &str {
        &self.path
    }
}

impl fmt::Display for HttpsUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "https://{}{}", self.host, self.path)
    }
}

fn check_path(path: &str) -> Result<(), String> {
    if path.len() > MAX_ADDRESS_BYTES {
        return Err(format!(
            "the address is longer than {MAX_ADDRESS_BYTES} bytes"
        ));
    }
    let allowed = |character: char| character.is_ascii_graphic() && character != '\\';
    if path.chars().all(allowed) {
        Ok(())
    } else {
        Err(
            "the path holds a space, a control character, a backslash or a non-ASCII character"
                .to_owned(),
        )
    }
}

/// Checks a host name: at least two labels of lower-case letters, digits and `-`, none
/// longer than 63 bytes, none starting or ending with `-`, and no more than 253 bytes.
fn check_host(host: &str) -> Result<(), String> {
    let refuse = || Err("the host is not a plain host name".to_owned());
    if host.is_empty() || host.len() > 253 {
        return refuse();
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return refuse();
    }
    for label in labels {
        let allowed = |character: char| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        };
        if label.is_empty()
            || label.len() > 63
            || !label.chars().all(allowed)
            || label.starts_with('-')
            || label.ends_with('-')
        {
            return refuse();
        }
    }
    // A name made only of digits and dots is an address, not a name.
    if host
        .chars()
        .all(|character| character.is_ascii_digit() || character == '.')
    {
        return refuse();
    }
    Ok(())
}

/// Checks a host a catalog entry allows: a host name, or `*.` and a host name for every
/// name below it (not the name itself).
pub(crate) fn check_host_pattern(pattern: &str) -> Result<(), String> {
    check_host(pattern.strip_prefix("*.").unwrap_or(pattern))
}

/// Whether one of `patterns` allows `host`.
pub(crate) fn host_allowed(patterns: &[String], host: &str) -> bool {
    patterns
        .iter()
        .any(|pattern| match pattern.strip_prefix("*.") {
            Some(suffix) => host
                .strip_suffix(suffix)
                .is_some_and(|start| start.len() > 1 && start.ends_with('.')),
            None => pattern == host,
        })
}

/// One request: a `GET` of `url`, from byte `range_from` on if it is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// The checked address.
    pub url: HttpsUrl,
    /// The first byte wanted; the transport sends `Range: bytes=<n>-`.
    pub range_from: Option<u64>,
}

/// The answer to a request, with its body unread.
pub struct HttpResponse {
    /// The status code.
    pub status: u16,
    /// The `Content-Length` header, if the server sent one.
    pub content_length: Option<u64>,
    /// The `Content-Range` header, if the server sent one.
    pub content_range: Option<String>,
    /// The `Location` header, if the server sent one.
    pub location: Option<String>,
    /// The body. Reading it may fail when the connection breaks.
    pub body: Box<dyn Read + Send>,
}

impl fmt::Debug for HttpResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("content_length", &self.content_length)
            .field("content_range", &self.content_range)
            .field("location", &self.location)
            .finish_non_exhaustive()
    }
}

/// Why a transport could not get an answer: no connection, a certificate that is not
/// valid, a time-out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{detail}")]
pub struct TransportError {
    /// What went wrong, without any header value.
    pub detail: String,
}

/// Sends one `GET` request over HTTPS and returns the answer with its body unread.
///
/// What the library relies on, and what every implementation has to keep:
///
/// - It speaks only HTTPS and checks the certificate of the server against the trust
///   store of the system, every time. There is no way to switch that off, and an
///   implementation must not offer one.
/// - It follows no redirect: a 3xx answer is returned as it is, with its `Location`.
/// - It sends no cookies, no credentials and no `Authorization` header, and no proxy of
///   the environment sees the request in plain text.
/// - It sends `Range: bytes=<n>-` exactly when [`HttpRequest::range_from`] is set.
/// - It bounds waiting: for the connection, for the answer, and between two blocks of the
///   body. A status is an answer, not an error.
///
/// The library never calls it with an address it did not check (see [`HttpsUrl`]).
pub trait Transport: Send + Sync {
    /// Sends `request` and returns the answer.
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError>;
}

/// `url` for a message: in full before the first redirect (`hops` is 0), else its host.
fn named(url: &HttpsUrl, hops: usize) -> String {
    if hops == 0 {
        url.to_string()
    } else {
        url.host().to_owned()
    }
}

/// The host of a refused `location` for a message, if it names a plain one, else `…`.
fn redirect_host(location: &str) -> String {
    location
        .split_once("://")
        .and_then(|(_, rest)| rest.split(['/', '?', '#']).next())
        .map(str::to_ascii_lowercase)
        .filter(|host| check_host(host).is_ok())
        .unwrap_or_else(|| "…".to_owned())
}

/// Whether `status` asks the client to ask again elsewhere.
fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Sends a request for `url` and follows redirects, each to an address that is `https`
/// and on a host of `allowed`, at most `max_redirects` times. Returns the first answer that
/// is not a redirect. The first host has to be allowed too.
///
/// An error names `url` in full, but an address a server redirected to only by its host:
/// its path and query are text of the server and can hold a signature.
///
/// This is the only way the library asks a [`Transport`]; it is public for tools that
/// check a catalog against its sources.
pub fn get_following(
    transport: &dyn Transport,
    allowed: &[String],
    url: HttpsUrl,
    range_from: Option<u64>,
    max_redirects: usize,
) -> Result<HttpResponse, LibraryError> {
    if !host_allowed(allowed, url.host()) {
        return Err(LibraryError::AddressRefused {
            address: url.to_string(),
            reason: format!("the host \"{}\" is not allowed for this entry", url.host()),
        });
    }
    let mut current = url;
    let mut hops = 0_usize;
    loop {
        let response = transport
            .get(&HttpRequest {
                url: current.clone(),
                range_from,
            })
            .map_err(|error| LibraryError::Transport {
                address: named(&current, hops),
                detail: error.detail,
            })?;
        if !is_redirect(response.status) {
            return Ok(response);
        }
        if hops == max_redirects {
            return Err(LibraryError::TooManyRedirects {
                limit: max_redirects,
            });
        }
        hops += 1;
        let Some(location) = response.location.as_deref() else {
            return Err(LibraryError::AddressRefused {
                address: named(&current, hops - 1),
                reason: "a redirect without a new address".to_owned(),
            });
        };
        let next = current
            .follow(location)
            .map_err(|reason| LibraryError::AddressRefused {
                address: redirect_host(location),
                reason: format!("{} redirected to it, and {reason}", current.host()),
            })?;
        if !host_allowed(allowed, next.host()) {
            return Err(LibraryError::RedirectRefused {
                host: next.host().to_owned(),
            });
        }
        current = next;
    }
}
