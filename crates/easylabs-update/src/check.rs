//! The question for the list of releases: a `GET` through a [`Transport`], with redirects
//! followed only on the same host and over HTTPS, and the answer read within its bounds. The
//! files of a release are asked for in the same way (see [`crate::Releases`]).

use crate::{ReleaseSource, Report, UpdateError, Version, clean_line, judge};
use easylabs_components::{
    CancelSignal,
    library::{
        HttpRequest, HttpResponse, HttpsSettings, HttpsTransport, HttpsUrl, Transport,
        TransportError,
    },
};
use std::{
    io::{self, Read},
    time::{Duration, Instant},
};

/// The largest answer that is read, in bytes.
pub const MAX_BODY_BYTES: u64 = 8 * 1024 * 1024;

/// How many releases one question asks for; the list gives the most recently published
/// first. Every entry of an answer is looked at, however many it holds; an answer that
/// holds this many may leave older releases out (see [`crate::Coverage`]).
///
/// A finished version leaves pre-releases out, so a row of them must not push the next finished
/// version out of the answer.
pub const RELEASES_ASKED: usize = 50;

/// The most redirects that are followed, each on the same host and over HTTPS.
pub const MAX_REDIRECTS: usize = 3;

/// The longest a whole check may take, redirects and reading the answer included. Each
/// single wait has its own, shorter bound (see [`https_settings`]); this one stops a server
/// that sends just enough never to fall silent.
pub const WHOLE_TIME: Duration = Duration::from_secs(60);

/// What a check takes into account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckOptions {
    /// Whether pre-releases count (`1.0.0-rc.1`, or a release flagged as one). Off unless
    /// asked for.
    pub include_prereleases: bool,
    /// The longest the whole check may take; [`WHOLE_TIME`] unless asked otherwise.
    pub whole_time: Duration,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            include_prereleases: false,
            whole_time: WHOLE_TIME,
        }
    }
}

/// The bounds of the transport of a check: every wait has a limit, and no answer is read
/// beyond [`MAX_BODY_BYTES`].
pub fn https_settings() -> HttpsSettings {
    HttpsSettings {
        connect_timeout: Duration::from_secs(15),
        answer_timeout: Duration::from_secs(20),
        stall_timeout: Duration::from_secs(20),
        // One byte more than is accepted, so that a longer answer is recognised as such.
        max_body_bytes: MAX_BODY_BYTES + 1,
    }
}

/// The transport of the program for a check: HTTPS only, certificates checked by the
/// system, with [`https_settings`].
pub fn https_transport() -> HttpsTransport {
    HttpsTransport::new(https_settings())
}

/// The time a check goes by.
pub trait Clock: Send + Sync {
    /// The time now.
    fn now(&self) -> Instant;
}

/// The clock of the system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Asks `source` for its releases through `transport` and compares the newest with
/// `current`, on the clock of the system and without a way to stop it; see [`check_with`].
pub fn check(
    source: &ReleaseSource,
    transport: &dyn Transport,
    current: &Version,
    options: &CheckOptions,
) -> Result<Report, UpdateError> {
    check_with(
        source,
        transport,
        current,
        options,
        &SystemClock,
        &CancelSignal::new(),
    )
}

/// Asks `source` for its releases through `transport` and compares the newest with
/// `current`. Sends exactly one request, plus one for each redirect it follows.
///
/// An answer counts only while it is still wanted and within its time: whatever the
/// question came to, it ends with [`UpdateError::Cancelled`] if `stop` was cancelled
/// meanwhile, and with [`UpdateError::TimedOut`] if [`CheckOptions::whole_time`] passed on
/// `clock` before it came to it. Before each request and each read it looks at both, so a
/// stopped or late check sends no further request and reads no further, at the latest one
/// bound of a single wait of the transport later.
pub fn check_with(
    source: &ReleaseSource,
    transport: &dyn Transport,
    current: &Version,
    options: &CheckOptions,
    clock: &dyn Clock,
    stop: &CancelSignal,
) -> Result<Report, UpdateError> {
    let wanted = Wanted::within(options.whole_time, clock, stop);
    let body = fetch(source, transport, &wanted);
    wanted.still()?;
    judge(&body?, source, current, options)
}

