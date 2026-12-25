//! A secret never shows, in any encoding: not when a server writes it back percent-encoded
//! with lower-case digits, JSON-escaped, as HTML references or in base64; not when a
//! machine prints its own token, split over several messages; and the key file of SSH,
//! the home folder of the person and the names of the machine never show in an error or
//! in the debug output of a line of output. (The text of a line itself is the person's
//! own output, passed on as untrusted text.) The tests encode and decode with their own
//! helpers (`common::encodings`), not with those of the crate.

mod common;

use common::{
    Browser, BrowserMode, TempDir, colab,
    encodings::{shows, variants},
    fake::Fake,
    remote,
    ssh::Lab,
};
use easylabs_remote::{
    Accelerator, Cancel, Flow, Lane, MachineRequest, RemoteCommand, RemoteError, RemoteRuntime,
    Shape,
};
use serde_json::json;

#[test]
fn every_variant_reads_back_as_the_secret() {
    // Made up, and two of them written in two parts: whoever scans this file for keys finds
    // none.
    for secret in [
        concat!("1/", "/0abc/def+ghi=j~k_l.m-N"),
        concat!("ya", "29.a0Af/x+y"),
        "plain-token-123",
    ] {
        for form in variants(secret) {
            assert!(
                shows(&form, secret),
                "{form} does not read back as {secret}"
            );
        }
        assert!(!shows("<hidden>", secret));
    }
}

/// Every text an error can be turned into.
fn texts_of(error: &RemoteError) -> Vec<String> {
    vec![error.to_string(), format!("{error:?}")]
}

fn cpu() -> MachineRequest {
    MachineRequest {
        accelerator: Accelerator::Cpu,
        shape: Shape::Standard,
        image_version: None,
    }
}

#[test]
fn a_server_that_repeats_a_secret_in_any_encoding_gets_none_into_an_error() {
    let fake = Fake::start();
    fake.state().fancy_tokens = true;
    let store = easylabs_remote::MemoryTokenStore::new();
    let mut runtime = colab(&fake, &store);
    let cancel = Cancel::new();
    runtime
        .sign_in(&mut Browser::new(&fake, BrowserMode::Visit), &cancel)
        .expect("sign-in");
    let machine = runtime.acquire(&cpu(), &cancel).expect("machine");
    let dir = TempDir::new("secret-encodings");
    {
        let mut state = fake.state();
        state.echo_secrets = true;
        state.echo_encoded = true;
    }
    let mut errors = Vec::new();
    // The access token, sent to the API.
    errors.push(runtime.offers(&cancel).expect_err("api"));
    // The token of the machine, sent with a piece of a file and when a kernel starts.
    errors.push(
        runtime
            .upload(
                &machine.id,
                &dir.file("a.bin", b"abc"),
                &remote("/content/a.bin"),
                &mut |_| {},
                &cancel,
            )
            .expect_err("upload"),
    );
    errors.push(
        runtime
            .execute(
                &machine.id,
                &RemoteCommand {
                    program: "echo".to_owned(),
                    args: vec!["x".to_owned()],
                    lane: Lane::Main,
                },
                &mut |_| Flow::Continue,
                &cancel,
            )
            .expect_err("kernel"),
    );
    // A runtime without an access token renews it: the refresh token and the client secret.
    let mut fresh = colab(&fake, &store);
    errors.push(fresh.offers(&cancel).expect_err("renewal"));
    // A new sign-in exchanges the code with its verifier.
    let mut other = colab(&fake, &easylabs_remote::MemoryTokenStore::new());
    errors.push(
        other
            .sign_in(&mut Browser::new(&fake, BrowserMode::Visit), &cancel)
            .expect_err("exchange"),
    );
    // Signing out withdraws the refresh token.
    if let Err(error) = fresh.sign_out(&cancel) {
        errors.push(error);
    }
    let secret_fields = [
        "authorization",
        "x-colab-runtime-proxy-token",
        "refresh_token",
        "client_secret",
        "code",
        "code_verifier",
        "token",
    ];
    let secrets: Vec<String> = fake
        .state()
        .echoed
        .iter()
        .filter(|(name, _)| secret_fields.contains(&name.as_str()))
        .map(|(_, value)| value.strip_prefix("Bearer ").unwrap_or(value).to_owned())
        .filter(|value| value.len() >= 4)
        .collect();
    for field in [
        "authorization",
        "x-colab-runtime-proxy-token",
        "refresh_token",
        "code_verifier",
    ] {
        assert!(
            fake.state().echoed.iter().any(|(name, _)| name == field),
            "the fake repeated no {field}"
        );
    }
    assert!(secrets.iter().any(|secret| secret.contains('/')));
    for error in &errors {
        for text in texts_of(error) {
            for secret in &secrets {
                assert!(!shows(&text, secret), "{secret} shows in {text}");
            }
        }
    }
}

