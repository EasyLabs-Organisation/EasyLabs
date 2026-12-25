//! Tokens never show: not in debug output, not in errors, not in the token store's output.

mod common;

use common::{TempDir, fake::Fake, remote, signed_in};
use easylabs_remote::{
    Accelerator, Cancel, MachineRequest, MemoryTokenStore, RemoteRuntime, Secret, Shape, TokenStore,
};

#[test]
fn a_secret_hides_its_value() {
    // Made up, and written in two parts: whoever scans this file for keys finds none.
    let value = concat!("ya", "29.placeholder-value");
    let secret = Secret::new(value);
    let shown = format!("{secret:?}");
    assert!(!shown.contains("placeholder-value"), "{shown}");
    assert_eq!(secret.expose(), value);
    let copy = secret.clone();
    assert_eq!(copy.expose(), secret.expose());
}

#[test]
fn the_memory_store_keeps_loads_and_deletes() {
    let mut store = MemoryTokenStore::new();
    assert!(store.load("key").expect("load").is_none());
    store.save("key", &Secret::new("value-one")).expect("save");
    assert_eq!(
        store
            .load("key")
            .expect("load")
            .map(|s| s.expose().to_owned()),
        Some("value-one".into())
    );
    let shown = format!("{store:?}");
    assert!(!shown.contains("value-one"), "{shown}");
    store.delete("key").expect("delete");
    store.delete("key").expect("deleting twice is fine");
    assert!(store.is_empty());
}

#[test]
fn no_token_appears_in_errors_or_debug_output() {
    let fake = Fake::start();
    let (mut runtime, store) = signed_in(&fake);
    let cancel = Cancel::new();
    let mut shown = Vec::new();
    let machine = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &cancel,
        )
        .expect("machine");
    shown.push(format!("{machine:?}"));
    shown.push(format!("{runtime:?}"));
    shown.push(format!("{store:?}"));
    let dir = TempDir::new("secrets");
    // A refused proxy token, a missing file, a gone machine, a dead grant.
    fake.state().invalidate_proxy_after = Some(0);
    let missing = runtime
        .download(
            &machine.id,
            &remote("/content/none.bin"),
            &dir.path().join("x"),
            None,
            &mut |_| {},
            &cancel,
        )
        .expect_err("missing");
    shown.push(format!("{missing} {missing:?}"));
    fake.state().runtimes.clear();
    let gone = runtime
        .upload(
            &machine.id,
            &dir.file("a", b"a"),
            &remote("/content/a"),
            &mut |_| {},
            &cancel,
        )
        .expect_err("gone");
    shown.push(format!("{gone} {gone:?}"));
    {
        let mut state = fake.state();
        state.refresh_tokens.clear();
        state.access_tokens.clear();
    }
    let expired = runtime.offers(&cancel).expect_err("expired");
    shown.push(format!("{expired} {expired:?}"));
    shown.push(format!("{runtime:?}"));

    let state = fake.state();
    let mut secrets: Vec<String> = state.access_tokens.keys().cloned().collect();
    secrets.extend(state.revoked.iter().cloned());
    secrets.push(common::fake::CLIENT_SECRET.to_owned());
    // Every access and refresh token the fake ever issued has one of these forms; the
    // tokens of machines all contain "proxy-".
    for counter in 1..=state.counter {
        secrets.push(format!("access-{counter}"));
        secrets.push(format!("refresh-{counter}"));
    }
    for text in &shown {
        for secret in &secrets {
            assert!(!text.contains(secret.as_str()), "{secret} shows in {text}");
        }
        assert!(!text.contains("proxy-"), "a machine token shows in {text}");
    }
}

#[cfg(windows)]
#[test]
#[ignore = "writes to and deletes from the Windows Credential Manager of the person running it"]
fn the_windows_credential_manager_keeps_loads_and_deletes() {
    use easylabs_remote::WindowsCredentialStore;
    let service = format!("EasyLabs test {}", std::process::id());
    let mut store = WindowsCredentialStore::new(&service).expect("store");
    let key = "placeholder-client.apps.example.invalid";
    let _ = store.delete(key);
    assert!(store.load(key).expect("load").is_none());
    store
        .save(key, &Secret::new("placeholder-grant"))
        .expect("save");
    assert_eq!(
        store
            .load(key)
            .expect("load")
            .map(|s| s.expose().to_owned()),
        Some("placeholder-grant".to_owned())
    );
    assert!(!format!("{store:?}").contains("placeholder-grant"));
    store.delete(key).expect("delete");
    assert!(store.load(key).expect("load").is_none());
    store.delete(key).expect("deleting twice is fine");
}

/// The names of the header, form and query fields that carry a secret.
const SECRET_FIELDS: &[&str] = &[
    "authorization",
    "x-colab-runtime-proxy-token",
    "token",
    "refresh_token",
    "code",
    "code_verifier",
    "client_secret",
];

