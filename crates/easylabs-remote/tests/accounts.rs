//! The sign-in of an account is one state for every window and every runtime that share
//! its store, and signing out says whether Google withdrew the sign-in or only this
//! computer forgot it.

mod common;

use common::{Browser, BrowserMode, colab, fake::Fake, signed_in};
use easylabs_remote::{Cancel, MemoryTokenStore, RemoteError, RemoteRuntime, Secret, TokenStore};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

#[test]
fn after_a_sign_out_in_one_window_every_window_shows_the_same_state() {
    let fake = Fake::start();
    let (mut first, store) = signed_in(&fake);
    let mut second = colab(&fake, &store);
    let cancel = Cancel::new();
    let mut browser = Browser::new(&fake, BrowserMode::Paste);
    second
        .sign_in(&mut browser, &cancel)
        .expect("second sign-in");
    assert_eq!(store.len(), 1);
    assert!(first.account(&cancel).expect("first").signed_in);
    first.sign_out(&cancel).expect("sign-out");
    assert!(store.is_empty());
    assert!(!second.account(&cancel).expect("second").signed_in);
    assert!(
        !colab(&fake, &store)
            .account(&cancel)
            .expect("new")
            .signed_in
    );
    assert!(!first.account(&cancel).expect("first again").signed_in);
}

#[test]
fn a_sign_in_in_another_window_is_seen_by_this_one() {
    let fake = Fake::start();
    let store = MemoryTokenStore::new();
    let cancel = Cancel::new();
    let mut first = colab(&fake, &store);
    assert!(!first.account(&cancel).expect("first").signed_in);
    let mut second = colab(&fake, &store);
    let mut browser = Browser::new(&fake, BrowserMode::Visit);
    second.sign_in(&mut browser, &cancel).expect("sign-in");
    assert!(first.account(&cancel).expect("first again").signed_in);
}

/// A store whose entry another window replaces right after it is read, once armed.
struct Replaced {
    inner: MemoryTokenStore,
    later: Secret,
    armed: Arc<AtomicBool>,
    deletes: Arc<AtomicU32>,
}

impl TokenStore for Replaced {
    fn load(&self, key: &str) -> Result<Option<Secret>, RemoteError> {
        let value = self.inner.load(key)?;
        if self.armed.swap(false, Ordering::SeqCst) {
            self.inner.clone().save(key, &self.later)?;
        }
        Ok(value)
    }
    fn save(&mut self, key: &str, value: &Secret) -> Result<(), RemoteError> {
        self.inner.save(key, value)
    }
    fn delete(&mut self, key: &str) -> Result<(), RemoteError> {
        self.deletes.fetch_add(1, Ordering::SeqCst);
        self.inner.delete(key)
    }
    fn delete_if(&mut self, key: &str, expected: &Secret) -> Result<bool, RemoteError> {
        let deleted = self.inner.delete_if(key, expected)?;
        if deleted {
            self.deletes.fetch_add(1, Ordering::SeqCst);
        }
        Ok(deleted)
    }
}

