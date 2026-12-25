//! The header of the window: the open project by its name, with the ways to the others behind it,
//! the areas when they are chosen here instead of in the rail, the run that is going on, the
//! window "Try it" once a project is open, the search, the quick settings of the view and, last
//! at its right end in every window, the settings.
//!
//! It is one row. In a narrow window, and with large text, the buttons at its right end show
//! their pictures alone, and the name of the project is cut short; none of the buttons ever
//! goes. How the row is shared out follows from the window, the text and the project alone,
//! never from whether a run goes on: otherwise everything would jump when one starts and when
//! it ends. It is drawn from left to right, as it is read, so that Tab goes through it in that
//! order.

use super::place::{Edge, Form, PlaceButton, area_icon};
use super::project_menu::{least_width, project_menu, wanted_width};
use super::run_button::{rooms, run_button};
use super::view_controls::view_controls;
use super::{
    Intent, action_tooltip, area_name, area_tooltip, button_height, button_width, key_text,
    wrapping_row,
};
use crate::{RunBadge, UiTexts};
use easylabs_egui_kit::{
    ActionButton, Icon, a11y, fit, icon_button, icon_button_with_tip, menu_item, quiet_button,
    theme,
};
use easylabs_theme::Role as ColorRole;
use easylabs_update::Version;
use easylabs_workbench::{ActionId, AppSettings, Area, Keymap, Navigation, ProjectSession};
use egui::accesskit::Role;
use egui::{
    Align, Frame, Key, Label, Layout, Popup, PopupCloseBehavior, Rect, RichText, ScrollArea, Ui,
    UiBuilder, pos2, vec2,
};

/// The share of the header a long name of a project keeps before a button gives up its own.
const NAME_SHARE: f32 = 0.3;

/// What the header shows.
pub struct HeaderFacts<'a> {
    /// The texts of the window.
    pub texts: &'a UiTexts,
    /// The keys in use.
    pub keymap: &'a Keymap,
    /// The area shown.
    pub area: Area,
    /// Where the areas are chosen.
    pub navigation: Navigation,
    /// The open project.
    pub project: Option<&'a ProjectSession>,
    /// The run going on, if an area reported one.
    pub run: Option<&'a RunBadge>,
    /// The version of EasyLabs.
    pub version: &'a Version,
}

/// How the header shares out its row.
#[derive(Debug, Clone, Copy)]
struct Shares {
    /// Whether "Try it" shows its name beside its picture.
    try_out_named: bool,
    /// Whether the search, the view and the settings do.
    others_named: bool,
    /// How the areas look in this row; `None` if they are not in it.
    areas: Option<Form>,
    /// The width of the areas in this row.
    of_areas: f32,
    /// The room for the name of the project, or for what stands there without one.
    name: f32,
    /// The width of "Try it", the search, the view and the settings, with the gap behind each.
    of_buttons: f32,
}

impl Shares {
    /// The first of the ways from the widest to the narrowest that has room in `ui`: the
    /// buttons give up their names, and areas chosen in the header take a row of their own,
    /// before the name of the project has less than its share.
    fn of(ui: &Ui, facts: &HeaderFacts<'_>) -> Self {
        let whole = ui.available_width();
        let space = ui.spacing().item_spacing.x;
        let alone = theme(ui).metrics().min_interactive + space;
        let named = |key: &str| button_width(ui, &facts.texts.text(key), true) + space;
        let open = facts.project.is_some();
        // The room of a run is kept while none goes on, too.
        let (least, all) = if open {
            let (least, all) = rooms(ui, facts.texts);
            (least + space, all + space)
        } else {
            (0.0, 0.0)
        };
        let title = wanted_width(ui, facts) + space;
        // In the smallest window the room for a run gives way before the name of the project does.
        let shortest = least_width(ui).min(title);
        let buttons = |try_out_named: bool, others_named: bool| {
            let try_out = match (open, try_out_named) {
                (false, _) => 0.0,
                (true, true) => named("window.try_out"),
                (true, false) => alone,
            };
            let others = if others_named {
                named("shell.commands") + named("shell.view") + named("settings.title")
            } else {
                3.0 * alone
            };
            try_out + others
        };
        let mut ways = Vec::new();
        if facts.navigation == Navigation::TopBar {
            ways.extend([
                (Some(Form::Both), true, true),
                (Some(Form::Name), true, true),
                (Some(Form::Name), true, false),
                (Some(Form::Name), false, false),
            ]);
        }
        ways.extend([
            (None, true, true),
            (None, true, false),
            (None, false, false),
        ]);
        let mut shares = Self {
            try_out_named: false,
            others_named: false,
            areas: None,
            of_areas: 0.0,
            name: 0.0,
            of_buttons: 0.0,
        };
        for (areas, try_out_named, others_named) in ways {
            let of_areas = areas.map_or(0.0, |form| areas_width(ui, facts, form));
            let of_buttons = buttons(try_out_named, others_named);
            let rest = whole - of_buttons - of_areas;
            shares = Self {
                try_out_named,
                others_named,
                areas,
                of_areas,
                name: (rest - least).min(title).max(shortest),
                of_buttons,
            };
            if rest - all >= title.min(whole * NAME_SHARE) {
                break;
            }
        }
        shares
    }
}

