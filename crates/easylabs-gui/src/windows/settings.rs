//! The settings window: every setting of the window that has an effect, a short list for
//! beginners and all of them for experts, a way back to the defaults for each part, whether
//! EasyLabs asks for updates at start, and undo for all of it. Every change takes effect at
//! once and is saved in the background.

use super::machines::MachinesSection;
use super::menu::MenuSection;
use crate::areas::{folders::PlaceChoice, visible_line};
use crate::look::first_settings;
use crate::shell::keys::chord;
use crate::shell::view_controls::{
    arrangement_row, choice_row, density_row, hint, language_row, navigation_row, preset_row,
    saved_layouts, size_row, theme_row,
};
use crate::{Services, UiTexts};
use easylabs_egui_kit::{
    Icon, Sign, a11y, fit, icon_button, page, slider, status_line, theme, window_head_with,
};
use easylabs_i18n::Language;
use easylabs_theme::{MAX_TEXT_SIZE_PERCENT, MIN_TEXT_SIZE_PERCENT};
use easylabs_workbench::{
    ActionId, ActionRegistry, Animation, AppSettings, Appearance, Area, Arrangement,
    CanvasSettings, Corners, KeyChord, Keymap, SettingsSection, ShortcutSettings, SnapshotHistory,
    TaskRunner, UpdateSettings, WbError, WorkspaceSettings,
};
use egui::{
    Align2, Context, Event, Id, Key, Label, Rect, RichText, ScrollArea, Separator, Slider,
    TextStyle, TextWrapMode, Ui, UiBuilder, Vec2, WidgetInfo, WidgetText, vec2,
};

/// The most recent projects Start can be asked to list.
const MAX_RECENT: u32 = 50;

/// How wide the window is, in lines of text: with larger text it is wider.
const WIDTH_LINES: f32 = 32.0;

/// How high the window is at most, in lines of text. The short list fits into that.
const HEIGHT_LINES: f32 = 40.0;

/// The settings that "Undo" in the settings window takes back. The arrangements are not
/// among them: they change while panes are dragged, and undo there belongs to the area.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewValues {
    language: Option<Language>,
    appearance: Appearance,
    canvas: CanvasSettings,
    workspace: WorkspaceSettings,
    shortcuts: ShortcutSettings,
    updates: UpdateSettings,
    projects_folder: Option<String>,
}

impl ViewValues {
    /// The values of `settings`.
    pub fn of(settings: &AppSettings) -> Self {
        Self {
            language: settings.language,
            appearance: settings.appearance.clone(),
            canvas: settings.canvas.clone(),
            workspace: settings.workspace.clone(),
            shortcuts: settings.shortcuts.clone(),
            updates: settings.updates.clone(),
            projects_folder: settings.projects_folder.clone(),
        }
    }

    /// Puts the values back into `settings`.
    pub fn restore(self, settings: &mut AppSettings) {
        settings.language = self.language;
        settings.appearance = self.appearance;
        settings.canvas = self.canvas;
        settings.workspace = self.workspace;
        settings.shortcuts = self.shortcuts;
        settings.updates = self.updates;
        settings.projects_folder = self.projects_folder;
    }
}

/// The undo list of the settings.
pub type SettingsHistory = SnapshotHistory<ViewValues>;

/// What the settings window holds between frames.
#[derive(Debug, Default)]
pub struct SettingsWindow {
    /// The name typed for a new saved arrangement.
    pub layout_name: String,
    /// Whether every setting is shown; `None` follows the arrangement: the short list in
    /// the simple arrangement, all settings in the expert one.
    pub show_all: Option<bool>,
    /// The action whose new key is awaited.
    pub recording: Option<ActionId>,
    /// The key pressed for [`Self::recording`], not handled yet.
    pub captured: Option<KeyChord>,
    /// The action whose last new key was refused, and why, in words.
    pub key_problem: Option<(ActionId, String)>,
    /// The machines that can compute runs besides this computer.
    pub machines: MachinesSection,
    /// The entry in the menu of the desktop.
    pub menu: MenuSection,
    /// Choosing the folder new projects go to.
    pub projects: PlaceChoice,
    /// The size of the window when it was drawn last.
    drawn: Option<Vec2>,
}

impl SettingsWindow {
    /// Awaits no new key any more: the list that asked for it is not on the screen. The keys do
    /// again what they always do.
    pub fn stop_recording(&mut self) {
        self.recording = None;
        self.captured = None;
    }

