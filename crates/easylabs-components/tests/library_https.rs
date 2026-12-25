//! The real transport of the library, ureq over HTTP to a server on 127.0.0.1.
//!
//! The transport of a program speaks only HTTPS and checks certificates against the trust
//! store of the system; a test server with a certificate that store trusts cannot be made
//! here. The tests therefore use the one constructor for tests, which changes only the
//! scheme and the address (`http://127.0.0.1:<port>/<host><path>`), and check everything
//! else through the real ureq: the headers that leave, that no redirect is followed by the
//! transport, the bounds, and how the library resumes and checks with it. The settings of
//! TLS are checked by the unit tests of the transport.

mod library_support;
mod loopback_support;

use easylabs_components::{
    CancelSignal, Library, LibraryError, LibraryState, SourceCheck,
    library::{HttpRequest, HttpsSettings, HttpsTransport, HttpsUrl, Transport, USER_AGENT},
};
use library_support::{
    METADATA_URL, REVISION, catalog, content, entry, file_url, open, plenty, scratch_folder,
};
use loopback_support::{Answer, LoopbackServer};
use std::{
    fs,
    io::{ErrorKind, Read},
    sync::Arc,
    time::Duration,
};

const ID: &str = "data.stories";
const FILE: &str = "stories.txt";

/// Bounds generous enough that a busy machine never runs into them.
fn calm() -> HttpsSettings {
    HttpsSettings {
        connect_timeout: Duration::from_secs(30),
        answer_timeout: Duration::from_secs(60),
        stall_timeout: Duration::from_secs(60),
        max_body_bytes: 64 * 1024 * 1024,
    }
}

fn transport(server: &LoopbackServer, settings: HttpsSettings) -> HttpsTransport {
    HttpsTransport::loopback_for_tests(settings, server.port())
}

/// The path the server sees for an address of the library.
fn seen_path(address: &str) -> String {
    let url = HttpsUrl::parse(address).unwrap();
    format!("/{}{}", url.host(), url.path())
}

fn library_with(root: &std::path::Path, bytes: &[u8]) -> Arc<Library> {
    open(root, &catalog(1, vec![entry(ID, &[(FILE, bytes)])]))
}

fn load(library: &Library, transport: &dyn Transport) -> Result<u64, LibraryError> {
    let agreement = library.offer(ID).unwrap().agree();
    library
        .load(
            &agreement,
            transport,
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .map(|loaded| loaded.bytes)
}

fn installed(root: &std::path::Path) -> Vec<u8> {
    fs::read(root.join("installed").join(ID).join("files").join(FILE)).unwrap()
}

#[test]
fn a_file_is_loaded_through_the_real_transport_with_neutral_headers_only() {
    let root = scratch_folder("https-plain");
    let bytes = content(150_000, 3);
    let library = library_with(&root, &bytes);
    let body = bytes.clone();
    let server = LoopbackServer::start(move |_, _| Answer::ok(&body));
    assert_eq!(
        load(&library, &transport(&server, calm())).unwrap(),
        150_000
    );
    assert_eq!(installed(&root), bytes);

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.path, seen_path(&file_url(FILE)));
    assert_eq!(request.header("user-agent"), Some(USER_AGENT));
    assert_eq!(request.header("accept-encoding"), Some("identity"));
    for name in ["range", "cookie", "authorization", "proxy-authorization"] {
        assert_eq!(request.header(name), None, "{name} is not sent");
    }
    // Nothing but what HTTP needs, the user agent and the plain body: no name of the
    // computer, no person, no language.
    let names: Vec<&str> = request
        .headers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    for name in &names {
        assert!(
            ["host", "user-agent", "accept", "accept-encoding"].contains(name),
            "unexpected header {name}: {names:?}"
        );
    }
}

#[test]
fn a_broken_transfer_goes_on_with_a_range_request_that_the_server_really_serves() {
    let root = scratch_folder("https-resume");
    let bytes = content(120_000, 5);
    let library = library_with(&root, &bytes);
    let whole = bytes.clone();
    let server = LoopbackServer::start(move |request, index| match index {
        0 => Answer::BreaksOff {
            status: 200,
            headers: Vec::new(),
            body: whole[..50_000].to_vec(),
            announced: whole.len() as u64,
        },
        _ => {
            let from: usize = request
                .header("range")
                .and_then(|range| range.strip_prefix("bytes="))
                .and_then(|range| range.strip_suffix('-'))
                .and_then(|from| from.parse().ok())
                .expect("the second request asks for the rest");
            Answer::part(&whole, from)
        }
    });
    let transport = transport(&server, calm());
    let error = load(&library, &transport).unwrap_err();
    assert!(error.can_resume(), "{error:?}");
    let LibraryState::NotLoaded { partial_bytes } = library.row(ID).unwrap().state else {
        panic!("not loaded after the break");
    };
    assert!(partial_bytes > 0, "what came stays on the disk");

    assert_eq!(load(&library, &transport).unwrap(), 120_000);
    assert_eq!(installed(&root), bytes);
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1].header("range"),
        Some(format!("bytes={partial_bytes}-").as_str())
    );
}

