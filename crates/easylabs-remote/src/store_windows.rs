//! The Windows Credential Manager as token store.

use crate::{RemoteError, Secret, TokenStore};
use keyring_core::{CredentialStore, Entry, Error};
use std::{fmt, sync::Arc};
use zeroize::Zeroize;

/// Keeps secrets in the Windows Credential Manager ("generic credentials" of the user),
/// through the crate `windows-native-keyring-store`. Each key becomes the credential
/// `<key>.<service>`; Windows protects it with the login of the user.
///
/// Every change goes through one lock of this program, so that a
/// [`TokenStore::delete_if`] of one window and a [`TokenStore::save`] of another never
/// overlap. The Credential Manager itself offers no such step: another program that
/// writes the same credential is not held back.
pub struct WindowsCredentialStore {
    store: Arc<CredentialStore>,
    service: String,
}

/// The lock every [`WindowsCredentialStore`] of this program takes for a change.
static CHANGES: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn changes() -> std::sync::MutexGuard<'static, ()> {
    match CHANGES.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

impl WindowsCredentialStore {
    /// A store whose credentials carry the name `service` (for example `"EasyLabs Colab"`).
    pub fn new(service: &str) -> Result<Self, RemoteError> {
        let store: Arc<CredentialStore> =
            windows_native_keyring_store::Store::new().map_err(|error| describe(&error))?;
        Ok(Self {
            store,
            service: service.to_owned(),
        })
    }

    fn entry(&self, key: &str) -> Result<Entry, RemoteError> {
        Entry::new_in_store(&self.store, &self.service, key).map_err(|error| describe(&error))
    }
}

impl fmt::Debug for WindowsCredentialStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WindowsCredentialStore")
            .field("service", &self.service)
            .finish()
    }
}

impl TokenStore for WindowsCredentialStore {
    fn load(&self, key: &str) -> Result<Option<Secret>, RemoteError> {
        match self.entry(key)?.get_password() {
            Ok(mut password) => {
                let secret = Secret::new(password.as_str());
                password.zeroize();
                Ok(Some(secret))
            }
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(describe(&error)),
        }
    }

    fn save(&mut self, key: &str, value: &Secret) -> Result<(), RemoteError> {
        let _change = changes();
        self.entry(key)?
            .set_password(value.expose())
            .map_err(|error| describe(&error))
    }

    fn delete(&mut self, key: &str) -> Result<(), RemoteError> {
        let _change = changes();
        self.delete_now(key)
    }

    fn delete_if(&mut self, key: &str, expected: &Secret) -> Result<bool, RemoteError> {
        let _change = changes();
        if self.load(key)?.as_ref() != Some(expected) {
            return Ok(false);
        }
        self.delete_now(key)?;
        Ok(true)
    }
}

impl WindowsCredentialStore {
    fn delete_now(&self, key: &str) -> Result<(), RemoteError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(describe(&error)),
        }
    }
}

/// The kind of a store error, never its text: some kinds of `keyring_core::Error` carry
/// the secret they could not decode, and the text of Windows may name the account.
fn describe(error: &Error) -> RemoteError {
    let reason = match error {
        Error::PlatformFailure(_) => "Windows reported an error of the Credential Manager",
        Error::NoStorageAccess(_) => "the Credential Manager cannot be used",
        Error::NoEntry => "nothing is stored",
        Error::BadEncoding(_) | Error::BadDataFormat(..) => {
            "the stored sign-in is not readable text"
        }
        Error::TooLong(..) => "the sign-in is longer than the Credential Manager allows",
        Error::Invalid(..) => "the Credential Manager does not accept the entry",
        _ => "the Credential Manager refused",
    };
    RemoteError::TokenStore { reason }
}
