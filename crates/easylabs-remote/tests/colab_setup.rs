//! Colab works only with a sign-in client of the person's own: no client of anyone else is
//! in the code, and without one the way shows "not set up" and nothing goes to the network.

mod common;

use common::{TempDir, fake::Fake};
use easylabs_remote::{
    Accelerator, Cancel, ColabConfig, ColabRuntime, ColabSetup, MachineId, MachineRequest,
    MemoryTokenStore, OAuthClient, RemoteRuntime, Shape,
};
use std::path::{Path, PathBuf};

/// The start of the secret of a Google client, written in two parts so that this file does
/// not hold it.
const SECRET_PREFIX: &str = concat!("GOCSPX", "-");

/// Whether `text` holds what a real Google client id or secret looks like: digits, a dash
/// and letters before `.apps.googleusercontent.com`, or the prefix of a client secret.
fn real_looking_ids(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let suffix = ".apps.googleusercontent.com";
    let mut rest = text;
    while let Some(at) = rest.find(suffix) {
        let before = &rest[..at];
        let start = before
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .map_or(0, |index| index + 1);
        let id = &before[start..];
        if let Some((number, tail)) = id.split_once('-')
            && number.len() >= 6
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && tail.len() >= 10
        {
            found.push(format!("{id}{suffix}"));
        }
        rest = &rest[at + suffix.len()..];
    }
    if let Some(at) = text.find(SECRET_PREFIX) {
        found.push(text[at..].chars().take(20).collect());
    }
    found
}

/// The largest file that is read: larger ones are build output or data, not code.
const LARGEST_SCANNED_BYTES: u64 = 4 << 20;

/// Every file below `folder` of any kind (also scripts, settings and workflows in folders
/// whose name starts with a dot), except the build output and the history of git.
fn files_below(folder: &Path, into: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if name != "target" && name != ".git" {
                files_below(&path, into);
            }
        } else if kind.is_file()
            && entry
                .metadata()
                .is_ok_and(|meta| meta.len() <= LARGEST_SCANNED_BYTES)
        {
            into.push(path);
        }
    }
}

#[test]
fn no_client_of_anyone_else_is_in_the_code() {
    let made_up = format!(
        "x {}-{}.apps.googleusercontent.com y",
        "123456789012", "abcdefghijklmnop"
    );
    assert_eq!(real_looking_ids(&made_up).len(), 1);
    assert_eq!(real_looking_ids(&format!("{SECRET_PREFIX}abcdef")).len(), 1);
    assert!(real_looking_ids("placeholder-client.apps.googleusercontent.com").is_empty());
    // The whole workspace: every crate, its tests and tools, the documents next to it.
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the workspace folder");
    let mut files = Vec::new();
    files_below(workspace, &mut files);
    assert!(files.len() > 100, "{} files", files.len());
    let mut found = Vec::new();
    for file in &files {
        let Ok(bytes) = std::fs::read(file) else {
            continue;
        };
        // Also a file that is not UTF-8 throughout: the ids are ASCII.
        let text = String::from_utf8_lossy(&bytes);
        for id in real_looking_ids(&text) {
            found.push(format!("{}: {id}", file.display()));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn without_a_client_of_the_person_colab_is_not_set_up() {
    let dir = TempDir::new("colab-setup");
    assert!(matches!(
        ColabSetup::from_client_file(None, 4096),
        ColabSetup::NotSetUp
    ));
    assert!(matches!(
        ColabSetup::from_client_file(Some(&dir.path().join("none.json")), 4096),
        ColabSetup::NotSetUp
    ));
    for bad in [
        &b""[..],
        b"{}",
        br#"{"web":{"client_id":"x"}}"#,
        br#"{"installed":{"client_id":"","auth_uri":"https://a.example","token_uri":"https://b.example"}}"#,
    ] {
        let file = dir.file("client.json", bad);
        let setup = ColabSetup::from_client_file(Some(&file), 4096);
        let ColabSetup::Unusable(error) = &setup else {
            panic!("{setup:?}");
        };
        assert_eq!(error.code(), "EL-REMOTE-001", "{error}");
        assert!(error.to_string().contains("not set up"), "{error}");
        assert!(!setup.is_ready());
    }
    let fake = Fake::start();
    let file = dir.file("client.json", &fake.client_file());
    let setup = ColabSetup::from_client_file(Some(&file), 4096);
    assert!(setup.is_ready(), "{setup:?}");
    assert!(fake.state().log.is_empty(), "{:?}", fake.state().log);
}

#[test]
fn nothing_goes_to_the_network_before_the_person_signs_in() {
    let fake = Fake::start();
    // A client with an empty id is refused before anything is made.
    let mut client = OAuthClient::from_google_json(&fake.client_file()).expect("client");
    client.client_id = String::new();
    let mut config = ColabConfig::google(client).expect("config");
    config.api = easylabs_remote::Endpoint::parse(&fake.base()).expect("api");
    let error = ColabRuntime::new(config, common::limits(), Box::new(MemoryTokenStore::new()))
        .expect_err("no client id");
    assert_eq!(error.code(), "EL-REMOTE-001");
    // A client of the person, but nobody signed in: every question is answered here.
    let mut runtime = common::colab(&fake, &MemoryTokenStore::new());
    let cancel = Cancel::new();
    let status = runtime.account(&cancel).expect("account");
    assert!(!status.signed_in);
    let machine = MachineId::new("runtime-1");
    let request = MachineRequest {
        accelerator: Accelerator::Cpu,
        shape: Shape::Standard,
        image_version: None,
    };
    for error in [
        runtime.offers(&cancel).map(|_| ()).expect_err("offers"),
        runtime.machines(&cancel).map(|_| ()).expect_err("machines"),
        runtime
            .acquire(&request, &cancel)
            .map(|_| ())
            .expect_err("acquire"),
        runtime
            .status(&machine, &cancel)
            .map(|_| ())
            .expect_err("status"),
    ] {
        assert_eq!(error.code(), "EL-REMOTE-002", "{error}");
    }
    runtime.sign_out(&cancel).expect("nothing to sign out");
    assert!(fake.state().log.is_empty(), "{:?}", fake.state().log);
}
