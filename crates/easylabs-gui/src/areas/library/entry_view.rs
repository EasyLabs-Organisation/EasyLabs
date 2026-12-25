//! The detail pane of an entry: everything known before the click, whether it fits, and
//! what can be done with it.

use super::{
    Command, Library, change_view,
    entry_actions::actions_part,
    fit::{self, FitVerdict, Knowledge},
    handle::knowledge,
    list_view::{category_name, state_text},
    numbers,
    shown::{Address, has_hidden, visible},
    widgets,
    words::Words,
    work::{Kind, Shelf},
};
use easylabs_components::{Entry, EntryState, EntryStatus, Mismatch};
use easylabs_egui_kit::Sign;
use easylabs_egui_kit::{ViewState, state_view};
use egui::{ScrollArea, Ui};

/// Draws the detail pane of the entry chosen in the list.
pub(crate) fn show(
    ui: &mut Ui,
    library: &mut Library,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) {
    ScrollArea::vertical()
        .id_salt("easylabs.library.entry")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let Some(shelf) = library.shelf.clone() else {
                return;
            };
            let chosen = library.view.selected.clone();
            let found = chosen.as_deref().and_then(|id| {
                let entry = shelf.catalog.entry(id)?;
                let status = shelf.statuses.iter().find(|status| status.id == id)?;
                Some((entry.clone(), status.clone()))
            });
            match found {
                Some((entry, status)) => {
                    entry_detail(ui, library, &shelf, &entry, &status, words, commands)
                }
                None => {
                    state_view(
                        ui,
                        ViewState::Empty {
                            title: &words.t("detail.none_title"),
                            hint: &words.t("detail.none_hint"),
                            action: None,
                        },
                    );
                }
            }
        });
}

fn entry_detail(
    ui: &mut Ui,
    library: &mut Library,
    shelf: &Shelf,
    entry: &Entry,
    status: &EntryStatus,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) {
    let language = words.language();
    let title = visible(entry.title.get(language), false);
    widgets::details_title(ui, &title);
    widgets::quiet(
        ui,
        &words.f(
            "detail.kind_and_id",
            &[
                ("kind", &category_name(words, entry.category)),
                ("id", &entry.id),
                ("state", &state_text(library, words, status)),
            ],
        ),
    );
    let purpose = entry.purpose.get(language);
    if has_hidden(entry.title.get(language)) || has_hidden(purpose) {
        widgets::marked(ui, &words.t("detail.hidden_characters"), Sign::Attention);
    }
    ui.label(visible(purpose, true));

    let verdict = fit::judge(
        &shelf.catalog,
        &entry.id,
        &status.fit,
        &knowledge(library),
        library.settings.comfortable_percent,
    );
    // The result of the last change comes first. For an entry that is not installed, the
    // offer comes next and the button after it: the click agrees to what stands above. For
    // an installed entry, or while an install runs or a preview is open, what can be done
    // comes before the offer.
    change_view::outcome_part(ui, library, shelf, entry, words, commands);
    let changing = !matches!(
        status.state,
        EntryState::NotInstalled | EntryState::NotSuitable { .. } | EntryState::NotYetAvailable
    ) || library
        .preview
        .as_ref()
        .is_some_and(|preview| preview.id == entry.id)
        || library.runs(|kind| matches!(kind, Kind::Install { id } if *id == entry.id));
    if changing {
        widgets::subheading(ui, &words.t("action.title"));
        actions_part(ui, library, shelf, entry, status, &verdict, words, commands);
    }
    offer_part(ui, shelf, entry, words, commands);
    dependencies_part(ui, library, shelf, entry, words);
    fit_part(ui, library, &verdict, words, commands);
    if !changing {
        widgets::subheading(ui, &words.t("action.title"));
        actions_part(ui, library, shelf, entry, status, &verdict, words, commands);
    }
}

fn offer_part(
    ui: &mut Ui,
    shelf: &Shelf,
    entry: &Entry,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) {
    let language = words.language();
    widgets::subheading(ui, &words.t("offer.title"));
    widgets::fact(
        ui,
        &words.t("offer.version"),
        &visible(&entry.version, false),
    );
    let size = if entry.files.is_empty() {
        words.t("size.none")
    } else {
        words.f(
            "offer.size_value",
            &[
                ("size", &numbers::size(entry.total_bytes(), language)),
                ("bytes", &numbers::grouped(entry.total_bytes(), language)),
            ],
        )
    };
    widgets::fact(ui, &words.t("offer.size"), &size);
    widgets::fact(
        ui,
        &words.t("offer.licence"),
        &visible(&entry.license, true),
    );
    if Address::may_open(&entry.license) && ui.button(words.t("offer.open_licence")).clicked() {
        commands.push(Command::OpenLink(entry.license.clone()));
    }
    address_part(ui, &entry.source, words, commands);
    widgets::fact(
        ui,
        &words.t("offer.revision"),
        &shelf.catalog.revision().to_string(),
    );
    if entry.files.is_empty() {
        widgets::quiet(ui, &words.t("offer.no_files"));
        return;
    }
    widgets::subheading(ui, &words.n("files", entry.files.len() as u64, &[]));
    for file in &entry.files {
        widgets::code_fact(
            ui,
            &visible(&file.path, false),
            &words.f(
                "offer.file",
                &[
                    ("size", &numbers::size(file.bytes, language)),
                    ("bytes", &numbers::grouped(file.bytes, language)),
                    ("sha256", &visible(&file.sha256, false)),
                ],
            ),
        );
    }
    widgets::subheading(ui, &words.t("offer.creates"));
    let folder = words.f("offer.folder", &[("id", &entry.id)]);
    widgets::code_fact(ui, &words.t("offer.creates_folder"), &folder);
    let mut created: Vec<String> = entry
        .files
        .iter()
        .map(|file| format!("files/{}", visible(&file.path, false)))
        .collect();
    created.push("receipt.json".to_owned());
    widgets::code_fact(ui, &words.t("offer.creates_files"), &created.join("\n"));
}

