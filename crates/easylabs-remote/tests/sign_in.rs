//! Signing in with Google: PKCE, the local receiver on 127.0.0.1, the pasted address,
//! refusals, time limits, signing out.

mod common;

use common::time::ClockMover;
use common::{Browser, BrowserMode, colab, colab_with, fake::Fake, limits};
use easylabs_remote::ManualClock;
use easylabs_remote::{
    AccountStatus, Cancel, MemoryTokenStore, OAuthClient, RemoteError, RemoteRuntime, SignInStep,
    Tier,
};
use std::{sync::Arc, time::Duration};

#[test]
fn signing_in_through_the_local_receiver_keeps_the_grant_and_reads_the_tier() {
    let fake = Fake::start();
    let store = MemoryTokenStore::new();
    let mut runtime = colab(&fake, &store);
    let cancel = Cancel::new();
    assert_eq!(
        runtime.account(&cancel).expect("account"),
        AccountStatus {
            signed_in: false,
            tier: None
        }
    );
    let mut browser = Browser::new(&fake, BrowserMode::Visit);
    let status = runtime.sign_in(&mut browser, &cancel).expect("sign-in");
    assert_eq!(
        status,
        AccountStatus {
            signed_in: true,
            tier: Some(Tier::Free)
        }
    );
    assert!(matches!(browser.steps[0], SignInStep::OpenAddress { .. }));
    assert_eq!(
        &browser.steps[1..],
        &[SignInStep::CodeReceived, SignInStep::Done]
    );
    assert_eq!(store.len(), 1);
    assert_eq!(fake.state().refresh_tokens.len(), 1);
    assert!(
        fake.state().violations.is_empty(),
        "{:?}",
        fake.state().violations
    );

    // A second runtime with the same store is signed in without a browser.
    let mut again = colab(&fake, &store);
    assert!(again.account(&cancel).expect("account").signed_in);
    assert_eq!(again.offers(&cancel).expect("offers").len(), 4);
}

#[test]
fn a_pasted_address_works_when_the_browser_cannot_reach_the_receiver() {
    let fake = Fake::start();
    let store = MemoryTokenStore::new();
    let mut runtime = colab(&fake, &store);
    let mut browser = Browser::new(&fake, BrowserMode::Paste);
    let status = runtime
        .sign_in(&mut browser, &Cancel::new())
        .expect("sign-in with the pasted address");
    assert!(status.signed_in);
    assert_eq!(store.len(), 1);
}

#[test]
fn refused_consent_is_an_error_of_its_own() {
    let fake = Fake::start();
    let store = MemoryTokenStore::new();
    let mut runtime = colab(&fake, &store);
    let mut browser = Browser::new(&fake, BrowserMode::Deny);
    let error = runtime
        .sign_in(&mut browser, &Cancel::new())
        .expect_err("consent was refused");
    assert_eq!(error, RemoteError::ConsentDenied);
    assert_eq!(error.code(), "EL-REMOTE-003");
    assert!(store.is_empty());
}

#[test]
fn a_call_with_a_wrong_state_is_ignored_and_the_real_answer_still_counts() {
    let fake = Fake::start();
    let store = MemoryTokenStore::new();
    let mut runtime = colab(&fake, &store);
    let mut browser = Browser::new(&fake, BrowserMode::ForgedFirst);
    let status = runtime
        .sign_in(&mut browser, &Cancel::new())
        .expect("the forged call does not end the sign-in");
    assert!(status.signed_in);
}

#[test]
fn signing_in_ends_at_its_time_limit() {
    let fake = Fake::start();
    let store = MemoryTokenStore::new();
    let mut bounds = limits();
    bounds.sign_in_timeout = Duration::from_millis(300);
    let clock = Arc::new(ManualClock::new());
    let mut runtime = colab_with(&fake, &store, bounds).with_clock(clock.clone());
    let mut browser = Browser::new(&fake, BrowserMode::Nothing);
    // The time passes on the clock of the runtime, not on the wall.
    let mover = ClockMover::start(&clock, bounds.sign_in_timeout);
    let error = runtime
        .sign_in(&mut browser, &Cancel::new())
        .expect_err("nobody signs in");
    assert!(mover.stop() >= 1);
    assert_eq!(error, RemoteError::SignInTimedOut);
}

