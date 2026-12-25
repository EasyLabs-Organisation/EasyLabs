//! The library on disk: offering, loading, checking and deleting its entries.

use super::{
    LibraryCatalog, LibraryEntry, LibraryError, LibraryKind, LoadPhase, LoadProgress, SourceCheck,
    fetch::{Fetcher, Folders, Wanted, disk_error},
    format::is_commit,
    net::{HttpsUrl, Transport, get_following},
    view::{LibraryRow, LibraryState, LibraryView},
};
use crate::{
    Availability, CancelSignal, Catalog, CatalogLimits, Category, Components, Entry, FileSpec,
    InUse, InstallError, Layout, LocalizedText, Progress, Reinstall, RemoveError, Requirements,
    SourceError, Verified, VerifyError,
    install::{OnBlock, unfinished},
    layout::{FILES_FOLDER, Found, find_below, id_of_staging, join_relative, remove_any},
    lock::{self, Mode},
    pin,
    receipt::{Inspection, checked, inspect},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// The size of the blocks a file is checked in.
const CHUNK_BYTES: usize = 64 * 1024;

/// The bounds the caller sets for the library. There are no built-in values: the caller
/// fills them, for example from the safety profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LibraryLimits {
    /// The bounds of the catalog: its size, entries, files per entry, the largest file,
    /// names and texts. The longest name has to hold a revision (40 bytes).
    pub catalog: CatalogLimits,
    /// The largest entry, all files together, in bytes. Checked before anything is loaded.
    pub max_entry_bytes: u64,
    /// The most redirects one request may follow.
    pub max_redirects: usize,
    /// The largest answer about the revision of a source, in bytes.
    pub max_answer_bytes: u64,
    /// Space that has to stay free on the disk besides what is loaded, in bytes.
    pub space_reserve_bytes: u64,
}

/// Tells how much space is free on the disk of a folder.
///
/// The program supplies one that asks the operating system; tests supply one that answers
/// what they need.
pub trait FreeSpace: Send + Sync {
    /// The bytes that can still be written on the disk that holds `folder`.
    fn available_bytes(&self, folder: &Path) -> io::Result<u64>;
}

/// What one entry is, as shown before the click: name, source, revision, licence with its
/// duties, every file with size and checksum, the total and the notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryOffer {
    /// The entry as the catalog lists it.
    pub entry: LibraryEntry,
    /// The revision of the catalog.
    pub catalog_revision: u64,
}

impl LibraryOffer {
    /// The person has seen the offer and agrees to its licence and size.
    pub fn agree(self) -> Agreement {
        Agreement { offer: self }
    }
}

/// The agreement of the person to one offer. [`Library::load`] loads exactly it: if the
/// catalog lists the entry differently by then, nothing is loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agreement {
    offer: LibraryOffer,
}

impl Agreement {
    /// The offer agreed to.
    pub fn offer(&self) -> &LibraryOffer {
        &self.offer
    }

    /// The id of the entry.
    pub fn id(&self) -> &str {
        &self.offer.entry.id
    }
}

/// What a load did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Loaded {
    /// The id of the entry.
    pub id: String,
    /// The revision that is now in place.
    pub revision: String,
    /// The size of its files.
    pub bytes: u64,
    /// Whether it was in place already, so nothing was loaded.
    pub already_present: bool,
}

/// What a deletion did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deleted {
    /// The id of the entry.
    pub id: String,
    /// The files of the entry that were deleted.
    pub removed_files: usize,
    /// Files in its folder that are not the entry's or were changed; they were kept.
    pub kept: Vec<String>,
    /// The bytes of an unfinished load that were deleted.
    pub discarded_bytes: u64,
}

/// The open models, tokenizers and datasets of a [`LibraryCatalog`], loaded below one root
/// folder.
///
/// All methods take `&self`, so one value can be shared, for example in an [`Arc`], between
/// the window and the threads that load. Loading, putting into place, deleting and checking
/// work through [`Components`] below the same root, with its locks, staging folder, journal
/// and receipts; see [`Layout`]. Loads that stop leave what came in `downloads/`, and the
/// next load goes on from there.
#[derive(Debug)]
pub struct Library {
    catalog: Arc<LibraryCatalog>,
    components: Components,
    limits: LibraryLimits,
    phases: Mutex<BTreeMap<String, LoadPhase>>,
    sources: Mutex<BTreeMap<String, SourceCheck>>,
}

