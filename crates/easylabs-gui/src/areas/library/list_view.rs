//! The list pane: the sections, in "Models & data" the cards of the library, and in
//! "Components" the catalog with its filters.

use super::{
    Command, Library, Section, StateFilter,
    fit::{self, Knowledge},
    handle::knowledge,
    machine_view, numbers, open_data, own_blocks,
    shown::visible,
    widgets,
    words::Words,
    work::Kind,
};
use crate::areas::AreaContext;
use easylabs_components::{
    CatalogOrigin, CatalogUpdate, Category, Checked, Entry, EntryState, EntryStatus,
};
use easylabs_devices::SystemPart;
use easylabs_egui_kit::Sign;
use easylabs_egui_kit::{ViewState, a11y, line_field, message_card, progress_row, state_view};
use easylabs_workbench::Arrangement;
use egui::{ScrollArea, Ui};

/// The kinds of entry, in the order the list shows them.
pub(crate) const CATEGORIES: [Category; 4] = [
    Category::Compute,
    Category::Models,
    Category::Data,
    Category::Extensions,
];

/// The name of a kind of entry.
pub(crate) fn category_name(words: &Words<'_>, category: Category) -> String {
    words.t(match category {
        Category::Compute => "category.compute",
        Category::Models => "category.models",
        Category::Data => "category.data",
        Category::Extensions => "category.extensions",
    })
}

/// The state of an entry in words; an install of this area that runs gives its share.
pub(crate) fn state_text(library: &Library, words: &Words<'_>, status: &EntryStatus) -> String {
    if let Some(share) = install_share(library, &status.id) {
        return words.f("state.loading", &[("percent", &share)]);
    }
    match &status.state {
        EntryState::NotYetAvailable => words.t("state.not_yet_available"),
        EntryState::NotSuitable { .. } | EntryState::NotInstalled => words.t("state.not_installed"),
        EntryState::Loading { progress } => words.f(
            "state.loading",
            &[(
                "percent",
                &numbers::percent(progress.bytes_done, progress.bytes_total).to_string(),
            )],
        ),
        EntryState::Installed { version, checked } => {
            let key = match checked {
                Checked::Unchanged => "state.installed",
                Checked::NotSince => "state.installed_unchecked",
            };
            words.f(key, &[("version", &visible(version, false))])
        }
        EntryState::UpdateAvailable { installed, offered } => words.f(
            "state.update",
            &[
                ("installed", &visible(installed, false)),
                ("offered", &visible(offered, false)),
            ],
        ),
        EntryState::Damaged { .. } => words.t("state.damaged"),
    }
}

/// The share of the running install of `id`, in percent, as text.
fn install_share(library: &Library, id: &str) -> Option<String> {
    let running = library.running.iter().find(
        |running| matches!(&running.kind, Kind::Install { id: installing } if installing == id),
    )?;
    let share = running
        .progress
        .as_ref()
        .and_then(easylabs_workbench::Progress::fraction)
        .map_or(0, |share| (share * 100.0) as u64);
    Some(share.to_string())
}

/// Whether `entry` with `status` passes the filters of the list.
fn passes(library: &Library, words: &Words<'_>, entry: &Entry, status: &EntryStatus) -> bool {
    let view = &library.view;
    if view.hidden.contains(&entry.category) {
        return false;
    }
    let state_ok = match view.state_filter {
        StateFilter::All => true,
        StateFilter::Installed => matches!(
            status.state,
            EntryState::Installed { .. } | EntryState::UpdateAvailable { .. }
        ),
        StateFilter::Updates => matches!(status.state, EntryState::UpdateAvailable { .. }),
        StateFilter::NotInstalled => matches!(
            status.state,
            EntryState::NotInstalled | EntryState::NotSuitable { .. } | EntryState::NotYetAvailable
        ),
        StateFilter::Damaged => matches!(status.state, EntryState::Damaged { .. }),
    };
    if !state_ok {
        return false;
    }
    let query = view.query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    [
        entry.id.as_str(),
        entry.title.get(words.language()),
        entry.title.en.as_str(),
        entry.purpose.get(words.language()),
        entry.license.as_str(),
    ]
    .iter()
    .any(|text| text.to_lowercase().contains(&query))
}

/// The entries the filters let through, with their state, in catalog order.
fn shown_entries<'a>(library: &'a Library, words: &Words<'_>) -> Vec<(&'a Entry, &'a EntryStatus)> {
    let Some(shelf) = &library.shelf else {
        return Vec::new();
    };
    shelf
        .statuses
        .iter()
        .filter_map(|status| Some((shelf.catalog.entry(&status.id)?, status)))
        .filter(|(entry, status)| passes(library, words, entry, status))
        .collect()
}

/// The short status in the header of the list pane.
pub(crate) fn status(library: &Library, words: &Words<'_>) -> String {
    match (&library.view.section, &library.shelf) {
        (Section::Components, Some(shelf)) => words.f(
            "list.count",
            &[
                ("shown", &shown_entries(library, words).len().to_string()),
                ("all", &shelf.statuses.len().to_string()),
            ],
        ),
        _ => String::new(),
    }
}