#[test]
fn signing_in_stops_when_cancelled() {
    let fake = Fake::start();
    let store = MemoryTokenStore::new();
    let mut runtime = colab(&fake, &store);
    let cancel = Cancel::new();
    // The person closes the window once the address is shown: the sign-in then waits for
    // the browser to come back.
    let mut window = ClosedWhenShown {
        cancel: cancel.clone(),
        shown: 0,
    };
    let error = runtime
        .sign_in(&mut window, &cancel)
        .expect_err("cancelled");
    assert_eq!(error, RemoteError::Cancelled);
    assert_eq!(window.shown, 1);
    assert!(store.is_empty());
}

/// A sign-in window that is closed as soon as it shows the address.
struct ClosedWhenShown {
    cancel: Cancel,
    shown: u32,
}

impl easylabs_remote::SignInUi for ClosedWhenShown {
    fn show(&mut self, step: &easylabs_remote::SignInStep) {
        if matches!(step, easylabs_remote::SignInStep::OpenAddress { .. }) {
            self.shown += 1;
            self.cancel.cancel();
        }
    }

    fn pasted_address(&mut self) -> Option<String> {
        None
    }
}

#[test]
fn signing_out_revokes_the_grant_and_forgets_it() {
    let fake = Fake::start();
    let (mut runtime, store) = common::signed_in(&fake);
    let refresh = fake
        .state()
        .refresh_tokens
        .iter()
        .next()
        .cloned()
        .expect("granted");
    let cancel = Cancel::new();
    runtime.sign_out(&cancel).expect("sign-out");
    assert!(store.is_empty());
    assert_eq!(fake.state().revoked, vec![refresh]);
    assert!(!runtime.account(&cancel).expect("account").signed_in);
    assert_eq!(
        runtime.offers(&cancel).expect_err("signed out"),
        RemoteError::NotSignedIn
    );
}

#[test]
fn calls_without_a_sign_in_say_so() {
    let fake = Fake::start();
    let mut runtime = colab(&fake, &MemoryTokenStore::new());
    let error = runtime.offers(&Cancel::new()).expect_err("not signed in");
    assert_eq!(error, RemoteError::NotSignedIn);
    assert_eq!(error.code(), "EL-REMOTE-002");
}

#[test]
fn only_a_desktop_client_file_is_taken() {
    let web = br#"{"web": {"client_id": "placeholder", "client_secret": "placeholder",
        "auth_uri": "https://accounts.google.com/o/oauth2/auth",
        "token_uri": "https://oauth2.googleapis.com/token"}}"#;
    let error = OAuthClient::from_google_json(web).expect_err("web client");
    assert_eq!(error.code(), "EL-REMOTE-001");
    let broken = OAuthClient::from_google_json(b"{").expect_err("not JSON");
    assert_eq!(broken.code(), "EL-REMOTE-001");
    let plain = br#"{"installed": {"client_id": "placeholder", "client_secret": "placeholder",
        "auth_uri": "http://accounts.example.invalid/auth",
        "token_uri": "https://oauth2.googleapis.com/token"}}"#;
    let error = OAuthClient::from_google_json(plain).expect_err("plain HTTP");
    assert_eq!(error.code(), "EL-REMOTE-023");
    let desktop = br#"{"installed": {"client_id": "placeholder.apps.example.invalid",
        "client_secret": "placeholder", "project_id": "placeholder",
        "auth_uri": "https://accounts.google.com/o/oauth2/auth",
        "token_uri": "https://oauth2.googleapis.com/token",
        "redirect_uris": ["http://localhost"]}}"#;
    let client = OAuthClient::from_google_json(desktop).expect("desktop client");
    assert_eq!(client.client_id, "placeholder.apps.example.invalid");
    assert_eq!(
        client.token_uri.as_str(),
        "https://oauth2.googleapis.com/token"
    );
    assert_eq!(
        client.revoke_uri.as_str(),
        "https://oauth2.googleapis.com/revoke"
    );
}
