//! The background work of "Models & data": opening the library, loading, deleting,
//! asking the sources and showing a folder or a page. Each runs as a task of the window,
//! never in a frame, and brings back the state of the library as the disk says afterwards.

use crate::{
    areas::library::failure::Failure,
    services::{ExternalOpener, LibraryNetwork},
};
use easylabs_components::{
    Agreement, CancelSignal, CatalogLimits, Deleted, Library as ModelLibrary, LibraryCatalog,
    LibraryKind, LibraryLimits, LibraryView, Loaded, SourceCheck,
};
use easylabs_workbench::{Arg, EasyLabsHome, Msg, Progress, TaskHandle, TaskRunner};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

/// The bounds of the library of the program. The catalog ships with the program; the
/// bounds leave room for its largest entry and stop anything far beyond it.
pub(crate) fn limits() -> LibraryLimits {
    LibraryLimits {
        catalog: CatalogLimits {
            max_catalog_bytes: 1024 * 1024,
            max_entries: 256,
            max_files_per_entry: 64,
            max_file_bytes: 8 * 1024 * 1024 * 1024,
            max_dependencies: 8,
            max_name_bytes: 128,
            max_path_bytes: 512,
            max_text_bytes: 4096,
        },
        max_entry_bytes: 8 * 1024 * 1024 * 1024,
        max_redirects: 5,
        max_answer_bytes: 1024 * 1024,
        // A disk filled to the last byte troubles the whole computer.
        space_reserve_bytes: 512 * 1024 * 1024,
    }
}

/// Whether `catalog` has a model that can be loaded.
pub(crate) fn has_models(catalog: &LibraryCatalog) -> bool {
    catalog
        .entries()
        .iter()
        .any(|entry| entry.kind == LibraryKind::Model && entry.is_released())
}

/// Whether the library that ships with the program has a model that can be loaded.
pub(crate) fn ships_models() -> bool {
    LibraryCatalog::built_in(&limits().catalog).is_ok_and(|catalog| has_models(&catalog))
}

/// The name of the folder of the library in the EasyLabs folder.
pub(crate) const FOLDER: &str = "library";

/// The folder of the library in the EasyLabs folder, beside the components.
pub(crate) fn folder(home: &EasyLabsHome) -> PathBuf {
    home.root().join(FOLDER)
}

/// The library and what it holds now.
#[derive(Clone)]
pub(crate) struct Snapshot {
    /// Counts up with every reading: of two, the one with the higher number began later and
    /// knows of everything that had ended when it began.
    pub(crate) number: u64,
    pub(crate) view: LibraryView,
    /// The bytes still free on the disk of the library, if the system tells.
    pub(crate) free: Option<u64>,
}

fn snapshot(library: &ModelLibrary, network: &LibraryNetwork) -> Snapshot {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Snapshot {
        // Taken before the reading begins: the fields are worked out in this order.
        number: NEXT.fetch_add(1, Ordering::SeqCst),
        view: library.view(),
        free: network.space.available_bytes(library.layout().root()).ok(),
    }
}

/// What a task brought back.
pub(crate) enum Done {
    Opened(Result<(Arc<ModelLibrary>, Snapshot), Failure>),
    Loaded {
        id: String,
        result: Result<Loaded, Failure>,
        snapshot: Snapshot,
    },
    Deleted {
        id: String,
        result: Result<Deleted, Failure>,
        snapshot: Snapshot,
    },
    Checked {
        results: Vec<(String, Result<SourceCheck, Failure>)>,
        snapshot: Snapshot,
    },
    Shown(Result<(), Failure>),
}

/// What a running task is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Open,
    Load { id: String },
    Delete { id: String },
    Check,
    Show,
}

/// A task that has not been collected yet.
pub(crate) struct Running {
    pub(crate) kind: Kind,
    pub(crate) handle: TaskHandle<Done>,
    /// Stops a load between two blocks of bytes.
    pub(crate) cancel: Option<CancelSignal>,
    /// The latest progress the task reported.
    pub(crate) progress: Option<Progress>,
}

impl Running {
    fn new(kind: Kind, handle: TaskHandle<Done>, cancel: Option<CancelSignal>) -> Self {
        Self {
            kind,
            handle,
            cancel,
            progress: None,
        }
    }
}