/// Draws the header. Settings changed in its popup "View" are changed in `settings`;
/// returns whether that happened.
pub fn top_bar(
    ui: &mut Ui,
    facts: &HeaderFacts<'_>,
    settings: &mut AppSettings,
    intents: &mut Vec<Intent>,
) -> bool {
    let texts = facts.texts;
    let theme = theme(ui);
    let metrics = *theme.metrics();
    let frame = Frame::new()
        .fill(theme.color(ColorRole::HeaderBg))
        .inner_margin(theme.margin_xy(metrics.gap_m, metrics.gap_s));
    let mut changed = false;
    egui::Panel::top("easylabs.header")
        .frame(frame)
        .show(ui, |ui| {
            a11y::named_scope(ui, Role::Region, &texts.text("shell.header"), None, |ui| {
                let shares = Shares::of(ui, facts);
                changed = first_row(ui, facts, shares, settings, intents);
                // Without room beside the name they take rows of their own.
                if facts.navigation == Navigation::TopBar && shares.areas.is_none() {
                    let both = areas_width(ui, facts, Form::Both) <= ui.available_width();
                    let form = if both { Form::Both } else { Form::Name };
                    area_buttons(ui, facts, form, intents);
                }
            });
        });
    changed
}

/// What the run and the buttons at the right end of the header took when they were drawn last.
/// They are drawn after what stands left of them, so the room for them is known before.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Controls {
    /// From the run to the settings.
    all: f32,
    /// The buttons alone, without the run.
    buttons: f32,
}

impl Controls {
    /// Whether the header has to be drawn again because the controls are `drawn` wide.
    fn differ(self, drawn: Self) -> bool {
        (self.all - drawn.all).abs() > 0.5 || (self.buttons - drawn.buttons).abs() > 0.5
    }
}

