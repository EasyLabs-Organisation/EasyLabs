//! The detail pane of "Models & data", with the chosen entry alone: what it is, its state and
//! why, what loading means before the click (size, licence, source) and the button that agrees
//! to it, progress with a way to stop, going on after a stop, using what is loaded, deleting,
//! and a look at the source.

use super::{
    Action, Models, ModelsView, Outcome,
    cards::{card_id, chip},
    kind_name, only_to_look_at, size_text, state_word, tells_state, trains,
};
use crate::areas::design::Tone;
use crate::areas::library::{
    numbers,
    shown::{Address, visible},
    widgets,
    words::Words,
};
use easylabs_components::{Hold, LibraryKind, LibraryRow, LibraryState, Reinstall, SourceCheck};
use easylabs_egui_kit::page::{self, fold_header};
use easylabs_egui_kit::theme::proportions::READING_WIDTH_LINES;
use easylabs_egui_kit::{
    Icon, Sign, message_card, primary_button, progress_row, quiet_button, small_button, theme,
};
use easylabs_theme::Role;
use egui::{
    Frame, Id, Label, RichText, ScrollArea, Sense, Stroke, TextStyle, Ui,
    accesskit::Role as A11yRole,
};

/// How many characters of a revision are shown; the whole one is in the source address.
const REVISION_SHOWN: usize = 12;

/// The id of the title of the details of the entry `id`: whoever opens them with the keyboard
/// goes on there.
pub(crate) fn title_id(id: &str) -> Id {
    Id::unique(("easylabs.models.title", id))
}

/// Draws the detail pane: the chosen entry, no wider than a line that reads well. Until the
/// library is read there is none, and the list says why.
pub(crate) fn show(ui: &mut Ui, models: &mut Models, words: &Words<'_>, actions: &mut Vec<Action>) {
    let Some(row) = models.selected_row().cloned() else {
        return;
    };
    let mut area = ScrollArea::vertical()
        .id_salt("easylabs.models.detail")
        .auto_shrink([false, false]);
    if starts_at_top(&mut models.view) {
        area = area.vertical_scroll_offset(0.0);
    }
    area.show(ui, |ui| {
        let line = ui.text_style_height(&TextStyle::Body);
        ui.set_max_width(ui.available_width().min(line * READING_WIDTH_LINES));
        // In an arrangement of one's own the cards may be behind a tab that no button reaches.
        if models.view.in_tabs && !models.view.expert {
            back(ui, &row, words, actions);
        }
        if let Some(failure) = &models.show_failure {
            widgets::failure_card(ui, words, words.t("models.show_failed"), failure);
        }
        entry(ui, models, &row, words, actions);
    });
}

/// Whether the details start at their top this frame: after a click that changed the
/// entry, when its result came, or when another entry is shown. Clears the request.
fn starts_at_top(view: &mut ModelsView) -> bool {
    let other = view.details_of != view.selected;
    view.details_of.clone_from(&view.selected);
    std::mem::take(&mut view.details_to_top) || other
}

/// The way back to the cards, where they are behind the details.
fn back(ui: &mut Ui, row: &LibraryRow, words: &Words<'_>, actions: &mut Vec<Action>) {
    let back = quiet_button(ui, Icon::Back, &words.t("models.back"));
    if !back.clicked() {
        return;
    }
    if back.has_focus() {
        // Whoever works with the keyboard goes on at the card they came from.
        ui.memory_mut(|memory| memory.request_focus(card_id(&row.entry.id)));
    }
    actions.push(Action::ShowCards);
}

/// The name of the entry as the title of its details. Only a card that was opened with a key
/// hands it the keyboard focus: a screen reader reads on from here, and the next key does not
/// press anything yet.
fn title(ui: &mut Ui, id: &str, name: &str) {
    let place = ui
        .add(Label::new(RichText::new(name).heading()).wrap())
        .rect;
    let id = title_id(id);
    if ui.memory(|memory| memory.has_focus(id)) {
        ui.interact(place, id, Sense::focusable_noninteractive());
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_role(A11yRole::Heading);
            node.set_label(name);
        });
    }
}

