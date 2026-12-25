//! Using an installed entry: its files are checked first and stay as they are while they
//! are used.

use crate::{
    Catalog, CatalogLimits, CatalogOrigin, Components, FileSpec, Layout, Verified, VerifyError,
    check_entry_id, components::Busy, layout::FILES_FOLDER, lock::Held, receipt::Receipt,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
};

/// An installed entry that is in use, from [`Components::open_for_use`].
///
/// While it lives, the entry and every entry it depends on stay as they are: removing,
/// updating, repairing or finishing a change of them is refused with an error that says
/// they are in use ([`RemoveError::InUse`](crate::RemoveError::InUse),
/// [`InstallError::InUse`](crate::InstallError::InUse)), also in another process. A
/// clean-up leaves them alone. The hold is a lock of the operating system: when the process
/// that holds it ends, also by a crash, it is gone, and nothing stays locked.
#[derive(Debug)]
pub struct InUse {
    id: String,
    files: PathBuf,
    verified: Verified,
    receipt: Receipt,
    entries: Vec<String>,
    _locks: Vec<Held>,
}

impl InUse {
    /// Opens the installed entry whose files are in `folder` for use, for a program that
    /// knows the folder of an entry and not the components it belongs to: `folder` is
    /// `<root>/installed/<id>/files`, as [`Library::files_folder`](crate::Library::files_folder)
    /// and [`InUse::files_folder`] name it. Any other folder holds no installed entry
    /// ([`VerifyError::NotInstalled`]).
    ///
    /// The entry is checked and held as [`Components::open_for_use`] does it. Its receipt is
    /// read with `limits`, which have to allow what the entry was installed with. Nothing is
    /// made below the root, and no change a crash interrupted is finished.
    pub fn of_folder(folder: &Path, limits: CatalogLimits) -> Result<Self, VerifyError> {
        let part = |path: Option<&Path>| {
            path.and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
        };
        let entry = folder.parent();
        let installed = entry.and_then(Path::parent);
        let is_place = part(Some(folder)).as_deref() == Some(FILES_FOLDER)
            && part(installed).as_deref() == Some("installed");
        // A folder that is no place of an entry is named by its last part only: the folders
        // above it may hold the name of the person.
        let id = part(if is_place { entry } else { Some(folder) }).unwrap_or_default();
        let not_installed = || VerifyError::NotInstalled { id: id.clone() };
        let root = installed
            .and_then(Path::parent)
            .filter(|_| is_place)
            .ok_or_else(not_installed)?;
        let layout = Layout::resolve(root).map_err(|_| not_installed())?;
        // The catalog says what can be installed; an entry that is installed is known by its
        // receipt alone.
        let catalog = Catalog::from_entries(0, Vec::new(), &limits).map_err(|_| not_installed())?;
        Components {
            layout,
            limits,
            catalog: RwLock::new((Arc::new(catalog), CatalogOrigin::BuiltIn)),
            busy: Mutex::new(Busy::default()),
        }
        .open_for_use(&id)
    }

    /// The id of the entry.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The installed version. For an entry of the library it is the revision of its source.
    pub fn version(&self) -> &str {
        &self.receipt.version
    }

    /// Where the installed version came from; none for one installed by an earlier build,
    /// which did not note it.
    pub fn source(&self) -> Option<&str> {
        self.receipt.source.as_deref()
    }

    /// The files of the entry, as its receipt lists them; the check before use found every
    /// one of them as listed. Their paths are below [`InUse::files_folder`].
    pub fn files(&self) -> &[FileSpec] {
        &self.receipt.files
    }

    /// The folder of the files of the entry. Read them only while this value lives.
    pub fn files_folder(&self) -> &Path {
        &self.files
    }

    /// What the check before use found for the entry itself: the number of its files and
    /// their size.
    pub fn verified(&self) -> &Verified {
        &self.verified
    }

    /// The entry and the entries it depends on, all of them checked and held, the entry
    /// first.
    pub fn entries(&self) -> &[String] {
        &self.entries
    }
}

impl Components {
    /// Opens the installed entry `id` for use.
    ///
    /// The entry and every entry its receipt depends on, at any depth, are held for use
    /// (refused with [`VerifyError::Busy`] while one of them is being changed), and every
    /// file of each is checked against the size and SHA-256 checksum of its receipt (see
    /// [`Components::verify`]). Only if all of them pass is the entry handed out; one that
    /// does not is shown as damaged from then on. Read the files only while the returned
    /// value lives, and from [`InUse::files_folder`].
    pub fn open_for_use(&self, id: &str) -> Result<InUse, VerifyError> {
        check_entry_id(id, usize::MAX).map_err(|fault| VerifyError::InvalidId {
            id: id.to_owned(),
            fault,
        })?;
        let mut entries = vec![id.to_owned()];
        let mut locks = Vec::new();
        let mut first = None;
        let mut index = 0;
        while let Some(current) = entries.get(index).cloned() {
            locks.push(self.hold_for_use(&current)?);
            let (verified, receipt) = self.verify_held(&current)?;
            for dependency in &receipt.depends_on {
                if !entries.contains(dependency) {
                    entries.push(dependency.clone());
                }
            }
            first.get_or_insert((verified, receipt));
            index += 1;
        }
        let (verified, receipt) =
            first.ok_or_else(|| VerifyError::NotInstalled { id: id.to_owned() })?;
        let files = self
            .files_folder(id)
            .map_err(|fault| VerifyError::InvalidId {
                id: id.to_owned(),
                fault,
            })?;
        Ok(InUse {
            id: id.to_owned(),
            files,
            verified,
            receipt,
            entries,
            _locks: locks,
        })
    }
}
