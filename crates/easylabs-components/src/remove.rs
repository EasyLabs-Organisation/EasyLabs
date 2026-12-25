//! Removing an entry and checking its checksums.

use crate::{
    Components, Damage, RemoveError, VerifyError, check_entry_id,
    journal::{self, ChangeError, Kind, shown},
    layout::{
        FILES_FOLDER, Found, RECEIPT_FILE, find_below, join_relative, list_below, names_in,
        remove_empty_tree,
    },
    lock::{self, Holder, Mode},
    owned::{Sum, receipt_checksum, sum_of},
    receipt::{Inspection, Receipt, inspect_files, read_receipt, read_receipt_and_sum},
};
use easylabs_ir::LeftOver;
use std::{collections::BTreeSet, fs, io, path::Path};

/// What a removal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    /// The id of the entry.
    pub id: String,
    /// How many files of the receipt were deleted.
    pub removed_files: usize,
    /// Files in the folder of the entry that were kept, as paths below that folder: files
    /// the receipt does not list, and listed files whose content changed. The folder stays
    /// while it holds them. Without a valid receipt nothing is provably the entry's, so
    /// every file is kept.
    pub kept: Vec<String>,
    /// The files of the receipt that were kept because their size or content is no longer
    /// the listed one, as paths below the folder of the entry.
    pub changed: Vec<String>,
    /// The temporary file of the journal of the removal, if it could not be removed, named
    /// by its path below the root. The removal is complete all the same;
    /// [`Components::clean_up`](crate::Components::clean_up) removes the file later. Usually
    /// `None`.
    pub left_over: Option<LeftOver>,
}

/// What a check of all checksums found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    /// The number of files checked.
    pub files: usize,
    /// Their size together, in bytes.
    pub bytes: u64,
}

/// The error of a removal for a change that could not be carried out.
fn change_error(id: &str, error: ChangeError) -> RemoveError {
    match error {
        ChangeError::Io {
            operation,
            path,
            detail,
        } => RemoveError::Io {
            operation,
            path,
            detail,
        },
        other => RemoveError::Unfinished {
            id: id.to_owned(),
            detail: match other {
                ChangeError::Conflict { paths } => paths.join(", "),
                ChangeError::Invalid { detail } => format!("its journal is not valid: {detail}"),
                ChangeError::Io { detail, .. } => detail,
            },
        },
    }
}