/// The chosen entry: what it is, its state, and what can be done with it.
fn entry(
    ui: &mut Ui,
    models: &mut Models,
    row: &LibraryRow,
    words: &Words<'_>,
    actions: &mut Vec<Action>,
) {
    let id = row.entry.id.as_str();
    let metrics = *theme(ui).metrics();
    let name = visible(&row.entry.name, false);
    let overline = words.f(
        "models.overline",
        &[
            ("kind", &kind_name(words, row.entry.kind)),
            ("publisher", &visible(&row.entry.publisher, false)),
        ],
    );
    ui.add(Label::new(RichText::new(overline).small().weak()).wrap());
    title(ui, id, &name);
    let summary = row.entry.summary.get(words.language());
    ui.add(Label::new(visible(summary, false)).wrap());
    if only_to_look_at(row) {
        // Before anything else: nobody is to load it for a training.
        widgets::marked(ui, &words.t("models.no_training"), Sign::Hint);
    }
    ui.add_space(metrics.gap_s);
    let (state, role) = state_word(models, words, row);
    // Nothing is here yet and it can be loaded: the offer below says so.
    let offered = row.can_load() && !tells_state(models, row);
    // Once everything is checked, the mark says enough.
    let checked = matches!(row.state, LibraryState::Present { .. })
        && !matches!(
            row.state,
            LibraryState::Present {
                checked: easylabs_components::Checked::NotSince,
                ..
            }
        );
    // While it loads, and right after that, the line below says the same with its numbers.
    let told_below = models.share(id).is_some()
        || (checked && matches!(models.outcome(id), Some(Outcome::Loaded(_))));
    if !offered && !told_below {
        chip(ui, &state, role);
    }
    let hint = match &row.state {
        // A load of this window runs: the hint is about it, not about starting one.
        _ if models.share(id).is_some() => words.g("library_state_hint.loading", &[]),
        LibraryState::NotLoaded { partial_bytes } => words.g(
            row.hint_key(),
            &[("size", &numbers::size(*partial_bytes, words.language()))],
        ),
        _ => remedy_hint(words, row),
    };
    // What a repair does with files that differ stands where the person agrees to it; while it
    // runs, there is no offer.
    let hint_in_offer = row.can_load() && moves_aside(row) && models.share(id).is_none();
    if !checked && !offered && !hint_in_offer {
        widgets::quiet(ui, &hint);
    }
    if let LibraryState::Damaged { damage } = &row.state {
        widgets::quiet(
            ui,
            &crate::areas::library::failure::damage_text(words, damage),
        );
    }
    if let LibraryState::NotReleased { holds } = &row.state {
        ui.add_space(metrics.gap_s);
        holds_block(ui, words, holds);
    }
    for note in &row.entry.notes {
        widgets::marked(ui, &words.g(note.text_key(), &[]), Role::TextMuted);
    }
    ui.add_space(metrics.gap_m);
    outcome(ui, models, row, words);
    act(ui, models, row, words, actions);
    let mut take = std::mem::take(&mut models.take);
    take.detail_ui(ui, row, words, actions);
    models.take = take;
    ui.add_space(metrics.gap_m);
    fold_header(ui, words.t("models.details_fold"))
        .id_salt(("easylabs.models.details", id))
        .default_open(models.view.expert)
        .show(ui, |ui| {
            facts(ui, models, row, words, actions);
            // The offer above opens the license already.
            let offered_above = row.can_load() && !models.busy(id);
            license(ui, row, words, actions, offered_above);
        });
}

/// Whether loading `row` again moves files that differ aside, inside the folder of the entry.
fn moves_aside(row: &LibraryRow) -> bool {
    matches!(&row.remedy.install, Reinstall::Ready { set_aside } if !set_aside.is_empty())
}

/// The sentence that explains the state of `row` and what loading or deleting does for it,
/// with the paths, revisions or details it names.
pub(crate) fn remedy_hint(words: &Words<'_>, row: &LibraryRow) -> String {
    let paths: Vec<String> = row
        .hint_paths()
        .iter()
        .map(|path| words.f("remedy.quoted", &[("text", &visible(path, false))]))
        .collect();
    let (installed_from, current, detail) = match &row.remedy.install {
        Reinstall::NewerCatalog {
            installed_from,
            current,
        } => (
            installed_from.to_string(),
            current.to_string(),
            String::new(),
        ),
        Reinstall::Stuck { detail } => (String::new(), String::new(), visible(detail, false)),
        Reinstall::Ready { .. } | Reinstall::MoveAway { .. } => {
            (String::new(), String::new(), String::new())
        }
    };
    words.g(
        row.hint_key(),
        &[
            ("paths", &paths.join(", ")),
            ("installed_from", &installed_from),
            ("current", &current),
            ("detail", &detail),
        ],
    )
}

