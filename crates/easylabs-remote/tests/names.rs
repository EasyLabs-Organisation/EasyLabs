//! The names of the machine and of the account, the key file and the folders of this
//! computer: in no error, in no debug output, in no record. The errors are closed types
//! (see `closed_errors.rs`), so this is no masking that could miss a spelling: the names
//! never get in. Every way out is tried: the message and the debug output of every kind of
//! error, the debug output of target, runtime and settings, and the record of a partial
//! download. What the client said is kept apart, as untrusted text, for the person who
//! asks for it.

mod common;

use common::ssh::{Lab, WORK_DIR};
use easylabs_remote::{
    Cancel, Flow, Lane, MachineId, RemoteCommand, RemoteError, RemotePath, RemoteRuntime,
};
use serde_json::json;
use std::path::Path;

/// Bits of the names that must not show, in any case.
const NAMES: &[&str] = &["lab.example", "anna", "10.0.0.7", "id test key"];

fn holds_a_name(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    NAMES.iter().copied().find(|name| lower.contains(name))
}

fn errors_of_every_kind() -> Vec<(Lab, RemoteError)> {
    let mut found = Vec::new();
    for scenario in [
        json!({"host_key": "unknown"}),
        json!({"host_key": "changed"}),
        json!({"auth": "rejected"}),
        json!({"auth": "password_only"}),
        json!({"unreachable": true}),
        json!({"readonly_work": true}),
        json!({"noisy_key": true}),
        json!({"noisy_key": true, "noisy_key_upper": true}),
    ] {
        let lab = Lab::with("names", scenario.clone());
        let error = lab
            .runtime()
            .check_connection(&Cancel::new())
            .expect_err("refused");
        found.push((lab, error));
    }
    // A machine that is not this one, and a file that is not there.
    let lab = Lab::new("names-other");
    let mut runtime = lab.runtime();
    let other = MachineId::new("ssh:anna@lab.example:22");
    let error = runtime
        .execute(
            &other,
            &RemoteCommand {
                program: "count".to_owned(),
                args: vec!["1".to_owned()],
                lane: Lane::Control,
            },
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect_err("gone");
    found.push((Lab::new("names-other-2"), error));
    let machine = runtime.machine_id().clone();
    let missing = RemotePath::new(&format!("{WORK_DIR}/none.bin")).expect("path");
    let error = runtime
        .download(
            &machine,
            &missing,
            &lab.dir.path().join("none.bin"),
            None,
            &mut |_| {},
            &Cancel::new(),
        )
        .expect_err("missing");
    found.push((lab, error));
    found
}

#[test]
fn no_error_of_any_kind_names_the_machine_the_account_or_a_file() {
    let errors = errors_of_every_kind();
    let mut codes: Vec<&str> = errors.iter().map(|(_, error)| error.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    assert!(codes.len() >= 7, "every kind is tried: {codes:?}");
    for (lab, error) in &errors {
        let folder = lab.dir.path().to_string_lossy().to_lowercase();
        let name = lab
            .dir
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        for text in [error.to_string(), format!("{error:?}")] {
            assert_eq!(holds_a_name(&text), None, "{text}");
            let lower = text.to_lowercase().replace('\\', "/");
            assert!(!lower.contains(&folder.replace('\\', "/")), "{text}");
            assert!(name.is_empty() || !lower.contains(&name), "{text}");
        }
    }
}

#[test]
fn what_the_client_said_is_kept_apart_from_the_error() {
    for scenario in [json!({"unreachable": true}), json!({"noisy_key": true})] {
        let lab = Lab::with("names-free", scenario.clone());
        let error = lab
            .runtime()
            .check_connection(&Cancel::new())
            .expect_err("refused");
        assert!(
            matches!(error, RemoteError::Network { .. }),
            "{scenario}: {error}"
        );
        assert_eq!(holds_a_name(&error.to_string()), None, "{error}");
    }
    // The words of the client are where the person can still read them.
    let lab = Lab::with("names-said", json!({"unreachable": true}));
    let mut runtime = lab.runtime();
    assert!(runtime.last_client_message().is_none());
    runtime
        .check_connection(&Cancel::new())
        .expect_err("refused");
    let said = runtime
        .last_client_message()
        .expect("the words of the client");
    assert!(
        said.shown().contains("Connection refused"),
        "{}",
        said.shown()
    );
    // Even its debug output is only a length.
    assert_eq!(holds_a_name(&format!("{said:?}")), None);
}

#[test]
fn the_debug_output_of_target_runtime_settings_and_machine_names_nothing() {
    let lab = Lab::new("names-debug");
    let runtime = lab.runtime();
    for text in [
        format!("{:?}", lab.target()),
        format!("{runtime:?}"),
        format!("{:?}", lab.settings()),
        format!("{:?}", runtime.machine_id()),
    ] {
        assert_eq!(holds_a_name(&text), None, "{text}");
        assert!(!text.contains(WORK_DIR), "{text}");
    }
}

fn record_of(to: &Path) -> String {
    let mut name = to.as_os_str().to_owned();
    name.push(".part.id");
    std::fs::read_to_string(name).unwrap_or_default()
}

#[test]
fn the_record_of_a_partial_download_names_neither_machine_nor_account() {
    let lab = Lab::with("names-partial", json!({"slow_get_ms": 20}));
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let source = lab.dir.file("big.bin", &common::pattern(200_000, 7));
    let remote = RemotePath::new(&format!("{WORK_DIR}/big.bin")).expect("path");
    runtime
        .upload(&machine, &source, &remote, &mut |_| {}, &Cancel::new())
        .expect("upload");
    let to = lab.dir.path().join("back.bin");
    let cancel = Cancel::new();
    let trigger = cancel.clone();
    let error = runtime
        .download(
            &machine,
            &remote,
            &to,
            None,
            &mut |transfer| {
                if transfer.done > 0 {
                    trigger.cancel();
                }
            },
            &cancel,
        )
        .expect_err("cancelled");
    assert_eq!(error, RemoteError::Cancelled);
    let record = record_of(&to);
    assert!(!record.is_empty(), "the partial copy keeps its record");
    assert_eq!(holds_a_name(&record), None, "{record}");
    assert!(!record.contains("easylabs"), "not even the path: {record}");
    // The record still binds the copy: the next attempt continues and finishes.
    runtime
        .download(&machine, &remote, &to, None, &mut |_| {}, &Cancel::new())
        .expect("continued");
    assert_eq!(
        std::fs::read(&to).expect("file"),
        common::pattern(200_000, 7)
    );
}
