//! Every address the library asks is `https` on a host the entry allows, without a user,
//! a password or a port, also after every redirect; and no body is read beyond what the
//! catalog lists, whatever the server announces or sends.

mod library_support;

use easylabs_components::library::{HttpsUrl, get_following};
use easylabs_components::{CancelSignal, Library, LibraryError};
use library_support::{
    FakeServer, METADATA_URL, Reply, catalog, content, entry, file_url, files_below, open, plenty,
    scratch_folder,
};
use std::fs;

const ID: &str = "data.stories";

fn load(library: &Library, server: &FakeServer) -> Result<(), LibraryError> {
    let agreement = library.offer(ID).unwrap().agree();
    library
        .load(
            &agreement,
            server,
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .map(|_| ())
}

const ALLOWED: [&str; 2] = ["huggingface.co", "*.hf.co"];

fn allowed() -> Vec<String> {
    ALLOWED.iter().map(|host| (*host).to_owned()).collect()
}

#[test]
fn only_plain_https_addresses_are_read() {
    let refused = [
        "http://huggingface.co/x",
        "HTTP://huggingface.co/x",
        "ftp://huggingface.co/x",
        "file:///C:/Windows/win.ini",
        "javascript:alert(1)",
        "data:text/plain,x",
        "//huggingface.co/x",
        "huggingface.co/x",
        "https:huggingface.co/x",
        "https:/huggingface.co/x",
        " https://huggingface.co/x",
        // A user name or password, also hidden behind other characters.
        "https://user@huggingface.co/x",
        "https://user:secret@huggingface.co/x",
        "https://huggingface.co@evil.example/x",
        "https://huggingface.co\\@evil.example/x",
        "https://huggingface.co%40evil.example/x",
        // A port, usual or not.
        "https://huggingface.co:443/x",
        "https://huggingface.co:8443/x",
        "https://huggingface.co:/x",
        // Hosts that are not plain names.
        "https://[::1]/x",
        "https://127.0.0.1/x",
        "https://hüggingface.co/x",
        "https://huggingface.co./x",
        "https://huggingface..co/x",
        "https://-huggingface.co/x",
        "https://huggingface.co\\evil.example/x",
        "https://hugging face.co/x",
        "https:///x",
        // Paths with what a server or a shell might read otherwise.
        "https://huggingface.co/a b",
        "https://huggingface.co/a\\b",
        "https://huggingface.co/\u{0}",
        "https://huggingface.co/ü",
    ];
    for address in refused {
        assert!(
            HttpsUrl::parse(address).is_err(),
            "{address:?} was taken as {:?}",
            HttpsUrl::parse(address)
        );
    }
    let long = format!("https://huggingface.co/{}", "a".repeat(5_000));
    assert!(HttpsUrl::parse(&long).is_err());

    let taken = [
        ("https://huggingface.co", "https://huggingface.co/"),
        (
            "HTTPS://HuggingFace.CO/A?b=1",
            "https://huggingface.co/A?b=1",
        ),
        (
            "https://huggingface.co/x#@evil.example",
            "https://huggingface.co/x",
        ),
        (
            "https://xn--hggingface-r9a.co/x",
            "https://xn--hggingface-r9a.co/x",
        ),
    ];
    for (address, shown) in taken {
        assert_eq!(HttpsUrl::parse(address).unwrap().to_string(), shown);
    }
}

#[test]
fn a_host_is_allowed_only_as_the_entry_names_it() {
    let server = FakeServer::new();
    for host in [
        // A punycode name is a name of its own, not the name it looks like.
        "xn--hggingface-r9a.co",
        "huggingface.co.evil.example",
        "evilhuggingface.co",
        "hf.co",
        "evilhf.co",
        "hf.co.evil.example",
    ] {
        let url = HttpsUrl::parse(&format!("https://{host}/x")).unwrap();
        let error = get_following(server.as_ref(), &allowed(), url, None, 3).unwrap_err();
        assert_eq!(error.code(), "EL-COMP-707", "{host}");
    }
    assert!(server.requests().is_empty(), "nothing was asked");
    for host in ["huggingface.co", "cdn-lfs.hf.co", "a.b.hf.co"] {
        let url = HttpsUrl::parse(&format!("https://{host}/x")).unwrap();
        let status = get_following(server.as_ref(), &allowed(), url, None, 3)
            .unwrap()
            .status;
        assert_eq!(status, 404, "{host} was asked");
    }
}

#[test]
fn every_redirect_is_held_to_the_same_rules_before_it_is_asked() {
    let start = "https://huggingface.co/start";
    let refused = [
        ("http://cdn.hf.co/x", "EL-COMP-707"),
        ("//evil.example/x", "EL-COMP-707"),
        ("https://user@cdn.hf.co/x", "EL-COMP-707"),
        ("https://cdn.hf.co:8443/x", "EL-COMP-707"),
        ("https://cdn.hf.co:443/x", "EL-COMP-707"),
        ("https://cdn.hf.cö/x", "EL-COMP-707"),
        ("https://127.0.0.1/x", "EL-COMP-707"),
        ("https://[::1]/x", "EL-COMP-707"),
        ("https://cdn.hf.co./x", "EL-COMP-707"),
        ("/\\evil.example/x", "EL-COMP-707"),
        ("\\\\evil.example\\x", "EL-COMP-707"),
        ("relative/path", "EL-COMP-707"),
        ("/path with space", "EL-COMP-707"),
        ("https://evil.example/x", "EL-COMP-708"),
        ("https://xn--hggingface-r9a.co/x", "EL-COMP-708"),
        ("https://huggingface.co.evil.example/x", "EL-COMP-708"),
    ];
    for (location, code) in refused {
        let server = FakeServer::new();
        server.on(start, vec![Reply::Redirect(location.to_owned())]);
        let url = HttpsUrl::parse(start).unwrap();
        let error = get_following(server.as_ref(), &allowed(), url, Some(7), 3).unwrap_err();
        assert_eq!(error.code(), code, "{location}: {error:?}");
        assert_eq!(server.requested_urls(), [start], "{location} was asked");
        // The message names no part of the address beyond what came in.
        assert!(error.to_string().len() < 1_000);
    }
    // Of an address a server sent, a message names the host at most.
    for location in [
        "http://cdn.hf.co/secret-of-the-server?Signature=secret-of-the-server",
        "https://user:secret-of-the-server@cdn.hf.co/x",
        "https://secret of the server/x",
        "secret-of-the-server://cdn.hf.co/x",
        "/secret-of-the-server with space",
        "https://evil.example/secret-of-the-server",
    ] {
        let server = FakeServer::new();
        server.on(start, vec![Reply::Redirect(location.to_owned())]);
        let url = HttpsUrl::parse(start).unwrap();
        let error = get_following(server.as_ref(), &allowed(), url, None, 3).unwrap_err();
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains("secret"), "{location}: {shown}");
    }
    // Also not when the server it leads to does not answer.
    let server = FakeServer::new();
    let signed = "https://cdn.hf.co/x?Signature=secret-of-the-server";
    server.on(start, vec![Reply::Redirect(signed.to_owned())]);
    server.on(signed, vec![Reply::Unreachable("no connection".to_owned())]);
    let url = HttpsUrl::parse(start).unwrap();
    let error = get_following(server.as_ref(), &allowed(), url, None, 3).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-718", "{error:?}");
    let shown = format!("{error} {error:?}");
    assert!(
        shown.contains("cdn.hf.co") && !shown.contains("secret"),
        "{shown}"
    );
    // An allowed one is asked, with the same range, and the host is lowered.
    let server = FakeServer::new();
    server.on(
        start,
        vec![Reply::Redirect("HTTPS://CDN.HF.CO/x".to_owned())],
    );
    let url = HttpsUrl::parse(start).unwrap();
    get_following(server.as_ref(), &allowed(), url, Some(7), 3).unwrap();
    let requests = server.requests();
    assert_eq!(requests[1].url.to_string(), "https://cdn.hf.co/x");
    assert_eq!(requests[1].range_from, Some(7));
}