/// Why an entry cannot be loaded yet, in a frame of the colour of a warning.
fn holds_block(ui: &mut Ui, words: &Words<'_>, holds: &[Hold]) {
    let kit = theme(ui);
    let metrics = kit.metrics();
    Frame::new()
        .stroke(Stroke::new(
            metrics.stroke,
            kit.color(Sign::Attention.role()),
        ))
        .corner_radius(kit.corner(metrics.radius_m))
        .inner_margin(kit.margin(metrics.gap_m))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            page::subheading(ui, &words.t("models.not_released_title"));
            ui.add(Label::new(words.g("library.not_released_note", &[])).wrap());
            let mut sizes = 0;
            let mut checksums = 0;
            for hold in holds {
                match hold {
                    Hold::SizeUnverified { .. } => sizes += 1,
                    Hold::ChecksumUnverified { .. } => checksums += 1,
                    other => {
                        widgets::marked(ui, &words.g(other.text_key(), &[]), Sign::Attention);
                    }
                }
            }
            for (count, key) in [
                (sizes, "models.holds_sizes"),
                (checksums, "models.holds_checksums"),
            ] {
                if count > 0 {
                    widgets::marked(
                        ui,
                        &words.f(key, &[("count", &count.to_string())]),
                        Sign::Attention,
                    );
                }
            }
            if sizes + checksums > 0 {
                fold_header(ui, words.t("models.holds_files"))
                    .id_salt("easylabs.models.holds")
                    .show(ui, |ui| {
                        for hold in holds {
                            if let Hold::SizeUnverified { path }
                            | Hold::ChecksumUnverified { path } = hold
                            {
                                let text =
                                    words.g(hold.text_key(), &[("path", &visible(path, false))]);
                                ui.add(Label::new(text).wrap());
                            }
                        }
                    });
            }
            widgets::quiet(ui, &words.t("models.not_released_next"));
        });
}

/// The result of the last load or deletion of the entry.
fn outcome(ui: &mut Ui, models: &Models, row: &LibraryRow, words: &Words<'_>) {
    let language = words.language();
    match models.outcome(&row.entry.id) {
        Some(Outcome::Loaded(loaded)) => {
            let key = if loaded.already_present {
                "models.already_here"
            } else {
                "models.loaded"
            };
            widgets::marked(
                ui,
                &words.f(key, &[("size", &numbers::size(loaded.bytes, language))]),
                Sign::Done,
            );
        }
        Some(Outcome::Deleted(deleted)) => {
            widgets::marked(
                ui,
                &words.f(
                    "models.deleted",
                    &[("files", &deleted.removed_files.to_string())],
                ),
                Sign::Done,
            );
            if !deleted.kept.is_empty() {
                let kept: Vec<String> = deleted
                    .kept
                    .iter()
                    .map(|path| visible(path, false))
                    .collect();
                widgets::marked(
                    ui,
                    &words.f("models.kept", &[("paths", &kept.join(", "))]),
                    Sign::Attention,
                );
            }
        }
        Some(Outcome::LoadFailed(failure)) => {
            let title = if failure.is_cancel() {
                words.t("models.stopped")
            } else {
                words.t("models.load_failed")
            };
            message_card(ui, &failure.card(words, title, Vec::new()));
        }
        Some(Outcome::DeleteFailed(failure)) => {
            message_card(
                ui,
                &failure.card(words, words.t("models.delete_failed"), Vec::new()),
            );
        }
        None => {}
    }
}

