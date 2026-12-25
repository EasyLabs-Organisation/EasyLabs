//! The background work of the area: every file operation, every call of a source and the
//! detection run here, never in a frame. Operations on the components take turns, so that
//! an install queued behind a catalog load sees the catalog that load brought.

pub(crate) use super::side_work::{Machine, spawn_detect, spawn_open_link, spawn_save};
use super::{
    error::LibraryError,
    failure::Failure,
    fit::{Knowledge, accepting_profile},
    preview::{Preview, Purpose, preview},
    settings::LibrarySettings,
};
use easylabs_components::{
    CancelSignal, Catalog, CatalogOrigin, CatalogUpdate, Components, EntryStatus, FileSpec,
    FreeSpace, HardwareProfile, InstallOptions, Installed, Offer, Removal, Source, Verified,
};
use easylabs_workbench::{Arg, EasyLabsHome, Msg, Progress, TaskHandle, TaskRunner};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

/// What is read from the folder of the components.
#[derive(Clone)]
pub(crate) struct Shelf {
    /// The components, shared with the background tasks.
    pub(crate) components: Arc<Components>,
    /// The catalog in use.
    pub(crate) catalog: Arc<Catalog>,
    /// Where it came from.
    pub(crate) origin: CatalogOrigin,
    /// The state of every entry, in catalog order.
    pub(crate) statuses: Vec<EntryStatus>,
    /// The free space of the disk of the components when the states were read, in MiB;
    /// `None` if it could not be measured.
    pub(crate) free_disk_mib: Option<u64>,
}

/// What a background task of the area brought back.
pub(crate) enum Done {
    /// The settings were read and the components opened.
    Opened {
        settings: LibrarySettings,
        settings_error: Option<LibraryError>,
        shelf: Result<Shelf, Failure>,
    },
    /// The components were opened again under other bounds.
    Reopened { shelf: Result<Shelf, Failure> },
    /// The catalog of the source was asked for.
    CatalogLoaded {
        result: Result<CatalogUpdate, Failure>,
        shelf: Option<Shelf>,
    },
    /// An install ran (also an update or a repair).
    Installed {
        id: String,
        result: Result<Installed, Failure>,
        shelf: Option<Shelf>,
    },
    /// A preview of a change was worked out.
    Previewed { result: Result<Preview, Failure> },
    /// A removal ran.
    Removed {
        id: String,
        result: Result<Removal, Failure>,
        shelf: Option<Shelf>,
    },
    /// The files of an entry were checked.
    Verified {
        id: String,
        result: Result<Verified, Failure>,
    },
    /// The computer was detected.
    Detected {
        machine: Box<Machine>,
        shelf: Option<Shelf>,
    },
    /// The settings were written.
    Saved { result: Result<(), Failure> },
    /// An address was handed to the opener.
    LinkOpened { result: Result<(), Failure> },
}

/// What a running task is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Open,
    CatalogLoad,
    Install { id: String },
    Preview { id: String },
    Remove { id: String },
    Verify { id: String },
    Detect,
    Save,
    Link,
}

/// A task of the area that has not been collected yet.
pub(crate) struct Running {
    pub(crate) kind: Kind,
    pub(crate) handle: TaskHandle<Done>,
    /// The signal that stops an install between two blocks of bytes.
    pub(crate) cancel: Option<CancelSignal>,
    /// The latest progress the task reported, kept when it is polled.
    pub(crate) progress: Option<Progress>,
}

/// What the background work of the components shares: the lock by which its operations
/// take turns, and the way to ask how much room is left on the disk of the components.
#[derive(Clone)]
pub(crate) struct Turns {
    /// Held by one operation on the components at a time.
    pub(crate) lock: Arc<Mutex<()>>,
    /// Tells how much room is left on a disk.
    pub(crate) space: Arc<dyn FreeSpace>,
}

pub(super) fn take_turn(turns: &Turns) -> std::sync::MutexGuard<'_, ()> {
    turns.lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the computer has, as far as `knowledge` tells, with the free space of the disk of
/// `components` measured now; while the computer is unknown, a computer that every other
/// requirement accepts.
pub(super) fn measured_profile(
    components: &Components,
    knowledge: &Knowledge,
    space: &dyn FreeSpace,
) -> HardwareProfile {
    let mut profile = knowledge
        .profile()
        .cloned()
        .unwrap_or_else(accepting_profile);
    profile.free_disk_mib = space
        .available_bytes(components.layout().root())
        .ok()
        .map(|bytes| bytes / (1024 * 1024));
    profile
}