#[test]
fn a_server_that_ignores_the_range_sends_the_whole_file_and_that_is_taken() {
    let root = scratch_folder("https-no-range");
    let bytes = content(90_000, 7);
    let library = library_with(&root, &bytes);
    let whole = bytes.clone();
    let server = LoopbackServer::start(move |_, index| match index {
        0 => Answer::BreaksOff {
            status: 200,
            headers: Vec::new(),
            body: whole[..30_000].to_vec(),
            announced: whole.len() as u64,
        },
        _ => Answer::ok(&whole),
    });
    let transport = transport(&server, calm());
    load(&library, &transport).unwrap_err();
    assert_eq!(load(&library, &transport).unwrap(), 90_000);
    assert_eq!(installed(&root), bytes);
    let requests = server.requests();
    assert!(
        requests[1].header("range").is_some(),
        "a part was asked for"
    );
}

#[test]
fn a_part_that_is_not_the_one_asked_for_is_refused_and_nothing_is_put_in_place() {
    let root = scratch_folder("https-wrong-part");
    let bytes = content(80_000, 9);
    let library = library_with(&root, &bytes);
    let whole = bytes.clone();
    let server = LoopbackServer::start(move |_, index| match index {
        0 => Answer::BreaksOff {
            status: 200,
            headers: Vec::new(),
            body: whole[..40_000].to_vec(),
            announced: whole.len() as u64,
        },
        // Claims to start at byte 0 although the rest was asked for.
        _ => Answer::Full {
            status: 206,
            headers: vec![(
                "Content-Range".to_owned(),
                format!("bytes 0-{}/{}", whole.len() - 1, whole.len()),
            )],
            body: whole.clone(),
        },
    });
    let transport = transport(&server, calm());
    load(&library, &transport).unwrap_err();
    let error = load(&library, &transport).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-713", "{error:?}");
    assert!(!root.join("installed").join(ID).exists());
}

#[test]
fn the_transport_follows_no_redirect_and_the_library_follows_one_to_an_allowed_host() {
    let root = scratch_folder("https-redirect");
    let bytes = content(10_000, 11);
    let library = library_with(&root, &bytes);
    let body = bytes.clone();
    let server = LoopbackServer::start(move |request, _| {
        if request.path.starts_with("/huggingface.co/") {
            let mut answer = Answer::redirect(302, "https://cas-bridge.hf.co/blob/stories");
            if let Answer::Full { headers, .. } = &mut answer {
                headers.push(("Set-Cookie".to_owned(), "session=abc; Path=/".to_owned()));
            }
            answer
        } else {
            Answer::ok(&body)
        }
    });
    assert_eq!(load(&library, &transport(&server, calm())).unwrap(), 10_000);
    let requests = server.requests();
    assert_eq!(
        requests.len(),
        2,
        "one request per hop, each sent by the library"
    );
    assert_eq!(requests[1].path, "/cas-bridge.hf.co/blob/stories");
    assert_eq!(
        requests[1].header("cookie"),
        None,
        "a cookie the server set is never sent back"
    );
}

#[test]
fn a_redirect_to_a_host_the_entry_does_not_allow_is_not_followed() {
    let root = scratch_folder("https-redirect-refused");
    let bytes = content(1_000, 13);
    let library = library_with(&root, &bytes);
    let server =
        LoopbackServer::start(|_, _| Answer::redirect(307, "https://files.example.org/stories"));
    let error = load(&library, &transport(&server, calm())).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-708", "{error:?}");
    assert_eq!(server.requests().len(), 1, "the other host was never asked");
}

