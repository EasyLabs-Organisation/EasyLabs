//! The buttons of the kit. An [`ActionButton`] has a look by its weight: the one main action of
//! a view is filled in the accent colour, the usual one softly, and a quiet one shows no frame
//! until it is pointed at or focused. [`icon_button`] is a square with a picture, and
//! [`icon_button_with_tip`] one with a tip of its own; [`more_menu`] keeps what is rarely needed
//! behind three dots, and [`small_button`] stands in a line of text.

use crate::display::one_line;
use crate::focus::place_of;
use crate::theme::proportions::{SMALL_BUTTON_PAD_SHARE, SQUARE_BUTTON_ROOM};
use crate::{Icon, KitTheme, a11y, theme};
use easylabs_theme::{MIN_INTERACTIVE_PX, Role};
use egui::menu::menu_style;
use egui::{
    Button, Color32, IntoAtoms, Key, LayerId, Order, Popup, RectAlign, Response, RichText, Stroke,
    Style, Ui, Vec2, Widget,
};

/// How much a button asks for the eye.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weight {
    /// One of several: softly filled.
    Usual,
    /// The main action of a view.
    Primary,
    /// Beside something more important: no frame at rest.
    Quiet,
}

/// A button with a look by its weight, with or without an icon before its text:
/// `ui.add(ActionButton::new("Start").icon(Icon::Play).primary())`, also with
/// [`Ui::add_enabled`]. Without a weight it looks like every other button of the window. Its
/// accessible name is its text, which goes in as one line without hidden characters
/// ([`one_line`]), like every text the kit shows. In a narrow place the text takes several
/// lines.
#[derive(Debug, Clone)]
#[must_use = "add it with `ui.add`"]
pub struct ActionButton {
    text: String,
    icon: Option<Icon>,
    weight: Weight,
    danger: bool,
}

impl ActionButton {
    /// The usual button with `text` on it.
    pub fn new(text: &str) -> Self {
        Self {
            text: one_line(text).into_owned(),
            icon: None,
            weight: Weight::Usual,
            danger: false,
        }
    }

    /// With `icon` before the text, in the colour of the text.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The one main action of a view, in the accent colour.
    pub fn primary(mut self) -> Self {
        self.weight = Weight::Primary;
        self
    }

    /// Without a frame until it is pointed at or focused.
    pub fn quiet(mut self) -> Self {
        self.weight = Weight::Quiet;
        self
    }

    /// For what deletes: the text in the colour of danger. The main action of a question that
    /// asks before something is deleted is filled with that colour.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// The colour of the fill, if the button has one of its own, and of what stands on it.
    fn colors(&self, theme: &KitTheme) -> (Option<Color32>, Option<Color32>) {
        let (fill, ink) = match (self.weight, self.danger) {
            (Weight::Primary, false) => (Some(Role::Accent), Some(Role::TextOnAccent)),
            // Danger is read on the ground of a pane, so the ground is read on danger.
            (Weight::Primary, true) => (Some(Role::Danger), Some(Role::PaneBg)),
            (Weight::Usual | Weight::Quiet, true) => (None, Some(Role::Danger)),
            (Weight::Usual | Weight::Quiet, false) => (None, None),
        };
        let color = |role: Option<Role>| role.map(|role| theme.color(role));
        (color(fill), color(ink))
    }
}

impl Widget for ActionButton {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = theme(ui);
        let (fill, ink) = self.colors(&theme);
        let text = RichText::new(self.text);
        let text = match ink {
            Some(ink) => text.color(ink),
            None => text,
        };
        let content = match self.icon {
            Some(icon) => (icon.tinted_atom(ui, ink), text).into_atoms(),
            None => text.into_atoms(),
        };
        let mut button = Button::new(content);
        if let Some(fill) = fill {
            let fill = answering(ui, &theme, fill);
            button = button.fill(fill).stroke(Stroke::NONE);
        }
        if self.weight == Weight::Quiet {
            button = button.frame_when_inactive(false);
        }
        ui.add(button)
    }
}

/// `fill` as the next button in `ui` shows it, which answers the pointer: egui leaves a fill
/// that is set by hand as it is.
fn answering(ui: &Ui, theme: &KitTheme, fill: Color32) -> Color32 {
    // As it was in the last frame, which is how egui finds the look of a button too.
    match ui.ctx().read_response(ui.next_auto_id()) {
        Some(last) if last.is_pointer_button_down_on() => theme.pressed(fill),
        Some(last) if last.hovered() => theme.pointed_at(fill),
        _ => fill,
    }
}

/// A button in the accent colour with `text` on it, for the main action of a place. Its
/// accessible name is `text`.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(ActionButton::new(text).primary())
}

/// The usual button, with `icon` before its `text`.
pub fn button(ui: &mut Ui, icon: Icon, text: &str) -> Response {
    ui.add(ActionButton::new(text).icon(icon))
}

/// A button without a frame until it is pointed at or focused, with `icon` before its `text`.
pub fn quiet_button(ui: &mut Ui, icon: Icon, text: &str) -> Response {
    ui.add(ActionButton::new(text).icon(icon).quiet())
}

/// A square button that shows only `icon`, without a frame until it is pointed at or focused.
/// `name` is its accessible name and its tip.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    icon_button_with_tip(ui, icon, name, name)
}

