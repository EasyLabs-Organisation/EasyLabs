//! Changes of an installed entry in the detail pane: the buttons, the preview of what
//! happens to each file with the question before it happens, and the result afterwards.

use super::{
    Command, Library, Outcome,
    entry_actions::{consent_part, shown_offer},
    fit::FitVerdict,
    numbers,
    preview::{Preview, Purpose},
    shown::visible,
    widgets,
    words::Words,
    work::Shelf,
};
use easylabs_components::{Entry, EntryState, EntryStatus, InstallError, Reinstall};
use easylabs_egui_kit::Sign;
use easylabs_egui_kit::{message_card, primary_button};
use egui::Ui;

/// The buttons of an entry that is installed, needs an update or is damaged.
pub(crate) fn installed_buttons(
    ui: &mut Ui,
    entry: &Entry,
    status: &EntryStatus,
    name: String,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) {
    let id = entry.id.clone();
    // An update or a repair is offered only where it puts the listed version in place.
    let offer = match &status.state {
        EntryState::UpdateAvailable { offered, .. } if status.can_install() => Some((
            words.f("action.update", &[("version", &visible(offered, false))]),
            Command::Preview {
                id: id.clone(),
                purpose: Purpose::Update,
            },
        )),
        EntryState::Damaged { .. } if status.can_install() => Some((
            words.t("action.repair"),
            Command::Preview {
                id: id.clone(),
                purpose: Purpose::Repair,
            },
        )),
        EntryState::Installed { .. } | EntryState::UpdateAvailable { .. } => Some((
            words.t("action.verify"),
            Command::Verify {
                id: id.clone(),
                name,
            },
        )),
        _ => None,
    };
    if let Some((label, command)) = offer
        && ui.button(label).clicked()
    {
        commands.push(command);
    }
    if status.can_remove()
        && widgets::asking_button(ui, "remove", true, &words.t("action.remove")).clicked()
    {
        commands.push(Command::Preview {
            id,
            purpose: Purpose::Remove,
        });
    }
}