/// Draws the list pane. The section "Components" is offered only where a source of
/// components is set. What a click asks for of the models goes into `actions`, of the blocks
/// into `block_actions`.
pub(crate) fn show(
    ui: &mut Ui,
    library: &mut Library,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
    (actions, block_actions): (&mut Vec<open_data::Action>, &mut Vec<own_blocks::Action>),
    ctx: &AreaContext<'_>,
) {
    ScrollArea::vertical()
        .id_salt("easylabs.library.list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut sections = vec![(Section::Models, words.t("section.models"))];
            if ctx.services.components_published {
                sections.push((Section::Components, words.t("section.components")));
            }
            sections.push((Section::Blocks, words.t("section.blocks")));
            sections.push((Section::Computer, words.t("section.computer")));
            if let Some(section) = widgets::choice(ui, library.view.section, &sections) {
                library.view.section = section;
                let unknown =
                    library.machine.is_none() && !library.runs(|kind| *kind == Kind::Detect);
                if section == Section::Computer && unknown {
                    commands.push(Command::Detect);
                }
            }
            ui.separator();
            if let Some(failure) = &library.settings_failure {
                message_card(
                    ui,
                    &failure.card(words, words.t("settings.failed"), Vec::new()),
                );
            }
            match library.view.section {
                Section::Models => open_data::show_list(ui, &mut library.models, words, actions),
                Section::Components => components(ui, library, words, commands),
                Section::Blocks => {
                    let own = &mut library.own_blocks;
                    own_blocks::show_list(ui, own, words, ctx, block_actions);
                }
                Section::Computer => {
                    let expert = ctx.state.arrangement == Arrangement::Expert;
                    machine_view::list(ui, library, words, commands, expert);
                }
            }
        });
}

fn catalog_line(library: &Library, words: &Words<'_>) -> String {
    let Some(shelf) = &library.shelf else {
        return String::new();
    };
    let revision = shelf.catalog.revision().to_string();
    match &shelf.origin {
        CatalogOrigin::BuiltIn => words.f("catalog.built_in", &[("revision", &revision)]),
        CatalogOrigin::Stored => words.f("catalog.stored", &[("revision", &revision)]),
        CatalogOrigin::BuiltInNewerThanStored { stored } => words.f(
            "catalog.built_in_newer",
            &[("revision", &revision), ("stored", &stored.to_string())],
        ),
        CatalogOrigin::BuiltInBecauseStoredInvalid { error } => words.f(
            "catalog.stored_invalid",
            &[("revision", &revision), ("code", error.code())],
        ),
    }
}

fn components(ui: &mut Ui, library: &mut Library, words: &Words<'_>, commands: &mut Vec<Command>) {
    if library.shelf.is_none() {
        match &library.shelf_failure {
            Some(failure) => {
                let card = failure.card(
                    words,
                    words.t("list.open_failed"),
                    vec![words.t("action.retry")],
                );
                if message_card(ui, &card).is_some() {
                    commands.push(Command::Reopen);
                }
            }
            None => {
                state_view(
                    ui,
                    ViewState::Loading {
                        label: &words.t("list.reading"),
                        progress: None,
                        cancel: false,
                    },
                );
            }
        }
        return;
    }
    catalog_part(ui, library, words, commands);
    ui.separator();
    machine_line(ui, library, words, commands);
    ui.separator();
    filters(ui, library, words);
    entries(ui, library, words, commands);
}

fn catalog_part(ui: &mut Ui, library: &Library, words: &Words<'_>, commands: &mut Vec<Command>) {
    widgets::quiet(ui, &catalog_line(library, words));
    let loading = library.runs(|kind| *kind == Kind::CatalogLoad);
    if loading {
        progress_row(ui, &words.t("catalog.loading"), None, false);
    } else if ui.button(words.t("catalog.load")).clicked() {
        commands.push(Command::LoadCatalog);
    }
    widgets::quiet(ui, &words.t("catalog.offline_hint"));
    match &library.catalog_outcome {
        Some(Ok(CatalogUpdate::Updated { from, to })) => widgets::marked(
            ui,
            &words.f(
                "catalog.updated",
                &[("from", &from.to_string()), ("to", &to.to_string())],
            ),
            Sign::Done,
        ),
        Some(Ok(CatalogUpdate::UpToDate { revision })) => widgets::marked(
            ui,
            &words.f("catalog.up_to_date", &[("revision", &revision.to_string())]),
            Sign::Done,
        ),
        Some(Err(failure)) => {
            let card = failure.card(words, words.t("catalog.failed"), Vec::new());
            message_card(ui, &card);
        }
        None => {}
    }
}

