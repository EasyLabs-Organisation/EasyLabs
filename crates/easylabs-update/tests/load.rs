//! Loading a release: the signed text first, the package only with it, both from the project
//! alone, and nothing on the disk unless it is the file that was signed.
//!
//! The transports answer from memory; the one test of the real transport talks to a server on
//! 127.0.0.1.

mod support;

use easylabs_components::{CancelSignal, library::HttpsTransport};
use easylabs_ir::VerifiedFile;
use easylabs_update::{
    Clock, InstallError, MAX_PACKAGE_BYTES, MAX_STATEMENT_BYTES, PACKAGE_TIME, Releases, Statement,
    System, SystemClock, UpdateError, Version, package_settings, package_transport,
};
use std::{
    io::{ErrorKind, Read},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};
use support::{
    Answer, LoopbackServer, MemoryTransport, Reply, Scratch, TestSignatures, address, sha256,
    source, statement_of,
};

const VERSION: &str = "0.2.0";
const CURRENT: &str = "0.1.0";

/// The addresses of the two files of [`VERSION`].
const PACKAGE: &str = "https://releases.example/easylabs-team/easylabs/releases/download/v0.2.0/\
                       EasyLabs-0.2.0-windows-x86_64.zip";
const SIGNED: &str = "https://releases.example/easylabs-team/easylabs/releases/download/v0.2.0/\
                      EasyLabs-0.2.0-windows-x86_64.zip.signed";

/// Where GitHub sends a request for a file on to.
const STORE: &str = "https://release-assets.githubusercontent.com/github-production/1?sig=a%2Fb";

/// Bytes that stand for a package; nothing here looks into it.
fn package() -> Vec<u8> {
    (0..200_000_u32)
        .map(|number| (number % 251) as u8)
        .collect()
}

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// The text of the release [`VERSION`] with `package`, signed by us.
fn statement(package: &[u8]) -> Statement {
    Statement::read(&statement_of(VERSION, package), &TestSignatures::OURS).unwrap()
}

/// What asking `transport` for the signed text of [`VERSION`] comes to.
fn ask(transport: &MemoryTransport) -> Result<Statement, InstallError> {
    Releases {
        source: &source(),
        transport,
        clock: &SystemClock,
        stop: &CancelSignal::new(),
    }
    .statement(
        &version(VERSION),
        &version(CURRENT),
        &System::WINDOWS,
        &TestSignatures::OURS,
    )
}

/// What loading `signed` through `transport` to `package.zip` in `scratch` comes to.
fn load(
    transport: &MemoryTransport,
    signed: &Statement,
    scratch: &Scratch,
) -> Result<VerifiedFile, InstallError> {
    Releases {
        source: &source(),
        transport,
        clock: &SystemClock,
        stop: &CancelSignal::new(),
    }
    .package(
        signed,
        &System::WINDOWS,
        &scratch.path("package.zip"),
        &mut |_, _| {},
    )
}

fn asked(transport: &MemoryTransport) -> Vec<String> {
    transport.requests().iter().map(address).collect()
}

// --- What is asked for ---------------------------------------------------------------------

#[test]
fn both_files_are_asked_for_at_the_addresses_of_the_project() {
    let whole = package();
    let signed = statement_of(VERSION, &whole);
    let transport = {
        let whole = whole.clone();
        MemoryTransport::new(move |request, _| match address(request).as_str() {
            PACKAGE => Reply::Redirect(302, STORE.to_owned()),
            STORE => Reply::ok(whole.clone()),
            SIGNED => Reply::ok(signed.clone()),
            _ => Reply::Status(404, Vec::new()),
        })
    };
    let statement = ask(&transport).unwrap();
    assert_eq!(statement.version, version(VERSION));
    assert_eq!(statement.changes, "What changed.");
    assert_eq!(asked(&transport), [SIGNED], "the package is not loaded yet");

    let scratch = Scratch::new("load");
    let mut file = load(&transport, &statement, &scratch).unwrap();
    assert_eq!(asked(&transport), [SIGNED, PACKAGE, STORE]);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    assert!(bytes == whole, "the file is not the package");
    assert_eq!(file.sha256(), sha256(&whole));
    // Always from the first byte on, also after a load that was stopped.
    let requests = transport.requests();
    assert!(requests.iter().all(|request| request.range_from.is_none()));
}