#[test]
fn a_sign_out_never_deletes_a_newer_sign_in_of_another_window() {
    let fake = Fake::start();
    let (_other, store) = signed_in(&fake);
    let newer = Secret::new(r#"{"schema_version":1,"refresh_token":"newer-placeholder"}"#);
    let armed = Arc::new(AtomicBool::new(false));
    let deletes = Arc::new(AtomicU32::new(0));
    let replaced = Replaced {
        inner: store.clone(),
        later: newer.clone(),
        armed: Arc::clone(&armed),
        deletes: Arc::clone(&deletes),
    };
    let mut runtime = easylabs_remote::ColabRuntime::new(
        common::config(&fake),
        common::limits(),
        Box::new(replaced),
    )
    .expect("runtime");
    assert!(runtime.account(&Cancel::new()).expect("account").signed_in);
    // The other window signs in again while this one signs out.
    armed.store(true, Ordering::SeqCst);
    runtime.sign_out(&Cancel::new()).expect("sign-out");
    assert_eq!(
        deletes.load(Ordering::SeqCst),
        0,
        "the newer sign-in is not deleted"
    );
    let kept = store
        .load(common::fake::CLIENT_ID)
        .expect("load")
        .expect("kept");
    assert_eq!(kept.expose(), newer.expose());
}

#[test]
fn a_sign_out_that_google_did_not_confirm_says_so() {
    let fake = Fake::start();
    for reply in [
        (503, json!({"error": "backend_error"})),
        (400, json!({"error": "invalid_request"})),
    ] {
        let (mut runtime, store) = signed_in(&fake);
        fake.state().revoke_reply = Some(reply.clone());
        let error = runtime.sign_out(&Cancel::new()).expect_err("not confirmed");
        assert_eq!(error.code(), "EL-REMOTE-057", "{reply:?}: {error:?}");
        assert!(store.is_empty(), "forgotten here all the same");
        assert!(!runtime.account(&Cancel::new()).expect("account").signed_in);
    }
    // A token Google does not know any more is withdrawn already.
    let (mut runtime, _store) = signed_in(&fake);
    fake.state().revoke_reply = Some((400, json!({"error": "invalid_token"})));
    runtime.sign_out(&Cancel::new()).expect("withdrawn already");
}

#[test]
fn an_unreadable_stored_sign_in_is_forgotten_but_not_reported_as_withdrawn() {
    let fake = Fake::start();
    let mut store = MemoryTokenStore::new();
    store
        .save(
            common::fake::CLIENT_ID,
            &Secret::new("not a stored sign-in"),
        )
        .expect("save");
    let mut runtime = colab(&fake, &store);
    let error = runtime.sign_out(&Cancel::new()).expect_err("not withdrawn");
    assert_eq!(error.code(), "EL-REMOTE-057", "{error:?}");
    assert!(store.is_empty());
    assert!(fake.state().revoked.is_empty());
}

/// A store in which another window stores a new sign-in at the worst moment: right after
/// this window checked which sign-in is stored, before it deletes it.
struct SavedInBetween {
    inner: MemoryTokenStore,
    later: Secret,
    /// The loads still to pass before the other window stores; armed when `Some`.
    loads_before: Arc<std::sync::Mutex<Option<u32>>>,
}

impl SavedInBetween {
    fn other_window_saves(&self, key: &str) -> Result<(), RemoteError> {
        self.inner.clone().save(key, &self.later)
    }
}

impl TokenStore for SavedInBetween {
    fn load(&self, key: &str) -> Result<Option<Secret>, RemoteError> {
        let value = self.inner.load(key)?;
        let mut armed = self.loads_before.lock().expect("lock");
        match *armed {
            Some(0) => {
                *armed = None;
                drop(armed);
                self.other_window_saves(key)?;
            }
            Some(left) => *armed = Some(left - 1),
            None => {}
        }
        Ok(value)
    }
    fn save(&mut self, key: &str, value: &Secret) -> Result<(), RemoteError> {
        self.inner.save(key, value)
    }
    fn delete(&mut self, key: &str) -> Result<(), RemoteError> {
        self.inner.delete(key)
    }
    fn delete_if(&mut self, key: &str, expected: &Secret) -> Result<bool, RemoteError> {
        // Still armed: the other window stores right before this one deletes.
        let mut armed = self.loads_before.lock().expect("lock");
        if *armed == Some(0) {
            *armed = None;
            drop(armed);
            self.other_window_saves(key)?;
        }
        self.inner.delete_if(key, expected)
    }
}

#[test]
fn a_sign_in_stored_between_the_check_and_the_delete_of_a_sign_out_is_kept() {
    let fake = Fake::start();
    let (_other, store) = signed_in(&fake);
    let newer = Secret::new(r#"{"schema_version":1,"refresh_token":"newer-placeholder"}"#);
    let loads_before = Arc::new(std::sync::Mutex::new(None));
    let in_between = SavedInBetween {
        inner: store.clone(),
        later: newer.clone(),
        loads_before: Arc::clone(&loads_before),
    };
    let mut runtime = easylabs_remote::ColabRuntime::new(
        common::config(&fake),
        common::limits(),
        Box::new(in_between),
    )
    .expect("runtime");
    assert!(runtime.account(&Cancel::new()).expect("account").signed_in);
    // The sign-out reads the sign-in it withdraws; the other window stores its own after
    // the next look at the store, which comes just before the delete.
    *loads_before.lock().expect("lock") = Some(1);
    runtime.sign_out(&Cancel::new()).expect("sign-out");
    let kept = store
        .load(common::fake::CLIENT_ID)
        .expect("load")
        .expect("the newer sign-in is kept");
    assert_eq!(kept.expose(), newer.expose());
}
