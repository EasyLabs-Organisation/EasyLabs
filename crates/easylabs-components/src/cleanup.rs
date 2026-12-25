//! What a crash leaves behind: unfinished changes, staging folders, and old versions that
//! earlier builds moved to `trash`.

use crate::{
    Components, StoreError,
    journal::{self, shown},
    layout::{
        FILES_FOLDER, RECEIPT_FILE, id_of_staging, list_below, names_in, remove_any,
        remove_empty_tree,
    },
    lock::{self, Mode},
    owned::{delete_if_own, delete_receipt_if, receipt_checksum},
    receipt::read_receipt,
};
use easylabs_ir::{RetryLimits, TEMPORARY_SUFFIX, remove_left_over};
use std::{collections::BTreeSet, path::Path};

/// What a clean-up did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanUp {
    /// The removed leftovers, as paths below the root such as `staging/<name>`.
    pub removed: Vec<String>,
    /// What was left in place because nothing proves EasyLabs wrote it, or because an
    /// unfinished change could not be finished, as paths below the root.
    pub kept: Vec<String>,
}

/// A leftover found below the root.
struct Leftover {
    /// Its path below the root, for the caller.
    label: String,
    /// The entry it belongs to, if its name says.
    id: Option<String>,
    /// Whether it is an old version in `trash` rather than a download in `staging`.
    trash: bool,
}

impl Components {
    fn store_io(
        &self,
        operation: &'static str,
        path: &Path,
    ) -> impl Fn(std::io::Error) -> StoreError {
        let path = shown(&self.layout, path);
        move |error| StoreError::Io {
            operation,
            path: path.clone(),
            detail: error.to_string(),
        }
    }