#[test]
fn a_machine_that_prints_its_own_token_gets_it_into_no_line() {
    let fake = Fake::start();
    fake.state().fancy_tokens = true;
    let store = easylabs_remote::MemoryTokenStore::new();
    let mut runtime = colab(&fake, &store);
    let cancel = Cancel::new();
    runtime
        .sign_in(&mut Browser::new(&fake, BrowserMode::Visit), &cancel)
        .expect("sign-in");
    let machine = runtime.acquire(&cpu(), &cancel).expect("machine");
    let mut lines = Vec::new();
    runtime
        .execute(
            &machine.id,
            &RemoteCommand {
                program: "show-token".to_owned(),
                args: Vec::new(),
                lane: Lane::Main,
            },
            &mut |line| {
                lines.push(line);
                Flow::Continue
            },
            &cancel,
        )
        .expect("the command runs");
    let token = fake.state().runtimes[machine.id.as_str()]
        .proxy_token
        .clone();
    assert!(lines.len() >= 2 * variants(&token).len(), "{}", lines.len());
    for line in &lines {
        let text = line.text().untrusted();
        assert!(!shows(text, &token), "the token shows in {text}");
        assert!(!shows(&line.text().shown(), &token));
        assert!(!shows(&format!("{line:?}"), &token));
    }
}

/// The forms the key file can take in a message: as given, with `/`, with `\`, with
/// doubled backslashes, and each in upper case.
fn local_forms(path: &str) -> Vec<String> {
    let mut forms = vec![
        path.to_owned(),
        path.replace('\\', "/"),
        path.replace('/', "\\"),
        path.replace('\\', "\\\\"),
    ];
    forms.extend(forms.clone().iter().map(|form| form.to_uppercase()));
    forms
}

fn holds_any(text: &str, forms: &[String]) -> Option<String> {
    let lower = text.to_lowercase();
    forms
        .iter()
        .find(|form| lower.contains(&form.to_lowercase()))
        .cloned()
}

#[test]
fn the_key_file_the_home_folder_and_the_names_never_show_in_an_error_or_a_debug_output() {
    let lab = Lab::new("key-in-output");
    let mut runtime = lab.runtime();
    let cancel = Cancel::new();
    runtime.check_connection(&cancel).expect("connection");
    // From now on the client complains about the key, naming its path several ways.
    lab.set(json!({"noisy_key": true, "noisy_key_upper": true}));
    let mut lines = Vec::new();
    let machine = runtime.machine_id().clone();
    let error = runtime
        .execute(
            &machine,
            &RemoteCommand {
                program: "count".to_owned(),
                args: vec!["3".to_owned()],
                lane: Lane::Main,
            },
            &mut |line| {
                lines.push(line);
                Flow::Continue
            },
            &cancel,
        )
        .expect_err("the connection closes");
    let key = lab.key.to_string_lossy().into_owned();
    let mut forbidden = local_forms(&key);
    for home in ["USERPROFILE", "HOME"] {
        if let Some(home) = std::env::var_os(home) {
            let home = home.to_string_lossy().into_owned();
            if home.len() > 3 {
                forbidden.extend(local_forms(&home));
            }
        }
    }
    forbidden.push("10.0.0.7".to_owned());
    forbidden.push("lab.example".to_owned());
    // The client's words about the key are no output of the person's command. They are kept
    // apart, as untrusted text, where the person reads them.
    assert!(lines.is_empty(), "{lines:?}");
    let said = runtime
        .last_client_message()
        .expect("the client said something");
    assert!(said.untrusted().contains("Identity file"), "{said:?}");
    assert!(
        holds_any(said.untrusted(), &forbidden).is_some(),
        "the words name the key file: {said:?}"
    );
    for text in [
        format!("{said:?}"),
        format!("{runtime:?}"),
        format!("{error:?}"),
        error.to_string(),
    ] {
        assert_eq!(holds_any(&text, &forbidden), None, "{text}");
    }
}

#[test]
fn a_cut_tail_of_what_the_client_said_never_shows_a_piece_of_the_key_file() {
    let lab = Lab::with("key-tail", json!({"noisy_key": true}));
    let mut settings = lab.settings();
    // Far less than what the client says: the kept tail starts inside a path.
    settings.diagnostic_bytes = 60;
    let runtime = easylabs_remote::SshRuntime::new(lab.target(), settings, common::limits())
        .expect("runtime")
        .with_clock(lab.clock.clone());
    let mut runtime = runtime;
    let error = runtime
        .check_connection(&Cancel::new())
        .expect_err("refused");
    let key = lab.key.to_string_lossy().to_lowercase().replace('\\', "/");
    let chars: Vec<char> = key.chars().collect();
    for text in texts_of(&error) {
        let lower = text.to_lowercase().replace("\\\\", "/").replace('\\', "/");
        for window in chars.windows(10) {
            let piece: String = window.iter().collect();
            assert!(
                !lower.contains(&piece),
                "{piece:?} of the key file shows in {text}"
            );
        }
    }
}
