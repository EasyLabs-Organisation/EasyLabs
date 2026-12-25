//! Installing an entry: load every file into a staging folder, checking size and checksum
//! while writing, then move the new version into the folder of the entry.
//!
//! Only files EasyLabs provably wrote are replaced; everything else in the folder stays
//! (see `replace.rs`), and the change is carried by a journal (see `journal.rs`), so that a
//! stop at any point leaves either the old version or an entry shown as unfinished.

use crate::{
    Availability, CancelSignal, Catalog, Components, Entry, FileSpec, FreeSpace, HardwareProfile,
    InstallError, Mismatch, Offer, Progress, Source,
    claim::Claim,
    hardware::assess_all,
    journal::{self, ChangeError, Kind, shown},
    layout::{FILES_FOLDER, RECEIPT_FILE, create_unique_folder, join_relative, remove_any},
    owned::{Held, held, sha256_hex},
    receipt::{RECEIPT_SCHEMA_VERSION, Receipt},
    remedy::Reinstall,
    replace,
};
use easylabs_ir::{
    LeftOver, RetryLimits, WriteError, WriteOptions, remove_left_over, rename_folder, write_atomic,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The free space of a build that does not ask the operating system: never known.
#[cfg(not(feature = "system-space"))]
struct Unmeasured;

#[cfg(not(feature = "system-space"))]
impl FreeSpace for Unmeasured {
    fn available_bytes(&self, _folder: &Path) -> io::Result<u64> {
        Err(io::Error::other(
            "this build does not ask the system for the free space",
        ))
    }
}

/// What is called after each block of bytes of a file: it records and reports the progress
/// and stops the install if it was cancelled.
pub(crate) type OnBlock<'a> = dyn FnMut(&Progress) -> Result<(), InstallError> + 'a;

/// Puts one file of an entry into the staging folder (the second argument), checking its
/// size and checksum, and calls the [`OnBlock`] at the start and after each block.
pub(crate) type FillFile<'a> =
    dyn FnMut(&FileSpec, &Path, &mut Progress, &mut OnBlock<'_>) -> Result<(), InstallError> + 'a;

/// How to install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptions {
    /// The computer it is installed on.
    pub profile: HardwareProfile,
    /// Install also if the entry does not fit the computer, for example for a tester who
    /// prepares a package for another machine.
    pub allow_unsuitable: bool,
}

/// What an install did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The id of the entry.
    pub id: String,
    /// The installed version.
    pub version: String,
    /// The size of its files, in bytes.
    pub bytes: u64,
    /// The version it replaced, if the folder had a valid receipt before.
    pub replaced: Option<String>,
    /// Files in the folder of the entry that are not the entry's and were kept where they
    /// are, as paths below that folder.
    pub kept: Vec<String>,
    /// The temporary file of the journal of the change, if it could not be removed, named
    /// by its path below the root. The install is complete all the same;
    /// [`Components::clean_up`](crate::Components::clean_up) removes the file later. Usually
    /// `None`.
    pub left_over: Option<LeftOver>,
}

/// What putting a new version in its place did.
struct Placed {
    /// The version it replaced, if the folder had a valid receipt before.
    replaced: Option<String>,
    /// Files in the folder of the entry that are not the entry's, kept where they are.
    kept: Vec<String>,
    /// The temporary file of the journal that could not be removed.
    left_over: Option<LeftOver>,
}

/// A staging folder that is removed unless it was moved into place or handed to a journal.
struct Staging<'a> {
    path: Option<PathBuf>,
    /// Called with the folder right before it is removed: the last chance to keep a file.
    give_back: &'a dyn Fn(&Path),
}

impl Drop for Staging<'_> {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            (self.give_back)(&path);
            // Nothing more can be done about a failure here; `leftovers` lists what stays.
            let _ = remove_any(&path);
        }
    }
}

/// The error of an install for a change that could not be planned or carried out.
pub(crate) fn change_error(id: &str, error: ChangeError) -> InstallError {
    match error {
        ChangeError::Conflict { paths } => InstallError::WouldReplace {
            id: id.to_owned(),
            paths,
        },
        ChangeError::Io {
            operation,
            path,
            detail,
        } => InstallError::Io {
            operation,
            path,
            detail,
        },
        ChangeError::Invalid { detail } => InstallError::Unfinished {
            id: id.to_owned(),
            detail,
        },
    }
}

