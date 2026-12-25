//! What can be done with an entry in the detail pane: the progress of a change that runs,
//! the button that installs the offer shown with the consent before it, and the buttons of
//! an installed entry.

use super::{
    Command, Library, change_view,
    entry_view::dependencies_ready,
    fit::FitVerdict,
    numbers,
    shown::visible,
    widgets,
    words::Words,
    work::{Kind, Shelf},
};
use easylabs_components::{Entry, EntryState, EntryStatus, Mismatch, Offer};
use easylabs_egui_kit::Sign;
use easylabs_egui_kit::{primary_button, progress_row};
use egui::Ui;

/// The offer of `entry` exactly as the pane shows it.
pub(crate) fn shown_offer(shelf: &Shelf, entry: &Entry) -> Offer {
    Offer {
        entry: entry.clone(),
        catalog_revision: shelf.catalog.revision(),
    }
}

/// Whether a change of an entry runs (only one at a time).
pub(crate) fn change_runs(library: &Library) -> bool {
    library.runs(|kind| {
        matches!(
            kind,
            Kind::Install { .. } | Kind::Remove { .. } | Kind::Preview { .. } | Kind::Verify { .. }
        )
    })
}

/// The progress of a running change of `id`, if there is one; returns whether one runs.
fn running_part(
    ui: &mut Ui,
    library: &Library,
    id: &str,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) -> bool {
    for running in &library.running {
        let (key, cancellable) = match &running.kind {
            Kind::Install { id: running_id } if running_id == id => ("progress.install", true),
            Kind::Remove { id: running_id } if running_id == id => ("progress.remove", false),
            Kind::Preview { id: running_id } if running_id == id => ("progress.preview", false),
            Kind::Verify { id: running_id } if running_id == id => ("progress.verify", false),
            _ => continue,
        };
        let fraction = running
            .progress
            .as_ref()
            .and_then(easylabs_workbench::Progress::fraction);
        if running.handle.is_cancelling() {
            widgets::quiet(ui, &words.t("progress.cancelling"));
        }
        if progress_row(ui, &words.t(key), fraction, cancellable) {
            commands.push(Command::Cancel(running.handle.id()));
        }
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn actions_part(
    ui: &mut Ui,
    library: &mut Library,
    shelf: &Shelf,
    entry: &Entry,
    status: &EntryStatus,
    verdict: &FitVerdict,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) {
    if running_part(ui, library, &entry.id, words, commands) {
        return;
    }
    if change_view::preview_part(ui, library, shelf, entry, verdict, words, commands) {
        return;
    }
    let busy = change_runs(library);
    if busy {
        widgets::quiet(ui, &words.t("action.busy"));
    }
    let name = visible(entry.title.get(words.language()), false);
    match &status.state {
        EntryState::NotYetAvailable => widgets::quiet(ui, &words.t("action.not_yet_available")),
        EntryState::NotInstalled | EntryState::NotSuitable { .. } => {
            let ready = dependencies_ready(shelf, entry);
            let agreed = consent_part(ui, library, entry, verdict, words);
            let label = words.f(
                "action.install",
                &[(
                    "size",
                    &numbers::size(entry.total_bytes(), words.language()),
                )],
            );
            let enabled = ready && agreed && !busy;
            let clicked = ui
                .add_enabled_ui(enabled, |ui| primary_button(ui, &label))
                .inner
                .clicked();
            if clicked {
                commands.push(Command::Install {
                    offer: Box::new(shown_offer(shelf, entry)),
                    name,
                });
            }
        }
        EntryState::Loading { .. } => widgets::quiet(ui, &words.t("state.loading_elsewhere")),
        EntryState::Installed { .. }
        | EntryState::UpdateAvailable { .. }
        | EntryState::Damaged { .. } => {
            if let EntryState::Damaged { damage } = &status.state {
                widgets::marked(
                    ui,
                    &super::failure::damage_text(words, damage),
                    Sign::Problem,
                );
            }
            if let Some(text) = change_view::remedy_text(words, status) {
                widgets::marked(ui, &text, Sign::Attention);
            }
            ui.add_enabled_ui(!busy, |ui| {
                widgets::buttons(ui, |ui| {
                    change_view::installed_buttons(ui, entry, status, name, words, commands);
                });
            });
        }
    }
}

/// The text of the consent and the boxes a fit that is not plain asks for; returns
/// whether the person agreed as far as needed.
pub(crate) fn consent_part(
    ui: &mut Ui,
    library: &mut Library,
    entry: &Entry,
    verdict: &FitVerdict,
    words: &Words<'_>,
) -> bool {
    widgets::quiet(
        ui,
        &words.f(
            "offer.consent",
            &[("licence", &visible(&entry.license, false))],
        ),
    );
    match verdict {
        // Too little room on the disk is not overruled: the files could not be written.
        FitVerdict::DoesNotFit { mismatches }
            if mismatches
                .iter()
                .any(|mismatch| matches!(mismatch, Mismatch::DiskSpace { .. })) =>
        {
            false
        }
        FitVerdict::DoesNotFit { .. } => {
            ui.checkbox(
                &mut library.view.allow_unsuitable,
                words.t("consent.unsuitable"),
            );
            library.view.allow_unsuitable
        }
        FitVerdict::Unknown(_) => {
            ui.checkbox(&mut library.view.allow_unknown, words.t("consent.unknown"));
            library.view.allow_unknown
        }
        FitVerdict::Fits | FitVerdict::Tight { .. } => true,
    }
}
