//! The check through the real transport (ureq), over plain HTTP to a server on 127.0.0.1
//! through the one constructor for tests: what leaves the computer, and that every wait
//! ends.
//!
//! The transport of the program speaks only HTTPS and checks certificates against the
//! trust store of the system; a test server with a certificate that store trusts cannot be
//! made here. How a refused certificate is told is checked with the words the transport
//! reports for it (`classify_transport_error`).

mod support;

use easylabs_components::library::{HttpsSettings, HttpsTransport, TransportError};
use easylabs_update::{
    CheckOptions, Finding, MAX_BODY_BYTES, USER_AGENT, UpdateError, Version, check,
    classify_transport_error, https_settings,
};
use std::{net::TcpListener, time::Duration};
use support::{Answer, LoopbackServer, list, release, source};

fn transport(server: &LoopbackServer, settings: HttpsSettings) -> HttpsTransport {
    HttpsTransport::loopback_for_tests(settings, server.port())
}

/// Bounds generous enough that a busy machine never runs into them.
fn calm() -> HttpsSettings {
    HttpsSettings {
        connect_timeout: Duration::from_secs(30),
        answer_timeout: Duration::from_secs(60),
        stall_timeout: Duration::from_secs(60),
        max_body_bytes: MAX_BODY_BYTES + 1,
    }
}

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

#[test]
fn the_request_names_the_program_and_its_version_and_nothing_else() {
    let body = list(&[release("v0.2.0", "Two", "Notes")]);
    let server = LoopbackServer::start(move |_, _| Answer::Full {
        status: 200,
        headers: vec![("Set-Cookie".to_owned(), "session=abc; Path=/".to_owned())],
        body: body.clone(),
    });
    let transport = transport(&server, calm());
    for _ in 0..2 {
        let report = check(
            &source(),
            &transport,
            &version("0.1.0"),
            &CheckOptions::default(),
        )
        .unwrap();
        assert!(matches!(report.finding, Finding::Newer(_)));
    }
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(
            request.line,
            "GET /api.releases.example/repos/easylabs-team/easylabs/releases?per_page=50 HTTP/1.1"
        );
        assert_eq!(request.header("user-agent"), Some(USER_AGENT));
        assert_eq!(
            USER_AGENT,
            concat!("EasyLabs/", env!("CARGO_PKG_VERSION")),
            "the program and its version"
        );
        // Only the headers HTTP needs; no token, no cookie (not even the one the server
        // set), no language, nothing about the person or the computer.
        let names: Vec<&str> = request
            .headers
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        for name in &names {
            assert!(
                ["host", "user-agent", "accept", "accept-encoding"].contains(name),
                "unexpected header {name}: {:?}",
                request.headers
            );
        }
        for (name, value) in &request.headers {
            for private in ["USERNAME", "USER", "COMPUTERNAME", "HOSTNAME", "USERDOMAIN"] {
                if let Ok(secret) = std::env::var(private)
                    && secret.len() >= 3
                {
                    assert!(
                        !value.to_lowercase().contains(&secret.to_lowercase()),
                        "the header {name} names the {private} of this computer"
                    );
                }
            }
        }
    }
}

#[test]
fn a_server_that_never_answers_ends_with_a_time_out() {
    let server = LoopbackServer::start(|_, _| Answer::NeverReplies);
    let settings = HttpsSettings {
        answer_timeout: Duration::from_millis(300),
        stall_timeout: Duration::from_millis(300),
        ..calm()
    };
    let report = check(
        &source(),
        &transport(&server, settings),
        &version("0.1.0"),
        &CheckOptions::default(),
    );
    assert_eq!(report, Err(UpdateError::TimedOut));
}

#[test]
fn no_server_at_all_is_no_connection() {
    // A port that was just free: nothing listens there.
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let transport = HttpsTransport::loopback_for_tests(calm(), port);
    let report = check(
        &source(),
        &transport,
        &version("0.1.0"),
        &CheckOptions::default(),
    );
    assert!(
        matches!(report, Err(UpdateError::Offline { .. })),
        "{report:?}"
    );
}

