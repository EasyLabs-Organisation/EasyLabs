//! Claiming an entry for an install: it is marked as being installed in this process (for
//! its state) and locked for every process, together with the entries it depends on.

use crate::{
    Components, Entry, InstallError, Progress,
    journal::shown,
    lock::{self, Held, Holder, Mode},
};
use std::io;

/// Marks an entry as being installed while it lives, in this process (for its state) and
/// for every process (through the locks).
pub(crate) struct Claim<'a> {
    components: &'a Components,
    id: String,
    _locks: Vec<Held>,
}

impl Claim<'_> {
    /// Records `progress` for the state of the entry.
    pub(crate) fn report(&self, progress: &Progress) {
        if let Some(slot) = self.components.busy().loading.get_mut(&self.id) {
            slot.clone_from(progress);
        }
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.components.busy().loading.remove(&self.id);
    }
}

impl Components {
    /// Marks `entry` as being installed, unless something is already done to it, and holds
    /// the entries of `chain` it depends on so that nobody changes them meanwhile.
    pub(crate) fn claim(&self, entry: &Entry, chain: &[&Entry]) -> Result<Claim<'_>, InstallError> {
        let busy = |id: &str| InstallError::Busy { id: id.to_owned() };
        let lock_failed = |error: io::Error| InstallError::Io {
            operation: "locking",
            path: shown(&self.layout, &self.layout.locks()),
            detail: error.to_string(),
        };
        let mut locks = Vec::new();
        locks.push(
            lock::try_entry(&self.layout, &entry.id, Mode::Exclusive)
                .map_err(lock_failed)?
                .map_err(|holder| match holder {
                    Holder::Changing => busy(&entry.id),
                    Holder::InUse => InstallError::InUse {
                        id: entry.id.clone(),
                    },
                })?,
        );
        for dependency in chain.iter().filter(|step| step.id != entry.id) {
            locks.push(
                lock::try_entry(&self.layout, &dependency.id, Mode::Shared)
                    .map_err(lock_failed)?
                    .map_err(|_| busy(&dependency.id))?,
            );
        }
        let mut state = self.busy();
        if state.loading.contains_key(&entry.id) {
            return Err(busy(&entry.id));
        }
        let first = Progress {
            entry: entry.id.clone(),
            file: entry
                .files
                .first()
                .map(|file| file.path.clone())
                .unwrap_or_default(),
            file_index: 0,
            file_count: entry.files.len(),
            file_bytes_done: 0,
            file_bytes_total: entry.files.first().map_or(0, |file| file.bytes),
            bytes_done: 0,
            bytes_total: entry.total_bytes(),
        };
        state.loading.insert(entry.id.clone(), first);
        Ok(Claim {
            components: self,
            id: entry.id.clone(),
            _locks: locks,
        })
    }
}