/// What can be done with the entry now: use it, load with consent, stop, delete, show the files.
fn act(
    ui: &mut Ui,
    models: &mut Models,
    row: &LibraryRow,
    words: &Words<'_>,
    actions: &mut Vec<Action>,
) {
    let id = row.entry.id.as_str();
    if let Some(share) = models.share(id) {
        let (state, _) = state_word(models, words, row);
        if progress_row(ui, &state, Some(share), true) {
            actions.push(Action::Stop { id: id.to_owned() });
        }
        return;
    }
    if models.busy(id) {
        progress_row(ui, &words.t("models.deleting"), None, false);
        return;
    }
    let here = matches!(
        row.state,
        LibraryState::Present { .. } | LibraryState::UpdateAvailable { .. }
    );
    if here {
        use_it(ui, models, row, words, actions);
    }
    if row.can_load() {
        consent(ui, models, row, words, actions);
    }
    if here {
        // Its files and deleting it are rarely needed.
        ui.add_space(theme(ui).metrics().gap_m);
        fold_header(ui, words.t("models.more"))
            .id_salt(("easylabs.models.more", id))
            // With what can only be looked at, showing its files is all there is to do.
            .default_open(models.view.expert || only_to_look_at(row))
            .show(ui, |ui| manage(ui, models, row, words, actions));
    } else if row.can_delete() {
        // What is half here or damaged can be deleted in sight.
        manage(ui, models, row, words, actions);
    }
}

/// What a loaded entry is for: a dataset of plain text goes into the open project with one click.
/// Models are taken into a project below ([`crate::areas::library::take_model`]); nothing takes
/// the others yet.
fn use_it(
    ui: &mut Ui,
    models: &Models,
    row: &LibraryRow,
    words: &Words<'_>,
    actions: &mut Vec<Action>,
) {
    if !trains(row) {
        widgets::quiet(ui, &use_today(words, row.entry.kind));
        return;
    }
    if let Some(reason) = models.take.no_place() {
        widgets::marked(ui, &words.t(reason), Sign::Hint);
        if reason == "take_model.no_project" && ui.button(words.t("models.go_to_start")).clicked() {
            actions.push(Action::GoToStart);
        }
        return;
    }
    let label = words.t("models.add_to_project");
    // Beside the button that loads a newer version this is not the green one.
    let button = if row.can_load() {
        ui.button(label)
    } else {
        primary_button(ui, &label)
    };
    if button.clicked() {
        actions.push(Action::AddToProject {
            id: row.entry.id.clone(),
        });
    }
}

/// The space the entry takes, where its files are, and deleting it.
fn manage(
    ui: &mut Ui,
    models: &mut Models,
    row: &LibraryRow,
    words: &Words<'_>,
    actions: &mut Vec<Action>,
) {
    let id = row.entry.id.as_str();
    let here = matches!(
        row.state,
        LibraryState::Present { .. } | LibraryState::UpdateAvailable { .. }
    );
    widgets::fact(
        ui,
        &words.t("models.takes"),
        &numbers::size(row.used_bytes, words.language()),
    );
    if here && let Some(place) = models.files_place_in_home(id) {
        widgets::code_fact(ui, &words.t("models.place"), &visible(&place, false));
    }
    let offers_delete = row.can_delete() && models.view.confirm_delete.as_deref() != Some(id);
    // A row without a button would stand there as an empty line.
    if here || offers_delete {
        widgets::buttons(ui, |ui| {
            if here && ui.button(words.t("models.show_files")).clicked() {
                actions.push(Action::ShowFiles { id: id.to_owned() });
            }
            if here
                && let Some(place) = models.files_place(id)
                && let Some(place) = place.to_str()
                && ui.button(words.t("action.copy_path")).clicked()
            {
                ui.ctx().copy_text(place.to_owned());
            }
            if offers_delete {
                let label = if matches!(row.state, LibraryState::NotLoaded { .. }) {
                    words.t("models.delete_partial")
                } else {
                    words.g("library.delete", &[])
                };
                if widgets::asking_button(ui, "delete", true, &label).clicked() {
                    models.view.confirm_delete = Some(id.to_owned());
                }
            }
        });
    }
    if row.can_delete() && models.view.confirm_delete.as_deref() == Some(id) {
        widgets::marked(
            ui,
            &words.f(
                "models.delete_question",
                &[
                    ("name", &visible(&row.entry.name, false)),
                    ("size", &numbers::size(row.used_bytes, words.language())),
                ],
            ),
            Sign::Attention,
        );
        widgets::buttons(ui, |ui| {
            if widgets::safe_answer(ui, "delete", &words.t("models.keep")).clicked() {
                models.view.confirm_delete = None;
            }
            if ui.button(words.t("models.delete_confirm")).clicked() {
                actions.push(Action::Delete { id: id.to_owned() });
            }
        });
    }
}

