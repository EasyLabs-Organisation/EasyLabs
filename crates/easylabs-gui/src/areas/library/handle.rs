//! What the area does with the results of its background tasks and with the commands of
//! its panes.

use super::{
    Command, Library, Outcome,
    failure::Failure,
    fit::{Knowledge, accepting_profile},
    preview::Purpose,
    shown::{Address, visible},
    words::Words,
    work::{self, Done, InstallJob, Kind},
};
use crate::areas::{AreaContext, ShellRequest};
use easylabs_components::{CatalogUpdate, InstallOptions};
use easylabs_workbench::{PaneKind, TaskId, TaskPoll};
use std::{sync::Arc, time::Duration};

/// What the area knows of the computer.
pub(crate) fn knowledge(library: &Library) -> Knowledge {
    if library.runs(|kind| *kind == Kind::Detect) {
        return Knowledge::Detecting;
    }
    library
        .machine
        .as_ref()
        .map_or(Knowledge::NotDetected, |machine| machine.knowledge.clone())
}

/// Collects the results of the tasks that ended.
pub(crate) fn poll(library: &mut Library, ctx: &mut AreaContext<'_>) {
    let mut index = 0;
    while index < library.running.len() {
        match library.running[index].handle.poll() {
            TaskPoll::Running(progress) => {
                library.running[index].progress = progress;
                index += 1;
            }
            TaskPoll::Done(result) => {
                let running = library.running.remove(index);
                match result {
                    Ok(done) => take(library, done, ctx),
                    Err(failure) => failed_task(library, &running.kind, Failure::Task(failure)),
                }
            }
            TaskPoll::Cancelled | TaskPoll::Collected => {
                library.running.remove(index);
            }
        }
    }
}

/// A task that ended without its result, for example after a panic.
fn failed_task(library: &mut Library, kind: &Kind, failure: Failure) {
    match kind {
        Kind::Install { id } | Kind::Preview { id } | Kind::Remove { id } | Kind::Verify { id } => {
            library.outcome = Some((id.clone(), Outcome::Failed(failure)));
        }
        Kind::CatalogLoad => library.catalog_outcome = Some(Err(failure)),
        Kind::Open => library.shelf_failure = Some(failure),
        Kind::Detect | Kind::Link => library.machine_failure = Some(failure),
        Kind::Save => library.settings_failure = Some(failure),
    }
}

/// The name of the entry `id` for people, from the catalog in use.
pub(crate) fn name_of(library: &Library, id: &str, words: Option<&Words<'_>>) -> String {
    let title = library
        .shelf
        .as_ref()
        .and_then(|shelf| shelf.catalog.entry(id))
        .map(|entry| match words {
            Some(words) => entry.title.get(words.language()).to_owned(),
            None => entry.title.en.clone(),
        });
    visible(&title.unwrap_or_else(|| id.to_owned()), false)
}