fn machine_line(ui: &mut Ui, library: &Library, words: &Words<'_>, commands: &mut Vec<Command>) {
    let language = words.language();
    match knowledge(library) {
        Knowledge::NotDetected => {
            widgets::quiet(ui, &words.t("machine.not_detected"));
            if ui.button(words.t("machine.detect")).clicked() {
                commands.push(Command::Detect);
            }
        }
        Knowledge::Detecting => {
            progress_row(ui, &words.t("machine.detecting"), None, false);
        }
        Knowledge::Incomplete { missing } => {
            widgets::marked(
                ui,
                &words.f(
                    "machine.incomplete",
                    &[("missing", &fit::missing_text(words, &missing))],
                ),
                Sign::Attention,
            );
        }
        Knowledge::Known(profile) => {
            let graphics: Vec<String> = profile
                .gpu_vendors
                .iter()
                .map(ToString::to_string)
                .collect();
            let graphics = if graphics.is_empty() {
                // An unread list is not an empty one.
                let unread = library.machine.as_ref().is_some_and(|machine| {
                    machine
                        .inventory
                        .undetermined
                        .iter()
                        .any(|entry| entry.part == SystemPart::GraphicsListing)
                });
                words.t(if unread {
                    "value.unknown"
                } else {
                    "machine.no_graphics"
                })
            } else {
                graphics.join(", ")
            };
            widgets::quiet(
                ui,
                &words.f(
                    "machine.known",
                    &[
                        ("os", &profile.os.to_string()),
                        ("arch", &profile.arch.to_string()),
                        ("graphics", &graphics),
                        ("memory", &numbers::mebibytes(profile.memory_mib, language)),
                    ],
                ),
            );
        }
    }
}

fn filters(ui: &mut Ui, library: &mut Library, words: &Words<'_>) {
    let field = ui.add(
        line_field(&mut library.view.query)
            .id_salt("easylabs.library.search")
            .hint_text(words.t("search.hint"))
            .desired_width(f32::INFINITY),
    );
    a11y::name(ui.ctx(), field.id, &words.t("search.name"), None);
    ui.horizontal_wrapped(|ui| {
        for category in CATEGORIES {
            let mut shown = !library.view.hidden.contains(&category);
            let label = words.f(
                "filter.category",
                &[("kind", &category_name(words, category))],
            );
            if ui.checkbox(&mut shown, label).changed() {
                library.view.hidden.retain(|hidden| *hidden != category);
                if !shown {
                    library.view.hidden.push(category);
                }
            }
        }
    });
    let states = [
        (StateFilter::All, words.t("filter.all")),
        (StateFilter::Installed, words.t("filter.installed")),
        (StateFilter::Updates, words.t("filter.updates")),
        (StateFilter::NotInstalled, words.t("filter.not_installed")),
        (StateFilter::Damaged, words.t("filter.damaged")),
    ];
    if let Some(state) = widgets::choice(ui, library.view.state_filter, &states) {
        library.view.state_filter = state;
    }
}

fn entries(ui: &mut Ui, library: &mut Library, words: &Words<'_>, commands: &mut Vec<Command>) {
    let language = words.language();
    let known = knowledge(library);
    let comfortable = library.settings.comfortable_percent;
    let in_tabs = library.own_blocks.in_tabs;
    let mut chosen = None;
    let shown = shown_entries(library, words);
    if shown.is_empty() {
        let response = state_view(
            ui,
            ViewState::Empty {
                title: &words.t("empty.title"),
                hint: &words.t("empty.hint"),
                action: Some(&words.t("empty.clear")),
            },
        );
        if response.action {
            library.view.query.clear();
            library.view.hidden.clear();
            library.view.state_filter = StateFilter::All;
        }
        return;
    }
    let Some(shelf) = &library.shelf else {
        return;
    };
    for category in CATEGORIES {
        let group: Vec<_> = shown
            .iter()
            .filter(|(entry, _)| entry.category == category)
            .collect();
        if group.is_empty() {
            continue;
        }
        widgets::subheading(
            ui,
            &words.f(
                "list.group",
                &[
                    ("kind", &category_name(words, category)),
                    ("count", &group.len().to_string()),
                ],
            ),
        );
        for (entry, status) in group {
            let verdict = fit::judge(&shelf.catalog, &entry.id, &status.fit, &known, comfortable);
            let size = if entry.files.is_empty() {
                words.t("size.none")
            } else {
                numbers::size(entry.total_bytes(), language)
            };
            let row = words.f(
                "list.row",
                &[
                    ("title", &visible(entry.title.get(language), false)),
                    ("state", &state_text(library, words, status)),
                    ("size", &size),
                    ("fit", &fit::verdict_word(words, &verdict)),
                ],
            );
            let selected = library.view.selected.as_deref() == Some(entry.id.as_str());
            let row = ui.selectable_label(selected, row);
            if row.clicked() {
                widgets::show_details(ui, &row, in_tabs, commands);
                if !selected {
                    chosen = Some(entry.id.clone());
                }
            }
        }
    }
    if let Some(id) = chosen {
        library.view.selected = Some(id);
        library.view.allow_unsuitable = false;
        library.view.allow_unknown = false;
        commands.push(Command::DropPreview);
    }
}
