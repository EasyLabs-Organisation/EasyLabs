//! The installed components below one root folder, and the state of every catalog entry.

use crate::{
    Availability, Catalog, CatalogError, CatalogLimits, Checked, Damage, Fit, HardwareProfile,
    InstallError, Layout, Mismatch, NameFault, Progress, Reinstall, Remedy, StoreError,
    hardware::assess_all,
    receipt::{Inspection, checked, inspect},
};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock},
};

/// How messages name the root folder itself: its own name is never shown.
pub(crate) const ROOT_SHOWN: &str = ".";

/// Where the catalog in use came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogOrigin {
    /// The catalog that ships with the program; no other one is stored.
    BuiltIn,
    /// The catalog taken by "check for updates", newer than the one that ships.
    Stored,
    /// The catalog that ships, because it is newer than the stored one, for example after
    /// the program was updated.
    BuiltInNewerThanStored {
        /// The revision of the stored catalog.
        stored: u64,
    },
    /// The catalog that ships, because the stored one is not valid.
    BuiltInBecauseStoredInvalid {
        /// Why the stored catalog was refused.
        error: CatalogError,
    },
}

/// The state of an entry, computed from the folder of installed components and the
/// catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryState {
    /// The entry is announced, its files are not published yet.
    NotYetAvailable,
    /// The entry is not installed and does not fit this computer.
    NotSuitable {
        /// Why it does not fit.
        mismatches: Vec<Mismatch>,
    },
    /// The entry is not installed.
    NotInstalled,
    /// The entry is being installed now, by this program.
    Loading {
        /// How far it has come.
        progress: Progress,
    },
    /// The entry is installed, matches the catalog, and no check found it changed.
    Installed {
        /// The installed version.
        version: String,
        /// Whether its files are as they were when their checksums last matched. Either
        /// way they are checked again before every use.
        checked: Checked,
    },
    /// The entry is installed, and the catalog offers other files for it.
    UpdateAvailable {
        /// The installed version.
        installed: String,
        /// The version the catalog offers.
        offered: String,
    },
    /// The folder of the entry is not a complete installation. What installing again and
    /// removing do for it, the remedy of its status says ([`EntryStatus::remedy`]).
    Damaged {
        /// What is wrong.
        damage: Damage,
    },
}

/// The state of an entry and how it fits the computer, for the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryStatus {
    /// The id of the entry.
    pub id: String,
    /// Its state.
    pub state: EntryState,
    /// How it fits the computer, together with everything it depends on, also when it is
    /// installed.
    pub fit: Fit,
    /// What installing the listed version and removing do for it now. An install or a
    /// repair is offered only where it puts the listed version in place; where it does
    /// not, this says what stands in the way.
    pub remedy: Remedy,
}

impl EntryStatus {
    /// Whether installing the version the catalog lists, as an install, an update or a
    /// repair, is offered: the state asks for one, and it puts that version in place.
    pub fn can_install(&self) -> bool {
        let wanted = matches!(
            self.state,
            EntryState::NotInstalled
                | EntryState::NotSuitable { .. }
                | EntryState::UpdateAvailable { .. }
                | EntryState::Damaged { .. }
        );
        wanted && self.remedy.install_cures()
    }

    /// Whether removing is offered: the entry is in place or damaged, and removing deletes
    /// something.
    pub fn can_remove(&self) -> bool {
        let installed = matches!(
            self.state,
            EntryState::Installed { .. }
                | EntryState::UpdateAvailable { .. }
                | EntryState::Damaged { .. }
        );
        installed && self.remedy.remove
    }
}

/// The installs this value runs now, with their progress, for the state of their entries.
/// Which entries are in use, by this or another value or process, the locks say (see
/// `lock.rs`).
#[derive(Debug, Default)]
pub(crate) struct Busy {
    /// The entries being installed, with their progress.
    pub(crate) loading: BTreeMap<String, Progress>,
}

