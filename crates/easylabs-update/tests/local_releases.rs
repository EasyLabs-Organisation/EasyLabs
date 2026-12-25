//! The server that plays the pages of a release on this computer answers as those pages do:
//! `tools/package/try-update.sh` walks through an update with it.

mod support;

/// The server itself. What it does as a program of its own is not used here.
#[path = "../examples/local_releases.rs"]
#[allow(dead_code)]
mod local_releases;

use easylabs_components::{
    CancelSignal,
    library::{HttpRequest, HttpsTransport, HttpsUrl, Transport as _},
};
use easylabs_update::{CheckOptions, Finding, SystemClock, Version, check_with, https_settings};
use std::{io::Read as _, net::TcpListener, path::PathBuf};
use support::{Scratch, source};

/// A server with the files of `folder`; it runs until the test program ends.
fn serving(folder: PathBuf) -> HttpsTransport {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || local_releases::serve(&listener, &folder));
    HttpsTransport::loopback_for_tests(https_settings(), port)
}

/// The status, where it is sent on to, and the body of what lies at `address`.
fn ask(transport: &HttpsTransport, address: &str) -> (u16, Option<String>, Vec<u8>) {
    let request = HttpRequest {
        url: HttpsUrl::parse(address).unwrap(),
        range_from: None,
    };
    let mut answer = transport.get(&request).unwrap();
    let mut body = Vec::new();
    answer.body.read_to_end(&mut body).unwrap();
    assert_eq!(answer.content_length, Some(body.len() as u64), "{address}");
    (answer.status, answer.location, body)
}

#[test]
fn the_list_of_this_computer_names_the_newer_version() {
    let folder = Scratch::new("local-list");
    let list = r#"[{"tag_name": "v0.2.0", "name": "EasyLabs 0.2.0", "draft": false,
        "prerelease": false, "published_at": "2026-01-01T00:00:00Z", "body": "Text"}]"#;
    folder.write("releases.json", list.as_bytes());
    let transport = serving(folder.folder().to_owned());
    let report = check_with(
        &source(),
        &transport,
        &Version::parse("0.1.0").unwrap(),
        &CheckOptions::default(),
        &SystemClock,
        &CancelSignal::new(),
    )
    .unwrap();
    let Finding::Newer(release) = report.finding else {
        panic!("{report:?}");
    };
    assert_eq!(release.version.to_string(), "0.2.0");
}

#[test]
fn a_file_is_sent_on_as_from_the_page_of_a_release_and_comes_whole() {
    let folder = Scratch::new("local-file");
    let package: Vec<u8> = (0..200_000_u32).flat_map(u32::to_le_bytes).collect();
    let name = "EasyLabs-0.2.0-linux-x86_64.tar.gz";
    folder.write(name, &package);
    let transport = serving(folder.folder().to_owned());
    let page = "https://releases.example/easylabs-team/easylabs/releases/download/v0.2.0";
    let (status, sent_on, body) = ask(&transport, &format!("{page}/{name}"));
    let sent_on = sent_on.unwrap();
    assert_eq!((status, body.len()), (302, 0));
    assert_eq!(
        sent_on,
        format!("https://files.githubusercontent.com/{name}")
    );
    let (status, onward, body) = ask(&transport, &sent_on);
    assert_eq!((status, onward), (200, None));
    assert!(body == package, "{} bytes came", body.len());
}

#[test]
fn what_is_not_in_the_folder_is_not_there() {
    let folder = Scratch::new("local-nothing");
    folder.write("release/releases.json", b"[]");
    folder.write("secret.txt", b"not for everybody");
    let transport = serving(folder.path("release"));
    for address in [
        "https://releases.example/a/b/releases/download/v1/other.zip",
        "https://files.githubusercontent.com/other.zip",
        "https://files.githubusercontent.com/%2e%2e/secret.txt",
        "https://files.githubusercontent.com/..%5Csecret.txt",
        "https://another.example/releases.json",
    ] {
        let (status, sent_on, body) = ask(&transport, address);
        assert_eq!((status, sent_on, body.len()), (404, None, 0), "{address}");
    }
}
