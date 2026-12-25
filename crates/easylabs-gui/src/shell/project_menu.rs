//! The open project in the header: its name, and behind it the ways to another one.

use super::top_bar::HeaderFacts;
use super::{Intent, button_width, folder_name, text_width};
use crate::{STRONG_FAMILY, areas::visible_line};
use easylabs_egui_kit::{Icon, a11y, menu_item, theme};
use easylabs_theme::Role as ColorRole;
use easylabs_workbench::{ActionId, project_key};
use egui::menu::menu_style;
use egui::{
    Button, FontFamily, Id, Key, Label, Popup, RichText, ScrollArea, Style, TextStyle, Ui,
    UiBuilder, vec2,
};
use std::path::PathBuf;

/// How many of the projects opened before the menu offers.
const OFFERED: usize = 5;

/// The width of the menu, in which most names and folders stand in one or two lines.
const MENU_WIDTH: f32 = 280.0;

/// The width [`project_menu`] takes where nothing is cut short.
pub(super) fn wanted_width(ui: &Ui, facts: &HeaderFacts<'_>) -> f32 {
    let title = text_width(ui, title(facts), TextStyle::Button).ceil();
    if facts.project.is_some() {
        title + button_width(ui, "", true)
    } else {
        let choose = facts.texts.text("shell.choose_project");
        title + ui.spacing().item_spacing.x + button_width(ui, &choose, true)
    }
}

/// The width [`project_menu`] needs for its button alone, with its text cut short.
pub(super) fn least_width(ui: &Ui) -> f32 {
    button_width(ui, "…", true)
}

/// Draws the name of the open project, at most `room` wide, as the button of a menu: its folder,
/// the projects opened before it (`recent`, the newest first), a new one, another folder, the
/// limits of the project and closing it. Without a project the name of the program stands there,
/// and the button says that one is chosen here.
pub(super) fn project_menu(
    ui: &mut Ui,
    facts: &HeaderFacts<'_>,
    recent: &[String],
    room: f32,
    intents: &mut Vec<Intent>,
) {
    let choose = facts.texts.text("shell.choose_project");
    // The same id whatever else the header shows: the button keeps the keyboard, and the menu
    // stays open, when a run starts or ends.
    let place = UiBuilder::new().scope_id(Id::unique("easylabs.header.project"));
    let drawn = ui.scope_builder(place, |ui| {
        ui.set_max_width(room);
        let mut name = title(facts);
        if facts.project.is_none() {
            let accent = theme(ui).color(ColorRole::Accent);
            // Where both have no room, the button stays.
            let width = text_width(ui, name.clone(), TextStyle::Button).ceil();
            if width + ui.spacing().item_spacing.x + least_width(ui) <= room {
                ui.add(Label::new(name.color(accent)).selectable(false));
            }
            name = RichText::new(choose.as_str());
        }
        let button = Button::new((name, Icon::Down.atom(ui)));
        ui.add(button.truncate().frame_when_inactive(false))
    });
    let mut button = drawn.inner;
    let mut called = choose;
    if let Some(project) = facts.project {
        // The name may be cut short: the whole one shows under the pointer, with its folder.
        let folder = visible_line(&project.info.folder.display().to_string());
        called = title(facts).text().to_owned();
        a11y::name(ui.ctx(), button.id, &called, Some(&folder));
        button = button.on_hover_ui(|ui| {
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.add(Label::new(called.as_str()));
            ui.add(Label::new(RichText::new(folder).weak()));
        });
    }
    let metrics = *theme(ui).metrics();
    let padding = vec2(metrics.gap_s, metrics.gap_xs);
    let shown = Popup::menu(&button)
        .style(move |style: &mut Style| {
            menu_style(style);
            // The menus of egui have hardly any room around their entries.
            style.spacing.button_padding = padding;
        })
        .gap(metrics.gap_xs)
        .width(MENU_WIDTH)
        .accessible_name(called)
        .show(|ui| {
            // With large text the menu may be higher than the window.
            let tallest = ui.ctx().content_rect().height() * 0.8;
            ScrollArea::vertical()
                .id_salt("easylabs.project_menu")
                .min_scrolled_height(tallest)
                .max_height(tallest)
                .show(ui, |ui| ways(ui, facts, recent, intents));
        });
    // Escape gives the keyboard back to the button, also from an entry of the menu.
    let closes = shown.is_some_and(|shown| shown.response.should_close());
    if closes && ui.input(|input| input.key_pressed(Key::Escape)) {
        button.request_focus();
    }
}

/// The open project by its name, or the name of the program.
fn title(facts: &HeaderFacts<'_>) -> RichText {
    let texts = facts.texts;
    let title = match facts.project {
        Some(project) => {
            // The name and the folder come from outside EasyLabs: every character that could
            // hide or reorder what a person reads is written out.
            let name = visible_line(&project.info.file.name);
            texts.format("shell.project", &[("name", name.as_str())])
        }
        None => texts.text("app.name"),
    };
    RichText::new(title)
        .strong()
        .family(FontFamily::Name(STRONG_FAMILY.into()))
}

/// The entries of the menu.
fn ways(ui: &mut Ui, facts: &HeaderFacts<'_>, recent: &[String], intents: &mut Vec<Intent>) {
    let texts = facts.texts;
    let quiet = |ui: &mut Ui, text: String| {
        let text = RichText::new(text).weak().small();
        ui.add(Label::new(text).selectable(false).wrap());
    };
    let open = facts.project.map(|project| &project.info.folder);
    if let Some(folder) = open {
        quiet(ui, visible_line(&folder.display().to_string()));
    }
    let open = open.map(|folder| project_key(folder));
    let others: Vec<&String> = recent
        .iter()
        .filter(|folder| Some(folder.as_str()) != open.as_deref())
        .take(OFFERED)
        .collect();
    let alone = open.is_none() && others.is_empty();
    if !others.is_empty() {
        quiet(ui, texts.text("pane.recent"));
    }
    for folder in others {
        let entry = menu_item(ui, Icon::Folder, &folder_name(folder));
        if entry.on_hover_text(visible_line(folder)).clicked() {
            intents.push(Intent::OpenProjectAt(PathBuf::from(folder)));
        }
    }
    if !alone {
        ui.separator();
    }
    for (icon, action) in [
        (Icon::Add, ActionId::NewProject),
        (Icon::Folder, ActionId::OpenProject),
        (Icon::Shield, ActionId::ChangeLimits),
        (Icon::Close, ActionId::CloseProject),
    ] {
        let of_the_open_one = matches!(action, ActionId::ChangeLimits | ActionId::CloseProject);
        if of_the_open_one && open.is_none() {
            continue;
        }
        let name = action.title().render(texts.actions());
        if menu_item(ui, icon, &name).clicked() {
            intents.push(Intent::Run(action));
        }
    }
}