#[test]
fn an_answer_beyond_the_bound_is_refused_by_the_real_transport_too() {
    let mut body = b"[".to_vec();
    body.extend(std::iter::repeat_n(
        b' ',
        usize::try_from(MAX_BODY_BYTES).unwrap(),
    ));
    body.push(b']');
    let server = LoopbackServer::start(move |_, _| Answer::ok(&body));
    let report = check(
        &source(),
        &transport(&server, https_settings()),
        &version("0.1.0"),
        &CheckOptions::default(),
    );
    assert_eq!(
        report,
        Err(UpdateError::TooLarge {
            limit_kib: MAX_BODY_BYTES / 1024
        })
    );
}

#[test]
fn a_redirect_is_not_followed_by_the_transport_itself() {
    let server = LoopbackServer::start(|_, _| Answer::Full {
        status: 302,
        headers: vec![("Location".to_owned(), "https://evil.example/x".to_owned())],
        body: Vec::new(),
    });
    let report = check(
        &source(),
        &transport(&server, calm()),
        &version("0.1.0"),
        &CheckOptions::default(),
    );
    assert_eq!(
        report,
        Err(UpdateError::RedirectElsewhere {
            host: "evil.example".to_owned()
        })
    );
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn every_wait_of_the_program_has_a_bound() {
    let settings = https_settings();
    for wait in [
        settings.connect_timeout,
        settings.answer_timeout,
        settings.stall_timeout,
    ] {
        assert!(wait > Duration::ZERO && wait <= Duration::from_secs(30));
    }
    assert_eq!(settings.max_body_bytes, MAX_BODY_BYTES + 1);
    let transport = easylabs_update::https_transport();
    let config = transport.config();
    assert!(config.https_only(), "only https");
    assert!(
        !config.tls_config().disable_verification(),
        "certificates are checked"
    );
    assert_eq!(
        config.max_redirects(),
        0,
        "the check follows redirects itself"
    );
}

fn classified(detail: &str) -> UpdateError {
    classify_transport_error(&TransportError {
        detail: detail.to_owned(),
    })
}

#[test]
fn the_words_of_the_transport_become_calm_kinds() {
    // The words `HttpsTransport` reports, and those of ureq and of the TLS of the system.
    assert_eq!(
        classified("no answer in time (Global)"),
        UpdateError::TimedOut
    );
    assert_eq!(classified("no answer in time"), UpdateError::TimedOut);
    assert!(matches!(
        classified("the host was not found"),
        UpdateError::Offline { .. }
    ));
    assert!(matches!(
        classified("no connection to the server"),
        UpdateError::Offline { .. }
    ));
    for refused in [
        "native-tls: The certificate chain was issued by an authority that is not trusted. (os error -2146762487)",
        "native-tls: The target principal name is incorrect. (os error -2146893022)",
        "native-tls: certificate has expired",
        "TLS required, but transport is unsecured",
        "the address is not an https address",
    ] {
        assert!(
            matches!(classified(refused), UpdateError::NotSecure { .. }),
            "{refused}"
        );
    }
    // A name that cannot be looked up is how a computer without a network fails first. The words
    // of the system are in its language, so on Windows only the code tells.
    for offline in [
        "io: No such host is known. (os error 11001)",
        "io: Der angegebene Host ist unbekannt. (os error 11001)",
        "io: This is usually a temporary error during hostname resolution. (os error 11002)",
        "io: A non-recoverable error occurred during a database lookup. (os error 11003)",
        "io: The requested name is valid, but no data of the requested type was found. (os error 11004)",
        "io: failed to lookup address information: Temporary failure in name resolution",
    ] {
        assert!(
            matches!(classified(offline), UpdateError::Offline { .. }),
            "{offline}"
        );
    }
    let other = classified("io: connection reset by peer");
    assert!(matches!(other, UpdateError::ConnectionFailed { .. }));
    // The words are cleaned and bounded before they are shown.
    let UpdateError::ConnectionFailed { detail } =
        classified(&format!("odd\u{202E}words\n{}", "x".repeat(5000)))
    else {
        panic!("not a connection failure");
    };
    assert!(!detail.contains('\u{202E}') && !detail.contains('\n'));
    assert!(detail.chars().count() <= 200);
}