    /// Keeps why `action` did not get the key it was given, and says it to a screen reader: the
    /// keyboard is on a button, not on the reason.
    fn refuse_key(&mut self, ctx: &Context, action: ActionId, why: String) {
        a11y::announce(ctx, why.clone());
        self.key_problem = Some((action, why));
    }
}

/// What happened in the settings window this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SettingsOutcome {
    /// A setting changed.
    pub changed: bool,
    /// "Undo" was pressed.
    pub undo: bool,
    /// "Redo" was pressed.
    pub redo: bool,
    /// The window is to close.
    pub close: bool,
    /// "Check for updates now" was pressed.
    pub check_updates: bool,
    /// The limits of the project are to be changed.
    pub limits: bool,
    /// The window "Agents" is to open.
    pub agents: bool,
    /// The place of the window, if it was drawn.
    pub rect: Option<Rect>,
}

/// What the settings window needs besides the settings.
pub struct SettingsFacts<'a> {
    /// The texts in the language of the window.
    pub texts: &'a UiTexts,
    /// The area shown, whose saved arrangements are offered.
    pub area: Area,
    /// The undo list of the settings.
    pub history: &'a SettingsHistory,
    /// The actions and their standard keys.
    pub registry: &'a ActionRegistry,
    /// The keys in use.
    pub keymap: &'a Keymap,
    /// Whether a project is open: agents are let into one project at a time.
    pub project_open: bool,
    /// The name of the safety profile in effect for the open project, translated.
    pub profile: Option<&'a str>,
    /// Whether a run goes on: it keeps the limits it started with.
    pub run_goes_on: bool,
    /// Where the parts about other machines and about the menu read, write and check.
    pub tasks: &'a TaskRunner,
    /// What the window reaches outside itself, for the same parts.
    pub services: &'a Services,
}

/// While a new key is awaited, takes the key pressed this frame out of the input, before
/// any action or control sees it. Escape ends the waiting and keeps the old key; Tab, and
/// Enter or Space without Ctrl or Alt, are left to the controls, so that "No key" and
/// "Cancel" can be reached and pressed with the keyboard.
pub fn capture_key(ctx: &Context, window: &mut SettingsWindow) {
    if window.recording.is_none() {
        return;
    }
    let mut cancelled = false;
    let mut captured = None;
    ctx.input_mut(|input| {
        input.events.retain(|event| {
            let Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            let plain = !(modifiers.ctrl || modifiers.command || modifiers.alt);
            let for_controls =
                *key == Key::Tab || (plain && matches!(key, Key::Enter | Key::Space));
            if for_controls {
                // Enter that asked for the new key repeats itself while it is held down, and
                // the keyboard is on "No key" by then.
                return !repeat || *key == Key::Tab;
            }
            if *pressed && captured.is_none() && !cancelled {
                if *key == Key::Escape && modifiers.is_none() {
                    cancelled = true;
                } else {
                    captured = chord(*key, *modifiers);
                }
            }
            false
        });
    });
    if cancelled {
        window.recording = None;
    } else if captured.is_some() {
        window.captured = captured;
    }
}

/// The size of the window, with its margins and its outline, as far as the main window has the
/// room.
fn size(ctx: &Context) -> Vec2 {
    let body = TextStyle::Body.resolve(&ctx.global_style());
    let line = ctx.fonts_mut(|fonts| fonts.row_height(&body));
    let room = super::window_room(ctx).size();
    vec2(WIDTH_LINES * line, HEIGHT_LINES * line).min(room)
}

