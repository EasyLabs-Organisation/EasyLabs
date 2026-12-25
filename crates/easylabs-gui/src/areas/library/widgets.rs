//! Small pieces the panes of the area are drawn with, on top of the kit.

use super::{Command, failure::Failure, words::Words};
use crate::areas::design::Tone;
use easylabs_egui_kit::{a11y, message_card, page, primary_button, status_line, theme};
use egui::{
    Button, Id, Label, Response, RichText, TextStyle, TextWrapMode, Ui, WidgetText,
    accesskit::Role as A11yRole,
};

/// The title of the details of a component or a device: in a narrow window, where they take the
/// place of the list, the keyboard goes on there ([`show_details`]).
pub(crate) fn details_title(ui: &mut Ui, text: &str) {
    page::details_title(ui, details_title_id(), text);
}

fn details_title_id() -> Id {
    Id::unique("easylabs.library.details.title")
}

/// The component or the device of `row` was chosen in the list, also once more: its details come
/// to the front. Where the two are tabs, whoever chose it with a key goes on at their title.
pub(crate) fn show_details(ui: &Ui, row: &Response, in_tabs: bool, commands: &mut Vec<Command>) {
    if in_tabs && row.has_focus() {
        ui.memory_mut(|memory| memory.request_focus(details_title_id()));
    }
    commands.push(Command::ShowDetails);
}

/// A smaller heading for a part of a pane, set apart from what stands above it.
pub(crate) fn subheading(ui: &mut Ui, text: &str) {
    ui.add_space(theme(ui).metrics().gap_s);
    page::subheading(ui, text);
}

/// A smaller heading for a part of a pane with a button beside it, or below it where the row has
/// no room for the whole button.
pub(crate) fn subheading_with_button(ui: &mut Ui, text: &str, button: &str) -> Response {
    ui.add_space(theme(ui).metrics().gap_s);
    page::button_row(ui, |ui| {
        page::subheading(ui, text);
        let whole = Some(TextWrapMode::Extend);
        let line = WidgetText::from(button);
        let line = line.into_galley(ui, whole, f32::INFINITY, TextStyle::Button);
        let needed = (line.size().x + 2.0 * ui.spacing().button_padding.x).ceil();
        if ui.available_size_before_wrap().x < needed {
            page::next_row(ui);
        }
        ui.button(button)
    })
}

/// A line of quiet text.
pub(crate) fn quiet(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).weak()).wrap());
}

/// A line of text in the colour of `tone`, which carries a meaning the words say too: a
/// state with the sign of the kit before it, so that it never rests on colour alone, or a
/// plain mark in the colour of a role.
pub(crate) fn marked(ui: &mut Ui, text: &str, tone: impl Into<Tone>) {
    match tone.into() {
        Tone::State(sign) => {
            status_line(ui, sign, text);
        }
        Tone::Plain(role) => {
            let color = theme(ui).color(role);
            ui.add(Label::new(RichText::new(text).color(color)).wrap());
        }
    }
}

/// One fact: a name and its value, wrapped as the width needs. The value can be selected
/// and copied. For assistive technology the pair is one group named by the fact.
pub(crate) fn fact(ui: &mut Ui, name: &str, value: &str) {
    page::fact(ui, name, value, false);
}

/// A long value that is technical (a checksum, a path), in the monospace font, wrapped below
/// its name.
pub(crate) fn code_fact(ui: &mut Ui, name: &str, value: &str) {
    let label = format!("{name}: {value}");
    a11y::named_scope(ui, A11yRole::Group, &label, None, |ui| {
        ui.add(Label::new(RichText::new(format!("{name}:")).weak()).selectable(false));
        ui.add(
            Label::new(RichText::new(value).monospace())
                .wrap()
                .selectable(true),
        );
    });
}

/// Lines that are technical (paths), in the monospace font, one per line, under a heading
/// that already says what they are: the group carries the heading and the lines as its name
/// for a screen reader. A name is one line, so there the lines are parted by "; ", never by
/// a space that a path can hold too.
pub(crate) fn code_lines(ui: &mut Ui, name: &str, lines: &[String]) {
    let label = format!("{name}: {}", lines.join("; "));
    a11y::named_scope(ui, A11yRole::Group, &label, None, |ui| {
        ui.add(
            Label::new(RichText::new(lines.join("\n")).monospace())
                .wrap()
                .selectable(true),
        );
    });
}

/// The card of a `failure` under `title`. If something did not open, its button copies the
/// address or the path, so that the person can open it themselves.
pub(crate) fn failure_card(ui: &mut Ui, words: &Words<'_>, title: String, failure: &Failure) {
    let copy = failure.copy();
    let actions = copy.iter().map(|(label, _)| words.t(label)).collect();
    if message_card(ui, &failure.card(words, title, actions)).is_some()
        && let Some((_, text)) = copy
    {
        ui.ctx().copy_text(text);
    }
}

/// A line of buttons that wraps on a narrow pane.
pub(crate) fn buttons<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(add).inner
}

/// The answer to a question that keeps everything as it is: the main button, which stands
/// before the answer that deletes something and takes the keyboard focus when the question
/// appears. `question` tells the questions apart; its [`asking_button`] gets the keyboard back.
pub(crate) fn safe_answer(ui: &mut Ui, question: &str, text: &str) -> Response {
    let button = primary_button(ui, text);
    let shown = Id::unique(("easylabs.library.safe_answer", question));
    let pass = ui.ctx().cumulative_pass_nr();
    let last = ui.data_mut(|data| {
        let last = data.get_temp::<u64>(shown);
        data.insert_temp(shown, pass);
        last
    });
    if last.is_none_or(|last| last + 1 < pass) {
        button.request_focus();
    }
    if button.clicked() {
        ui.data_mut(|data| data.insert_temp(answered_id(question), pass));
    }
    button
}

/// The button that asks `question`. Once that is answered with the [`safe_answer`], the button
/// stands here again and has the keyboard.
pub(crate) fn asking_button(ui: &mut Ui, question: &str, enabled: bool, text: &str) -> Response {
    let button = ui.add_enabled(enabled, Button::new(text));
    let pass = ui.ctx().cumulative_pass_nr();
    let answered = ui.data(|data| data.get_temp::<u64>(answered_id(question)));
    if answered.is_some_and(|answered| answered + 1 == pass) {
        button.request_focus();
    }
    button
}

/// Where the pass is kept in which `question` got its safe answer.
fn answered_id(question: &str) -> Id {
    Id::unique(("easylabs.library.answered", question))
}

/// A choice among a few values, as a row of buttons where the chosen one is marked; the
/// button of each value is named by its text. Returns the value chosen this frame.
pub(crate) fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: T,
    values: &[(T, String)],
) -> Option<T> {
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        for (value, text) in values {
            if ui
                .selectable_label(current == *value, text.as_str())
                .clicked()
            {
                chosen = Some(*value);
            }
        }
    });
    chosen
}
