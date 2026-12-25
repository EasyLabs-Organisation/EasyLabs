//! The first start: one page on which a person sets up EasyLabs before it does anything. The
//! language, the look, the layout, the folder of their projects, whether to look for updates and
//! whether EasyLabs goes into the menu of the desktop. Every row has an answer already, so that
//! one press on the button is enough.

use crate::areas::{folders::PlaceChoice, visible_line};
use crate::shell::{button_height, button_width, text_width};
use crate::{Services, UiTexts};
use easylabs_egui_kit::fit::{dialog_width, fitted};
use easylabs_egui_kit::{a11y, dialog_frame, page, primary_button, segments, theme};
use easylabs_i18n::Language;
use easylabs_workbench::{
    AppSettings, Arrangement, LegacyResult, TaskRunner, ThemeChoice, WbError,
};
use egui::accesskit::Role as A11yRole;
use egui::{Align, Button, Context, Label, Layout, RichText, TextStyle, Ui, Vec2};

/// How wide the page is where the window has the room.
const WIDTH: f32 = 560.0;

/// The room, in lines of text, below which a name stands above its choice and not beside it.
const TWO_COLUMNS_LINES: f32 = 18.0;

/// What the first start found of the earlier application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyReport {
    /// It was not looked for.
    NotLooked,
    /// Its settings were taken over: the settings of the window hold them.
    Imported {
        /// The language, which only the answer of the person sets.
        language: Language,
        /// What was not taken over.
        ignored: Vec<&'static str>,
    },
    /// There were none.
    NothingFound,
    /// They were there but could not be used.
    Refused {
        /// The code of the reason.
        code: String,
    },
}

impl LegacyReport {
    /// The report of what `import_legacy_settings` returned.
    pub fn of(result: &Result<LegacyResult, WbError>) -> Self {
        match result {
            Ok(LegacyResult {
                imported: Some(old),
                ignored,
            }) => Self::Imported {
                language: old.language,
                ignored: ignored.clone(),
            },
            Ok(LegacyResult { imported: None, .. }) => Self::NothingFound,
            Err(error) => Self::Refused {
                code: error.code().to_owned(),
            },
        }
    }
}

/// The state of the dialog of the first start. What it does not hold, it changes in the settings
/// at once.
#[derive(Debug)]
pub struct FirstStart {
    /// The language chosen; the window speaks it while the dialog is open.
    pub chosen: Language,
    /// Whether EasyLabs looks for updates at every start from now on. Off until the user
    /// ticks it: without their word nothing goes to the network.
    pub check_updates: bool,
    /// Whether EasyLabs makes its entry in the menu of the desktop; `None` where it has none to
    /// make. On until the user takes the tick away: nobody else makes one for them.
    pub menu_entry: Option<bool>,
    /// What was found of the earlier application.
    pub legacy: LegacyReport,
    /// Choosing another folder for the projects.
    pub projects: PlaceChoice,
}

/// What the dialog of the first start needs besides its state and the settings.
pub struct FirstStartFacts<'a> {
    /// The texts in the language of the window.
    pub texts: &'a UiTexts,
    /// Where the question for a folder waits for its answer.
    pub tasks: &'a TaskRunner,
    /// The file dialogs and the folder projects go to unless another one is chosen.
    pub services: &'a Services,
}