#[test]
fn a_file_comes_only_from_the_hosts_of_the_project() {
    let whole = package();
    let signed = statement(&whole);
    for elsewhere in [
        "https://evil.example/x",
        "https://githubusercontent.com/x",
        "https://evilgithubusercontent.com/x",
        "https://release-assets.githubusercontent.com.evil.example/x",
        "https://api.releases.example/x",
        "https://xreleases.example/x",
    ] {
        let transport =
            MemoryTransport::new(move |_, _| Reply::Redirect(302, elsewhere.to_owned()));
        let scratch = Scratch::new("elsewhere");
        for error in [
            ask(&transport).unwrap_err(),
            load(&transport, &signed, &scratch).unwrap_err(),
        ] {
            assert!(
                matches!(
                    error,
                    InstallError::Net(UpdateError::RedirectElsewhere { .. })
                ),
                "{elsewhere}: {error}"
            );
        }
        assert_eq!(asked(&transport), [SIGNED, PACKAGE], "it was followed");
        assert!(scratch.files("").is_empty());
    }
    // Not even to a host of the project without encryption.
    let transport =
        MemoryTransport::new(|_, _| Reply::Redirect(302, "http://releases.example/x".to_owned()));
    let scratch = Scratch::new("plain");
    assert_eq!(
        load(&transport, &signed, &scratch).unwrap_err(),
        UpdateError::RedirectNotHttps.into()
    );
}

// --- The signed text -----------------------------------------------------------------------

/// Without a valid signature there is no [`Statement`], and without one no package can be
/// asked for: one request goes out, the one for the signed text.
#[test]
fn a_release_without_our_signature_is_not_ours() {
    let whole = package();
    let ours = statement_of(VERSION, &whole);
    let text = ours[ours.iter().position(|byte| *byte == b'\n').unwrap() + 1..].to_vec();
    let mut changed = ours.clone();
    *changed.last_mut().unwrap() ^= 1;
    let mut too_long = ours.clone();
    too_long.resize(MAX_STATEMENT_BYTES + 1, b'x');
    for (what, reply) in [
        ("none", Reply::Status(404, b"Not Found".to_vec())),
        ("one that is gone", Reply::Status(410, Vec::new())),
        (
            "somebody else's",
            Reply::ok(TestSignatures::THEIRS.sign_bytes(&text)),
        ),
        ("one without its first line", Reply::ok(text.clone())),
        ("one that was changed", Reply::ok(changed)),
        ("a page", Reply::ok("<!DOCTYPE html><title>Sign in</title>")),
        ("nothing", Reply::ok("")),
        ("one that is too long", Reply::ok(too_long)),
        (
            "one that says it is too long",
            Reply::Announced(200, ours.clone(), u64::MAX),
        ),
    ] {
        let reply = std::sync::Mutex::new(Some(reply));
        let transport = MemoryTransport::new(move |_, _| reply.lock().unwrap().take().unwrap());
        assert_eq!(
            ask(&transport).unwrap_err(),
            InstallError::NotOurs,
            "{what}"
        );
        assert_eq!(asked(&transport), [SIGNED], "{what}");
    }
}