/// Draws the settings window in the middle of the main window, with everything else dimmed. It is
/// as high as what it shows, up to [`HEIGHT_LINES`], and scrolls from there on.
pub fn settings_window(
    ctx: &Context,
    facts: &SettingsFacts<'_>,
    settings: &mut AppSettings,
    window: &mut SettingsWindow,
) -> SettingsOutcome {
    let texts = facts.texts;
    let mut outcome = SettingsOutcome::default();
    outcome.changed |= take_captured(ctx, facts, settings, window);
    let id = super::OverWindow::Settings.id();
    let size = size(ctx);
    // Every change took effect and is saved, so nothing is lost with the window.
    outcome.close = super::dim_behind(ctx, id);
    let shown = egui::Window::new(texts.text("settings.title"))
        .id(id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .constrain_to(super::window_room(ctx))
        .default_width(size.x)
        .min_width(size.x)
        .max_width(size.x)
        .show(ctx, |ui| {
            let top = ui.cursor().top();
            head(ui, facts, &mut outcome);
            ui.separator();
            let style = ui.style();
            let outline = 2.0 * style.visuals.window_stroke.width;
            let around = style.spacing.window_margin.sum().y + outline;
            let room = size.y - around - (ui.cursor().top() - top);
            let room = room.max(theme(ui).metrics().min_interactive);
            ScrollArea::vertical()
                .id_salt("easylabs.settings.scroll")
                .max_height(room)
                // Not only as high as the window was when it showed less.
                .min_scrolled_height(room)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let (changed, check_updates) = short(ui, facts, settings, window);
                    outcome.changed |= changed;
                    outcome.check_updates |= check_updates;
                    let all = shows_all(settings, window);
                    if all {
                        outcome.changed |= rest(ui, facts, settings, window);
                        if let Some(entry) = &facts.services.menu_entry {
                            part_line(ui);
                            page::heading(ui, &texts.text("menu.section"));
                            window.menu.ui(ui, texts, facts.tasks, entry);
                        }
                        window.machines.ui(ui, texts, facts.tasks, facts.services);
                        part_line(ui);
                        outcome.limits |= limits(ui, facts);
                        part_line(ui);
                        outcome.agents |= agents(ui, texts, facts.project_open);
                        part_line(ui);
                        outcome.changed |= reset_all(ui, texts, settings);
                    } else {
                        window.stop_recording();
                    }
                    part_line(ui);
                    if more_or_fewer(ui, texts, all) {
                        window.show_all = Some(!all);
                    }
                });
        });
    if let Some(shown) = shown {
        let rect = shown.response.rect;
        // It stands in the middle by the size it had when it was drawn last.
        let before = window.drawn.replace(rect.size());
        if before.is_none_or(|before| (before - rect.size()).length() > 0.5) {
            fit::settle(ctx, "the settings window changed its size");
        }
        outcome.rect = Some(rect);
    }
    outcome
}

/// The button that shows every setting, or only the short list again. It stands at the end of
/// either, so that nothing below it is overlooked. `true` if it was pressed.
fn more_or_fewer(ui: &mut Ui, texts: &UiTexts, all: bool) -> bool {
    let text = texts.text(if all {
        "settings.show_fewer"
    } else {
        "settings.show_all"
    });
    // The same button in both places: it keeps the keyboard.
    let place = UiBuilder::new().scope_id(Id::unique("easylabs.settings.more_or_fewer"));
    ui.scope_builder(place, |ui| ui.button(text).clicked())
        .inner
}

/// The head of the window. "Undo" and "Redo" stand beside the title once there is something
/// to take back; the cross keeps its place, so nothing below moves then.
fn head(ui: &mut Ui, facts: &SettingsFacts<'_>, outcome: &mut SettingsOutcome) {
    let texts = facts.texts;
    let history = facts.history;
    let steps = [
        (Icon::Undo, "action_title.undo", history.can_undo()),
        (Icon::Redo, "action_title.redo", history.can_redo()),
    ];
    let count = if history.can_undo() || history.can_redo() {
        2
    } else {
        0
    };
    let title = texts.text("settings.title");
    let close = texts.text("window_placeholder.close");
    let cross = window_head_with(ui, &title, &close, count, |ui| {
        for (icon, key, can) in steps {
            let name = texts.text(key);
            let step = ui.add_enabled_ui(can, |ui| icon_button(ui, icon, &name));
            if step.inner.clicked() {
                match icon {
                    Icon::Undo => outcome.undo = true,
                    _ => outcome.redo = true,
                }
            }
        }
    });
    if cross.clicked() {
        outcome.close = true;
    }
}

/// Whether every setting is shown ([`SettingsWindow::show_all`]).
fn shows_all(settings: &AppSettings, window: &SettingsWindow) -> bool {
    window
        .show_all
        .unwrap_or(settings.workspace.arrangement == Arrangement::Expert)
}

/// The room between one setting and the next: more than within one, so that a title is read
/// with what stands below it and not with what stands above.
fn setting_gap(ui: &mut Ui) {
    ui.add_space(theme(ui).metrics().gap_m);
}

/// The line between two parts of the window, with a [`setting_gap`] on either side.
pub(super) fn part_line(ui: &mut Ui) {
    let gap = theme(ui).metrics().gap_m;
    ui.add(Separator::default().spacing(2.0 * gap));
}