/// What a person can do with a loaded entry in this version: a model can be taken into a
/// project ([`crate::areas::library::take_model`]), nothing takes the others yet.
fn use_today(words: &Words<'_>, kind: LibraryKind) -> String {
    words.t(match kind {
        LibraryKind::Dataset => "models.only_look",
        LibraryKind::Model => "models.use_model",
        LibraryKind::Tokenizer => "models.use_tokenizer",
    })
}

/// The offer before the click and the button that agrees and loads. The click is the consent
/// to exactly this offer; what that is in every detail stands in a fold below.
fn consent(
    ui: &mut Ui,
    models: &Models,
    row: &LibraryRow,
    words: &Words<'_>,
    actions: &mut Vec<Action>,
) {
    let kit = theme(ui);
    let metrics = kit.metrics();
    let id = row.entry.id.as_str();
    let name = visible(&row.entry.name, false);
    let size = size_text(words, row);
    let address = Address::parse(&row.entry.source.page());
    let license = visible(&row.entry.license.spdx, false);
    Frame::new()
        .fill(kit.color(Role::InsetBg))
        .stroke(Stroke::new(metrics.hairline, kit.color(Role::Border)))
        .corner_radius(kit.corner(metrics.radius_m))
        .inner_margin(kit.margin(metrics.gap_m))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                Label::new(words.g(
                    "library.consent_question",
                    &[
                        ("name", &name),
                        ("source", &visible(&address.host, false)),
                        ("size", &size),
                    ],
                ))
                .wrap(),
            );
            page::button_row(ui, |ui| {
                ui.label(words.g("library.license", &[("license", &license)]));
                if small_button(ui, &words.t("models.read_license")).clicked() {
                    actions.push(Action::OpenLink(row.entry.license.url.clone()));
                }
            });
            if let Some(free) = models.snapshot.as_ref().and_then(|snapshot| snapshot.free)
                && let Some(needed) = row.needed_bytes
                && needed > free
            {
                widgets::marked(
                    ui,
                    &words.f(
                        "models.space_short",
                        &[
                            ("free", &numbers::size(free, words.language())),
                            ("needed", &numbers::size(needed, words.language())),
                        ],
                    ),
                    Sign::Attention,
                );
            }
            // A repair moves files that differ aside; the person agrees to that too.
            if moves_aside(row) {
                widgets::marked(ui, &remedy_hint(words, row), Sign::Attention);
            }
            let label = match &row.state {
                LibraryState::NotLoaded { partial_bytes } if *partial_bytes > 0 => {
                    words.t("models.go_on")
                }
                LibraryState::Damaged { .. } => words.f("models.repair", &[("size", &size)]),
                LibraryState::UpdateAvailable { .. } => {
                    words.f("models.update", &[("size", &size)])
                }
                _ => words.f("models.load", &[("size", &size)]),
            };
            ui.add_space(metrics.gap_xs);
            // The next step for a training is the green one; this is none.
            let agree = if only_to_look_at(row) {
                ui.button(label)
            } else {
                primary_button(ui, &label)
            };
            if agree.clicked() {
                actions.push(Action::Load { id: id.to_owned() });
            }
            widgets::quiet(ui, &words.f("models.agree_note", &[("license", &license)]));
            fold_header(ui, words.t("models.exactly"))
                .id_salt(("easylabs.models.exactly", id))
                .default_open(models.view.expert)
                .show(ui, |ui| exactly(ui, row, words));
        });
}

/// What exactly is loaded: the version at the source, the addresses and every file with the
/// size and checksum it is checked against.
fn exactly(ui: &mut Ui, row: &LibraryRow, words: &Words<'_>) {
    widgets::fact(
        ui,
        &words.t("models.fact_revision"),
        &revision_text(words, row),
    );
    let page = row.entry.source.page();
    widgets::fact(ui, &words.t("models.fact_source"), &visible(&page, false));
    widgets::fact(
        ui,
        &words.t("models.fact_license_page"),
        &visible(&row.entry.license.url, false),
    );
    widgets::quiet(
        ui,
        &words.f(
            "models.offer_files",
            &[("count", &row.entry.files.len().to_string())],
        ),
    );
    for file in &row.entry.files {
        let size = file.bytes.verified().map_or_else(
            || words.t("models.size_unchecked"),
            |bytes| numbers::size(*bytes, words.language()),
        );
        let checksum = file.sha256.verified().map_or_else(
            || words.t("models.checksum_unchecked"),
            |checksum| visible(checksum, false),
        );
        widgets::code_fact(
            ui,
            &format!("{} · {size} · SHA-256", visible(&file.path, false)),
            &checksum,
        );
    }
    widgets::quiet(ui, &words.t("models.load_note"));
}