/// An [`icon_button`] whose tip says more than its name, such as the key for it. The tip stands
/// in the place of the name: one that is added with [`Response::on_hover_text`] shows below it,
/// in a box of its own. A screen reader reads the tip after the name.
pub fn icon_button_with_tip(ui: &mut Ui, icon: Icon, name: &str, tip: &str) -> Response {
    let (name, tip) = (one_line(name), one_line(tip));
    let side = theme(ui).metrics().min_interactive;
    // With the room a button has beside its text it would be no square.
    let usual = std::mem::take(&mut ui.spacing_mut().button_padding);
    let picture = icon.centered_atom(ui, side * SQUARE_BUTTON_ROOM);
    let square = Button::new(picture)
        .min_size(Vec2::splat(side))
        .frame_when_inactive(false);
    let response = ui.add(square);
    ui.spacing_mut().button_padding = usual;
    let response = response.on_hover_text(&*tip).on_disabled_hover_text(&*tip);
    // egui has described the button with its tip. The name alone is not said a second time.
    let description = (tip != name).then_some(&*tip);
    a11y::name(ui.ctx(), response.id, &name, description);
    response
}

/// The button "…" with a menu of what is rarely needed, drawn by `add` ([`menu_item`]). `name`
/// says for what it is, for example "More for this run"; it is the name of the button and of
/// the menu. Returns what `add` returned while the menu is open.
///
/// The menu opens with a click, Enter or Space; the arrow keys go through it, and Escape closes
/// it. After a choice or Escape the button has the keyboard focus again.
pub fn more_menu<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let button = icon_button(ui, Icon::More, name);
    let metrics = *theme(ui).metrics();
    let padding = Vec2::new(metrics.gap_s, metrics.gap_xs);
    let shown = Popup::menu(&button)
        .style(move |style: &mut Style| {
            menu_style(style);
            // The menus of egui have hardly any room around their entries.
            style.spacing.button_padding = padding;
        })
        .align(RectAlign::BOTTOM_END)
        .gap(metrics.gap_xs)
        .accessible_name(one_line(name))
        .show(add);
    let closes = shown
        .as_ref()
        .is_some_and(|shown| shown.response.should_close());
    let by_pointer = ui.input(|input| input.pointer.any_click());
    give_focus_back(ui, &button, closes && !by_pointer);
    shown.map(|shown| shown.inner)
}

/// One line of a [`more_menu`]: `icon`, then `text`. The menu closes when it is chosen.
pub fn menu_item(ui: &mut Ui, icon: Icon, text: &str) -> Response {
    let content = (icon.atom(ui), one_line(text).into_owned());
    let response = ui.add(Button::new(content).frame_when_inactive(false));
    if response.clicked() {
        // By itself egui closes a menu only for the pointer.
        ui.close();
    }
    response
}

/// Gives the keyboard focus back to `button` after its menu `closes` by a key, which took the
/// focus with it. The key is let go first: held down, it would press the button and open the
/// menu again. Who has taken the focus in between keeps it.
fn give_focus_back(ui: &Ui, button: &Response, closes: bool) {
    let ctx = ui.ctx();
    // The number of the last frame in which the button waited for the focus.
    let waits = button.id.with("easylabs.focus_back");
    let frame = ctx.cumulative_frame_nr();
    let waited: Option<u64> = ctx.data_mut(|data| data.remove_temp(waits));
    if !closes && waited.is_none_or(|last| last + 1 < frame) {
        return;
    }
    let menu = LayerId::new(Order::Foreground, Popup::default_response_id(button));
    let elsewhere = ctx
        .memory(|memory| memory.focused())
        .and_then(|id| place_of(ctx, id))
        .is_some_and(|(layer, _)| layer != menu);
    if elsewhere {
        return;
    }
    let held = ui.input(|input| {
        [Key::Enter, Key::Space, Key::Escape]
            .iter()
            .any(|key| input.keys_down.contains(key))
    });
    if held {
        ctx.data_mut(|data| data.insert_temp(waits, frame));
    } else {
        button.request_focus();
    }
}

/// A small button for an action on what a line of text says, such as "Copy" behind a
/// checksum. It is lower than the other buttons, but never lower than
/// [`MIN_INTERACTIVE_PX`], and its label keeps clear of its frame at every text size, also
/// where it takes several lines. Its accessible name is its text, which goes in as one line
/// without hidden characters.
///
/// [`small_button`] adds one; the widget itself is there for
/// [`Ui::add_enabled`](egui::Ui::add_enabled).
#[derive(Debug, Clone)]
#[must_use = "add it with `ui.add`"]
pub struct SmallButton {
    text: String,
}

impl SmallButton {
    /// A small button with `text` on it.
    pub fn new(text: &str) -> Self {
        Self {
            text: one_line(text).into_owned(),
        }
    }
}

impl Widget for SmallButton {
    fn ui(self, ui: &mut Ui) -> Response {
        // The small button of egui has no room at all above and below its label. A button takes
        // both that room, in whole points, and its least height from the spacing in force.
        let padding = (theme(ui).metrics().gap_xs * SMALL_BUTTON_PAD_SHARE).ceil();
        let spacing = ui.spacing_mut();
        let usual = (spacing.button_padding.y, spacing.interact_size.y);
        spacing.button_padding.y = padding;
        spacing.interact_size.y = MIN_INTERACTIVE_PX;
        let response = ui.add(Button::new(self.text));
        let spacing = ui.spacing_mut();
        (spacing.button_padding.y, spacing.interact_size.y) = usual;
        response
    }
}

/// Adds a [`SmallButton`] with `text` on it.
pub fn small_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(SmallButton::new(text))
}