#[test]
fn a_body_is_never_read_beyond_the_listed_size() {
    let root = scratch_folder("addresses-sizes");
    let bytes = content(20_000, 6);
    let library = open(
        &root,
        &catalog(1, vec![entry(ID, &[("stories.txt", &bytes)])]),
    );
    let server = FakeServer::new();
    let url = file_url("stories.txt");
    let mut shorter = bytes.clone();
    shorter.truncate(12_000);
    let cases: [(Reply, &str); 5] = [
        // Announced as listed, but it never ends: it stops one byte past the size.
        (
            Reply::Endless {
                length: Some(20_000),
            },
            "EL-COMP-714",
        ),
        // Never ending and not announced: refused before a byte is read.
        (Reply::Endless { length: None }, "EL-COMP-712"),
        // Announced longer than listed.
        (
            Reply::Endless {
                length: Some(u64::MAX),
            },
            "EL-COMP-711",
        ),
        // Announced as listed, but ends early.
        (
            Reply::Lying {
                body: shorter,
                length: Some(20_000),
            },
            "EL-COMP-715",
        ),
        // Announced shorter than listed.
        (
            Reply::Lying {
                body: bytes.clone(),
                length: Some(19_999),
            },
            "EL-COMP-711",
        ),
    ];
    for (reply, code) in cases {
        server.on(&url, vec![reply]);
        let error = load(&library, &server).unwrap_err();
        assert_eq!(error.code(), code, "{error:?}");
        assert!(!root.join("installed").join(ID).exists());
        // Nothing stays that is larger than the file.
        let partial = root
            .join("downloads")
            .join(ID)
            .join(library_support::REVISION)
            .join("partial")
            .join("stories.txt");
        assert!(fs::metadata(&partial).map_or(0, |metadata| metadata.len()) <= 20_000);
        let _ = library.delete(ID);
    }
    assert!(files_below(&root.join("installed")).is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_answer_about_the_revision_is_read_only_up_to_its_bound() {
    let root = scratch_folder("addresses-answer");
    let library = open(
        &root,
        &catalog(1, vec![entry(ID, &[("stories.txt", b"abc")])]),
    );
    let server = FakeServer::new();
    for length in [None, Some(u64::MAX)] {
        server.on(METADATA_URL, vec![Reply::Endless { length }]);
        let error = library.check_source(ID, server.as_ref()).unwrap_err();
        assert_eq!(error.code(), "EL-COMP-721", "{error:?}");
    }
    drop(library);
    fs::remove_dir_all(root).unwrap();
}