/// The title of a setting, as the rows of choices have theirs.
fn setting_title(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).strong()).selectable(false));
}

/// Draws one setting and changes it in place; `true` if it was changed.
type Row = fn(&mut Ui, &UiTexts, &mut AppSettings) -> bool;

/// Draws `rows` below each other, each with a [`setting_gap`] after it; `true` if one was
/// changed.
fn setting_rows(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings, rows: &[Row]) -> bool {
    let mut changed = false;
    for row in rows {
        changed |= row(ui, texts, settings);
        setting_gap(ui);
    }
    changed
}

/// The few things most people change, always at the top: the language, the theme, the size,
/// where new projects go and the updates. Returns whether a setting changed and whether "Check
/// for updates now" was pressed.
fn short(
    ui: &mut Ui,
    facts: &SettingsFacts<'_>,
    settings: &mut AppSettings,
    window: &mut SettingsWindow,
) -> (bool, bool) {
    let texts = facts.texts;
    let mut changed = setting_rows(ui, texts, settings, &[language_row, theme_row, size_row]);
    changed |= projects_row(ui, facts, settings, &mut window.projects);
    setting_gap(ui);
    let (updated, check_updates) = updates(ui, texts, &mut settings.updates);
    changed |= updated;
    (changed, check_updates)
}

/// The rest of the look and of the way of working, with the keys. Returns whether a setting
/// changed.
fn rest(
    ui: &mut Ui,
    facts: &SettingsFacts<'_>,
    settings: &mut AppSettings,
    window: &mut SettingsWindow,
) -> bool {
    let texts = facts.texts;
    part_line(ui);
    page::heading(ui, &texts.text("settings.appearance"));
    let mut changed = setting_rows(
        ui,
        texts,
        settings,
        &[preset_row, text_size, motion_row, density_row, corners_row],
    );
    changed |= reset_button(ui, texts, "settings.reset_appearance", || {
        settings.reset_to(SettingsSection::Appearance, first_settings());
    });

    part_line(ui);
    page::heading(ui, &texts.text("settings.work"));
    changed |= setting_rows(ui, texts, settings, &[navigation_row, arrangement_row]);
    if settings.workspace.arrangement == Arrangement::Expert {
        changed |= saved_layouts(ui, texts, settings, facts.area, &mut window.layout_name);
        setting_gap(ui);
    }
    changed |= setting_rows(ui, texts, settings, &[recent_limit]);
    changed |= reset_button(ui, texts, "settings.reset_work", || {
        settings.reset_to(SettingsSection::Workspace, first_settings());
    });

    part_line(ui);
    let list = page::fold_header(ui, texts.text("settings.keys"))
        .id_salt("easylabs.settings.keys")
        .show(ui, |ui| {
            changed |= keys(ui, facts, settings, window);
        });
    if list.body_returned.is_none() {
        window.stop_recording();
    }
    changed
}

/// The button that puts every setting back to how it was at the first start, and what it leaves
/// alone. Returns whether it was pressed.
fn reset_all(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let changed = reset_button(ui, texts, "settings.reset_all", || {
        for section in [
            SettingsSection::Appearance,
            SettingsSection::Canvas,
            SettingsSection::Workspace,
            SettingsSection::Shortcuts,
        ] {
            settings.reset_to(section, first_settings());
        }
    });
    hint(ui, &texts.text("settings.reset_all_hint"));
    changed
}

/// The part "Updates": whether EasyLabs asks at start (off unless switched on) and a button
/// that asks now. Returns whether the setting changed and whether to ask now.
fn updates(ui: &mut Ui, texts: &UiTexts, updates: &mut UpdateSettings) -> (bool, bool) {
    // Titled like the rows above it, not like a part of its own.
    setting_title(ui, &texts.text("update.section"));
    let changed = ui
        .checkbox(&mut updates.check_at_start, texts.text("update.at_start"))
        .changed();
    hint(ui, &texts.text("update.at_start_hint"));
    let check = ui
        .button(texts.text("update.check_now"))
        .on_hover_text(texts.text("update.check_hint"))
        .clicked();
    (changed, check)
}