/// What a repair or an update does about the state of `status`, or why it is not
/// offered; `None` where there is nothing to say beyond the state.
pub(crate) fn remedy_text(words: &Words<'_>, status: &EntryStatus) -> Option<String> {
    if !matches!(
        status.state,
        EntryState::Damaged { .. } | EntryState::UpdateAvailable { .. }
    ) {
        return None;
    }
    let paths = |paths: &[String]| {
        paths
            .iter()
            .map(|path| words.f("remedy.quoted", &[("text", &visible(path, false))]))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Some(match &status.remedy.install {
        Reinstall::Ready { set_aside } if set_aside.is_empty() => return None,
        Reinstall::Ready { set_aside } => {
            words.f("remedy.set_aside", &[("paths", &paths(set_aside))])
        }
        Reinstall::MoveAway { paths: away } => {
            words.f("remedy.move_away", &[("paths", &paths(away))])
        }
        Reinstall::NewerCatalog {
            installed_from,
            current,
        } => words.f(
            "remedy.newer_catalog",
            &[
                ("installed_from", &installed_from.to_string()),
                ("current", &current.to_string()),
            ],
        ),
        Reinstall::Stuck { detail } => {
            words.f("remedy.stuck", &[("detail", &visible(detail, false))])
        }
    })
}

/// A list of paths under a heading; nothing if it is empty.
fn paths(ui: &mut Ui, heading: &str, hint: &str, list: &[String]) {
    if list.is_empty() {
        return;
    }
    widgets::subheading(ui, heading);
    if !hint.is_empty() {
        widgets::quiet(ui, hint);
    }
    let shown: Vec<String> = list.iter().map(|path| visible(path, false)).collect();
    widgets::code_lines(ui, heading, &shown);
}

/// The preview of a change of `entry`, with its question; returns whether one is shown.
#[allow(clippy::too_many_arguments)]
pub(crate) fn preview_part(
    ui: &mut Ui,
    library: &mut Library,
    shelf: &Shelf,
    entry: &Entry,
    verdict: &FitVerdict,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) -> bool {
    let Some(preview) = library
        .preview
        .clone()
        .filter(|preview| preview.id == entry.id)
    else {
        return false;
    };
    let name = visible(entry.title.get(words.language()), false);
    let (title, goes) = match preview.purpose {
        Purpose::Remove => ("preview.remove_title", "preview.goes_remove"),
        Purpose::Update => ("preview.update_title", "preview.goes_replace"),
        Purpose::Repair => ("preview.repair_title", "preview.goes_replace"),
    };
    widgets::subheading(ui, &words.f(title, &[("name", &name)]));
    if preview.purpose != Purpose::Remove {
        let new: Vec<String> = entry
            .files
            .iter()
            .map(|file| format!("files/{}", file.path))
            .collect();
        paths(ui, &words.t("preview.comes"), "", &new);
    }
    paths(ui, &words.t(goes), "", &preview.own);
    paths(
        ui,
        &words.t("preview.stays"),
        &words.t("preview.stays_hint"),
        &preview.kept,
    );
    paths(
        ui,
        &words.t("preview.undecided"),
        &words.t("preview.undecided_hint"),
        &preview.undecided,
    );
    if preview_is_empty(&preview) {
        widgets::quiet(ui, &words.t("preview.empty"));
    }
    match preview.purpose {
        Purpose::Remove => {
            widgets::marked(
                ui,
                &words.f("preview.remove_question", &[("name", &name)]),
                Sign::Attention,
            );
            widgets::buttons(ui, |ui| {
                let keep = words.t("preview.keep");
                if widgets::safe_answer(ui, "remove", &keep).clicked() {
                    commands.push(Command::DropPreview);
                }
                if ui.button(words.t("preview.remove_confirm")).clicked() {
                    commands.push(Command::Remove {
                        id: entry.id.clone(),
                        name: name.clone(),
                    });
                }
            });
        }
        Purpose::Update | Purpose::Repair => {
            let agreed = consent_part(ui, library, entry, verdict, words);
            widgets::buttons(ui, |ui| {
                let label = words.f(
                    "preview.change_confirm",
                    &[("version", &visible(&entry.version, false))],
                );
                let clicked = ui
                    .add_enabled_ui(agreed, |ui| primary_button(ui, &label))
                    .inner
                    .clicked();
                if clicked {
                    commands.push(Command::Install {
                        offer: Box::new(shown_offer(shelf, entry)),
                        name: name.clone(),
                    });
                }
                if ui.button(words.t("preview.keep")).clicked() {
                    commands.push(Command::DropPreview);
                }
            });
        }
    }
    true
}

fn preview_is_empty(preview: &Preview) -> bool {
    preview.own.is_empty() && preview.kept.is_empty() && preview.undecided.is_empty()
}

/// The result of the last change of `entry`, if it was that entry.
pub(crate) fn outcome_part(
    ui: &mut Ui,
    library: &Library,
    shelf: &Shelf,
    entry: &Entry,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) {
    let Some((id, outcome)) = &library.outcome else {
        return;
    };
    if *id != entry.id {
        return;
    }
    let language = words.language();
    let name = visible(entry.title.get(language), false);
    widgets::subheading(ui, &words.t("outcome.title"));
    match outcome {
        Outcome::Installed(installed) => {
            widgets::marked(
                ui,
                &words.f(
                    "outcome.installed",
                    &[
                        ("name", &name),
                        ("version", &visible(&installed.version, false)),
                        ("size", &numbers::size(installed.bytes, language)),
                    ],
                ),
                Sign::Done,
            );
            if let Some(replaced) = &installed.replaced {
                ui.label(words.f(
                    "outcome.replaced",
                    &[("version", &visible(replaced, false))],
                ));
            }
            paths(
                ui,
                &words.t("outcome.kept"),
                &words.t("preview.stays_hint"),
                &installed.kept,
            );
        }
        Outcome::Removed(removal) => {
            widgets::marked(
                ui,
                &words.n("removed", removal.removed_files as u64, &[("name", &name)]),
                Sign::Done,
            );
            paths(
                ui,
                &words.t("outcome.kept"),
                &words.t("preview.stays_hint"),
                &removal.kept,
            );
            paths(ui, &words.t("outcome.changed"), "", &removal.changed);
            if removal.kept.is_empty() {
                widgets::quiet(ui, &words.t("outcome.nothing_kept"));
            } else {
                widgets::quiet(ui, &words.t("outcome.folder_stays"));
            }
        }
        Outcome::Verified(verified) => widgets::marked(
            ui,
            &words.n(
                "verified",
                verified.files as u64,
                &[("size", &numbers::size(verified.bytes, language))],
            ),
            Sign::Done,
        ),
        Outcome::Failed(failure) => {
            let (title, actions) = match failure {
                super::failure::Failure::Install(InstallError::Cancelled { .. }) => (
                    words.f("outcome.cancelled", &[("name", &name)]),
                    vec![words.t("action.install_again")],
                ),
                super::failure::Failure::Install(InstallError::OfferChanged { .. }) => (
                    words.f("outcome.offer_changed", &[("name", &name)]),
                    vec![words.t("action.dismiss")],
                ),
                _ => (
                    words.f("outcome.failed", &[("name", &name)]),
                    vec![words.t("action.dismiss")],
                ),
            };
            let card = failure.card(words, title, actions);
            if message_card(ui, &card).is_some() {
                if failure.is_cancel() {
                    commands.push(Command::Install {
                        offer: Box::new(shown_offer(shelf, entry)),
                        name,
                    });
                } else {
                    commands.push(Command::DismissOutcome);
                }
            }
        }
    }
}