/// The first row of the header: the name of the project and the areas at its left, the run and
/// the buttons at its right end. `true` if a setting changed.
fn first_row(
    ui: &mut Ui,
    facts: &HeaderFacts<'_>,
    shares: Shares,
    settings: &mut AppSettings,
    intents: &mut Vec<Intent>,
) -> bool {
    let metrics = *theme(ui).metrics();
    let height = button_height(ui);
    let space = ui.spacing().item_spacing.x;
    let size = vec2(ui.available_size_before_wrap().x, height);
    let row = Rect::from_min_size(ui.cursor().min, size);
    let kept = egui::Id::unique("easylabs.header.controls");
    let known: Option<Controls> = ui.data(|data| data.get_temp(kept));
    let guess = shares.of_buttons - space;
    let controls = known.unwrap_or(Controls {
        all: guess,
        buttons: guess,
    });

    // The name and the areas, in the room the controls at the right leave.
    let end = pos2(row.right() - controls.all - space, row.bottom());
    let mut left = ui.new_child(
        fixed("easylabs.header.left")
            .max_rect(Rect::from_min_max(row.min, end))
            .layout(Layout::left_to_right(Align::Center)),
    );
    left.set_min_height(height);
    project_menu(
        &mut left,
        facts,
        &settings.recent_projects,
        shares.name,
        intents,
    );
    if let Some(form) = shares.areas {
        left.add_space(metrics.gap_s);
        area_buttons(&mut left, facts, form, intents);
    }

    // The run and the buttons, from left to right, so that the last one ends the row. Each has
    // an id of its own: it keeps the keyboard, and the popup "View" stays open, when a run
    // starts or ends.
    let start = pos2(row.right() - controls.all, row.top());
    let mut right = ui.new_child(
        fixed("easylabs.header.right")
            .max_rect(Rect::from_min_max(start, row.max))
            .layout(Layout::left_to_right(Align::Center)),
    );
    right.set_min_height(height);
    if let Some(run) = facts.run {
        let room = row.width() - controls.buttons - space - shares.name - shares.of_areas;
        // Without room for its picture the status bar alone says that it goes on.
        if room >= metrics.min_interactive + space {
            run_button(&mut right, facts.texts, run, room, intents);
        }
    }
    let buttons_from = right.cursor().left();
    if facts.project.is_some() {
        right.scope_builder(fixed("easylabs.header.try_out"), |ui| {
            try_out_button(ui, facts, shares.try_out_named, intents);
        });
    }
    right.scope_builder(fixed("easylabs.header.search"), |ui| {
        search_button(ui, facts, shares.others_named, intents);
    });
    let view = right.scope_builder(fixed("easylabs.header.view"), |ui| {
        view_popup(ui, facts, shares.others_named, settings, intents)
    });
    right.scope_builder(fixed("easylabs.header.settings"), |ui| {
        settings_button(ui, facts, shares.others_named, intents);
    });

    let drawn = right.min_rect();
    ui.advance_cursor_after_rect(left.min_rect().union(drawn));
    let measured = Controls {
        all: drawn.width(),
        buttons: drawn.right() - buttons_from,
    };
    if known != Some(measured) {
        ui.data_mut(|data| data.insert_temp(kept, measured));
    }
    if controls.differ(measured) {
        fit::settle(ui.ctx(), "the controls of the header changed their width");
    }
    view.inner
}

/// A child whose id is `name`, whatever stands before it.
fn fixed(name: &'static str) -> UiBuilder {
    UiBuilder::new().scope_id(egui::Id::unique(name))
}

/// The width the areas take beside the name of the project when they look like `form`.
fn areas_width(ui: &Ui, facts: &HeaderFacts<'_>, form: Form) -> f32 {
    let space = ui.spacing().item_spacing.x;
    let height = button_height(ui);
    let areas = Area::ALL.map(|area| {
        let name = area_name(facts.texts, area);
        area_button(facts, area, &name, form).width(ui, height) + space
    });
    areas.into_iter().sum::<f32>() + theme(ui).metrics().gap_s
}

/// The button of `area`, which is called `name`.
fn area_button<'a>(
    facts: &HeaderFacts<'_>,
    area: Area,
    name: &'a str,
    form: Form,
) -> PlaceButton<'a> {
    PlaceButton {
        icon: area_icon(area),
        name,
        shown: facts.area == area,
        form,
        edge: Edge::Lower,
    }
}

fn area_buttons(ui: &mut Ui, facts: &HeaderFacts<'_>, form: Form, intents: &mut Vec<Intent>) {
    let texts = facts.texts;
    a11y::named_scope(ui, Role::Group, &texts.text("shell.areas"), None, |ui| {
        // A button that does not fit goes on in the next row.
        wrapping_row(ui, |ui| {
            let height = button_height(ui);
            for area in Area::ALL {
                let name = area_name(texts, area);
                let button = area_button(facts, area, &name, form);
                let size = vec2(button.width(ui, height), height);
                let button =
                    button
                        .show(ui, size)
                        .on_hover_text(area_tooltip(texts, facts.keymap, area));
                if button.clicked() {
                    intents.push(Intent::Run(ActionId::GoTo(area)));
                }
            }
        });
    });
}