/// The part about the limits of the open project: which hold, and the button that changes them.
/// `true` if it was pressed.
fn limits(ui: &mut Ui, facts: &SettingsFacts<'_>) -> bool {
    let texts = facts.texts;
    let title = facts.profile.map_or_else(
        || texts.text("approve.profile"),
        |profile| texts.format("shell.profile", &[("profile", profile)]),
    );
    page::heading(ui, &title);
    hint(ui, &texts.text("settings.limits_hint"));
    let blocked = if facts.profile.is_none() {
        Some("settings.limits_no_project")
    } else {
        facts.run_goes_on.then_some("approve.change_blocked")
    };
    let change = egui::Button::new(texts.text("approve.change_button")).wrap();
    let pressed = ui.add_enabled(blocked.is_none(), change).clicked();
    if let Some(blocked) = blocked {
        hint(ui, &texts.text(blocked));
    }
    pressed
}

/// The part "Agents", last of all settings since most people never need it: what an agent
/// is, and the button that opens the window for the project. `true` if it was pressed.
fn agents(ui: &mut Ui, texts: &UiTexts, project_open: bool) -> bool {
    page::heading(ui, &texts.text("agents.title"));
    hint(ui, &texts.text("agents.what"));
    hint(ui, &texts.text("agents.who_needs_it"));
    let open = egui::Button::new(texts.text("agents.open_window")).wrap();
    let pressed = ui.add_enabled(project_open, open).clicked();
    if !project_open {
        hint(ui, &texts.text("agents.no_project"));
    }
    pressed
}

/// A button that puts something back to what it is at the first start; `true` if it was pressed.
fn reset_button(ui: &mut Ui, texts: &UiTexts, key: &str, reset: impl FnOnce()) -> bool {
    if ui.button(texts.text(key)).clicked() {
        reset();
        return true;
    }
    false
}

/// The size of text alone, in steps of 5 %.
fn text_size(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let mut percent = settings
        .appearance
        .text_size_percent
        .clamp(MIN_TEXT_SIZE_PERCENT, MAX_TEXT_SIZE_PERCENT);
    let shown = percent.to_string();
    let shown = texts.format("view.size_value", &[("percent", shown.as_str())]);
    let control = Slider::new(&mut percent, MIN_TEXT_SIZE_PERCENT..=MAX_TEXT_SIZE_PERCENT)
        .step_by(5.0)
        .text(texts.text("settings.text_size"));
    let moved = slider(ui, control, &shown).changed();
    hint(ui, &texts.text("settings.text_size_hint"));
    if moved && percent != settings.appearance.text_size_percent {
        settings.appearance.text_size_percent = percent;
        return true;
    }
    false
}

/// Movement on or off. "Reduced" in a file written by hand acts like off and is shown so.
fn motion_row(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let mut on = settings.appearance.animation == Animation::Full;
    let choices = [
        (true, texts.text("settings.motion_on")),
        (false, texts.text("settings.motion_off")),
    ];
    let changed = choice_row(ui, &texts.text("settings.motion"), &mut on, &choices);
    hint(ui, &texts.text("settings.motion_hint"));
    if changed {
        settings.appearance.animation = if on { Animation::Full } else { Animation::Off };
    }
    changed
}

/// How round corners are.
fn corners_row(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let choices = [
        (Corners::Square, texts.text("settings.corners_square")),
        (Corners::Small, texts.text("settings.corners_small")),
        (Corners::Medium, texts.text("settings.corners_medium")),
        (Corners::Large, texts.text("settings.corners_large")),
    ];
    choice_row(
        ui,
        &texts.text("settings.corners"),
        &mut settings.appearance.corners,
        &choices,
    )
}

/// The folder new projects go to, and choosing another one.
fn projects_row(
    ui: &mut Ui,
    facts: &SettingsFacts<'_>,
    settings: &mut AppSettings,
    choice: &mut PlaceChoice,
) -> bool {
    let texts = facts.texts;
    let mut changed = false;
    if let Some(place) = choice.take() {
        let folder = Some(place.folder.to_string_lossy().into_owned());
        changed = settings.projects_folder != folder;
        settings.projects_folder = folder;
    }
    let folder = settings.projects_folder_or(&facts.services.projects);
    let standard = facts.services.projects_for(texts.language());
    let elsewhere = folder != standard;
    let folder = visible_line(&folder.to_string_lossy());
    // A path that has no room beside the title goes below it.
    page::text_row(ui, |ui| {
        setting_title(ui, &texts.text("settings.projects"));
        hint(ui, &folder);
    });
    page::button_row(ui, |ui| {
        let change = egui::Button::new(texts.text("settings.projects_change"));
        if ui.add_enabled(!choice.is_open(), change).clicked() {
            let title = texts.text("settings.projects_choose");
            choice.ask(title, &facts.services.files, facts.tasks);
        }
        if elsewhere
            && ui
                .button(texts.text("settings.projects_standard"))
                .clicked()
        {
            // The folder of the language is remembered: another language later moves nothing.
            settings.projects_folder = (standard != facts.services.projects)
                .then(|| standard.to_string_lossy().into_owned());
            changed = true;
        }
    });
    choice.refusal_ui(ui, texts);
    hint(ui, &texts.text("settings.projects_hint"));
    changed
}

