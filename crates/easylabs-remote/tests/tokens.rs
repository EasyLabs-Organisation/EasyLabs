//! Tokens that run out: the access token of the account and the token of a machine.

mod common;

use common::{TempDir, fake::Fake, remote, signed_in};
use easylabs_remote::{
    Accelerator, Cancel, MachineRequest, MachineStatus, RemoteError, RemoteRuntime, Shape,
};
use std::time::Duration;

fn cpu() -> MachineRequest {
    MachineRequest {
        accelerator: Accelerator::Cpu,
        shape: Shape::Standard,
        image_version: None,
    }
}

#[test]
fn an_access_token_the_api_refuses_is_renewed_once_and_the_call_repeated() {
    let fake = Fake::start();
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    runtime.offers(&cancel).expect("offers");
    let before = fake.state().refreshes;
    fake.state().access_tokens.clear();
    assert_eq!(runtime.offers(&cancel).expect("offers again").len(), 4);
    assert_eq!(fake.state().refreshes, before + 1);
}

#[test]
fn an_access_token_close_to_its_end_is_renewed_before_it_is_used() {
    let fake = Fake::start();
    // Tokens live 30 s, the runtime renews 60 s ahead: every call renews first.
    fake.state().access_ttl = Duration::from_secs(30);
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    runtime.offers(&cancel).expect("offers");
    runtime.offers(&cancel).expect("offers again");
    assert!(fake.state().refreshes >= 2, "{}", fake.state().refreshes);
    assert!(
        !fake
            .state()
            .log
            .iter()
            .any(|line| line.starts_with("refused 401")),
        "no call should have been refused"
    );
}

#[test]
fn a_refused_refresh_token_means_signing_in_again_and_is_forgotten() {
    let fake = Fake::start();
    let (mut runtime, store) = signed_in(&fake);
    let cancel = Cancel::new();
    {
        let mut state = fake.state();
        state.refresh_tokens.clear();
        state.access_tokens.clear();
    }
    let error = runtime.offers(&cancel).expect_err("the grant is gone");
    assert_eq!(error, RemoteError::SignInExpired);
    assert_eq!(error.code(), "EL-REMOTE-004");
    assert!(store.is_empty());
    assert!(!runtime.account(&cancel).expect("account").signed_in);
}

#[test]
fn a_machine_token_close_to_its_end_is_renewed_before_it_is_used() {
    let fake = Fake::start();
    fake.state().proxy_ttl_s = 30;
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    let machine = runtime.acquire(&cpu(), &cancel).expect("machine");
    let dir = TempDir::new("proxy-early");
    let file = dir.file("a.bin", b"hello");
    runtime
        .upload(
            &machine.id,
            &file,
            &remote("/content/a.bin"),
            &mut |_| {},
            &cancel,
        )
        .expect("upload");
    assert!(fake.state().runtime_gets >= 1);
}

#[test]
fn a_machine_token_the_runtime_refuses_is_renewed_and_the_request_repeated() {
    let fake = Fake::start();
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    let machine = runtime.acquire(&cpu(), &cancel).expect("machine");
    fake.state().invalidate_proxy_after = Some(0);
    let dir = TempDir::new("proxy-late");
    let file = dir.file("a.bin", b"hello");
    runtime
        .upload(
            &machine.id,
            &file,
            &remote("/content/a.bin"),
            &mut |_| {},
            &cancel,
        )
        .expect("upload after renewal");
    assert_eq!(fake.state().runtime_gets, 1);
    let id = fake.runtime_ids()[0].clone();
    assert_eq!(fake.state().runtimes[&id].files["content/a.bin"], b"hello");
}

#[test]
fn a_machine_that_is_gone_is_reported_as_gone() {
    let fake = Fake::start();
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    let machine = runtime.acquire(&cpu(), &cancel).expect("machine");
    fake.state().runtimes.clear();
    let dir = TempDir::new("gone");
    let file = dir.file("a.bin", b"hello");
    let error = runtime
        .upload(
            &machine.id,
            &file,
            &remote("/content/a.bin"),
            &mut |_| {},
            &cancel,
        )
        .expect_err("gone");
    assert!(matches!(error, RemoteError::MachineGone), "{error:?}");
    assert_eq!(
        runtime.status(&machine.id, &cancel).expect("status"),
        MachineStatus::Gone
    );
}