/// A text of ours counts only as the release it was asked as: never an older one, never one
/// for another system.
#[test]
fn a_release_of_ours_that_is_not_the_one_asked_for_is_not_offered() {
    let whole = package();
    let text = |version: &str, system: &str| {
        TestSignatures::OURS.sign(&format!(
            "EasyLabs update 1\nversion {version}\nsystem {system}\nbytes {}\nsha256 {}\n\n",
            whole.len(),
            sha256(&whole)
        ))
    };
    for signed in [
        text("0.1.0", "windows-x86_64"),
        text("0.0.9", "windows-x86_64"),
        text("0.3.0", "windows-x86_64"),
        text(VERSION, "linux-x86_64"),
    ] {
        let transport = MemoryTransport::always(signed);
        assert_eq!(ask(&transport).unwrap_err(), InstallError::OtherRelease);
    }
    let later = TestSignatures::OURS.sign("EasyLabs update 2\nversion 0.2.0\n");
    let transport = MemoryTransport::always(later);
    assert_eq!(ask(&transport).unwrap_err(), InstallError::NewerForm);
}

/// A server in trouble says nothing about whose release it is.
#[test]
fn the_network_fails_with_its_own_errors() {
    for (reply, code) in [
        (Reply::Status(503, Vec::new()), "EL-UPDATE-032"),
        (Reply::Status(429, Vec::new()), "EL-UPDATE-030"),
        (Reply::Status(204, Vec::new()), "EL-UPDATE-033"),
        (
            Reply::Fails("the host was not found".to_owned()),
            "EL-UPDATE-011",
        ),
        (
            Reply::Breaks(b"signature ".to_vec(), ErrorKind::ConnectionReset),
            "EL-UPDATE-043",
        ),
        (
            Reply::Breaks(b"signature ".to_vec(), ErrorKind::TimedOut),
            "EL-UPDATE-010",
        ),
    ] {
        let reply = std::sync::Mutex::new(Some(reply));
        let transport = MemoryTransport::new(move |_, _| reply.lock().unwrap().take().unwrap());
        assert_eq!(ask(&transport).unwrap_err().code(), code);
    }
}

// --- The package ---------------------------------------------------------------------------

#[test]
fn what_arrives_is_the_signed_file_or_nothing_is_kept() {
    let whole = package();
    let signed = statement(&whole);
    let mut one_bit = whole.clone();
    one_bit[100_000] ^= 1;
    let mut longer = whole.clone();
    longer.push(0);
    let length = whole.len() as u64;
    for (what, reply) in [
        ("one bit differs", Reply::ok(one_bit.clone())),
        ("it is cut short", Reply::ok(&whole[..whole.len() - 1])),
        ("it is longer", Reply::ok(longer.clone())),
        ("it is empty", Reply::ok("")),
        (
            "it is cut short and does not say so",
            Reply::Announced(200, whole[..1000].to_vec(), length),
        ),
        (
            "it is longer and does not say so",
            Reply::Announced(200, longer, length),
        ),
        (
            "it says another length",
            Reply::Announced(200, whole.clone(), length + 1),
        ),
    ] {
        let reply = std::sync::Mutex::new(Some(reply));
        let transport = MemoryTransport::new(move |_, _| reply.lock().unwrap().take().unwrap());
        let scratch = Scratch::new("other");
        assert_eq!(
            load(&transport, &signed, &scratch).unwrap_err(),
            InstallError::OtherFile,
            "{what}"
        );
        assert!(scratch.files("").is_empty(), "{what}: something was kept");
    }
}

#[test]
fn a_load_that_breaks_off_leaves_nothing_and_the_next_one_begins_anew() {
    let whole = package();
    let signed = statement(&whole);
    let scratch = Scratch::new("broken");
    let half = whole[..whole.len() / 2].to_vec();
    let transport = MemoryTransport::new(move |_, index| match index {
        0 => Reply::Breaks(half.clone(), ErrorKind::ConnectionReset),
        1 => Reply::Breaks(half.clone(), ErrorKind::TimedOut),
        2 => Reply::Fails("no connection to the server".to_owned()),
        3 => Reply::Status(404, Vec::new()),
        _ => Reply::ok(whole.clone()),
    });
    for code in [
        "EL-UPDATE-043",
        "EL-UPDATE-010",
        "EL-UPDATE-011",
        "EL-UPDATE-031",
    ] {
        let error = load(&transport, &signed, &scratch).unwrap_err();
        assert_eq!(error.code(), code);
        assert!(scratch.files("").is_empty(), "{code}: something was kept");
    }
    assert!(load(&transport, &signed, &scratch).is_ok());
    let requests = transport.requests();
    assert!(requests.iter().all(|request| request.range_from.is_none()));
    // What an earlier load left there is replaced.
    scratch.write("package.zip", b"an old package");
    assert!(load(&transport, &signed, &scratch).is_ok());
}