/// Draws the dialog of the first start; `true` when the user starts EasyLabs. The look, the
/// layout and a folder that was chosen go into `settings` at once.
pub fn first_start_ui(
    ctx: &Context,
    facts: &FirstStartFacts<'_>,
    state: &mut FirstStart,
    settings: &mut AppSettings,
) -> bool {
    let texts = facts.texts;
    let mut start = false;
    let id = super::first_start_dialog_id();
    let forward = super::take_forward(ctx, id);
    let title = texts.text("first_start.title");
    let intro = texts.text("first_start.intro");
    let question = egui::Modal::new(id).frame(dialog_frame(ctx));
    question.show(ctx, |ui| {
        if forward {
            ui.ctx().move_to_top(ui.layer_id());
        }
        ui.set_max_width(dialog_width(ctx, WIDTH));
        // The body scrolls in a small window; the button that starts stays in view.
        start = a11y::named_scope(ui, A11yRole::Dialog, &title, Some(&intro), |ui| {
            fitted(
                ui,
                "first_start",
                |ui| {
                    ui.heading(&title);
                    ui.add(Label::new(&intro).wrap());
                    legacy(ui, texts, &state.legacy);
                    ui.add_space(theme(ui).metrics().gap_m);
                    rows(ui, facts, state, settings);
                },
                |ui| {
                    ui.separator();
                    let button = primary_button(ui, &texts.text("first_start.start"));
                    // The one way on has the focus first, so that the keyboard reaches it at once.
                    if super::unsaved::first_frame(ui.ctx(), id) || forward {
                        button.request_focus();
                    }
                    button.clicked()
                },
            )
        })
        .inner;
    });
    start
}

/// Everything there is to choose, one row each.
fn rows(
    ui: &mut Ui,
    facts: &FirstStartFacts<'_>,
    state: &mut FirstStart,
    settings: &mut AppSettings,
) {
    let texts = facts.texts;
    let language = texts.text("view.language");
    let look = texts.text("view.theme");
    let layout = texts.text("view.arrangement");
    let projects = texts.text("first_start.projects");
    let updates = texts.text("first_start.updates_name");
    let menu = texts.text("first_start.menu_name");
    let size = texts.text("view.size");
    let width = page::fact_width(
        ui,
        &[&language, &look, &layout, &projects, &updates, &menu, &size],
    )
    .ceil();

    let languages = [Language::En, Language::De].map(|own| (own, texts.language_name(own)));
    choice(
        ui,
        width,
        "language",
        &language,
        &mut state.chosen,
        &languages,
    );

    let looks = [
        (ThemeChoice::Light, texts.text("view.light")),
        (ThemeChoice::Dark, texts.text("view.dark")),
        (ThemeChoice::HighContrast, texts.text("view.high_contrast")),
    ];
    let theme = &mut settings.appearance.theme;
    choice(ui, width, "look", &look, theme, &looks);

    // No row chooses the size; one that came along explains why everything is larger or smaller.
    let percent = settings.appearance.scale_percent;
    if matches!(state.legacy, LegacyReport::Imported { .. }) && percent != 100 {
        let percent = percent.to_string();
        let value = texts.format("view.size_value", &[("percent", percent.as_str())]);
        row(ui, width, &size, |ui| {
            let height = button_height(ui);
            let line = Vec2::new(ui.available_width(), height);
            ui.allocate_ui_with_layout(line, Layout::left_to_right(Align::Center), |ui| {
                ui.label(value);
            });
        });
    }

    let layouts = [
        (Arrangement::Simple, texts.text("first_start.simple")),
        (Arrangement::Expert, texts.text("view.expert")),
    ];
    let arrangement = &mut settings.workspace.arrangement;
    choice(ui, width, "layout", &layout, arrangement, &layouts);

    row(ui, width, &projects, |ui| {
        projects_ui(ui, facts, state, settings, &projects);
    });

    row(ui, width, &updates, |ui| {
        ui.checkbox(&mut state.check_updates, texts.text("update.at_start"));
        page::hint(ui, &texts.text("first_start.updates"));
    });

    if let Some(wanted) = &mut state.menu_entry {
        row(ui, width, &menu, |ui| {
            ui.checkbox(wanted, texts.text("menu.at_first_start"))
                .on_hover_text(texts.text("menu.files"));
            page::hint(ui, &texts.text("menu.what"));
        });
    }
}