/// Opens the library below the EasyLabs folder with `catalog`, or else with the catalog
/// that ships.
pub(crate) fn spawn_open(
    tasks: &TaskRunner,
    home: EasyLabsHome,
    network: LibraryNetwork,
    catalog: Option<LibraryCatalog>,
) -> Running {
    let handle = tasks.spawn(Msg::new("library_task.library"), false, move |_| {
        let limits = limits();
        let opened = catalog
            .map_or_else(|| LibraryCatalog::built_in(&limits.catalog), Ok)
            .map_err(|error| Failure::Models(error.into()))
            .and_then(|catalog| {
                ModelLibrary::open(folder(&home), catalog, limits).map_err(Failure::Models)
            })
            .map(|library| {
                let snapshot = snapshot(&library, &network);
                (Arc::new(library), snapshot)
            });
        Ok(Done::Opened(opened))
    });
    Running::new(Kind::Open, handle, None)
}

/// Loads the entry the person agreed to, with progress and a way to stop.
pub(crate) fn spawn_load(
    tasks: &TaskRunner,
    library: Arc<ModelLibrary>,
    agreement: Agreement,
    name: String,
    network: LibraryNetwork,
) -> Running {
    let id = agreement.id().to_owned();
    let cancel = CancelSignal::new();
    let signal = cancel.clone();
    let label = Msg::new("library_task.load").with("name", Arg::Text(name));
    let kind = Kind::Load { id: id.clone() };
    let handle = tasks.spawn(label, true, move |task| {
        let mut progress = |report: &easylabs_components::LoadProgress| {
            task.report(
                report.progress.bytes_done,
                Some(report.progress.bytes_total),
                None,
            );
            if task.is_cancelled() {
                signal.cancel();
            }
        };
        if task.is_cancelled() {
            signal.cancel();
        }
        let result = library
            .load(
                &agreement,
                network.transport.as_ref(),
                network.space.as_ref(),
                &mut progress,
                &signal,
            )
            .map_err(Failure::Models);
        Ok(Done::Loaded {
            id,
            result,
            snapshot: snapshot(&library, &network),
        })
    });
    Running::new(kind, handle, Some(cancel))
}

/// Deletes a loaded entry.
pub(crate) fn spawn_delete(
    tasks: &TaskRunner,
    library: Arc<ModelLibrary>,
    id: String,
    name: String,
    network: LibraryNetwork,
) -> Running {
    let label = Msg::new("library_task.delete").with("name", Arg::Text(name));
    let kind = Kind::Delete { id: id.clone() };
    let handle = tasks.spawn(label, false, move |_| {
        let result = library.delete(&id).map_err(Failure::Models);
        Ok(Done::Deleted {
            id,
            result,
            snapshot: snapshot(&library, &network),
        })
    });
    Running::new(kind, handle, None)
}

/// Asks the source of each of `ids` which revision it offers now. Nothing is loaded.
pub(crate) fn spawn_check(
    tasks: &TaskRunner,
    library: Arc<ModelLibrary>,
    ids: Vec<String>,
    network: LibraryNetwork,
) -> Running {
    let handle = tasks.spawn(Msg::new("library_task.sources"), true, move |task| {
        let mut results = Vec::new();
        for id in ids {
            if task.is_cancelled() {
                break;
            }
            let result = library
                .check_source(&id, network.transport.as_ref())
                .map_err(Failure::Models);
            results.push((id, result));
        }
        Ok(Done::Checked {
            results,
            snapshot: snapshot(&library, &network),
        })
    });
    Running::new(Kind::Check, handle, None)
}

/// Hands `target` to the opener of the system: the folder of a loaded entry, or a web
/// address (`link`) that was checked before.
pub(crate) fn spawn_show(
    tasks: &TaskRunner,
    opener: Arc<dyn ExternalOpener>,
    target: PathBuf,
    link: bool,
) -> Running {
    let label = if link {
        "library_task.open_link"
    } else {
        "library_task.folder"
    };
    let handle = tasks.spawn(Msg::new(label), false, move |_| {
        Ok(Done::Shown(
            if link {
                opener.open_web_page(&target.to_string_lossy())
            } else {
                opener.show_folder(&target)
            }
            .map_err(Failure::Opener),
        ))
    });
    Running::new(Kind::Show, handle, None)
}

/// Shows the folder of the loaded entry `id` with the opener of the system. The folder is
/// looked up in the task, since that reads the disk.
pub(crate) fn spawn_show_files(
    tasks: &TaskRunner,
    library: Arc<ModelLibrary>,
    opener: Arc<dyn ExternalOpener>,
    id: String,
) -> Running {
    let handle = tasks.spawn(Msg::new("library_task.folder"), false, move |_| {
        let shown = match library.files_folder(&id) {
            Some(folder) => opener.show_folder(&folder).map_err(Failure::Opener),
            None => Err(super::not_in_place(&id)),
        };
        Ok(Done::Shown(shown))
    });
    Running::new(Kind::Show, handle, None)
}