#[test]
fn loading_tells_how_far_it_is_and_stops_when_it_is_not_wanted_any_more() {
    let whole = package();
    let signed = statement(&whole);
    let total = whole.len() as u64;
    let transport = MemoryTransport::always(whole);
    let source = source();
    let stop = CancelSignal::new();
    let releases = Releases {
        source: &source,
        transport: &transport,
        clock: &SystemClock,
        stop: &stop,
    };
    let scratch = Scratch::new("progress");
    let place = scratch.path("package.zip");
    let mut told = Vec::new();
    releases
        .package(&signed, &System::WINDOWS, &place, &mut |done, all| {
            told.push((done, all));
        })
        .unwrap();
    assert_eq!(told.first(), Some(&(0, total)));
    assert_eq!(told.last(), Some(&(total, total)));
    assert!(told.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert!(told.len() > 2, "it is told on the way, too");

    let scratch = Scratch::new("stopped");
    let place = scratch.path("package.zip");
    let error = releases
        .package(&signed, &System::WINDOWS, &place, &mut |done, _| {
            if done > 0 {
                stop.cancel();
            }
        })
        .unwrap_err();
    assert_eq!(error, UpdateError::Cancelled.into());
    assert!(scratch.files("").is_empty());
    // Once it is stopped nothing more is asked for.
    let before = transport.requests().len();
    for error in [
        releases
            .package(&signed, &System::WINDOWS, &place, &mut |_, _| {})
            .unwrap_err(),
        releases
            .statement(
                &version(VERSION),
                &version(CURRENT),
                &System::WINDOWS,
                &TestSignatures::OURS,
            )
            .unwrap_err(),
    ] {
        assert_eq!(error, UpdateError::Cancelled.into());
    }
    assert_eq!(transport.requests().len(), before);
}

/// A clock on which half an hour passes each time somebody looks at it.
struct HalfHours {
    start: Instant,
    looks: AtomicU32,
}

impl Clock for HalfHours {
    fn now(&self) -> Instant {
        self.start + Duration::from_secs(1800) * self.looks.fetch_add(1, Ordering::Relaxed)
    }
}

#[test]
fn a_server_that_sends_just_enough_is_stopped_after_the_whole_time() {
    let whole = package();
    let signed = statement(&whole);
    let transport = MemoryTransport::always(whole);
    let clock = HalfHours {
        start: Instant::now(),
        looks: AtomicU32::new(0),
    };
    let scratch = Scratch::new("slow");
    let mut last = 0;
    let error = Releases {
        source: &source(),
        transport: &transport,
        clock: &clock,
        stop: &CancelSignal::new(),
    }
    .package(
        &signed,
        &System::WINDOWS,
        &scratch.path("package.zip"),
        &mut |done, _| last = done,
    )
    .unwrap_err();
    assert_eq!(error, UpdateError::TimedOut.into());
    assert!(last > 0, "it had not begun");
    assert!(scratch.files("").is_empty());
    assert_eq!(PACKAGE_TIME, Duration::from_secs(2 * 60 * 60));
}

#[test]
fn a_package_larger_than_the_bound_is_not_even_asked_for() {
    let text = |bytes: u64| {
        let file = TestSignatures::OURS.sign(&format!(
            "EasyLabs update 1\nversion {VERSION}\nsystem windows-x86_64\nbytes {bytes}\n\
             sha256 {}\n\n",
            sha256(b"x")
        ));
        Statement::read(&file, &TestSignatures::OURS).unwrap()
    };
    let transport = MemoryTransport::always("x");
    let scratch = Scratch::new("large");
    let error = load(&transport, &text(MAX_PACKAGE_BYTES + 1), &scratch).unwrap_err();
    assert!(matches!(error, InstallError::Damaged { .. }), "{error}");
    assert!(asked(&transport).is_empty());
    // One of exactly that size is; it is just not what comes.
    let error = load(&transport, &text(MAX_PACKAGE_BYTES), &scratch).unwrap_err();
    assert_eq!(error, InstallError::OtherFile);
    assert_eq!(asked(&transport), [PACKAGE]);
}

#[test]
fn a_disk_that_takes_nothing_is_told_as_such() {
    let whole = package();
    let signed = statement(&whole);
    let transport = MemoryTransport::always(whole);
    let error = Releases {
        source: &source(),
        transport: &transport,
        clock: &SystemClock,
        stop: &CancelSignal::new(),
    }
    .package(
        &signed,
        &System::WINDOWS,
        &Scratch::new("no-folder").path("missing/package.zip"),
        &mut |_, _| {},
    )
    .unwrap_err();
    assert!(matches!(error, InstallError::Disk { .. }), "{error}");
}

// --- The real transport --------------------------------------------------------------------

#[test]
fn the_real_transport_brings_both_files_and_names_only_the_program() {
    let whole: Vec<u8> = package().repeat(15);
    let signed = statement_of(VERSION, &whole);
    let served = whole.clone();
    let server = LoopbackServer::start(move |request, _| {
        let path = request.line.split(' ').nth(1).unwrap_or_default();
        if path.ends_with(".zip") {
            Answer::Full {
                status: 302,
                headers: vec![("Location".to_owned(), STORE.to_owned())],
                body: Vec::new(),
            }
        } else if path.ends_with(".zip.signed") {
            Answer::ok(&signed)
        } else {
            Answer::ok(&served)
        }
    });
    let transport = HttpsTransport::loopback_for_tests(package_settings(), server.port());
    let source = source();
    let stop = CancelSignal::new();
    let releases = Releases {
        source: &source,
        transport: &transport,
        clock: &SystemClock,
        stop: &stop,
    };
    let statement = releases
        .statement(
            &version(VERSION),
            &version(CURRENT),
            &System::WINDOWS,
            &TestSignatures::OURS,
        )
        .unwrap();
    let scratch = Scratch::new("real");
    let place = scratch.path("package.zip");
    let file = releases
        .package(&statement, &System::WINDOWS, &place, &mut |_, _| {})
        .unwrap();
    assert_eq!(file.size(), whole.len() as u64);
    drop(file);
    assert!(std::fs::read(&place).unwrap() == whole);

    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    for request in &requests {
        assert_eq!(
            request.header("user-agent"),
            Some(easylabs_update::USER_AGENT)
        );
        for (name, _) in &request.headers {
            assert!(
                ["host", "user-agent", "accept", "accept-encoding"].contains(&name.as_str()),
                "unexpected header {name}"
            );
        }
    }
}

#[test]
fn every_wait_for_a_package_has_a_bound() {
    let settings = package_settings();
    for wait in [
        settings.connect_timeout,
        settings.answer_timeout,
        settings.stall_timeout,
    ] {
        assert!(wait > Duration::ZERO && wait <= Duration::from_secs(30));
    }
    assert_eq!(settings.max_body_bytes, MAX_PACKAGE_BYTES + 1);
    let transport = package_transport();
    let config = transport.config();
    assert!(config.https_only(), "only https");
    assert!(
        !config.tls_config().disable_verification(),
        "certificates are checked"
    );
    assert_eq!(config.max_redirects(), 0, "redirects are looked at first");
}