/// One row of the page: `name` in a column `name_width` wide and beside it what `add` draws, the
/// name on the middle line of a control. Where the room is narrow, or the text large, the name
/// stands above.
fn row(ui: &mut Ui, name_width: f32, name: &str, add: impl FnOnce(&mut Ui)) {
    let metrics = *theme(ui).metrics();
    let label = |ui: &mut Ui| {
        let name = RichText::new(name).strong();
        ui.add(Label::new(name).wrap().selectable(false));
    };
    let line = ui.text_style_height(&TextStyle::Body);
    if ui.available_width() < TWO_COLUMNS_LINES * line {
        label(ui);
        add(ui);
    } else {
        let height = button_height(ui).max(metrics.min_interactive);
        ui.horizontal_top(|ui| {
            let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, metrics.gap_m);
            let column = Vec2::new(name_width, height);
            ui.allocate_ui_with_layout(column, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(column);
                label(ui);
            });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                add(ui);
            });
        });
    }
    ui.add_space(metrics.gap_s);
}

/// A [`row`] with a few short choices, of which `current` is chosen. `id` tells the rows apart: the
/// name changes with the language.
fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    name_width: f32,
    id: &str,
    name: &str,
    current: &mut T,
    choices: &[(T, String)],
) {
    let choices: Vec<(T, &str)> = choices
        .iter()
        .map(|(value, text)| (*value, text.as_str()))
        .collect();
    row(ui, name_width, name, |ui| {
        segments(ui, id, name, current, &choices);
    });
}

/// The folder new projects will go to, and the button for another one.
fn projects_ui(
    ui: &mut Ui,
    facts: &FirstStartFacts<'_>,
    state: &mut FirstStart,
    settings: &mut AppSettings,
    name: &str,
) {
    let texts = facts.texts;
    let asked = state.projects.is_open();
    if let Some(place) = state.projects.take() {
        settings.projects_folder = Some(place.folder.to_string_lossy().into_owned());
    }
    let asks = state.projects.is_open();
    let folder = settings.projects_folder_or(facts.services.projects_for(state.chosen));
    let folder = visible_line(&folder.to_string_lossy());
    let text = texts.text("first_start.projects_change");
    let needs = text_width(ui, folder.as_str(), TextStyle::Body)
        + ui.spacing().item_spacing.x
        + button_width(ui, &text, false);
    let beside = needs.ceil() <= ui.available_width();
    let parts = |ui: &mut Ui| {
        ui.add(Label::new(folder.as_str()).wrap());
        ui.add_enabled(!asks, Button::new(text.as_str()))
    };
    // A long path takes the lines it needs, with the button below it.
    let change = if beside {
        ui.horizontal(parts).inner
    } else {
        parts(ui)
    };
    a11y::name(ui.ctx(), change.id, &text, Some(name));
    if asked && !asks {
        // It could not be pressed while its dialog was open, and so lost the keyboard.
        change.request_focus();
    }
    if change.clicked() {
        let title = texts.text("settings.projects_choose");
        state
            .projects
            .ask(title, &facts.services.files, facts.tasks);
    }
    state.projects.refusal_ui(ui, texts);
}

/// What became of the settings of the earlier application. What was taken over stands in the
/// rows. Someone who never had it reads nothing about it.
fn legacy(ui: &mut Ui, texts: &UiTexts, report: &LegacyReport) {
    match report {
        LegacyReport::NotLooked | LegacyReport::NothingFound => {}
        LegacyReport::Refused { code } => {
            let line = texts.format("first_start.refused", &[("code", code.as_str())]);
            ui.add(Label::new(line).wrap());
        }
        LegacyReport::Imported { ignored, .. } => {
            ui.add(Label::new(texts.text("first_start.taken_over")).wrap());
            if !ignored.is_empty() {
                // The names of the earlier application in words of the window; a name it
                // does not know stands as it is.
                let what = ignored
                    .iter()
                    .map(|name| match *name {
                        "compute" => texts.text("first_start.field.compute"),
                        other => (*other).to_owned(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let line = texts.format("first_start.ignored", &[("what", what.as_str())]);
                page::hint(ui, &line);
            }
        }
    }
}