fn take(library: &mut Library, done: Done, ctx: &mut AreaContext<'_>) {
    let words = Words::new(ctx.texts).ok();
    let announce = |ctx: &mut AreaContext<'_>, key: &str, args: &[(&str, &str)]| {
        if let Some(words) = &words {
            ctx.request(ShellRequest::Announce(words.f(key, args)));
        }
    };
    match done {
        Done::Opened {
            settings,
            settings_error,
            shelf,
        } => {
            library.settings = settings;
            library.settings_failure = settings_error.map(Failure::Library);
            set_shelf(library, shelf);
        }
        Done::Reopened { shelf } => set_shelf(library, shelf),
        Done::CatalogLoaded { result, shelf } => {
            if let Some(shelf) = shelf {
                library.shelf = Some(shelf);
            }
            let key = match &result {
                Ok(CatalogUpdate::Updated { .. }) => "announce.catalog_updated",
                Ok(CatalogUpdate::UpToDate { .. }) => "announce.catalog_up_to_date",
                Err(_) => "announce.catalog_failed",
            };
            announce(ctx, key, &[]);
            library.catalog_outcome = Some(result);
        }
        Done::Installed { id, result, shelf } => {
            if let Some(shelf) = shelf {
                library.shelf = Some(shelf);
            }
            let name = name_of(library, &id, words.as_ref());
            let key = match &result {
                Ok(_) => "announce.installed",
                Err(failure) if failure.is_cancel() => "announce.cancelled",
                Err(_) => "announce.install_failed",
            };
            announce(ctx, key, &[("name", &name)]);
            library.preview = None;
            library.outcome = Some((
                id,
                match result {
                    Ok(installed) => Outcome::Installed(installed),
                    Err(failure) => Outcome::Failed(failure),
                },
            ));
        }
        Done::Previewed { result } => match result {
            Ok(preview) => {
                announce(ctx, "announce.preview_ready", &[]);
                library.preview = Some(preview);
            }
            Err(failure) => {
                let id = library.view.selected.clone().unwrap_or_default();
                library.outcome = Some((id, Outcome::Failed(failure)));
            }
        },
        Done::Removed { id, result, shelf } => {
            if let Some(shelf) = shelf {
                library.shelf = Some(shelf);
            }
            let name = name_of(library, &id, words.as_ref());
            let key = if result.is_ok() {
                "announce.removed"
            } else {
                "announce.remove_failed"
            };
            announce(ctx, key, &[("name", &name)]);
            library.preview = None;
            library.outcome = Some((
                id,
                match result {
                    Ok(removal) => Outcome::Removed(removal),
                    Err(failure) => Outcome::Failed(failure),
                },
            ));
        }
        Done::Verified { id, result } => {
            library.outcome = Some((
                id,
                match result {
                    Ok(verified) => Outcome::Verified(verified),
                    Err(failure) => Outcome::Failed(failure),
                },
            ));
        }
        Done::Detected { machine, shelf } => {
            if let Some(shelf) = shelf {
                library.shelf = Some(shelf);
            }
            library.machine = Some(*machine);
            library.machine_failure = None;
            announce(ctx, "announce.detected", &[]);
        }
        Done::Saved { result } => {
            library.settings_failure = result.err();
        }
        Done::LinkOpened { result } => {
            library.machine_failure = result.err();
        }
    }
}

fn set_shelf(library: &mut Library, shelf: Result<work::Shelf, Failure>) {
    match shelf {
        Ok(shelf) => {
            library.shelf = Some(shelf);
            library.shelf_failure = None;
        }
        Err(failure) => {
            library.shelf = None;
            library.shelf_failure = Some(failure);
        }
    }
}

/// Asks the task `task` of the area to stop; `false` if it is not one of the area.
pub(crate) fn cancel(library: &mut Library, task: TaskId) -> bool {
    let Some(running) = library
        .running
        .iter()
        .find(|running| running.handle.id() == task)
    else {
        return false;
    };
    if let Some(signal) = &running.cancel {
        signal.cancel();
    }
    running.handle.cancel();
    true
}