/// The search over everything: the actions, the settings and the blocks. Its tip says so with
/// the key for it, also where the button is a picture alone.
fn search_button(ui: &mut Ui, facts: &HeaderFacts<'_>, named: bool, intents: &mut Vec<Intent>) {
    let texts = facts.texts;
    let name = texts.text("shell.commands");
    let key = key_text(texts, facts.keymap, ActionId::OpenPalette);
    let finds = texts.text("palette.search");
    let tip = if key.is_empty() {
        finds
    } else {
        format!("{finds} ({key})")
    };
    let button = if named {
        quiet_button(ui, Icon::Search, &name).on_hover_text(tip)
    } else {
        icon_button_with_tip(ui, Icon::Search, &name, &tip)
    };
    if button.clicked() {
        intents.push(Intent::Run(ActionId::OpenPalette));
    }
}

/// The way to the window "Try it", which has the same name. Its tip has the key for it.
fn try_out_button(ui: &mut Ui, facts: &HeaderFacts<'_>, named: bool, intents: &mut Vec<Intent>) {
    let name = facts.texts.text("window.try_out");
    let tip = action_tooltip(facts.texts, facts.keymap, ActionId::OpenTryOut);
    let button = if named {
        ui.add(ActionButton::new(&name).icon(Icon::Chat))
            .on_hover_text(tip)
    } else {
        icon_button_with_tip(ui, Icon::Chat, &name, &tip)
    };
    if button.clicked() {
        intents.push(Intent::Run(ActionId::OpenTryOut));
    }
}

/// The way to the settings, the last button of the header: in every window it stands at the same
/// place. Its tip has the key for it.
fn settings_button(ui: &mut Ui, facts: &HeaderFacts<'_>, named: bool, intents: &mut Vec<Intent>) {
    let name = facts.texts.text("settings.title");
    let tip = action_tooltip(facts.texts, facts.keymap, ActionId::OpenSettings);
    let button = if named {
        quiet_button(ui, Icon::Settings, &name).on_hover_text(tip)
    } else {
        icon_button_with_tip(ui, Icon::Settings, &name, &tip)
    };
    if button.clicked() {
        intents.push(Intent::Run(ActionId::OpenSettings));
    }
}

/// The button "View" and its popup; `true` if a setting changed.
fn view_popup(
    ui: &mut Ui,
    facts: &HeaderFacts<'_>,
    named: bool,
    settings: &mut AppSettings,
    intents: &mut Vec<Intent>,
) -> bool {
    let texts = facts.texts;
    let name = texts.text("shell.view");
    let button = if named {
        quiet_button(ui, Icon::View, &name)
    } else {
        icon_button(ui, Icon::View, &name)
    };
    let mut changed = false;
    // Every size stands in one row.
    let width = easylabs_egui_kit::fit::dialog_width(ui.ctx(), 376.0);
    let shown = Popup::from_toggle_button_response(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(width)
        .show(|ui| {
            let tallest = ui.ctx().content_rect().height() * 0.8;
            ScrollArea::vertical()
                .id_salt("easylabs.view_popup")
                .min_scrolled_height(tallest)
                .max_height(tallest)
                .show(ui, |ui| {
                    changed = view_controls(ui, texts, settings);
                    ui.separator();
                    view_ways(ui, facts, intents);
                });
        });
    // What had the keyboard in the popup is gone with it: its button keeps it.
    let closes = shown.is_some_and(|shown| shown.response.should_close());
    if closes && ui.input(|input| input.key_pressed(Key::Escape)) {
        button.request_focus();
    }
    changed
}

/// What the popup "View" leads to, below the settings of the view. Each way closes it.
fn view_ways(ui: &mut Ui, facts: &HeaderFacts<'_>, intents: &mut Vec<Intent>) {
    let texts = facts.texts;
    // With large text the version does not fit beside the check: it goes on in the next row.
    ui.horizontal_wrapped(|ui| {
        let check = menu_item(ui, Icon::Update, &texts.text("update.check"))
            .on_hover_text(texts.text("update.check_hint"));
        if check.clicked() {
            intents.push(Intent::CheckForUpdates);
        }
        let version = facts.version.to_string();
        let version = texts.format("shell.version", &[("version", version.as_str())]);
        let version = RichText::new(version).weak().small();
        ui.add(Label::new(version).selectable(false).extend());
    });
    let about = ActionId::OpenAbout.title().render(texts.actions());
    if menu_item(ui, Icon::Info, &about).clicked() {
        intents.push(Intent::Run(ActionId::OpenAbout));
    }
}