impl Components {
    fn remove_io<'a>(
        &'a self,
        operation: &'static str,
        path: &'a Path,
    ) -> impl Fn(io::Error) -> RemoveError + 'a {
        move |error| RemoveError::Io {
            operation,
            path: shown(&self.layout, path),
            detail: error.to_string(),
        }
    }

    /// The installed entries, other than `id`, that depend on `id`: by their receipt or by
    /// the catalog. A folder without a valid receipt counts by the catalog.
    fn dependents(&self, id: &str) -> Result<Vec<String>, RemoveError> {
        let installed = self.layout.installed();
        let names = names_in(&installed).map_err(self.remove_io("listing", &installed))?;
        let catalog = self.catalog();
        let mut dependents = Vec::new();
        for (name, _) in names {
            if name == id || check_entry_id(&name, usize::MAX).is_err() {
                continue;
            }
            let mut needs: BTreeSet<String> = BTreeSet::new();
            if let Some(entry) = catalog.entry(&name) {
                needs.extend(entry.depends_on.iter().cloned());
            }
            if let Ok(receipt) =
                read_receipt(&self.layout, &installed.join(&name), &name, &self.limits)
            {
                needs.extend(receipt.depends_on);
            }
            if needs.contains(id) {
                dependents.push(name);
            }
        }
        Ok(dependents)
    }

    /// Removes the installed entry `id`.
    ///
    /// With a valid receipt, the files it lists are deleted, each only while it still has
    /// the listed size and SHA-256 checksum; the receipt goes first, so that a stop halfway
    /// leaves an entry shown as damaged, never as installed, and a journal lets the next
    /// open or removal finish the work. Then the folders they emptied go. Every other file
    /// in the folder of the entry is kept and reported ([`Removal::kept`]). Without a valid
    /// receipt nothing proves which files are the entry's: only empty folders are removed,
    /// so removing again never deletes more. Links are never followed.
    ///
    /// Refused while another installed entry depends on it, and while the entry or one of
    /// its dependents is being installed, also by another process.
    pub fn remove(&self, id: &str) -> Result<Removal, RemoveError> {
        let folder = self
            .layout
            .entry_folder(id)
            .map_err(|fault| RemoveError::InvalidId {
                id: id.to_owned(),
                fault,
            })?;
        let busy = || RemoveError::Busy { id: id.to_owned() };
        if self.busy().loading.contains_key(id) {
            return Err(busy());
        }
        let _lock = lock::try_entry(&self.layout, id, Mode::Exclusive)
            .map_err(self.remove_io("locking", &self.layout.locks()))?
            .map_err(|holder| match holder {
                Holder::Changing => busy(),
                Holder::InUse => RemoveError::InUse { id: id.to_owned() },
            })?;
        let pending = crate::journal::exists(&self.layout, id);
        self.finish_pending(id)
            .map_err(|error| change_error(id, error))?;
        match fs::symlink_metadata(&folder) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(RemoveError::NotAFolder { id: id.to_owned() }),
            // An interrupted removal, finished just now, removed it.
            Err(error) if pending && easylabs_ir::nothing_at(&folder, &error) => {
                crate::record::forget(&self.layout, id)
                    .map_err(self.remove_io("deleting", &self.layout.checks()))?;
                return Ok(Removal {
                    id: id.to_owned(),
                    removed_files: 0,
                    kept: Vec::new(),
                    changed: Vec::new(),
                    left_over: None,
                });
            }
            Err(error) if easylabs_ir::nothing_at(&folder, &error) => {
                return Err(RemoveError::NotInstalled { id: id.to_owned() });
            }
            Err(error) => return Err(self.remove_io("looking at", &folder)(error)),
        }
        let dependents = self.dependents(id)?;
        if !dependents.is_empty() {
            return Err(RemoveError::RequiredBy {
                id: id.to_owned(),
                dependents,
            });
        }
        let receipt_path = folder.join(RECEIPT_FILE);
        let sum = receipt_checksum(&self.layout, &receipt_path, self.limits.max_catalog_bytes)
            .map_err(self.remove_io("reading", &receipt_path))?;
        let (removed_files, changed, left_over) =
            match (read_receipt(&self.layout, &folder, id, &self.limits), sum) {
                (Ok(receipt), Some(sum)) => {
                    let mut change = journal::new(id, Kind::Remove);
                    change.old_receipt = Some(sum);
                    change.old = receipt.files;
                    let left_over = journal::begin(&self.layout, &self.limits, &change)
                        .map_err(|error| change_error(id, error))?;
                    let finished =
                        journal::finish(&self.layout, &self.limits, &change).map_err(|error| {
                            // The temporary file of the journal that stays is named with
                            // the error.
                            let mut error = change_error(id, error);
                            if let (
                                RemoveError::Io { detail, .. }
                                | RemoveError::Unfinished { detail, .. },
                                Some(left),
                            ) = (&mut error, &left_over)
                            {
                                detail.push_str(&format!("; {left}"));
                            }
                            error
                        })?;
                    (finished.removed, finished.changed, left_over)
                }
                _ => {
                    remove_empty_tree(&folder).map_err(self.remove_io("deleting", &folder))?;
                    (0, Vec::new(), None)
                }
            };
        // What a check found belongs to the receipt that is gone now.
        crate::record::forget(&self.layout, id)
            .map_err(self.remove_io("deleting", &self.layout.checks()))?;
        let kept = list_below(&folder).map_err(self.remove_io("listing", &folder))?;
        Ok(Removal {
            id: id.to_owned(),
            removed_files,
            kept,
            changed,
            left_over,
        })
    }

    /// Checks every file of the installed entry `id` against the size and SHA-256 checksum
    /// of its receipt. [`Components::open_for_use`] does it before every use.
    ///
    /// Each file is read once, at most as many bytes as its receipt lists, and never
    /// through a link. What the check finds is noted for the state of the entry, in every
    /// process: a file with other content or another size makes the entry damaged
    /// ([`Damage::Changed`]) until it is repaired, removed or passes a later check; a check
    /// that passes shows it as checked ([`Checked::Unchanged`](crate::Checked)) while its
    /// files keep their size and time. Refused while the entry is being changed
    /// ([`VerifyError::Busy`]).
    pub fn verify(&self, id: &str) -> Result<Verified, VerifyError> {
        check_entry_id(id, usize::MAX).map_err(|fault| VerifyError::InvalidId {
            id: id.to_owned(),
            fault,
        })?;
        let _lock = self.hold_for_use(id)?;
        self.verify_held(id).map(|(verified, _)| verified)
    }

    /// Takes the lock of the use of the entry `id` (a checked id).
    pub(crate) fn hold_for_use(&self, id: &str) -> Result<lock::Held, VerifyError> {
        lock::try_entry(&self.layout, id, Mode::Use)
            .map_err(|error| VerifyError::Io {
                path: shown(&self.layout, &self.layout.locks()),
                detail: error.to_string(),
            })?
            .map_err(|_| VerifyError::Busy { id: id.to_owned() })
    }

    /// [`Components::verify`] for an entry whose use the caller holds; gives the receipt
    /// with what it found.
    pub(crate) fn verify_held(&self, id: &str) -> Result<(Verified, Receipt), VerifyError> {
        let damaged = |damage: Damage| VerifyError::Damaged {
            id: id.to_owned(),
            damage,
        };
        // A file missing or of another size is checked with the others: every file that
        // is not as listed is noted, and the size is named first.
        let shown_damage = match inspect_files(&self.layout, id, &self.limits) {
            (Inspection::Absent, _) => {
                return Err(VerifyError::NotInstalled { id: id.to_owned() });
            }
            (Inspection::Complete(_), _) => None,
            (
                Inspection::Damaged(
                    damage @ (Damage::MissingFile { .. } | Damage::WrongSize { .. }),
                ),
                _,
            ) => Some(damage),
            (Inspection::Damaged(damage), _) => return Err(damaged(damage)),
        };
        let folder = self.layout.installed().join(id);
        let (receipt, sum) =
            read_receipt_and_sum(&self.layout, &folder, id, &self.limits).map_err(damaged)?;
        let files = folder.join(FILES_FOLDER);
        let before = crate::record::stamps(&files, &receipt.files);
        let mut changed = Vec::new();
        let mut first_error = None;
        let mut bytes: u64 = 0;
        for file in &receipt.files {
            let path = join_relative(&files, &file.path);
            let error = match find_below(&files, &file.path) {
                Ok(Found::File(_)) => {
                    match sum_of(&self.layout, &path, file, self.limits.max_file_bytes) {
                        Ok(Sum::Matches) => {
                            bytes = bytes.saturating_add(file.bytes);
                            continue;
                        }
                        Ok(Sum::OtherSize(found)) => {
                            changed.push(file.path.clone());
                            VerifyError::Damaged {
                                id: id.to_owned(),
                                damage: Damage::WrongSize {
                                    path: file.path.clone(),
                                    expected: file.bytes,
                                    found,
                                },
                            }
                        }
                        Ok(Sum::OtherContent(found)) => {
                            changed.push(file.path.clone());
                            VerifyError::ChecksumMismatch {
                                path: file.path.clone(),
                                expected: file.sha256.clone(),
                                found,
                            }
                        }
                        Err(error) => VerifyError::Io {
                            path: file.path.clone(),
                            detail: error.to_string(),
                        },
                    }
                }
                Ok(_) => {
                    changed.push(file.path.clone());
                    VerifyError::Damaged {
                        id: id.to_owned(),
                        damage: Damage::MissingFile {
                            path: file.path.clone(),
                        },
                    }
                }
                Err(error) => VerifyError::Io {
                    path: file.path.clone(),
                    detail: error.to_string(),
                },
            };
            first_error.get_or_insert(error);
        }
        let first_error = shown_damage.map(damaged).or(first_error);
        if !changed.is_empty() {
            let noted = crate::record::note(
                &self.layout,
                id,
                &sum,
                crate::record::Finding::Failed { paths: changed },
            );
            if let (Err(failure), Some(found)) = (noted, &first_error) {
                // The finding counts for this process; the person learns that it was not
                // written, so that a restart does not hide it unnoticed.
                return Err(VerifyError::NotNoted {
                    found: Box::new(found.clone()),
                    detail: failure.to_string(),
                });
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        // Noted as passed only if no file changed while it was read. A failure to note it
        // only shows the entry as not checked since; a finding it replaces counts as cured
        // in this process.
        let after = crate::record::stamps(&files, &receipt.files);
        if before == after {
            let _ = crate::record::note(
                &self.layout,
                id,
                &sum,
                crate::record::Finding::Passed { files: after },
            );
        }
        Ok((
            Verified {
                files: receipt.files.len(),
                bytes,
            },
            receipt,
        ))
    }
}