/// The shelf of `components` as the disk says now.
pub(super) fn shelf_of(
    components: Arc<Components>,
    knowledge: &Knowledge,
    space: &dyn FreeSpace,
) -> Shelf {
    let profile = measured_profile(&components, knowledge, space);
    let statuses = components.statuses(&profile);
    Shelf {
        free_disk_mib: profile.free_disk_mib,
        catalog: components.catalog(),
        origin: components.catalog_origin(),
        components,
        statuses,
    }
}

/// Reads the settings of the area from the EasyLabs folder `root`.
fn read_settings(root: &Path) -> (LibrarySettings, Option<LibraryError>) {
    let path = LibrarySettings::path(root);
    if !path.exists() {
        return (LibrarySettings::default(), None);
    }
    // The file holds a handful of values; a file far larger than that is not one.
    match easylabs_ir::read_bounded(&path, easylabs_ir::MAX_JSON_BYTES as u64) {
        Ok(bytes) => match LibrarySettings::from_bytes(&bytes) {
            Ok(settings) => (settings, None),
            Err(error) => (LibrarySettings::default(), Some(error)),
        },
        Err(error) => (
            LibrarySettings::default(),
            Some(LibraryError::SettingsUnreadable {
                detail: error.to_string(),
            }),
        ),
    }
}

/// Opens the components below the EasyLabs folder with the catalog that ships, under the
/// bounds of `settings`.
fn open_shelf(
    home: &EasyLabsHome,
    settings: &LibrarySettings,
    knowledge: &Knowledge,
    space: &dyn FreeSpace,
) -> Result<Shelf, Failure> {
    let memory = knowledge.profile().map_or(0, |profile| profile.memory_mib);
    let limits = settings.catalog_limits(memory);
    let built_in = Catalog::built_in(&limits).map_err(Failure::Catalog)?;
    let components =
        Components::open(home.components_folder(), built_in, limits).map_err(Failure::Store)?;
    Ok(shelf_of(Arc::new(components), knowledge, space))
}

/// Reads the settings and opens the components.
pub(crate) fn spawn_open(tasks: &TaskRunner, home: EasyLabsHome, turns: Turns) -> Running {
    let handle = tasks.spawn(Msg::new("library_task.read"), false, move |_| {
        let _turn = take_turn(&turns);
        let (settings, settings_error) = read_settings(home.root());
        let shelf = open_shelf(
            &home,
            &settings,
            &Knowledge::NotDetected,
            turns.space.as_ref(),
        );
        Ok(Done::Opened {
            settings,
            settings_error,
            shelf,
        })
    });
    Running {
        kind: Kind::Open,
        handle,
        cancel: None,
        progress: None,
    }
}

/// Opens the components again, under the bounds of `settings`.
pub(crate) fn spawn_reopen(
    tasks: &TaskRunner,
    home: EasyLabsHome,
    settings: LibrarySettings,
    knowledge: Knowledge,
    turns: Turns,
) -> Running {
    let handle = tasks.spawn(Msg::new("library_task.read"), false, move |_| {
        let _turn = take_turn(&turns);
        Ok(Done::Reopened {
            shelf: open_shelf(&home, &settings, &knowledge, turns.space.as_ref()),
        })
    });
    Running {
        kind: Kind::Open,
        handle,
        cancel: None,
        progress: None,
    }
}

/// Asks the source for its catalog.
pub(crate) fn spawn_catalog_load(
    tasks: &TaskRunner,
    components: Arc<Components>,
    source: Arc<dyn Source + Send + Sync>,
    knowledge: Knowledge,
    turns: Turns,
) -> Running {
    let handle = tasks.spawn(Msg::new("library_task.catalog"), false, move |_| {
        let _turn = take_turn(&turns);
        let result = components
            .check_for_updates(source.as_ref())
            .map_err(Failure::Update);
        Ok(Done::CatalogLoaded {
            result,
            shelf: Some(shelf_of(components, &knowledge, turns.space.as_ref())),
        })
    });
    Running {
        kind: Kind::CatalogLoad,
        handle,
        cancel: None,
        progress: None,
    }
}