/// The installed components below one root folder.
///
/// It reads the folder each time a state is asked for, so that the state is what is on disk,
/// not what was remembered. All methods take `&self`, so one value can be shared between the
/// interface and a thread that installs. Several values, also in several processes, may
/// manage the same root: an entry is locked while it is installed, repaired or removed, and
/// its dependencies while it is installed (see [`InstallError::Busy`] and
/// [`RemoveError::Busy`](crate::RemoveError::Busy)).
#[derive(Debug)]
pub struct Components {
    pub(crate) layout: Layout,
    pub(crate) limits: CatalogLimits,
    pub(crate) catalog: RwLock<(Arc<Catalog>, CatalogOrigin)>,
    pub(crate) busy: Mutex<Busy>,
}

impl Components {
    /// Opens the components below `root`, creating its folders as needed, and finishes
    /// every change a crash interrupted whose entry no other value holds (see
    /// [`Damage::Unfinished`]); one that cannot be finished stays and its entry is shown as
    /// damaged.
    ///
    /// `built_in` is the catalog that ships with the program. A catalog stored by an earlier
    /// "check for updates" is used instead if it is valid and newer; see
    /// [`Components::catalog_origin`].
    pub fn open(
        root: impl Into<PathBuf>,
        built_in: Catalog,
        limits: CatalogLimits,
    ) -> Result<Self, StoreError> {
        let root = root.into();
        let failed = |operation: &'static str, shown: String| {
            move |error: std::io::Error| StoreError::Io {
                operation,
                path: shown.clone(),
                detail: error.to_string(),
            }
        };
        // The root itself is shown as ".", like every path below it is shown relative to it:
        // its name is chosen freely and may be the name of the person.
        //
        // `create_dir_all` follows a link that is already there to see whether it leads to a
        // folder. A link it cannot follow (its target is gone, or the session may not go
        // through a junction) fails as "already exists". Such a link is resolved below
        // instead, whose error says why the folder cannot be reached.
        if let Err(error) = fs::create_dir_all(&root)
            && !fs::symlink_metadata(&root).is_ok_and(|found| crate::pin::is_link(&found))
        {
            return Err(failed("creating", ROOT_SHOWN.to_owned())(error));
        }
        // The root is resolved once, here: a link to it or above it is followed now and
        // never again, and every step checks that it still resolves to the same folder.
        let layout = Layout::resolve(&root).map_err(failed("resolving", ROOT_SHOWN.to_owned()))?;
        for folder in layout.fixed_folders().into_iter().skip(1) {
            match fs::create_dir(&folder) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    let shown = crate::journal::shown(&layout, &folder);
                    return Err(failed("creating", shown)(error));
                }
            }
        }
        // Each of them has to be a real folder, no link or junction.
        for folder in layout.fixed_folders() {
            let shown = crate::journal::shown(&layout, &folder);
            crate::pin::folder(&layout, &folder).map_err(failed("checking", shown))?;
        }
        let (catalog, origin) = crate::update::choose_catalog(&layout, built_in, &limits)?;
        let components = Self {
            layout,
            limits,
            catalog: RwLock::new((Arc::new(catalog), origin)),
            busy: Mutex::new(Busy::default()),
        };
        components.finish_all(&mut Vec::new())?;
        Ok(components)
    }

    /// The folders this value works in.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The limits catalogs, receipts and downloads are held against.
    pub fn limits(&self) -> &CatalogLimits {
        &self.limits
    }

    /// The catalog in use.
    pub fn catalog(&self) -> Arc<Catalog> {
        let guard = self.catalog.read().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(&guard.0)
    }

    /// Where the catalog in use came from.
    pub fn catalog_origin(&self) -> CatalogOrigin {
        let guard = self.catalog.read().unwrap_or_else(PoisonError::into_inner);
        guard.1.clone()
    }

    /// The folder of the files of the entry `id`, for the program that uses them. Check them
    /// with [`Components::verify`] before first use.
    pub fn files_folder(&self, id: &str) -> Result<PathBuf, NameFault> {
        Ok(self
            .layout
            .entry_folder(id)?
            .join(crate::layout::FILES_FOLDER))
    }

    pub(crate) fn busy(&self) -> MutexGuard<'_, Busy> {
        self.busy.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the entry `id` is installed completely, in any version.
    pub(crate) fn is_complete(&self, id: &str) -> bool {
        matches!(
            inspect(&self.layout, id, &self.limits),
            Inspection::Complete(_)
        )
    }

    /// The state of the entry `id` of the catalog on this computer; `None` if the catalog
    /// does not list it.
    pub fn status(&self, id: &str, profile: &HardwareProfile) -> Option<EntryStatus> {
        let catalog = self.catalog();
        let entry = catalog.entry(id)?;
        // The entry fits only if everything it depends on fits too, and the disk has room for
        // what is still to be loaded: the dependencies that are not installed, and the entry
        // unless it is installed as the catalog lists it.
        let chain = catalog.with_dependencies(id).unwrap_or_else(|| vec![entry]);
        let inspection = inspect(&self.layout, id, &self.limits);
        let remedy = crate::remedy::assess(
            &self.layout,
            &self.limits,
            id,
            &entry.files,
            catalog.revision(),
        );
        // A version of a newer catalog than this one is never offered to be replaced by
        // the version this one lists.
        let newer = matches!(remedy.install, Reinstall::NewerCatalog { .. });
        let current = match &inspection {
            Inspection::Complete(receipt) => {
                entry.availability != Availability::Published
                    || newer
                    || (receipt.version == entry.version && receipt.files == entry.files)
            }
            _ => false,
        };
        let needed_bytes = chain
            .iter()
            .filter(|step| {
                if step.id == id {
                    !current
                } else {
                    !self.is_complete(&step.id)
                }
            })
            .fold(0_u64, |sum, step| sum.saturating_add(step.total_bytes()));
        let fit = assess_all(
            chain.iter().map(|needed| &needed.requirements),
            needed_bytes,
            profile,
        );
        let loading = self.busy().loading.get(id).cloned();
        let state = match loading {
            Some(progress) => EntryState::Loading { progress },
            None => match inspection {
                Inspection::Complete(receipt) => {
                    let differs = receipt.version != entry.version || receipt.files != entry.files;
                    if entry.availability == Availability::Published && differs && !newer {
                        EntryState::UpdateAvailable {
                            installed: receipt.version,
                            offered: entry.version.clone(),
                        }
                    } else {
                        let checked = checked(&self.layout, id, &receipt, &self.limits);
                        EntryState::Installed {
                            version: receipt.version,
                            checked,
                        }
                    }
                }
                Inspection::Damaged(damage) => EntryState::Damaged { damage },
                Inspection::Absent if entry.availability == Availability::NotYetAvailable => {
                    EntryState::NotYetAvailable
                }
                Inspection::Absent if !fit.is_suitable() => EntryState::NotSuitable {
                    mismatches: fit.mismatches.clone(),
                },
                Inspection::Absent => EntryState::NotInstalled,
            },
        };
        Some(EntryStatus {
            id: id.to_owned(),
            state,
            fit,
            remedy,
        })
    }

    /// The state of every entry of the catalog, in catalog order.
    pub fn statuses(&self, profile: &HardwareProfile) -> Vec<EntryStatus> {
        self.catalog()
            .entries()
            .iter()
            .filter_map(|entry| self.status(&entry.id, profile))
            .collect()
    }

    /// The entries to install, in order, so that `id` can be installed: its dependencies
    /// that are not installed completely, then `id` itself unless it is. Empty if nothing
    /// is missing.
    pub fn install_order(&self, id: &str) -> Result<Vec<String>, InstallError> {
        let catalog = self.catalog();
        let chain = catalog
            .with_dependencies(id)
            .ok_or_else(|| InstallError::UnknownEntry { id: id.to_owned() })?;
        Ok(chain
            .into_iter()
            .filter(|entry| !self.is_complete(&entry.id))
            .map(|entry| entry.id.clone())
            .collect())
    }
}