/// The entry of [`Components`] an entry of the library is installed as: released entries
/// with their files, the others as not yet available.
fn component_entry(entry: &LibraryEntry) -> Entry {
    let released = entry.is_released();
    let files = if released {
        entry
            .files
            .iter()
            .filter_map(|file| {
                Some(FileSpec {
                    path: file.path.clone(),
                    bytes: *file.bytes.verified()?,
                    sha256: file.sha256.verified()?.clone(),
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    Entry {
        id: entry.id.clone(),
        category: match entry.kind {
            LibraryKind::Model | LibraryKind::Tokenizer => Category::Models,
            LibraryKind::Dataset => Category::Data,
        },
        title: LocalizedText {
            en: entry.name.clone(),
            de: entry.name.clone(),
        },
        purpose: entry.summary.clone(),
        version: entry
            .source
            .revision
            .verified()
            .cloned()
            .unwrap_or_else(|| "unverified".to_owned()),
        license: entry.license.spdx.clone(),
        source: entry.source.page(),
        availability: if released {
            Availability::Published
        } else {
            Availability::NotYetAvailable
        },
        files,
        requirements: Requirements {
            os: Vec::new(),
            arch: Vec::new(),
            gpu_vendor: Vec::new(),
            min_memory_mib: 0,
            min_gpu_memory_mib: 0,
        },
        depends_on: Vec::new(),
    }
}

/// Sets the step of a load for the state of its entry while it lives.
struct PhaseMark<'a> {
    library: &'a Library,
    id: String,
}

impl Drop for PhaseMark<'_> {
    fn drop(&mut self) {
        self.library.phases().remove(&self.id);
    }
}

impl Library {
    /// Opens the library below `root` with `catalog`, creating its folders as needed and
    /// finishing changes a crash interrupted. What a load had put together when the program or
    /// the computer stopped goes back to its download, so that the next load goes on with it.
    pub fn open(
        root: impl Into<PathBuf>,
        catalog: LibraryCatalog,
        limits: LibraryLimits,
    ) -> Result<Self, LibraryError> {
        let entries = catalog.entries().iter().map(component_entry).collect();
        let installable = Catalog::from_entries(catalog.revision(), entries, &limits.catalog)?;
        let components = Components::open(root, installable, limits.catalog)?;
        let library = Self {
            catalog: Arc::new(catalog),
            components,
            limits,
            phases: Mutex::new(BTreeMap::new()),
            sources: Mutex::new(BTreeMap::new()),
        };
        library.take_up_staged();
        Ok(library)
    }

    /// The catalog.
    pub fn catalog(&self) -> &LibraryCatalog {
        &self.catalog
    }

    /// The limits.
    pub fn limits(&self) -> &LibraryLimits {
        &self.limits
    }

    /// The folders the library works in.
    pub fn layout(&self) -> &Layout {
        self.components.layout()
    }

    fn phases(&self) -> MutexGuard<'_, BTreeMap<String, LoadPhase>> {
        self.phases.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sources(&self) -> MutexGuard<'_, BTreeMap<String, SourceCheck>> {
        self.sources.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn mark_phase(&self, id: &str, phase: LoadPhase) -> PhaseMark<'_> {
        self.phases().insert(id.to_owned(), phase);
        PhaseMark {
            library: self,
            id: id.to_owned(),
        }
    }

    fn entry(&self, id: &str) -> Result<&LibraryEntry, LibraryError> {
        self.catalog
            .entry(id)
            .ok_or_else(|| LibraryError::UnknownEntry { id: id.to_owned() })
    }

    /// The offer of the entry `id`, to show before the click. Refused for an entry that is
    /// not released ([`LibraryError::NotReleased`]).
    pub fn offer(&self, id: &str) -> Result<LibraryOffer, LibraryError> {
        let entry = self.entry(id)?;
        let holds = entry.holds();
        if !holds.is_empty() {
            return Err(LibraryError::NotReleased {
                id: id.to_owned(),
                holds,
            });
        }
        Ok(LibraryOffer {
            entry: entry.clone(),
            catalog_revision: self.catalog.revision(),
        })
    }

    /// Loads the entry of `agreement` from its source through `transport` and puts it into
    /// place.
    ///
    /// Before anything is loaded: the offer has to be what the catalog lists, the entry
    /// released and not larger than [`LibraryLimits::max_entry_bytes`], and the disk must
    /// have the space still needed plus [`LibraryLimits::space_reserve_bytes`]. Every
    /// address is `https` on a host the entry allows, also after a redirect. Every file is
    /// loaded at the revision of the catalog, never at a newer one; the announced length
    /// has to be the listed size, a byte beyond it stops the load and deletes the file, and
    /// the SHA-256 checksum has to match, else the file is deleted. Only when every file is
    /// complete are they checked once more and moved into the folder of the entry, through
    /// the install of [`Components`] (staging folder, receipt, journal). After an error
    /// nothing new is in place, and the files that came whole stay for the next load.
    ///
    /// A load that is cancelled or whose transfer breaks keeps what came, and the next load
    /// of the same revision goes on from there with a range request. `cancel` is looked at
    /// after each block while files are loaded; the short final check is not cancelled.
    /// While it runs the entry is locked: a second load of it, here or in another process,
    /// gets `Busy` ([`InstallError::Busy`]).
    pub fn load(
        &self,
        agreement: &Agreement,
        transport: &dyn Transport,
        space: &dyn FreeSpace,
        progress: &mut dyn FnMut(&LoadProgress),
        cancel: &CancelSignal,
    ) -> Result<Loaded, LibraryError> {
        let offer = agreement.offer();
        let id = offer.entry.id.as_str();
        let entry = self.entry(id)?;
        if *entry != offer.entry || offer.catalog_revision != self.catalog.revision() {
            return Err(LibraryError::OfferChanged { id: id.to_owned() });
        }
        let holds = entry.holds();
        let (Some(revision), Some(total), true) = (
            entry.source.revision.verified(),
            entry.known_total_bytes(),
            holds.is_empty(),
        ) else {
            return Err(LibraryError::NotReleased {
                id: id.to_owned(),
                holds,
            });
        };
        if total > self.limits.max_entry_bytes {
            return Err(LibraryError::EntryTooLarge {
                id: id.to_owned(),
                bytes: total,
                limit: self.limits.max_entry_bytes,
            });
        }
        let wanted = wanted_files(entry)?;
        let installable = self.components.catalog();
        let expected = component_entry(entry);
        let component = installable
            .entry(id)
            .filter(|listed| **listed == expected)
            .ok_or_else(|| LibraryError::OfferChanged { id: id.to_owned() })?;

        let claim = self.components.claim(component, &[component])?;
        let _phase = self.mark_phase(id, LoadPhase::Downloading);
        self.components
            .finish_pending(id)
            .map_err(|error| unfinished(id, error))?;
        let layout = self.layout();
        if let Inspection::Complete(receipt) = inspect(layout, id, &self.limits.catalog)
            && receipt.version == component.version
            && receipt.files == component.files
        {
            return Ok(Loaded {
                id: id.to_owned(),
                revision: revision.clone(),
                bytes: total,
                already_present: true,
            });
        }
        // Nothing is asked of the source unless putting the files in place would put this
        // revision there: never over a version of a newer catalog, never over files that
        // are not provably EasyLabs's. The same judgement shows on the state of the entry.
        self.components
            .ready_to_install(id, &component.files, installable.revision())?;

        let folders = Folders::new(layout, id, revision);
        folders.prepare(layout)?;
        let needed = self.space_needed(&folders, total, &wanted);
        let available =
            space
                .available_bytes(layout.root())
                .map_err(|error| LibraryError::SpaceUnknown {
                    detail: error.to_string(),
                })?;
        if available < needed {
            return Err(LibraryError::NotEnoughSpace { needed, available });
        }
        if cancel.is_cancelled() {
            return Err(LibraryError::Cancelled { id: id.to_owned() });
        }

        let fetcher = Fetcher {
            transport,
            allowed: &entry.source.allowed_hosts,
            max_redirects: self.limits.max_redirects,
            layout,
        };
        let mut done = Progress {
            entry: id.to_owned(),
            file: String::new(),
            file_index: 0,
            file_count: wanted.len(),
            file_bytes_done: 0,
            file_bytes_total: 0,
            bytes_done: 0,
            bytes_total: total,
        };
        for (index, file) in wanted.iter().enumerate() {
            done.file = file.path.clone();
            done.file_index = index;
            done.file_bytes_done = 0;
            done.file_bytes_total = file.bytes;
            let mut on_block = |report: &Progress| -> Result<(), LibraryError> {
                claim.report(report);
                progress(&LoadProgress {
                    phase: LoadPhase::Downloading,
                    progress: report.clone(),
                });
                if cancel.is_cancelled() {
                    return Err(LibraryError::Cancelled { id: id.to_owned() });
                }
                Ok(())
            };
            fetcher.fetch_file(&folders, file, &mut done, &mut on_block)?;
        }

        let _phase = self.mark_phase(id, LoadPhase::Checking);
        let mut report = |report: &Progress| {
            progress(&LoadProgress {
                phase: LoadPhase::Checking,
                progress: report.clone(),
            });
        };
        let mut fill = |file: &FileSpec,
                        folder: &Path,
                        done: &mut Progress,
                        on_block: &mut OnBlock<'_>|
         -> Result<(), InstallError> {
            self.move_checked(&folders.complete, file, folder, done, on_block)
        };
        let give_back =
            |staging: &Path| self.put_back(&folders.complete, &component.files, staging);
        let installed = self.components.install_claimed(
            &installable,
            component,
            &[component],
            &claim,
            &mut report,
            &CancelSignal::new(),
            &mut fill,
            &give_back,
        )?;
        drop(claim);
        // What is left is empty folders; a failure only leaves them for the next load.
        let _ = remove_any(&folders.entry);
        Ok(Loaded {
            id: id.to_owned(),
            revision: revision.clone(),
            bytes: installed.bytes,
            already_present: false,
        })
    }

    /// Checks the complete file `file` in `complete` against its size and checksum, then
    /// moves it into the staging `folder`. A file whose checksum is wrong is deleted.
    fn move_checked(
        &self,
        complete: &Path,
        file: &FileSpec,
        folder: &Path,
        done: &mut Progress,
        on_block: &mut OnBlock<'_>,
    ) -> Result<(), InstallError> {
        on_block(done)?;
        let from = join_relative(complete, &file.path);
        match find_below(complete, &file.path) {
            Ok(Found::File(size)) if size == file.bytes => {}
            Ok(Found::File(size)) => {
                return Err(InstallError::LengthMismatch {
                    path: file.path.clone(),
                    expected: file.bytes,
                    announced: size,
                });
            }
            Ok(_) => {
                return Err(InstallError::Source(SourceError::NotFound {
                    what: format!("\"{}\"", file.path),
                }));
            }
            Err(error) => return Err(self.components.io_error("looking at", &from)(error)),
        }
        // Both folders stay where they are from the check to the move, and the file is
        // opened without following a link.
        let layout = self.layout();
        let _source =
            pin::parent(layout, &from).map_err(self.components.io_error("reading", &from))?;
        let mut reader = pin::open_file(layout, &from, file.bytes)
            .map_err(self.components.io_error("reading", &from))?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; CHUNK_BYTES];
        loop {
            let count = match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(self.components.io_error("reading", &from)(error)),
            };
            hasher.update(&buffer[..count]);
            done.file_bytes_done = done.file_bytes_done.saturating_add(count as u64);
            done.bytes_done = done.bytes_done.saturating_add(count as u64);
            on_block(done)?;
        }
        drop(reader);
        let found = format!("{:x}", hasher.finalize());
        if found != file.sha256 || done.file_bytes_done != file.bytes {
            let _ = fs::remove_file(&from);
            return Err(InstallError::ChecksumMismatch {
                path: file.path.clone(),
                expected: file.sha256.clone(),
                found,
            });
        }
        let target = join_relative(&folder.join(FILES_FOLDER), &file.path);
        let parent = target.parent().unwrap_or(folder);
        let _target = pin::real_folder(layout, parent)
            .map_err(self.components.io_error("creating", parent))?;
        crate::layout::move_checked_file(&from, &target)
            .map_err(self.components.io_error("moving", &from))
    }

    /// Moves the files of `files` that an install put into the folder `staging` back to
    /// `complete`, so that the next load does not ask the source for them again. It checks
    /// each of them once more; one that cannot be moved is only loaded again.
    fn put_back(&self, complete: &Path, files: &[FileSpec], staging: &Path) {
        let layout = self.layout();
        let staged = staging.join(FILES_FOLDER);
        for file in files {
            if !matches!(find_below(&staged, &file.path), Ok(Found::File(size)) if size == file.bytes)
            {
                continue;
            }
            let from = join_relative(&staged, &file.path);
            let to = join_relative(complete, &file.path);
            let parent = to.parent().unwrap_or(complete);
            // Both folders stay where they are while the file is moved.
            if let Ok(_source) = pin::parent(layout, &from)
                && let Ok(_target) = pin::real_folder(layout, parent)
            {
                let _ = crate::layout::move_checked_file(&from, &to);
            }
        }
    }

    /// Clears the staging folders that no load uses and no journal names: a load was putting
    /// its files together there when the program or the computer stopped. The files go back
    /// to the download, where the state of the entry counts them and deleting it finds them.
    /// A folder that cannot be cleared now stays for the next time, and so does every folder
    /// of an entry that has a journal, also one that cannot be read.
    fn take_up_staged(&self) {
        let layout = self.layout();
        for label in self.components.leftovers().unwrap_or_default() {
            let Some(name) = label.strip_prefix("staging/") else {
                continue;
            };
            let Some(entry) = id_of_staging(name).and_then(|id| self.catalog.entry(id)) else {
                continue;
            };
            let Ok(Ok(_lock)) = lock::try_entry(layout, &entry.id, Mode::Staging) else {
                continue;
            };
            if crate::journal::exists(layout, &entry.id) {
                continue;
            }
            let staging = layout.staging().join(name);
            let listed = component_entry(entry);
            let in_place = matches!(
                inspect(layout, &entry.id, &self.limits.catalog),
                Inspection::Complete(receipt) if receipt.version == listed.version
            );
            if !in_place {
                let folders = Folders::new(layout, &entry.id, &listed.version);
                self.put_back(&folders.complete, &listed.files, &staging);
            }
            let _ = remove_any(&staging);
        }
    }

    /// Deletes the entry `id`: its installed files, as far as they are provably the
    /// entry's (see [`Components::remove`]), and what an unfinished load left.
    pub fn delete(&self, id: &str) -> Result<Deleted, LibraryError> {
        self.entry(id)?;
        let layout = self.layout();
        let (removed_files, kept) = match inspect(layout, id, &self.limits.catalog) {
            Inspection::Absent => (0, Vec::new()),
            _ => {
                let removal = self.components.remove(id)?;
                (removal.removed_files, removal.kept)
            }
        };
        let downloads = layout.downloads().join(id);
        let _lock = lock::try_entry(layout, id, Mode::Staging)
            .map_err(|error| {
                LibraryError::Remove(RemoveError::Io {
                    operation: "locking",
                    path: "locks".to_owned(),
                    detail: error.to_string(),
                })
            })?
            .map_err(|_| LibraryError::Remove(RemoveError::Busy { id: id.to_owned() }))?;
        let discarded_bytes = bytes_below(&downloads);
        match fs::symlink_metadata(&downloads) {
            Ok(_) => remove_any(&downloads).map_err(disk_error(layout, "deleting", &downloads))?,
            Err(error) if easylabs_ir::nothing_at(&downloads, &error) => {}
            Err(error) => return Err(disk_error(layout, "looking at", &downloads)(error)),
        }
        Ok(Deleted {
            id: id.to_owned(),
            removed_files,
            kept,
            discarded_bytes,
        })
    }

    /// Checks every file of the loaded entry `id` against its size and SHA-256 checksum,
    /// and notes what it found for its state (see [`Components::verify`]).
    pub fn verify(&self, id: &str) -> Result<Verified, VerifyError> {
        self.components.verify(id)
    }

    /// Opens the loaded entry `id` for use: its files are checked, and while the returned
    /// value lives the entry is neither deleted nor loaded again, also not from another
    /// process (see [`Components::open_for_use`]).
    pub fn open_for_use(&self, id: &str) -> Result<InUse, VerifyError> {
        self.components.open_for_use(id)
    }

    /// The folder of the files of the loaded entry `id`, to show it to the person; `None`
    /// unless it is in place and no check found it changed. A program that reads the files
    /// takes them with [`Library::open_for_use`].
    pub fn files_folder(&self, id: &str) -> Option<PathBuf> {
        match inspect(self.layout(), id, &self.limits.catalog) {
            Inspection::Complete(_) => self.components.files_folder(id).ok(),
            _ => None,
        }
    }

    /// Where the files of the entry `id` are once it is loaded; `None` if `id` is no entry
    /// id. Reads nothing from the disk and says nothing about whether they are there.
    pub fn files_place(&self, id: &str) -> Option<PathBuf> {
        let folder = self.layout().entry_folder(id).ok()?;
        Some(folder.join(FILES_FOLDER))
    }

    /// Asks the source of `id` which revision it offers now, and remembers the answer for
    /// [`Library::view`]. Only the address of the source is asked, through `transport`;
    /// nothing is loaded, and loading stays at the revision the catalog lists.
    pub fn check_source(
        &self,
        id: &str,
        transport: &dyn Transport,
    ) -> Result<SourceCheck, LibraryError> {
        let entry = self.entry(id)?;
        let found = self.ask_source(entry, transport);
        let check = match &found {
            Ok(check) => check.clone(),
            Err(error) => SourceCheck::Failed {
                code: error.code().to_owned(),
            },
        };
        self.sources().insert(id.to_owned(), check);
        found
    }

    fn ask_source(
        &self,
        entry: &LibraryEntry,
        transport: &dyn Transport,
    ) -> Result<SourceCheck, LibraryError> {
        let address = entry.source.metadata_address();
        let url = HttpsUrl::parse(&address).map_err(|reason| LibraryError::AddressRefused {
            address: address.clone(),
            reason,
        })?;
        let response = get_following(
            transport,
            &entry.source.allowed_hosts,
            url,
            None,
            self.limits.max_redirects,
        )?;
        if response.status != 200 {
            return Err(LibraryError::Status {
                address,
                status: response.status,
            });
        }
        let limit = self.limits.max_answer_bytes;
        let bad = |detail: String| LibraryError::BadAnswer {
            address: address.clone(),
            detail,
        };
        if response.content_length.is_some_and(|length| length > limit) {
            return Err(bad(format!("it is longer than {limit} bytes")));
        }
        let mut body = Vec::new();
        response
            .body
            .take(limit.saturating_add(1))
            .read_to_end(&mut body)
            .map_err(|error| LibraryError::Transport {
                address: address.clone(),
                detail: error.to_string(),
            })?;
        if body.len() as u64 > limit {
            return Err(bad(format!("it is longer than {limit} bytes")));
        }
        let value: serde_json::Value =
            serde_json::from_slice(&body).map_err(|_| bad("it is not JSON".to_owned()))?;
        let current = value
            .get("sha")
            .and_then(serde_json::Value::as_str)
            .filter(|sha| is_commit(sha))
            .ok_or_else(|| bad("it names no revision".to_owned()))?;
        Ok(match entry.source.revision.verified() {
            Some(pinned) if pinned == current => SourceCheck::Current,
            _ => SourceCheck::Moved {
                revision: current.to_owned(),
            },
        })
    }

    /// The state of the entry `id`; `None` if the catalog does not list it.
    pub fn row(&self, id: &str) -> Option<LibraryRow> {
        let entry = self.catalog.entry(id)?;
        let layout = self.layout();
        let listed = component_entry(entry);
        let mut remedy = crate::remedy::assess(
            layout,
            &self.limits.catalog,
            id,
            &listed.files,
            self.catalog.revision(),
        );
        let downloaded = bytes_below(&layout.downloads().join(id));
        // Deleting also clears what an unfinished load left.
        remedy.remove |= downloaded > 0;
        let newer = matches!(remedy.install, Reinstall::NewerCatalog { .. });
        let loading = self.components.busy().loading.get(id).cloned();
        let state = match loading {
            Some(progress) => LibraryState::Loading {
                progress: LoadProgress {
                    phase: self
                        .phases()
                        .get(id)
                        .copied()
                        .unwrap_or(LoadPhase::Downloading),
                    progress,
                },
            },
            None => match inspect(layout, id, &self.limits.catalog) {
                Inspection::Complete(receipt) => {
                    let differs =
                        receipt.version != listed.version || receipt.files != listed.files;
                    // A revision of a newer catalog is never offered to be replaced.
                    if entry.is_released() && differs && !newer {
                        LibraryState::UpdateAvailable {
                            installed: receipt.version,
                            offered: listed.version,
                        }
                    } else {
                        let checked = checked(layout, id, &receipt, &self.limits.catalog);
                        LibraryState::Present {
                            revision: receipt.version,
                            checked,
                        }
                    }
                }
                Inspection::Damaged(damage) => LibraryState::Damaged { damage },
                Inspection::Absent => {
                    let holds = entry.holds();
                    if holds.is_empty() {
                        let partial_bytes =
                            entry.source.revision.verified().map_or(0, |revision| {
                                bytes_below(&layout.downloads().join(id).join(revision))
                            });
                        LibraryState::NotLoaded { partial_bytes }
                    } else {
                        LibraryState::NotReleased { holds }
                    }
                }
            },
        };
        let used_bytes = bytes_below(&layout.installed().join(id)).saturating_add(downloaded);
        let needed_bytes = match (
            entry.source.revision.verified(),
            entry.known_total_bytes(),
            wanted_files(entry),
        ) {
            (Some(revision), Some(total), Ok(wanted)) if entry.is_released() => {
                let folders = Folders::new(layout, id, revision);
                Some(self.space_needed(&folders, total, &wanted))
            }
            _ => None,
        };
        Some(LibraryRow {
            entry: entry.clone(),
            state,
            source: self.sources().get(id).cloned().unwrap_or_default(),
            used_bytes,
            needed_bytes,
            remedy,
        })
    }

    /// The free space a load asks for: what of `total` bytes in the files `wanted` is not in
    /// `folders` yet, and the reserve.
    fn space_needed(&self, folders: &Folders, total: u64, wanted: &[Wanted]) -> u64 {
        let present = wanted.iter().fold(0_u64, |sum, file| {
            sum.saturating_add(folders.present_bytes(&file.path, file.bytes))
        });
        total
            .saturating_sub(present)
            .saturating_add(self.limits.space_reserve_bytes)
    }

    /// Every entry with its state, and the space the library takes.
    pub fn view(&self) -> LibraryView {
        let rows: Vec<LibraryRow> = self
            .catalog
            .entries()
            .iter()
            .filter_map(|entry| self.row(&entry.id))
            .collect();
        let used_bytes = rows
            .iter()
            .fold(0_u64, |sum, row| sum.saturating_add(row.used_bytes));
        LibraryView {
            catalog_revision: self.catalog.revision(),
            rows,
            used_bytes,
        }
    }
}