/// The error of an install for a change of an earlier attempt that could not be finished.
pub(crate) fn unfinished(id: &str, error: ChangeError) -> InstallError {
    let detail = match error {
        ChangeError::Conflict { paths } => format!(
            "files that are not EasyLabs's stand where new files go: {}",
            paths.join(", ")
        ),
        ChangeError::Io {
            operation,
            path,
            detail,
        } => format!("{operation} \"{path}\" failed: {detail}"),
        ChangeError::Invalid { detail } => format!("its journal is not valid: {detail}"),
    };
    InstallError::Unfinished {
        id: id.to_owned(),
        detail,
    }
}

impl Components {
    pub(crate) fn io_error<'a>(
        &'a self,
        operation: &'static str,
        path: &'a Path,
    ) -> impl Fn(io::Error) -> InstallError + 'a {
        move |error| InstallError::Io {
            operation,
            path: shown(&self.layout, path),
            detail: error.to_string(),
        }
    }

    /// Carries an unfinished change of the entry `id` to its end. The caller holds the
    /// lock of the entry. A change that cannot be finished shows the entry as stuck until
    /// one can.
    pub(crate) fn finish_pending(&self, id: &str) -> Result<(), ChangeError> {
        if !journal::exists(&self.layout, id) {
            crate::remedy::forget_stuck(&self.layout, id);
            return Ok(());
        }
        let finished = journal::read(&self.layout, id, &self.limits)
            .and_then(|pending| journal::finish(&self.layout, &self.limits, &pending));
        match finished {
            Ok(_) => {
                crate::remedy::forget_stuck(&self.layout, id);
                Ok(())
            }
            Err(error) => {
                let detail = unfinished(id, error.clone()).to_string();
                crate::remedy::remember_stuck(&self.layout, id, detail);
                Err(error)
            }
        }
    }

    /// `profile` with the free space of the disk of the components as `space` tells it now;
    /// the smaller value if the profile names one too. An error if neither tells it.
    fn with_free_space(
        &self,
        id: &str,
        profile: &HardwareProfile,
        space: &dyn FreeSpace,
    ) -> Result<HardwareProfile, InstallError> {
        const MIB: u64 = 1024 * 1024;
        let measured = space
            .available_bytes(self.layout.root())
            .map(|bytes| bytes / MIB);
        let free_disk_mib = match (profile.free_disk_mib, measured) {
            (Some(named), Ok(measured)) => named.min(measured),
            (Some(named), Err(_)) => named,
            (None, Ok(measured)) => measured,
            (None, Err(error)) => {
                return Err(InstallError::SpaceUnknown {
                    id: id.to_owned(),
                    detail: error.to_string(),
                });
            }
        };
        Ok(HardwareProfile {
            free_disk_mib: Some(free_disk_mib),
            ..profile.clone()
        })
    }

    /// What installing `files` of catalog revision `revision` does to the entry `id` now,
    /// as its state shows it; an error if it would not put that version in place. Gives
    /// the paths that are moved aside on the way (see [`Reinstall::Ready`]).
    pub(crate) fn ready_to_install(
        &self,
        id: &str,
        files: &[FileSpec],
        revision: u64,
    ) -> Result<Vec<String>, InstallError> {
        match crate::remedy::assess(&self.layout, &self.limits, id, files, revision).install {
            Reinstall::Ready { set_aside } => Ok(set_aside),
            Reinstall::MoveAway { paths } => Err(InstallError::WouldReplace {
                id: id.to_owned(),
                paths,
            }),
            Reinstall::NewerCatalog {
                installed_from,
                current,
            } => Err(InstallError::OlderCatalog {
                id: id.to_owned(),
                installed_from,
                current,
            }),
            Reinstall::Stuck { detail } if journal::exists(&self.layout, id) => {
                Err(InstallError::Unfinished {
                    id: id.to_owned(),
                    detail,
                })
            }
            Reinstall::Stuck { detail } => Err(InstallError::Io {
                operation: "looking at",
                path: format!("installed/{id}"),
                detail,
            }),
        }
    }

    /// Installs exactly the `offer` the person agreed to, from `source`.
    ///
    /// The offer has to be what the catalog lists for its entry at this moment, as it is
    /// stored now: a newer catalog that another value or process stored after the offer was
    /// shown counts. If the catalog changed the entry meanwhile, nothing is installed
    /// ([`InstallError::OfferChanged`]) and the new offer has to be shown and agreed to.
    ///
    /// Every file is loaded into a staging folder and checked while it is written: the
    /// source has to announce the listed size, a byte beyond it stops the load at once, and
    /// the SHA-256 checksum has to match. Only when every file and the receipt are written
    /// does the new version go into the folder of the entry. There only files that a valid
    /// receipt lists with their size and checksum are replaced; any other file stays and is
    /// listed in [`Installed::kept`], and if one stands where a new file goes, nothing is
    /// changed ([`InstallError::WouldReplace`]). After an error or `cancel` before that,
    /// nothing of the attempt is kept and an installed version stays as it was.
    ///
    /// While it runs, the entry is locked for every other install, repair or removal, also
    /// of another process, and its dependencies cannot be removed or replaced.
    ///
    /// `progress` is called at the start of each file and after each block of bytes. An
    /// install or removal of the same entry or a dependency from it gets `Busy`.
    ///
    /// The free space of the disk is asked of the operating system at the root of the
    /// components (with the feature `system-space`; a build without it asks nobody, and
    /// then only a free space the profile names counts); see
    /// [`Components::install_with_space`].
    pub fn install(
        &self,
        offer: &Offer,
        source: &dyn Source,
        options: &InstallOptions,
        progress: &mut dyn FnMut(&Progress),
        cancel: &CancelSignal,
    ) -> Result<Installed, InstallError> {
        #[cfg(feature = "system-space")]
        let space = crate::library::SystemFreeSpace;
        #[cfg(not(feature = "system-space"))]
        let space = Unmeasured;
        self.install_with_space(offer, source, options, &space, progress, cancel)
    }

    /// [`Components::install`], with the free space of the disk asked of `space` at the
    /// root of the components. When the profile names a free space too, the smaller of the
    /// two counts. A free space that neither tells is never taken as enough: nothing is
    /// installed then ([`InstallError::SpaceUnknown`]).
    pub fn install_with_space(
        &self,
        offer: &Offer,
        source: &dyn Source,
        options: &InstallOptions,
        space: &dyn FreeSpace,
        progress: &mut dyn FnMut(&Progress),
        cancel: &CancelSignal,
    ) -> Result<Installed, InstallError> {
        let id = offer.id();
        // The offer is held against the catalog as it is stored now, also when another
        // value or process stored a newer one after the offer was shown; no catalog is
        // stored until the entry is claimed.
        let locks = self.layout.locks();
        let (turn, catalog) = self
            .current_catalog()
            .map_err(self.io_error("locking", &locks))?;
        let entry = catalog
            .entry(id)
            .ok_or_else(|| InstallError::UnknownEntry { id: id.to_owned() })?;
        if *entry != offer.entry {
            return Err(InstallError::OfferChanged {
                id: id.to_owned(),
                agreed: offer.entry.version.clone(),
                listed: entry.version.clone(),
            });
        }
        if entry.availability == Availability::NotYetAvailable {
            return Err(InstallError::NotYetAvailable { id: id.to_owned() });
        }
        // One catalog for every step: the dependencies are those of this entry.
        let chain = catalog
            .with_dependencies(id)
            .ok_or_else(|| InstallError::UnknownEntry { id: id.to_owned() })?;
        // The entry fits only if everything it depends on fits too, and the disk has room
        // for its files. Too little room is never overruled: the files could not be written.
        let profile = self.with_free_space(id, &options.profile, space)?;
        let fit = assess_all(
            chain.iter().map(|needed| &needed.requirements),
            entry.total_bytes(),
            &profile,
        );
        let no_room = fit
            .mismatches
            .iter()
            .any(|mismatch| matches!(mismatch, Mismatch::DiskSpace { .. }));
        if !fit.is_suitable() && (no_room || !options.allow_unsuitable) {
            return Err(InstallError::NotSuitable {
                id: id.to_owned(),
                mismatches: fit.mismatches,
            });
        }
        let claim = self.claim(entry, &chain)?;
        drop(turn);
        let mut fill = |file: &FileSpec,
                        folder: &Path,
                        done: &mut Progress,
                        on_block: &mut OnBlock<'_>|
         -> Result<(), InstallError> {
            self.load_file(source, entry, file, folder, done, on_block)
        };
        let installed = self.install_claimed(
            &catalog,
            entry,
            &chain,
            &claim,
            progress,
            cancel,
            &mut fill,
            // The source gives the files again.
            &|_| {},
        );
        drop(claim);
        installed
    }

    /// The steps of an install after the entry was claimed: finish an earlier change, put
    /// every file into a new staging folder through `fill`, write the receipt, and move the
    /// new version into place. `chain` is the entry with its dependencies, from `catalog`.
    ///
    /// After an error before that, `give_back` is called with the staging folder, right
    /// before it is removed.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn install_claimed(
        &self,
        catalog: &Catalog,
        entry: &Entry,
        chain: &[&Entry],
        claim: &Claim<'_>,
        progress: &mut dyn FnMut(&Progress),
        cancel: &CancelSignal,
        fill: &mut FillFile<'_>,
        give_back: &dyn Fn(&Path),
    ) -> Result<Installed, InstallError> {
        let id = entry.id.as_str();
        self.finish_pending(id)
            .map_err(|error| unfinished(id, error))?;
        // Before anything is loaded: the install has to put this version in place, and
        // never one of an older catalog than the installed one, damaged or not.
        self.ready_to_install(id, &entry.files, catalog.revision())?;
        let missing: Vec<String> = chain
            .iter()
            .filter(|step| step.id != id && !self.is_complete(&step.id))
            .map(|step| step.id.clone())
            .collect();
        if !missing.is_empty() {
            return Err(InstallError::MissingDependencies {
                id: id.to_owned(),
                missing,
            });
        }
        if cancel.is_cancelled() {
            return Err(InstallError::Cancelled { id: id.to_owned() });
        }
        let staging_root = self.layout.staging();
        let folder = create_unique_folder(&staging_root, id)
            .map_err(self.io_error("creating a staging folder in", &staging_root))?;
        let mut staging = Staging {
            path: Some(folder.clone()),
            give_back,
        };

        let mut done = Progress {
            entry: id.to_owned(),
            file: String::new(),
            file_index: 0,
            file_count: entry.files.len(),
            file_bytes_done: 0,
            file_bytes_total: 0,
            bytes_done: 0,
            bytes_total: entry.total_bytes(),
        };
        for (index, file) in entry.files.iter().enumerate() {
            done.file = file.path.clone();
            done.file_index = index;
            done.file_bytes_done = 0;
            done.file_bytes_total = file.bytes;
            let mut on_block = |report: &Progress| -> Result<(), InstallError> {
                claim.report(report);
                progress(report);
                if cancel.is_cancelled() {
                    return Err(InstallError::Cancelled { id: id.to_owned() });
                }
                Ok(())
            };
            fill(file, &folder, &mut done, &mut on_block)?;
        }

        let receipt = Receipt {
            schema_version: RECEIPT_SCHEMA_VERSION,
            id: id.to_owned(),
            version: entry.version.clone(),
            catalog_revision: Some(catalog.revision()),
            license: Some(entry.license.clone()),
            source: Some(entry.source.clone()),
            depends_on: entry.depends_on.clone(),
            files: entry.files.clone(),
        };
        let receipt_sum = self.write_receipt(&folder, &receipt)?;
        if cancel.is_cancelled() {
            return Err(InstallError::Cancelled { id: id.to_owned() });
        }
        // Every file was checked while it was written; as it is now, it is noted as checked
        // once it is in place, if it is still the same then.
        let staged = crate::record::stamps(&folder.join(FILES_FOLDER), &entry.files);
        // The folder is judged again as it is now, right before it changes.
        let set_aside = self.ready_to_install(id, &entry.files, catalog.revision())?;
        self.set_aside(id, &set_aside)?;
        let Placed {
            replaced,
            kept,
            left_over,
        } = self
            .move_into_place(id, &folder, &entry.files, receipt_sum.clone(), &mut staging)
            .inspect_err(|error| self.note_found_changed(id, error))?;
        let files = self.layout.installed().join(id).join(FILES_FOLDER);
        let placed = crate::record::stamps(&files, &entry.files);
        if crate::record::only_moved(&staged, &placed) {
            // A failure to note it only shows the entry as not checked since.
            let _ = crate::record::note(
                &self.layout,
                id,
                &receipt_sum,
                crate::record::Finding::Passed { files: placed },
            );
        } else {
            // A finding of an earlier receipt with the same bytes must not stay.
            crate::record::forget(&self.layout, id)
                .map_err(self.io_error("deleting", &self.layout.checks()))?;
        }
        Ok(Installed {
            id: id.to_owned(),
            version: entry.version.clone(),
            bytes: entry.total_bytes(),
            replaced,
            kept,
            left_over,
        })
    }

    /// Moves aside, inside the folder of the entry `id`, what stands at `paths` (below that
    /// folder, each `files/<path>` of a file of its receipt that is not as the receipt lists
    /// it), so that the install the person agreed to can put the listed files in their
    /// place. Nothing is deleted: each goes to `changed-<n>/<path>`, with the first free
    /// `n`, and stays there as the person's; a folder or a link moves as it is, never
    /// followed. Folders it empties go.
    fn set_aside(&self, id: &str, paths: &[String]) -> Result<(), InstallError> {
        let folder = self.layout.installed().join(id);
        let files = folder.join(FILES_FOLDER);
        let mut aside: Option<PathBuf> = None;
        let mut moved = Vec::new();
        for path in paths {
            let Some(relative) = path.strip_prefix(&format!("{FILES_FOLDER}/")) else {
                continue;
            };
            let from = join_relative(&files, relative);
            let _source = crate::pin::parent(&self.layout, &from)
                .map_err(self.io_error("looking at", &from))?;
            if fs::symlink_metadata(&from).is_err() {
                continue;
            }
            let base = match &aside {
                Some(base) => PathBuf::clone(base),
                None => {
                    let mut number = 1_u32;
                    while fs::symlink_metadata(folder.join(format!("changed-{number}"))).is_ok() {
                        number += 1;
                    }
                    aside
                        .insert(folder.join(format!("changed-{number}")))
                        .clone()
                }
            };
            let to = join_relative(&base, relative);
            let parent = to.parent().unwrap_or(&base);
            let _target = crate::pin::real_folder(&self.layout, parent)
                .map_err(self.io_error("creating", parent))?;
            fs::rename(&from, &to).map_err(self.io_error("moving aside", &from))?;
            moved.push(relative);
        }
        crate::layout::remove_emptied_folders(&files, moved)
            .map_err(self.io_error("deleting an empty folder in", &files))
    }

    /// After an install stopped because files stand where new files go: notes the files of
    /// the receipt among them, which have their listed size but other content, as found
    /// changed, so that the state shows it and a repair can move them aside.
    fn note_found_changed(&self, id: &str, error: &InstallError) {
        let InstallError::WouldReplace { paths, .. } = error else {
            return;
        };
        let folder = self.layout.installed().join(id);
        let Ok((receipt, sum)) =
            crate::receipt::read_receipt_and_sum(&self.layout, &folder, id, &self.limits)
        else {
            return;
        };
        let files = folder.join(FILES_FOLDER);
        let changed: Vec<String> = receipt
            .files
            .iter()
            .filter(|spec| paths.contains(&format!("{FILES_FOLDER}/{}", spec.path)))
            .filter(|spec| {
                matches!(
                    held(&self.layout, &files, spec, &self.limits),
                    Ok(Held::Changed)
                )
            })
            .map(|spec| spec.path.clone())
            .collect();
        if !changed.is_empty() {
            // Kept for this process if it cannot be written; the install reports its own
            // error.
            let _ = crate::record::note_changed(&self.layout, id, &sum, changed, &self.limits);
        }
    }

    /// Writes the receipt into the staging `folder` and returns its checksum.
    fn write_receipt(&self, folder: &Path, receipt: &Receipt) -> Result<String, InstallError> {
        let receipt_path = folder.join(RECEIPT_FILE);
        let _pins = crate::pin::folder(&self.layout, folder)
            .map_err(self.io_error("writing the receipt in", folder))?;
        let bytes = crate::json::encode(receipt).map_err(|detail| InstallError::Io {
            operation: "writing the receipt",
            path: shown(&self.layout, &receipt_path),
            detail,
        })?;
        let written = write_atomic(&receipt_path, &bytes, WriteOptions { overwrite: false })
            .map_err(|error| InstallError::Io {
                operation: "writing the receipt",
                path: shown(&self.layout, &receipt_path),
                detail: error.to_string(),
            })?;
        if let Some(left) = written.left_over {
            self.remove_receipt_left_over(&receipt_path, left)?;
        }
        // What the state of the entry will read, read now: a receipt that is not readable
        // under the limits in use would show the new version as damaged.
        crate::receipt::read_receipt(&self.layout, folder, &receipt.id, &self.limits).map_err(
            |damage| InstallError::ReceiptNotReadable {
                id: receipt.id.clone(),
                detail: damage.to_string(),
            },
        )?;
        Ok(sha256_hex(&bytes))
    }

    /// Puts the complete staging `folder` in the place of the entry `id`: in one step if
    /// the entry has no folder, else through a journal that replaces only EasyLabs's own
    /// files. Returns the replaced version and the files that were kept, and the temporary file
    /// of the journal that could not be removed.
    fn move_into_place(
        &self,
        id: &str,
        folder: &Path,
        files: &[FileSpec],
        receipt_sum: String,
        staging: &mut Staging<'_>,
    ) -> Result<Placed, InstallError> {
        let plan = replace::plan(&self.layout, &self.limits, id, files)
            .map_err(|error| change_error(id, error))?;
        let target = self.layout.installed().join(id);
        if !plan.folder_exists {
            #[cfg(test)]
            BEFORE_MOVE.with(|hook| {
                if let Some(hook) = &*hook.borrow() {
                    hook(&target);
                }
            });
            // The one way that never replaces anything: whatever has the name of the entry
            // now, also something another program made after the plan, stays as it is.
            rename_folder(folder, &target, &RetryLimits::LARGE_FOLDER).map_err(
                |error| match error {
                    WriteError::Exists { .. } => InstallError::WouldReplace {
                        id: id.to_owned(),
                        paths: vec![".".to_owned()],
                    },
                    WriteError::Io { detail, .. } => InstallError::Io {
                        operation: "moving the new version to",
                        path: shown(&self.layout, &target),
                        detail,
                    },
                    other => InstallError::Io {
                        operation: "moving the new version to",
                        path: shown(&self.layout, &target),
                        detail: other.to_string(),
                    },
                },
            )?;
            staging.path = None;
            return Ok(Placed {
                replaced: None,
                kept: Vec::new(),
                left_over: None,
            });
        }
        let mut change = journal::new(id, Kind::Replace);
        change.staging = folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        change.old_receipt = plan.old_receipt;
        change.new_receipt = Some(receipt_sum);
        change.old = plan.old;
        change.new = files.to_vec();
        let left_over = journal::begin(&self.layout, &self.limits, &change)
            .map_err(|error| change_error(id, error))?;
        // From here the journal owns the staging folder: a stop leaves it for the journal.
        staging.path = None;
        journal::finish(&self.layout, &self.limits, &change).map_err(|error| {
            // The temporary file of the journal that stays is named with the error.
            let mut error = unfinished(id, error);
            if let (InstallError::Unfinished { detail, .. }, Some(left)) = (&mut error, &left_over)
            {
                detail.push_str(&format!("; {left}"));
            }
            error
        })?;
        Ok(Placed {
            replaced: plan.old_version,
            kept: plan.kept,
            left_over,
        })
    }

    /// Removes the temporary file `left` that writing the receipt at `receipt_path` into
    /// the staging folder left behind. The staging folder becomes the folder of the entry,
    /// which must hold nothing else, so a file that still cannot be removed ends the install
    /// with an error that names it.
    fn remove_receipt_left_over(
        &self,
        receipt_path: &Path,
        left: LeftOver,
    ) -> Result<(), InstallError> {
        let failed = |detail: String| InstallError::Io {
            operation: "removing the temporary file of the receipt",
            path: shown(&self.layout, receipt_path),
            detail,
        };
        // Another program replaced the receipt: the file holds the only copy of it and is
        // left alone, and the folder is not what the install made.
        if left.is_only_name() {
            return Err(failed(left.to_string()));
        }
        let cleanup = remove_left_over(receipt_path, &RetryLimits::default())
            .map_err(|error| failed(format!("{left}; {error}")))?;
        match cleanup.failed.into_iter().next() {
            Some(still) => Err(failed(still.to_string())),
            None if cleanup.in_use.is_empty() => Ok(()),
            None => Err(failed(left.to_string())),
        }
    }
}

#[cfg(test)]
/// For tests: what another program does at one moment, given the path it acts on.
pub(crate) type Hook = std::cell::RefCell<Option<Box<dyn Fn(&Path)>>>;

#[cfg(test)]
thread_local! {
    /// For tests: what another program does right before a new version moves into the
    /// folder of an entry that has none yet.
    pub(crate) static BEFORE_MOVE: Hook =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