/// Does what the panes asked for this frame.
pub(crate) fn run_commands(
    library: &mut Library,
    commands: Vec<Command>,
    ctx: &mut AreaContext<'_>,
) {
    let turns = library.turns(Arc::clone(&ctx.services.library.space));
    for command in commands {
        let shelf = library.shelf.clone();
        let components = shelf.as_ref().map(|shelf| Arc::clone(&shelf.components));
        match command {
            Command::LoadCatalog => {
                if let Some(components) = components {
                    library.catalog_outcome = None;
                    let source = Arc::clone(&ctx.services.components);
                    let running = work::spawn_catalog_load(
                        ctx.tasks,
                        components,
                        source,
                        knowledge(library),
                        turns.clone(),
                    );
                    library.running.push(running);
                }
            }
            Command::Install { offer, name } => {
                if let Some(components) = components {
                    let known = knowledge(library);
                    let options = InstallOptions {
                        profile: known.profile().cloned().unwrap_or_else(accepting_profile),
                        allow_unsuitable: library.view.allow_unsuitable,
                    };
                    library.outcome = None;
                    let job = InstallJob {
                        components,
                        source: Arc::clone(&ctx.services.components),
                        offer: *offer,
                        options,
                        name,
                        knowledge: known,
                    };
                    library
                        .running
                        .push(work::spawn_install(ctx.tasks, job, turns.clone()));
                }
            }
            Command::Preview { id, purpose } => {
                if let Some(shelf) = &shelf {
                    let receipt = receipt_files(shelf, &id, purpose);
                    library.outcome = None;
                    library.preview = None;
                    library.running.push(work::spawn_preview(
                        ctx.tasks,
                        Arc::clone(&shelf.components),
                        id,
                        purpose,
                        receipt,
                        turns.clone(),
                    ));
                }
            }
            Command::DropPreview => library.preview = None,
            Command::Remove { id, name } => {
                if let Some(components) = components {
                    library.outcome = None;
                    let known = knowledge(library);
                    library.running.push(work::spawn_remove(
                        ctx.tasks,
                        components,
                        id,
                        name,
                        known,
                        turns.clone(),
                    ));
                }
            }
            Command::Verify { id, name } => {
                if let Some(components) = components {
                    library.outcome = None;
                    library.running.push(work::spawn_verify(
                        ctx.tasks,
                        components,
                        id,
                        name,
                        turns.clone(),
                    ));
                }
            }
            Command::Cancel(task) => {
                cancel(library, task);
            }
            Command::Detect => {
                let limit = Duration::from_secs(library.settings.detect_seconds);
                library.running.push(work::spawn_detect(
                    ctx.tasks,
                    Arc::clone(&library.detector),
                    limit,
                    components,
                    turns.clone(),
                ));
            }
            Command::Settings(settings) => {
                let bounds_changed = settings.limits_profile != library.settings.limits_profile;
                library.settings = settings;
                library.running.push(work::spawn_save(
                    ctx.tasks,
                    ctx.services.home.root(),
                    &library.settings,
                ));
                if bounds_changed {
                    library.running.push(work::spawn_reopen(
                        ctx.tasks,
                        ctx.services.home.clone(),
                        library.settings.clone(),
                        knowledge(library),
                        turns.clone(),
                    ));
                }
            }
            Command::OpenLink(address) => {
                if Address::may_open(&address) {
                    library.running.push(work::spawn_open_link(
                        ctx.tasks,
                        Arc::clone(&ctx.services.opener),
                        address,
                    ));
                } else {
                    library.machine_failure = Some(Failure::Library(
                        super::error::LibraryError::AddressRefused {
                            address: visible(&address, false),
                        },
                    ));
                }
            }
            Command::DismissOutcome => library.outcome = None,
            Command::ShowDetails => {
                ctx.request(ShellRequest::ShowPane(PaneKind::BlockDetail));
            }
            Command::Reopen => {
                library.shelf_failure = None;
                library.running.push(work::spawn_reopen(
                    ctx.tasks,
                    ctx.services.home.clone(),
                    library.settings.clone(),
                    knowledge(library),
                    turns.clone(),
                ));
            }
        }
    }
}

/// The file list of the installed version of `id`, where the area knows it: when the
/// entry is installed and up to date, its receipt lists what the catalog lists.
fn receipt_files(
    shelf: &work::Shelf,
    id: &str,
    purpose: Purpose,
) -> Option<Vec<easylabs_components::FileSpec>> {
    let status = shelf.statuses.iter().find(|status| status.id == id)?;
    let up_to_date = matches!(
        status.state,
        easylabs_components::EntryState::Installed { .. }
    );
    let published = shelf
        .catalog
        .entry(id)
        .filter(|entry| entry.availability == easylabs_components::Availability::Published)?;
    (up_to_date && purpose != Purpose::Repair).then(|| published.files.clone())
}