/// An install the person agreed to.
pub(crate) struct InstallJob {
    /// The components to install into.
    pub(crate) components: Arc<Components>,
    /// Where the files come from.
    pub(crate) source: Arc<dyn Source + Send + Sync>,
    /// Exactly what was agreed to.
    pub(crate) offer: Offer,
    /// The computer and whether an entry that does not fit may be installed.
    pub(crate) options: InstallOptions,
    /// The name of the entry, for the status bar.
    pub(crate) name: String,
    /// What is known of the computer, to read the states again afterwards.
    pub(crate) knowledge: Knowledge,
}

/// Installs exactly the offer of `job`, the offer the person agreed to.
pub(crate) fn spawn_install(tasks: &TaskRunner, job: InstallJob, turns: Turns) -> Running {
    let InstallJob {
        components,
        source,
        offer,
        mut options,
        name,
        knowledge,
    } = job;
    let cancel = CancelSignal::new();
    let signal = cancel.clone();
    let id = offer.id().to_owned();
    let label = Msg::new("library_task.install").with("name", Arg::Text(name));
    let handle = tasks.spawn(label, true, move |task| {
        let _turn = take_turn(&turns);
        let mut progress = |progress: &easylabs_components::Progress| {
            task.report(progress.bytes_done, Some(progress.bytes_total), None);
            if task.is_cancelled() {
                signal.cancel();
            }
        };
        if task.is_cancelled() {
            signal.cancel();
        }
        // The room on the disk as it is now, not as it was when the states were read.
        options.profile.free_disk_mib =
            measured_profile(&components, &knowledge, turns.space.as_ref()).free_disk_mib;
        let result = components
            .install(&offer, source.as_ref(), &options, &mut progress, &signal)
            .map_err(Failure::Install);
        Ok(Done::Installed {
            id: offer.id().to_owned(),
            result,
            shelf: Some(shelf_of(components, &knowledge, turns.space.as_ref())),
        })
    });
    Running {
        kind: Kind::Install { id },
        handle,
        cancel: Some(cancel),
        progress: None,
    }
}

/// Works out what `purpose` does to the folder of `id`.
pub(crate) fn spawn_preview(
    tasks: &TaskRunner,
    components: Arc<Components>,
    id: String,
    purpose: Purpose,
    receipt: Option<Vec<FileSpec>>,
    turns: Turns,
) -> Running {
    let kind = Kind::Preview { id: id.clone() };
    let handle = tasks.spawn(Msg::new("library_task.preview"), true, move |_| {
        let _turn = take_turn(&turns);
        let result =
            preview(&components, &id, purpose, receipt.as_deref()).map_err(Failure::Library);
        Ok(Done::Previewed { result })
    });
    Running {
        kind,
        handle,
        cancel: None,
        progress: None,
    }
}

/// Removes the entry `id`.
pub(crate) fn spawn_remove(
    tasks: &TaskRunner,
    components: Arc<Components>,
    id: String,
    name: String,
    knowledge: Knowledge,
    turns: Turns,
) -> Running {
    let kind = Kind::Remove { id: id.clone() };
    let label = Msg::new("library_task.remove").with("name", Arg::Text(name));
    let handle = tasks.spawn(label, false, move |_| {
        let _turn = take_turn(&turns);
        let result = components.remove(&id).map_err(Failure::Remove);
        Ok(Done::Removed {
            id,
            result,
            shelf: Some(shelf_of(components, &knowledge, turns.space.as_ref())),
        })
    });
    Running {
        kind,
        handle,
        cancel: None,
        progress: None,
    }
}

/// Checks the files of the installed entry `id` against their checksums.
pub(crate) fn spawn_verify(
    tasks: &TaskRunner,
    components: Arc<Components>,
    id: String,
    name: String,
    turns: Turns,
) -> Running {
    let kind = Kind::Verify { id: id.clone() };
    let label = Msg::new("library_task.verify").with("name", Arg::Text(name));
    let handle = tasks.spawn(label, false, move |_| {
        let _turn = take_turn(&turns);
        let result = components.verify(&id).map_err(Failure::Verify);
        Ok(Done::Verified { id, result })
    });
    Running {
        kind,
        handle,
        cancel: None,
        progress: None,
    }
}
