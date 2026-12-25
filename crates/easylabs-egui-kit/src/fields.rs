//! The parameter field: label, text input, help, and the reason a value is refused.

use crate::display::one_line;
use crate::sign::{Sign, paint_sign};
use crate::{KitTheme, theme};
use easylabs_theme::Role;
use egui::accesskit::Invalid;
use egui::{
    Align, Align2, Frame, Label, Layout, Response, RichText, Stroke, TextBuffer, TextEdit, Ui,
};

/// The state of the value in a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldState<'a> {
    /// The field holds the default value.
    Default,
    /// The person has set a value; the label is drawn strong.
    Set,
    /// The text is refused; the message says why and what to enter.
    Invalid(&'a str),
}

/// What a field shows besides its text. All texts come translated from the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldView<'a> {
    /// The name of the parameter; also the accessible name of the input.
    pub label: &'a str,
    /// One line of help below the input; also its accessible description.
    pub summary: &'a str,
    /// Shown greyed inside the empty input, usually the default value.
    pub hint: &'a str,
    /// Default, set, or refused.
    pub state: FieldState<'a>,
}

/// What happened to a field this frame.
#[derive(Debug, Clone)]
pub struct FieldResponse {
    /// The response of the text input.
    pub response: Response,
    /// The text was changed.
    pub changed: bool,
    /// The input lost the focus (Enter, Tab, a click elsewhere): the moment to take the value.
    pub committed: bool,
}

/// A field for one line of `text`, which stands in the middle of its height. egui alone puts it
/// at the top of a field that is higher than a line, as every field with the theme in force is,
/// and so higher than the label of a button beside it.
pub fn line_field(text: &mut dyn TextBuffer) -> TextEdit<'_> {
    TextEdit::singleline(text).align(Align2::LEFT_CENTER)
}

/// A labelled one-line input for `text`, which looks as every other field does. A refused value
/// keeps its text, gets a strong red edge, is marked invalid for assistive technology, and its
/// message is shown as text below it.
///
/// Every text of `view` is shown, and handed to assistive technology, as one line without
/// hidden characters ([`one_line`]): it may hold names from outside.
pub fn param_field(ui: &mut Ui, text: &mut String, view: &FieldView<'_>) -> FieldResponse {
    let theme = theme(ui);
    let summary = one_line(view.summary);
    let hint = one_line(view.hint);
    ui.vertical(|ui| {
        let name = RichText::new(one_line(view.label));
        let name = if view.state == FieldState::Set {
            name.strong()
        } else {
            name
        };
        let label = ui.add(Label::new(name).selectable(false));
        let message = match view.state {
            FieldState::Invalid(message) => Some(one_line(message)),
            FieldState::Default | FieldState::Set => None,
        };
        let mut input = line_field(text)
            .hint_text(hint.into_owned())
            .desired_width(f32::INFINITY);
        if message.is_some() {
            input = input.frame(refused_frame(ui, &theme));
        }
        let response = ui.add(input).labelled_by(label.id);
        let description = [Some(summary.as_ref()), message.as_deref()]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        ui.ctx().accesskit_node_builder(response.id, |node| {
            if description.is_empty() {
                node.clear_description();
            } else {
                node.set_description(description.as_str());
            }
            if message.is_some() {
                node.set_invalid(Invalid::True);
            }
        });
        if !summary.is_empty() {
            ui.add(Label::new(RichText::new(summary.as_ref()).small().weak()).wrap());
        }
        if let Some(message) = &message {
            refusal(ui, &theme, message);
        }
        FieldResponse {
            changed: response.changed(),
            committed: committed_once(ui, &response),
            response,
        }
    })
    .inner
}

/// The frame of a field whose value is refused: that of every other field, with a strong edge in
/// the colour of danger. The edge takes its width from the padding, so nothing moves when a value
/// is refused or taken.
fn refused_frame(ui: &Ui, theme: &KitTheme) -> Frame {
    let metrics = theme.metrics();
    let edge = Stroke::new(metrics.focus_width, theme.color(Role::Danger));
    Frame::new()
        .fill(ui.visuals().text_edit_bg_color())
        .corner_radius(theme.corner(metrics.radius_s))
        .inner_margin(ui.spacing().button_padding)
        .apply_stroke_and_expansion_without_layout_shift(edge, 0.0)
}

/// Whether the input lost the focus, reported once per loss. egui reports the loss for up
/// to two frames (the second for a focus that moved in the middle of a frame), and a frame
/// may be drawn twice; the value must still be taken once.
fn committed_once(ui: &Ui, response: &Response) -> bool {
    let key = response.id.with("easylabs_committed");
    let lost = response.lost_focus();
    let reported = ui.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    if lost != reported {
        ui.data_mut(|data| {
            if lost {
                data.insert_temp(key, true);
            } else {
                data.remove_temp::<bool>(key);
            }
        });
    }
    lost && !reported
}

/// The message of a refused value: a sign in the danger colour, then the text, so the
/// meaning does not hang on colour alone.
fn refusal(ui: &mut Ui, theme: &KitTheme, message: &str) {
    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
        paint_sign(ui, theme, Role::Danger, Sign::Problem);
        ui.add(Label::new(message).wrap());
    });
}