/// Whether an answer is still wanted: not stopped, and before its deadline.
pub(crate) struct Wanted<'a> {
    clock: &'a dyn Clock,
    deadline: Option<Instant>,
    stop: &'a CancelSignal,
}

impl<'a> Wanted<'a> {
    /// Wanted for `whole` from now on, unless `stop` ends it before.
    pub(crate) fn within(whole: Duration, clock: &'a dyn Clock, stop: &'a CancelSignal) -> Self {
        Self {
            clock,
            // A bound too large to add to the clock is no bound beyond the waits of the
            // transport.
            deadline: clock.now().checked_add(whole),
            stop,
        }
    }

    /// Fails once it is not wanted any more.
    pub(crate) fn still(&self) -> Result<(), UpdateError> {
        if self.stop.is_cancelled() {
            Err(UpdateError::Cancelled)
        } else if self
            .deadline
            .is_some_and(|deadline| self.clock.now() >= deadline)
        {
            Err(UpdateError::TimedOut)
        } else {
            Ok(())
        }
    }

    /// Reads the next bytes of `body` to `block` if they are still wanted; 0 at its end.
    pub(crate) fn read(&self, body: &mut dyn Read, block: &mut [u8]) -> Result<usize, UpdateError> {
        loop {
            self.still()?;
            match body.read(block) {
                Ok(count) => return Ok(count),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::TimedOut => {
                    return Err(UpdateError::TimedOut);
                }
                Err(error) => {
                    return Err(UpdateError::BrokenOff {
                        detail: detail(&error.to_string()),
                    });
                }
            }
        }
    }
}

/// The body of the answer to the question, if it is a list of releases of status 200.
fn fetch(
    source: &ReleaseSource,
    transport: &dyn Transport,
    wanted: &Wanted<'_>,
) -> Result<Vec<u8>, UpdateError> {
    let same_host = |host: &str| host == source.host();
    let response = found(source.request_url(), &same_host, transport, wanted)?;
    read_whole(response, MAX_BODY_BYTES, wanted)
}

/// The answer of status 200 to a request for `url`, which may be sent on to the hosts
/// `allowed` says yes to.
pub(crate) fn found(
    url: HttpsUrl,
    allowed: &dyn Fn(&str) -> bool,
    transport: &dyn Transport,
    wanted: &Wanted<'_>,
) -> Result<HttpResponse, UpdateError> {
    let response = ask_following(url, allowed, transport, wanted)?;
    let status = response.status;
    match status {
        200 => Ok(response),
        403 | 429 => Err(UpdateError::Busy { status }),
        404 | 410 => Err(UpdateError::NotFound { status }),
        500..=599 => Err(UpdateError::ServerTrouble { status }),
        _ => Err(UpdateError::UnexpectedStatus { status }),
    }
}

/// The whole body of `response`, which may have `limit` bytes, while it is `wanted`.
pub(crate) fn read_whole(
    response: HttpResponse,
    limit: u64,
    wanted: &Wanted<'_>,
) -> Result<Vec<u8>, UpdateError> {
    let too_large = || UpdateError::TooLarge {
        limit_kib: limit / 1024,
    };
    if response.content_length.is_some_and(|length| length > limit) {
        return Err(too_large());
    }
    // One byte more than is accepted, so that a longer answer is recognised as such.
    let mut limited = response.body.take(limit + 1);
    let mut body = Vec::new();
    let mut block = [0_u8; 16 * 1024];
    loop {
        match wanted.read(&mut limited, &mut block)? {
            0 => break,
            count => body.extend_from_slice(&block[..count]),
        }
    }
    if body.len() as u64 > limit {
        return Err(too_large());
    }
    Ok(body)
}