/// How many recent projects Start lists.
fn recent_limit(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let mut limit = settings.workspace.recent_limit.clamp(1, MAX_RECENT);
    let shown = limit.to_string();
    let control = Slider::new(&mut limit, 1..=MAX_RECENT).text(texts.text("settings.recent_limit"));
    let moved = slider(ui, control, &shown).changed();
    hint(ui, &texts.text("settings.recent_hint"));
    if moved && limit != settings.workspace.recent_limit {
        settings.workspace.recent_limit = limit;
        return true;
    }
    false
}

/// Gives the key captured for the recorded action to it, or says why it cannot have it.
fn take_captured(
    ctx: &Context,
    facts: &SettingsFacts<'_>,
    settings: &mut AppSettings,
    window: &mut SettingsWindow,
) -> bool {
    let Some(chord) = window.captured.take() else {
        return false;
    };
    let Some(action) = window.recording.take() else {
        return false;
    };
    let given = [chord.clone()];
    match facts
        .registry
        .rebind(&mut settings.shortcuts, action, vec![chord])
    {
        Ok(()) => {
            window.key_problem = None;
            say_keys(ctx, facts, action, &given);
            true
        }
        Err(error) => {
            window.refuse_key(ctx, action, key_problem(facts, &error));
            false
        }
    }
}

/// Says to a screen reader which keys `action` has from now on.
fn say_keys(ctx: &Context, facts: &SettingsFacts<'_>, action: ActionId, keys: &[KeyChord]) {
    let texts = facts.texts;
    let title = action.title().render(texts.actions());
    a11y::announce(ctx, format!("{title}: {}", keys_text(texts, keys)));
}

/// The keys `keys` as a person reads them, or that there is none.
fn keys_text(texts: &UiTexts, keys: &[KeyChord]) -> String {
    if keys.is_empty() {
        return texts.text("settings.key_none");
    }
    let labels: Vec<String> = keys.iter().map(|chord| texts.key_label(chord)).collect();
    labels.join(", ")
}

/// Why a key was refused, in the words of the explanation of its code.
fn key_problem(facts: &SettingsFacts<'_>, error: &WbError) -> String {
    let texts = facts.texts;
    let key = |text: &str| {
        KeyChord::parse(text).map_or_else(|_| text.to_owned(), |chord| texts.key_label(&chord))
    };
    let fields: Vec<(&str, String)> = match error {
        WbError::ShortcutReserved { chord } => vec![("chord", key(chord))],
        WbError::ShortcutTaken { chord, action } => {
            let title = facts
                .registry
                .specs()
                .iter()
                .find(|spec| spec.id.name() == action)
                .map_or_else(|| action.clone(), |spec| texts.actions().text(spec.title));
            vec![("chord", key(chord)), ("action", title)]
        }
        _ => Vec::new(),
    };
    let fields: Vec<(&str, &str)> = fields
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let explained = texts.general().explain(error.code(), &fields);
    format!("{} {}", explained.what, explained.fix)
}