/// An address of the catalog: in full, its real host on its own, warnings, and a button
/// to open it only if it is a plain web address.
fn address_part(ui: &mut Ui, address: &str, words: &Words<'_>, commands: &mut Vec<Command>) {
    let parsed = Address::parse(address);
    widgets::code_fact(ui, &words.t("offer.source"), &visible(address, false));
    let host = if parsed.host.is_empty() {
        words.t("offer.no_host")
    } else {
        visible(&parsed.host, false)
    };
    widgets::fact(ui, &words.t("offer.host"), &host);
    if parsed.has_user {
        widgets::marked(ui, &words.t("offer.user_in_address"), Sign::Attention);
    }
    if parsed.host_is_not_ascii() {
        widgets::marked(ui, &words.t("offer.host_not_ascii"), Sign::Attention);
    }
    if Address::may_open(address) {
        if ui.button(words.t("offer.open_source")).clicked() {
            commands.push(Command::OpenLink(address.to_owned()));
        }
    } else {
        widgets::quiet(ui, &words.t("offer.not_openable"));
    }
}

/// Whether every entry `entry` depends on is installed.
pub(crate) fn dependencies_ready(shelf: &Shelf, entry: &Entry) -> bool {
    entry.depends_on.iter().all(|needed| {
        shelf.statuses.iter().any(|status| {
            status.id == *needed
                && matches!(
                    status.state,
                    EntryState::Installed { .. } | EntryState::UpdateAvailable { .. }
                )
        })
    })
}

fn dependencies_part(
    ui: &mut Ui,
    library: &mut Library,
    shelf: &Shelf,
    entry: &Entry,
    words: &Words<'_>,
) {
    if entry.depends_on.is_empty() {
        return;
    }
    widgets::subheading(ui, &words.t("offer.needs"));
    let mut chosen = None;
    for needed in &entry.depends_on {
        let name = shelf.catalog.entry(needed).map_or_else(
            || needed.clone(),
            |found| visible(found.title.get(words.language()), false),
        );
        let state = shelf
            .statuses
            .iter()
            .find(|status| status.id == *needed)
            .map(|status| state_text(library, words, status))
            .unwrap_or_default();
        let label = words.f("offer.needs_entry", &[("name", &name), ("state", &state)]);
        if ui.button(label).clicked() {
            chosen = Some(needed.clone());
        }
    }
    if !dependencies_ready(shelf, entry) {
        widgets::marked(ui, &words.t("offer.needs_first"), Sign::Attention);
    }
    if let Some(id) = chosen {
        library.view.selected = Some(id);
    }
}

fn fit_part(
    ui: &mut Ui,
    library: &Library,
    verdict: &FitVerdict,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) {
    widgets::subheading(ui, &words.t("fit.title"));
    let role = match verdict {
        FitVerdict::Fits => Sign::Done,
        FitVerdict::Tight { .. } | FitVerdict::Unknown(_) => Sign::Attention,
        FitVerdict::DoesNotFit { .. } => Sign::Problem,
    };
    widgets::marked(ui, &fit::verdict_word(words, verdict), role);
    for reason in fit::verdict_reasons(words, verdict, library.settings.comfortable_percent) {
        ui.label(reason);
    }
    let no_room = matches!(verdict, FitVerdict::DoesNotFit { mismatches }
        if mismatches.iter().any(|mismatch| matches!(mismatch, Mismatch::DiskSpace { .. })));
    if !no_room {
        let free = library.shelf.as_ref().and_then(|shelf| shelf.free_disk_mib);
        widgets::quiet(
            ui,
            &free.map_or_else(
                || words.t("fit.disk_unknown"),
                |free| {
                    words.f(
                        "fit.disk_free",
                        &[("free", &numbers::mebibytes(free, words.language()))],
                    )
                },
            ),
        );
    }
    if matches!(verdict, FitVerdict::Unknown(Knowledge::NotDetected))
        && ui.button(words.t("machine.detect")).clicked()
    {
        commands.push(Command::Detect);
    }
}