/// Sends a request for `url` and follows redirects over HTTPS to the hosts `allowed` says yes
/// to, at most [`MAX_REDIRECTS`] times. Returns the first answer that is not a redirect.
fn ask_following(
    mut url: HttpsUrl,
    allowed: &dyn Fn(&str) -> bool,
    transport: &dyn Transport,
    wanted: &Wanted<'_>,
) -> Result<HttpResponse, UpdateError> {
    let mut hops = 0_usize;
    loop {
        wanted.still()?;
        let response = transport
            .get(&HttpRequest {
                url: url.clone(),
                range_from: None,
            })
            .map_err(|error| classify_transport_error(&error))?;
        if !matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            return Ok(response);
        }
        if hops == MAX_REDIRECTS {
            return Err(UpdateError::TooManyRedirects {
                limit: MAX_REDIRECTS,
            });
        }
        hops += 1;
        let Some(location) = response.location.as_deref().map(str::trim) else {
            return Err(UpdateError::RedirectRefused {
                reason: "a redirect without a new address".to_owned(),
            });
        };
        let plain = location
            .get(..7)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("http://"));
        if plain {
            return Err(UpdateError::RedirectNotHttps);
        }
        let next = url
            .follow(location)
            .map_err(|reason| UpdateError::RedirectRefused {
                reason: detail(&reason),
            })?;
        if !allowed(next.host()) {
            return Err(UpdateError::RedirectElsewhere {
                host: clean_line(next.host(), MAX_DETAIL_CHARS).text,
            });
        }
        url = next;
    }
}

/// The most characters of a technical detail that are kept.
const MAX_DETAIL_CHARS: usize = 200;

/// `text` cleaned and shortened for a message.
fn detail(text: &str) -> String {
    clean_line(text, MAX_DETAIL_CHARS).text
}

/// The codes of the operating system that mean the server could not be reached (refused,
/// network or host unreachable, network down), on Windows, Linux and macOS, and those of
/// Windows for a name that could not be looked up (11001 to 11004): its words for them are in
/// the language of the system.
const UNREACHABLE: [u32; 16] = [
    10061, 10051, 10065, 10050, 11001, 11002, 11003, 11004, 111, 101, 113, 100, 61, 51, 65, 50,
];

/// The codes of the operating system that mean a connection timed out.
const TIMED_OUT: [u32; 3] = [10060, 110, 60];

/// The code of the operating system in `text` ("… (os error 10061)"), if it names one.
fn os_error(text: &str) -> Option<u32> {
    let (_, after) = text.rsplit_once("(os error ")?;
    after.split_once(')')?.0.trim().parse().ok()
}

/// What a failure of the transport means for the person: no answer in time, no
/// connection, a connection that was not secure, or another failure. The words are those
/// of [`easylabs_components::library::HttpsTransport`] and of the TLS of the system;
/// words it does not know make a plain connection failure.
pub fn classify_transport_error(error: &TransportError) -> UpdateError {
    let text = error.detail.to_ascii_lowercase();
    let detail = detail(&error.detail);
    let code = os_error(&text);
    if text.contains("in time")
        || text.contains("timed out")
        || code.is_some_and(|code| TIMED_OUT.contains(&code))
    {
        UpdateError::TimedOut
    } else if text.contains("tls")
        || text.contains("certificate")
        || text.contains("not an https address")
        || text.contains("ssl")
    {
        UpdateError::NotSecure { detail }
    } else if text.contains("host was not found")
        || text.contains("failed to lookup address")
        || text.contains("no connection")
        || text.contains("connection refused")
        || text.contains("connection failed")
        || text.contains("dns")
        || code.is_some_and(|code| UNREACHABLE.contains(&code))
    {
        UpdateError::Offline { detail }
    } else {
        UpdateError::ConnectionFailed { detail }
    }
}