/// Every action with its keys: change a key, take it away, or go back to the standard one.
fn keys(
    ui: &mut Ui,
    facts: &SettingsFacts<'_>,
    settings: &mut AppSettings,
    window: &mut SettingsWindow,
) -> bool {
    let texts = facts.texts;
    let mut changed = false;
    hint(ui, &texts.text("settings.keys_hint"));
    changed |= reset_button(ui, texts, "settings.reset_keys", || {
        settings.reset_to(SettingsSection::Shortcuts, first_settings());
    });
    let title_of = |id: ActionId| {
        facts
            .registry
            .get(id)
            .map_or_else(String::new, |spec| texts.actions().text(spec.title))
    };
    ui.separator();
    for spec in facts.registry.specs() {
        let title = title_of(spec.id);
        let shown = keys_text(texts, facts.keymap.shortcuts(spec.id));
        // One row per action; it wraps between its parts, never inside a word.
        ui.push_id(spec.id.name(), |ui| {
            ui.horizontal_wrapped(|ui| {
                let whole = TextWrapMode::Extend;
                ui.add(Label::new(RichText::new(&title).strong()).wrap_mode(whole));
                ui.add(Label::new(RichText::new(&shown).monospace()).wrap_mode(whole));
                changed |= key_buttons(ui, facts, settings, window, spec.id, &title);
            });
            // Beside the action it is about: the list is longer than the window is high.
            if window.recording == Some(spec.id) {
                status_line(ui, Sign::Hint, &waiting_for_key(texts, &title));
            }
            if let Some((_, why)) = window.key_problem.as_ref().filter(|(id, _)| *id == spec.id) {
                status_line(ui, Sign::Problem, why);
            }
        });
        ui.separator();
    }
    changed
}

/// What to do while a new key for the action `title` is awaited.
fn waiting_for_key(texts: &UiTexts, title: &str) -> String {
    texts.format("settings.key_waiting", &[("action", title)])
}

/// The buttons of one action in the list of keys; `true` if its keys changed.
fn key_buttons(
    ui: &mut Ui,
    facts: &SettingsFacts<'_>,
    settings: &mut AppSettings,
    window: &mut SettingsWindow,
    id: ActionId,
    title: &str,
) -> bool {
    let texts = facts.texts;
    if window.recording == Some(id) {
        let mut changed = false;
        let [remove, cancel] =
            ["settings.key_remove", "settings.key_cancel"].map(|key| texts.text(key));
        keep_together(ui, [&remove, &cancel]);
        if ui.button(remove).clicked() {
            match facts
                .registry
                .rebind(&mut settings.shortcuts, id, Vec::new())
            {
                Ok(()) => {
                    changed = true;
                    window.key_problem = None;
                    say_keys(ui.ctx(), facts, id, &[]);
                }
                Err(error) => window.refuse_key(ui.ctx(), id, key_problem(facts, &error)),
            }
            window.recording = None;
        }
        if ui.button(cancel).clicked() {
            window.recording = None;
        }
        return changed;
    }
    let [change, default] =
        ["settings.key_change", "settings.key_default"].map(|key| texts.text(key));
    keep_together(ui, [&change, &default]);
    let name = texts.format("settings.key_change_named", &[("action", title)]);
    if named_button(ui, &change, &name, true) {
        window.recording = Some(id);
        window.key_problem = None;
        a11y::announce(ui.ctx(), waiting_for_key(texts, title));
    }
    let own = settings.shortcuts.bindings.contains_key(id.name());
    let name = texts.format("settings.key_default_named", &[("action", title)]);
    if !named_button(ui, &default, &name, own) {
        return false;
    }
    // Refused like any other key: the standard one may belong to another action by now.
    let standard = facts.registry.get(id).map(|spec| spec.shortcuts.clone());
    let standard = standard.unwrap_or_default();
    match facts
        .registry
        .rebind(&mut settings.shortcuts, id, standard.clone())
    {
        Ok(()) => {
            window.key_problem = None;
            say_keys(ui.ctx(), facts, id, &standard);
            true
        }
        Err(error) => {
            window.refuse_key(ui.ctx(), id, key_problem(facts, &error));
            false
        }
    }
}

/// Begins the next row if the two buttons that come next do not fit side by side into what is
/// left of this one, so that the second is not left over for a row alone.
fn keep_together(ui: &mut Ui, labels: [&str; 2]) {
    let padding = 2.0 * ui.spacing().button_padding.x;
    let widths = labels.map(|label| {
        let text = WidgetText::from(label);
        let whole = Some(TextWrapMode::Extend);
        let line = text.into_galley(ui, whole, f32::INFINITY, TextStyle::Button);
        (line.size().x + padding).ceil()
    });
    let needed = widths[0] + ui.spacing().item_spacing.x + widths[1];
    if ui.available_size_before_wrap().x < needed {
        page::next_row(ui);
    }
}

/// A button showing `text` whose name for assistive technology is the longer `name`;
/// `true` if it was pressed.
fn named_button(ui: &mut Ui, text: &str, name: &str, enabled: bool) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(text));
    response.widget_info(|| WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, name));
    response.clicked()
}