#[test]
fn a_server_that_repeats_every_token_gets_none_into_an_error() {
    use common::{Browser, BrowserMode, colab};
    use easylabs_remote::{Flow, Lane, RemoteCommand};
    let fake = Fake::start();
    let (mut runtime, store) = signed_in(&fake);
    let cancel = Cancel::new();
    let machine = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &cancel,
        )
        .expect("machine");
    let dir = TempDir::new("echo");
    fake.state().echo_secrets = true;
    let mut errors = Vec::new();
    let mut keep = |result: Result<(), easylabs_remote::RemoteError>| {
        if let Err(error) = result {
            errors.push(format!("{error} | {error:?}"));
        }
    };
    keep(runtime.account(&cancel).map(|_| ()));
    keep(runtime.offers(&cancel).map(|_| ()));
    keep(runtime.machines(&cancel).map(|_| ()));
    keep(runtime.status(&machine.id, &cancel).map(|_| ()));
    keep(
        runtime
            .upload(
                &machine.id,
                &dir.file("a", b"a"),
                &remote("/content/a"),
                &mut |_| {},
                &cancel,
            )
            .map(|_| ()),
    );
    keep(
        runtime
            .download(
                &machine.id,
                &remote("/content/a"),
                &dir.path().join("b"),
                None,
                &mut |_| {},
                &cancel,
            )
            .map(|_| ()),
    );
    keep(
        runtime
            .checksum(&machine.id, &remote("/content/a"), &cancel)
            .map(|_| ()),
    );
    let command = RemoteCommand {
        program: "echo".to_owned(),
        args: vec!["x".to_owned()],
        lane: Lane::Control,
    };
    keep(
        runtime
            .execute(&machine.id, &command, &mut |_| Flow::Continue, &cancel)
            .map(|_| ()),
    );
    keep(runtime.release(&machine.id, &cancel));
    // A second window has no access token yet: it asks for one with the refresh token.
    let mut second = colab(&fake, &store);
    keep(second.offers(&cancel).map(|_| ()));
    // Signing out withdraws the refresh token.
    keep(runtime.sign_out(&cancel));
    // A new sign-in exchanges a code with the verifier and the client secret.
    let mut fresh = colab(&fake, &easylabs_remote::MemoryTokenStore::new());
    let mut browser = Browser::new(&fake, BrowserMode::Visit);
    keep(fresh.sign_in(&mut browser, &cancel).map(|_| ()));
    errors.push(format!("{runtime:?} {second:?} {fresh:?} {store:?}"));

    let state = fake.state();
    let secrets: Vec<String> = state
        .echoed
        .iter()
        .filter(|(name, _)| SECRET_FIELDS.contains(&name.as_str()))
        .map(|(_, value)| {
            value
                .strip_prefix("Bearer ")
                .unwrap_or(value.as_str())
                .to_owned()
        })
        .filter(|value| value.len() >= 6)
        .collect();
    for field in [
        "authorization",
        "refresh_token",
        "code_verifier",
        "client_secret",
        "code",
    ] {
        assert!(
            state.echoed.iter().any(|(name, _)| name == field),
            "the server never saw {field}"
        );
    }
    assert!(errors.len() >= 10, "{errors:#?}");
    for text in &errors {
        for secret in &secrets {
            assert!(!text.contains(secret.as_str()), "{secret} shows in {text}");
        }
        assert!(!text.contains(common::fake::CLIENT_SECRET), "{text}");
    }
}

#[test]
fn the_key_file_of_ssh_never_shows() {
    use common::ssh::Lab;
    use easylabs_remote::{Flow, Lane, RemoteCommand, SshRuntime, SshTarget};
    use serde_json::json;
    let lab = Lab::with("key-never-shows", json!({"noisy_key": true}));
    let folder = lab.dir.path().join("KEYFOLDER-sentinel");
    std::fs::create_dir_all(&folder).expect("folder");
    let key = folder.join("id_KEYNAME-sentinel");
    std::fs::write(&key, b"not a key").expect("key");
    lab.set(json!({"noisy_key": true, "key": key}));
    let target = SshTarget {
        key_file: Some(key.clone()),
        ..lab.target()
    };
    let mut runtime = SshRuntime::new(target.clone(), lab.settings(), common::limits())
        .expect("runtime")
        .with_clock(lab.clock.clone());
    let cancel = Cancel::new();
    let machine = runtime.machine_id().clone();
    let mut shown = vec![
        format!("{target:?}"),
        format!("{runtime:?}"),
        format!("{:?}", lab.settings()),
    ];
    let errors = [
        runtime.check_connection(&cancel).map(|_| ()),
        runtime
            .execute(
                &machine,
                &RemoteCommand {
                    program: "count".to_owned(),
                    args: vec!["1".to_owned()],
                    lane: Lane::Control,
                },
                &mut |_| Flow::Continue,
                &cancel,
            )
            .map(|_| ()),
        runtime
            .upload(
                &machine,
                &lab.dir.file("up", b"x"),
                &remote("/home/anna/easylabs/up"),
                &mut |_| {},
                &cancel,
            )
            .map(|_| ()),
        runtime
            .download(
                &machine,
                &remote("/home/anna/easylabs/up"),
                &lab.dir.path().join("down"),
                None,
                &mut |_| {},
                &cancel,
            )
            .map(|_| ()),
        runtime.sample_resources(&cancel).map(|_| ()),
    ];
    for error in errors {
        let error = error.expect_err("the connection closes");
        assert!(error.is_connection_problem(), "{error}");
        shown.push(format!("{error} | {error:?}"));
    }
    for text in &shown {
        for sentinel in ["KEYFOLDER-sentinel", "KEYNAME-sentinel"] {
            assert!(!text.contains(sentinel), "{sentinel} shows in {text}");
        }
    }
    // The words of the client are kept apart from the errors, where the person can still
    // read them.
    let said = runtime
        .last_client_message()
        .expect("the message of the client");
    assert!(
        said.untrusted().contains("Identity file") || said.untrusted().contains("Load key"),
        "the message of the client is still there: {}",
        said.shown()
    );
}
