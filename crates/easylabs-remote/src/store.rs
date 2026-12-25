//! Where the long-lived sign-in (the refresh token) is kept.

use crate::{RemoteError, Secret};
use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex, MutexGuard},
};

/// A place for secrets that outlive the program, under a key per account and client.
///
/// EasyLabs keeps the sign-in in the store of the operating system
/// ([`WindowsCredentialStore`](crate::WindowsCredentialStore) on Windows), never in a file
/// of its own. [`MemoryTokenStore`] is for tests and for "do not remember me".
pub trait TokenStore: Send {
    /// The secret under `key`, if there is one.
    fn load(&self, key: &str) -> Result<Option<Secret>, RemoteError>;

    /// Keeps `value` under `key`, replacing what was there.
    fn save(&mut self, key: &str, value: &Secret) -> Result<(), RemoteError>;

    /// Forgets the secret under `key`. Forgetting what is not there is fine.
    fn delete(&mut self, key: &str) -> Result<(), RemoteError>;

    /// Forgets the secret under `key` only if it is `expected`, in one step that no
    /// [`TokenStore::save`] of this program can come between: a sign-in another window
    /// stored meanwhile is kept. `true` if it was forgotten.
    fn delete_if(&mut self, key: &str, expected: &Secret) -> Result<bool, RemoteError>;
}

/// A store in memory. Clones share their content, so a test can keep one and give another
/// to a runtime.
#[derive(Clone, Default)]
pub struct MemoryTokenStore(Arc<Mutex<BTreeMap<String, Secret>>>);

impl MemoryTokenStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The number of keys.
    pub fn len(&self) -> usize {
        self.entries().len()
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
    }

    fn entries(&self) -> MutexGuard<'_, BTreeMap<String, Secret>> {
        // A panic while the lock was held cannot leave the map half changed: every change
        // is one call of `insert` or `remove`.
        match self.0.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// The debug output counts the entries: a key holds the id of the sign-in client.
impl fmt::Debug for MemoryTokenStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MemoryTokenStore")
            .field("entries", &self.len())
            .finish()
    }
}

impl TokenStore for MemoryTokenStore {
    fn load(&self, key: &str) -> Result<Option<Secret>, RemoteError> {
        Ok(self.entries().get(key).cloned())
    }

    fn save(&mut self, key: &str, value: &Secret) -> Result<(), RemoteError> {
        self.entries().insert(key.to_owned(), value.clone());
        Ok(())
    }

    fn delete(&mut self, key: &str) -> Result<(), RemoteError> {
        self.entries().remove(key);
        Ok(())
    }

    fn delete_if(&mut self, key: &str, expected: &Secret) -> Result<bool, RemoteError> {
        let mut entries = self.entries();
        if entries.get(key) == Some(expected) {
            entries.remove(key);
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MemoryTokenStore, TokenStore};
    use crate::Secret;

    #[test]
    fn the_debug_output_names_neither_the_client_nor_the_sign_in() {
        let mut store = MemoryTokenStore::new();
        store
            .save("client-id.example", &Secret::new("sign-in"))
            .expect("save");
        let shown = format!("{store:?}");
        assert!(shown.contains('1'), "{shown}");
        for hidden in ["client-id", "sign-in"] {
            assert!(!shown.contains(hidden), "{shown}");
        }
    }

    #[test]
    fn only_the_expected_secret_is_deleted() {
        let mut store = MemoryTokenStore::new();
        store.save("key", &Secret::new("newer")).expect("save");
        assert!(
            !store
                .delete_if("key", &Secret::new("older"))
                .expect("delete")
        );
        assert_eq!(store.len(), 1);
        assert!(
            store
                .delete_if("key", &Secret::new("newer"))
                .expect("delete")
        );
        assert!(store.is_empty());
        assert!(
            !store
                .delete_if("key", &Secret::new("newer"))
                .expect("nothing there")
        );
    }
}