/// The files of a released entry with their addresses.
fn wanted_files(entry: &LibraryEntry) -> Result<Vec<Wanted>, LibraryError> {
    let not_released = || LibraryError::NotReleased {
        id: entry.id.clone(),
        holds: entry.holds(),
    };
    entry
        .files
        .iter()
        .map(|file| {
            let address = entry
                .source
                .file_address(&file.path)
                .ok_or_else(not_released)?;
            let url = HttpsUrl::parse(&address).map_err(|reason| LibraryError::AddressRefused {
                address: address.clone(),
                reason,
            })?;
            Ok(Wanted {
                path: file.path.clone(),
                bytes: *file.bytes.verified().ok_or_else(not_released)?,
                sha256: file.sha256.verified().ok_or_else(not_released)?.clone(),
                url,
            })
        })
        .collect()
}

/// The bytes of the regular files below `folder`, without following links; 0 if it is
/// missing or cannot be read.
fn bytes_below(folder: &Path) -> u64 {
    let mut total: u64 = 0;
    let mut pending = vec![folder.to_path_buf()];
    while let Some(path) = pending.pop() {
        let Ok(items) = fs::read_dir(&path) else {
            continue;
        };
        for item in items.flatten() {
            let Ok(metadata) = fs::symlink_metadata(item.path()) else {
                continue;
            };
            if metadata.is_dir() {
                pending.push(item.path());
            } else if metadata.is_file() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    total
}