#[test]
fn a_redirect_to_plain_http_is_not_followed() {
    let root = scratch_folder("https-redirect-http");
    let bytes = content(1_000, 15);
    let library = library_with(&root, &bytes);
    let server = LoopbackServer::start(|_, _| {
        Answer::redirect(301, "http://huggingface.co/datasets/example/data/stories")
    });
    let error = load(&library, &transport(&server, calm())).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-707", "{error:?}");
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_redirect_loop_ends_at_the_bound_of_the_library() {
    let root = scratch_folder("https-redirect-loop");
    let bytes = content(1_000, 17);
    let library = library_with(&root, &bytes);
    let address = file_url(FILE);
    let server = LoopbackServer::start(move |_, _| Answer::redirect(302, &address));
    let error = load(&library, &transport(&server, calm())).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-709", "{error:?}");
    // The first request and one for each redirect the bound of the tests allows.
    assert_eq!(server.requests().len(), library.limits().max_redirects + 1);
}

#[test]
fn the_transport_stops_reading_at_its_bound() {
    let body = vec![7_u8; 4_096];
    let server = LoopbackServer::start(move |_, _| Answer::ok(&body));
    let transport = transport(
        &server,
        HttpsSettings {
            max_body_bytes: 1_000,
            ..calm()
        },
    );
    let response = transport
        .get(&HttpRequest {
            url: HttpsUrl::parse(&file_url(FILE)).unwrap(),
            range_from: None,
        })
        .unwrap();
    assert_eq!(response.content_length, Some(4_096));
    let mut read = Vec::new();
    let error = response
        .body
        .take(10_000)
        .read_to_end(&mut read)
        .unwrap_err();
    assert!(read.len() <= 1_000, "{} bytes came through", read.len());
    assert_ne!(error.kind(), ErrorKind::Interrupted);
}

#[test]
fn a_packed_answer_is_refused_because_its_length_is_not_the_length_of_the_file() {
    let server = LoopbackServer::start(|_, _| Answer::Full {
        status: 200,
        headers: vec![("Content-Encoding".to_owned(), "gzip".to_owned())],
        body: vec![1, 2, 3],
    });
    let error = transport(&server, calm())
        .get(&HttpRequest {
            url: HttpsUrl::parse(&file_url(FILE)).unwrap(),
            range_from: None,
        })
        .unwrap_err();
    assert!(error.detail.contains("Content-Encoding"), "{error}");
}

#[test]
fn a_server_that_falls_silent_ends_the_transfer_and_what_came_stays() {
    let root = scratch_folder("https-silent");
    let bytes = content(64_000, 19);
    let library = library_with(&root, &bytes);
    let start = bytes[..20_000].to_vec();
    let server = LoopbackServer::start(move |_, _| Answer::FallsSilent {
        body: start.clone(),
        announced: 64_000,
    });
    // The silence has to be noticed after the first bytes came. How long they take depends
    // on the computer, so a bound that ran out before any byte came is doubled and the load
    // tried again.
    let mut stall_timeout = Duration::from_millis(300);
    let partial_bytes = loop {
        let transport = transport(
            &server,
            HttpsSettings {
                stall_timeout,
                ..calm()
            },
        );
        let error = load(&library, &transport).unwrap_err();
        assert!(error.can_resume(), "{error:?}");
        let LibraryState::NotLoaded { partial_bytes } = library.row(ID).unwrap().state else {
            panic!("not loaded after the silence");
        };
        if partial_bytes > 0 || stall_timeout > Duration::from_secs(10) {
            break partial_bytes;
        }
        stall_timeout *= 2;
    };
    assert!(partial_bytes > 0, "what came stays");
}

#[test]
fn a_server_that_never_answers_ends_the_request() {
    let server = LoopbackServer::start(|_, _| Answer::NeverReplies);
    let error = transport(
        &server,
        HttpsSettings {
            answer_timeout: Duration::from_millis(300),
            ..calm()
        },
    )
    .get(&HttpRequest {
        url: HttpsUrl::parse(&file_url(FILE)).unwrap(),
        range_from: None,
    })
    .unwrap_err();
    assert!(error.detail.contains("in time"), "{error}");
}

#[test]
fn the_source_is_asked_for_its_revision_through_the_real_transport() {
    let root = scratch_folder("https-source");
    let bytes = content(100, 21);
    let library = library_with(&root, &bytes);
    let answer = format!("{{\"sha\":\"{REVISION}\",\"id\":\"example/data\"}}");
    let server = LoopbackServer::start(move |_, _| Answer::ok(answer.as_bytes()));
    let check = library
        .check_source(ID, &transport(&server, calm()))
        .unwrap();
    assert_eq!(check, SourceCheck::Current);
    assert_eq!(server.requests()[0].path, seen_path(METADATA_URL));
}