    /// The staging folders that journals name: they hold a new version that is not in
    /// place yet and are never a leftover.
    fn journal_staging(&self) -> BTreeSet<String> {
        journal::pending_ids(&self.layout)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|id| journal::read(&self.layout, &id, &self.limits).ok())
            .filter_map(|pending| pending.staging)
            .collect()
    }

    /// Whether an install of the entry `id` runs now, in this or another process.
    fn in_use(&self, id: &str) -> Result<bool, StoreError> {
        lock::try_entry(&self.layout, id, Mode::Staging)
            .map(|held| held.is_err())
            .map_err(self.store_io("locking", &self.layout.locks()))
    }

    fn leftover_list(&self) -> Result<Vec<Leftover>, StoreError> {
        // Nothing is listed through a link, and the folders stay where they are meanwhile.
        let _pins = crate::pin::store(&self.layout)
            .map_err(self.store_io("checking", self.layout.root()))?;
        let named = self.journal_staging();
        let mut found = Vec::new();
        for (label, folder, trash) in [
            ("staging", self.layout.staging(), false),
            ("trash", self.layout.trash(), true),
        ] {
            let names = names_in(&folder).map_err(self.store_io("listing", &folder))?;
            for (name, _) in names {
                let id = id_of_staging(&name).map(str::to_owned);
                if !trash && named.contains(&name) {
                    continue;
                }
                if !trash
                    && let Some(id) = &id
                    && self.in_use(id)?
                {
                    continue;
                }
                found.push(Leftover {
                    label: format!("{label}/{name}"),
                    id,
                    trash,
                });
            }
        }
        Ok(found)
    }

    /// What crashes left in `staging` and `trash`, as paths below the root such as
    /// `staging/<name>`. Folders a running install uses, in this or another process, and
    /// folders an unfinished change still needs are not listed.
    pub fn leftovers(&self) -> Result<Vec<String>, StoreError> {
        Ok(self
            .leftover_list()?
            .into_iter()
            .map(|leftover| leftover.label)
            .collect())
    }

    /// Finishes every change a crash interrupted, then removes the leftovers that
    /// [`Components::leftovers`] lists, as far as they are provably EasyLabs's: a staging
    /// folder holds only what an install wrote; in `trash`, only files a valid receipt
    /// there lists, with their size and checksum, are deleted. Everything else stays and
    /// is listed in [`CleanUp::kept`]. Safe while other processes use the same root.
    pub fn clean_up(&self) -> Result<CleanUp, StoreError> {
        let mut report = CleanUp {
            removed: Vec::new(),
            kept: Vec::new(),
        };
        self.finish_all(&mut report.kept)?;
        self.clear_journal_temporaries(&mut report)?;
        for leftover in self.leftover_list()? {
            let path = self.layout.root().join(&leftover.label);
            match (&leftover.id, leftover.trash) {
                (Some(id), false) => {
                    let Ok(_lock) = lock::try_entry(&self.layout, id, Mode::Staging)
                        .map_err(self.store_io("locking", &self.layout.locks()))?
                    else {
                        continue;
                    };
                    remove_any(&path).map_err(self.store_io("deleting", &path))?;
                    report.removed.push(leftover.label);
                }
                (Some(id), true) => {
                    let kept = self.clear_old_version(id, &path)?;
                    if kept.is_empty() {
                        report.removed.push(leftover.label);
                    } else {
                        report.kept.extend(
                            kept.into_iter()
                                .map(|below| format!("{}/{below}", leftover.label)),
                        );
                    }
                }
                (None, _) => report.kept.push(leftover.label),
            }
        }
        Ok(report)
    }

    /// Removes the temporary files that writing a journal could not remove (see
    /// [`easylabs_ir::remove_left_over`]), and adds what it removed and what stays to
    /// `report`, as paths below the root.
    fn clear_journal_temporaries(&self, report: &mut CleanUp) -> Result<(), StoreError> {
        let folder = self.layout.journal();
        let names = names_in(&folder).map_err(self.store_io("listing", &folder))?;
        let targets: BTreeSet<String> = names
            .iter()
            .filter_map(|(name, _)| target_of_temporary(name))
            .collect();
        for target in targets {
            let path = folder.join(&target);
            let cleanup = remove_left_over(&path, &RetryLimits::default()).map_err(|error| {
                StoreError::Io {
                    operation: "looking for temporary files of",
                    path: shown(&self.layout, &path),
                    detail: error.to_string(),
                }
            })?;
            let below = |name: String| format!("journal/{name}");
            report
                .removed
                .extend(cleanup.removed.into_iter().map(below));
            report.kept.extend(cleanup.in_use.into_iter().map(below));
            report
                .kept
                .extend(cleanup.failed.into_iter().map(|left| below(left.shown)));
        }
        Ok(())
    }

    /// Finishes the unfinished changes whose entries nobody holds. Those that cannot be
    /// finished are added to `kept`.
    pub(crate) fn finish_all(&self, kept: &mut Vec<String>) -> Result<(), StoreError> {
        let _pins = crate::pin::store(&self.layout)
            .map_err(self.store_io("checking", self.layout.root()))?;
        let ids = journal::pending_ids(&self.layout)
            .map_err(self.store_io("listing", &self.layout.journal()))?;
        for id in ids {
            let Ok(_lock) = lock::try_entry(&self.layout, &id, Mode::Exclusive)
                .map_err(self.store_io("locking", &self.layout.locks()))?
            else {
                continue;
            };
            if self.finish_pending(&id).is_err() {
                kept.push(format!("journal/{id}.json"));
            }
        }
        Ok(())
    }

    /// Deletes in the old version at `folder` (in `trash`) what its receipt provably lists
    /// and returns what stays, as paths below `folder`.
    fn clear_old_version(&self, id: &str, folder: &Path) -> Result<Vec<String>, StoreError> {
        if let Ok(receipt) = read_receipt(&self.layout, folder, id, &self.limits) {
            let files = folder.join(FILES_FOLDER);
            for spec in &receipt.files {
                // A changed or missing file is simply not deleted; `list_below` reports it.
                delete_if_own(&self.layout, &files, spec, &self.limits)
                    .map_err(self.store_io("deleting", &files))?;
            }
            let receipt_path = folder.join(RECEIPT_FILE);
            if let Some(sum) =
                receipt_checksum(&self.layout, &receipt_path, self.limits.max_catalog_bytes)
                    .map_err(self.store_io("reading", &receipt_path))?
            {
                delete_receipt_if(
                    &self.layout,
                    &receipt_path,
                    &sum,
                    self.limits.max_catalog_bytes,
                )
                .map_err(self.store_io("deleting", &receipt_path))?;
            }
        }
        remove_empty_tree(folder).map_err(self.store_io("deleting", folder))?;
        list_below(folder).map_err(self.store_io("listing", folder))
    }
}

/// The name of the file whose temporary file is called `name`, if `name` has the form of
/// one: `.<target>.<number>.<number>` and [`TEMPORARY_SUFFIX`]. A target `.` or `..`,
/// which would name a folder, is none.
fn target_of_temporary(name: &str) -> Option<String> {
    let rest = name.strip_prefix('.')?.strip_suffix(TEMPORARY_SUFFIX)?;
    let mut parts = rest.rsplitn(3, '.');
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let (number, process, target) = (parts.next()?, parts.next()?, parts.next()?);
    let file = !target.is_empty() && target != "." && target != "..";
    (digits(number) && digits(process) && file).then(|| target.to_owned())
}

#[cfg(test)]
mod tests {
    use super::target_of_temporary;

    #[test]
    fn only_the_names_of_temporary_files_name_a_target() {
        assert_eq!(
            target_of_temporary(".a.json.12.3.tmp").as_deref(),
            Some("a.json")
        );
        for name in [
            "a.json",
            ".a.json",
            ".a.json.12.tmp",
            ".a.json.x.3.tmp",
            ".a.json.12.3.TMP",
            "..12.3.tmp",
            ".12.3.tmp",
            // The folder itself or the one above it is never a target.
            "...12.3.tmp",
            "....12.3.tmp",
        ] {
            assert_eq!(target_of_temporary(name), None, "{name}");
        }
    }
}
