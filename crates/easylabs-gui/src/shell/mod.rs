//! The window frame around the areas: header or rail, docking, status bar, command palette,
//! keys and where "Undo" goes. Each part draws what it is given and reports what the user
//! asked for as [`Intent`]s; the application does them after the frame.

pub mod dock;
pub mod keys;
pub mod palette;
mod place;
mod project_menu;
pub mod rail;
mod run_button;
pub mod status_bar;
pub mod top_bar;
pub mod undo_router;
pub mod view_controls;

use crate::UiTexts;
use crate::areas::visible_line;
use easylabs_workbench::{ActionId, Area, Keymap, TaskId};
use egui::{
    Align, InnerResponse, Layout, Rect, TextStyle, TextWrapMode, Ui, UiBuilder, WidgetText, vec2,
};
pub(crate) use place::area_icon;
use place::icon_side;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// A row of `height` from the right, centred across: the controls added first keep their
/// place at its right end, and a [`wrapping_row`] after them takes the rest of its width and
/// goes on below it when it is full. Give it the height of the tallest control in it, so
/// that everything in its first row stands on one middle line.
pub(crate) fn right_row(ui: &Ui, height: f32) -> UiBuilder {
    let size = vec2(ui.available_size_before_wrap().x, height);
    UiBuilder::new()
        .max_rect(Rect::from_min_size(ui.cursor().min, size))
        .layout(Layout::right_to_left(Align::Center))
}

/// How high a button is, at least as high as any control.
pub(crate) fn button_height(ui: &Ui) -> f32 {
    let button = ui.text_style_height(&TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
    ui.spacing().interact_size.y.max(button)
}

/// The width a button with `text` takes in one row, with a picture before the text if `pictured`.
pub(crate) fn button_width(ui: &Ui, text: &str, pictured: bool) -> f32 {
    let spacing = ui.spacing();
    let picture = if pictured {
        icon_side(ui) + spacing.icon_spacing
    } else {
        0.0
    };
    let text = text_width(ui, text, TextStyle::Button);
    (picture + text + 2.0 * spacing.button_padding.x).ceil()
}

/// The width of `text` in one line, in `style` where it does not say another one itself.
pub(crate) fn text_width(ui: &Ui, text: impl Into<WidgetText>, style: TextStyle) -> f32 {
    text.into()
        .into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, style)
        .size()
        .x
}

/// Runs `add_contents` in a row from left to right that goes on in a new row when it is
/// full. It starts one control high and grows with what wraps: unlike a row that is as high
/// as the room it is given, it never pushes its contents down a tall panel. Unlike
/// [`Ui::horizontal_wrapped`] it runs from left to right also inside a layout from right
/// to left.
pub(crate) fn wrapping_row<R>(
    ui: &mut Ui,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let start = vec2(
        ui.available_size_before_wrap().x,
        ui.spacing().interact_size.y,
    );
    let layout = Layout::left_to_right(Align::Center).with_main_wrap(true);
    ui.allocate_ui_with_layout(start, layout, add_contents)
}

/// What the user asked the window frame for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Run an action.
    Run(ActionId),
    /// Cancel a background task.
    CancelTask(TaskId),
    /// Copy the command line shown in the status bar.
    CopyCommand,
    /// Take the message with this index out of the status bar.
    DismissNotice(usize),
    /// Ask the public list of releases for a newer version of EasyLabs.
    CheckForUpdates,
    /// Ask whether the open project is to be approved, or approved up to another profile.
    ApproveProject,
    /// Show the window "Agents", with the proposals that wait.
    ShowAgents,
    /// Open the project in this folder, one of those opened before.
    OpenProjectAt(PathBuf),
    /// The pointer rests on what the window said last: it stays while somebody may read it.
    MessageUnderPointer,
}

/// The name of `area` in the language of `texts`.
pub fn area_name(texts: &UiTexts, area: Area) -> String {
    texts.text(&format!("area.{}", area.name()))
}

/// The name of the project in `folder` for people: the last part of the folder, with hidden
/// characters written out, since it comes from outside.
pub(crate) fn folder_name(folder: &str) -> String {
    let name = Path::new(folder).file_name();
    visible_line(&name.map_or(Cow::Borrowed(folder), |name| name.to_string_lossy()))
}

/// The first key of `action`, as people read it; empty if it has none.
pub fn key_text(texts: &UiTexts, keymap: &Keymap, action: ActionId) -> String {
    keymap
        .shortcuts(action)
        .first()
        .map(|chord| texts.key_label(chord))
        .unwrap_or_default()
}

/// What `action` does, with its key if it has one.
pub(crate) fn action_tooltip(texts: &UiTexts, keymap: &Keymap, action: ActionId) -> String {
    let title = action.title().render(texts.actions());
    let key = key_text(texts, keymap, action);
    if key.is_empty() {
        title
    } else {
        format!("{title} ({key})")
    }
}

/// The tooltip of the button of `area`: its name, its key and what it is for.
pub fn area_tooltip(texts: &UiTexts, keymap: &Keymap, area: Area) -> String {
    let name = area_name(texts, area);
    let key = key_text(texts, keymap, ActionId::GoTo(area));
    let head = if key.is_empty() {
        name
    } else {
        texts.format(
            "shell.area_shortcut",
            &[("area", name.as_str()), ("key", key.as_str())],
        )
    };
    format!(
        "{head}\n{}",
        texts.text(&format!("area_hint.{}", area.name()))
    )
}