/// The version of the entry at its source, shortened; the whole one is in the address of
/// the source.
fn revision_text(words: &Words<'_>, row: &LibraryRow) -> String {
    row.entry.source.revision.verified().map_or_else(
        || words.t("models.revision_unchecked"),
        |revision| {
            visible(
                &revision.chars().take(REVISION_SHOWN).collect::<String>(),
                false,
            )
        },
    )
}

/// The facts of the entry, its files and the look at its source.
fn facts(
    ui: &mut Ui,
    models: &Models,
    row: &LibraryRow,
    words: &Words<'_>,
    actions: &mut Vec<Action>,
) {
    let language = words.language();
    let entry = &row.entry;
    widgets::fact(
        ui,
        &words.t("models.fact_kind"),
        &kind_name(words, entry.kind),
    );
    widgets::fact(
        ui,
        &words.t("models.fact_publisher"),
        &visible(&entry.publisher, false),
    );
    widgets::fact(ui, &words.t("models.fact_size"), &size_text(words, row));
    widgets::fact(
        ui,
        &words.t("models.fact_files"),
        &entry.files.len().to_string(),
    );
    widgets::fact(
        ui,
        &words.t("models.fact_revision"),
        &revision_text(words, row),
    );
    let page = entry.source.page();
    widgets::fact(ui, &words.t("models.fact_source"), &visible(&page, false));
    fold_header(ui, words.t("models.files"))
        .id_salt(("easylabs.models.files", entry.id.as_str()))
        .show(ui, |ui| {
            for file in &entry.files {
                let size = file.bytes.verified().map_or_else(
                    || words.t("models.size_unchecked"),
                    |bytes| numbers::size(*bytes, language),
                );
                widgets::fact(ui, &visible(&file.path, false), &size);
            }
        });
    if ui.button(words.t("models.open_source")).clicked() {
        actions.push(Action::OpenLink(page));
    }
    widgets::subheading(ui, &words.t("models.freshness"));
    let freshness = match &row.source {
        SourceCheck::Moved { revision } => words.g(
            row.source.text_key(),
            &[(
                "revision",
                &visible(
                    &revision.chars().take(REVISION_SHOWN).collect::<String>(),
                    false,
                ),
            )],
        ),
        SourceCheck::Failed { code } => {
            words.g(row.source.text_key(), &[("code", &visible(code, false))])
        }
        other => words.g(other.text_key(), &[]),
    };
    let role: Tone = match row.source {
        SourceCheck::Current => Sign::Done.into(),
        SourceCheck::Moved { .. } => Role::Info.into(),
        SourceCheck::Failed { .. } => Sign::Attention.into(),
        SourceCheck::Unchecked => Role::TextMuted.into(),
    };
    widgets::marked(ui, &freshness, role);
    if models.checking() {
        progress_row(ui, &words.t("models.checking"), None, false);
    } else if ui.button(words.g("library.check_source", &[])).clicked() {
        actions.push(Action::Check {
            ids: vec![entry.id.clone()],
        });
    }
}

/// The licence with what it asks for, and its text unless `offered_above` has the button.
fn license(
    ui: &mut Ui,
    row: &LibraryRow,
    words: &Words<'_>,
    actions: &mut Vec<Action>,
    offered_above: bool,
) {
    let license = &row.entry.license;
    widgets::subheading(ui, &words.t("models.license_title"));
    widgets::fact(
        ui,
        &words.t("models.fact_license"),
        &visible(&license.spdx, false),
    );
    if !license.obligations.is_empty() {
        widgets::quiet(ui, &words.g("library.obligations", &[]));
        for obligation in &license.obligations {
            ui.add(Label::new(words.g(obligation.text_key(), &[])).wrap());
        }
    }
    // The address stands here before the click that opens it.
    widgets::fact(
        ui,
        &words.t("models.fact_license_page"),
        &visible(&license.url, false),
    );
    if !offered_above && ui.button(words.t("models.read_license")).clicked() {
        actions.push(Action::OpenLink(license.url.clone()));
    }
}
