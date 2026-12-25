//! A text and what a model wrote after it, as one running text: where the answer begins shows by
//! its colour alone, so that the eye reads on from the input into it.

use crate::areas::visible_line;
use easylabs_egui_kit::theme;
use easylabs_theme::Role;
use egui::text::LayoutJob;
use egui::{FontSelection, Label, RichText, Ui};

/// One line of such a text: what it has of the input, and after that of the answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Line {
    /// The part of the input.
    pub input: String,
    /// The part of the answer.
    pub answer: String,
}

impl Line {
    /// Whether nothing stands in the line.
    pub fn is_empty(&self) -> bool {
        self.input.is_empty() && self.answer.is_empty()
    }

    /// Draws the line, the input quiet and the answer in the colour of text, with every hidden
    /// character written out.
    pub fn ui(&self, ui: &mut Ui) {
        self.draw(ui, "");
    }

    /// Draws the line as [`Self::ui`] does, with a sign at its end that the text would go on.
    pub fn ui_cut(&self, ui: &mut Ui) {
        let after_a_sentence = self.answer.ends_with(|c: char| c.is_ascii_punctuation());
        self.draw(ui, if after_a_sentence { " …" } else { "…" });
    }

    /// Draws the line and `after` behind it.
    fn draw(&self, ui: &mut Ui, after: &str) {
        let kit = theme(ui);
        let mut text = LayoutJob::default();
        for (part, role) in [
            (self.input.as_str(), Role::TextMuted),
            (self.answer.as_str(), Role::Text),
            (after, Role::TextMuted),
        ] {
            RichText::new(visible_line(part))
                .color(kit.color(role))
                .append_to(
                    &mut text,
                    ui.style(),
                    FontSelection::Default,
                    ui.text_valign(),
                );
        }
        ui.add(Label::new(text).wrap());
    }
}

/// `input` and the `answer` that goes on from it, line by line: the last line of the input is
/// the first one of the answer. Every line break stays one, also the two characters many files
/// from Windows have for it.
pub(crate) fn lines(input: &str, answer: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = pieces(input)
        .map(|piece| Line {
            input: piece.to_owned(),
            answer: String::new(),
        })
        .collect();
    let mut answer = pieces(answer);
    if let (Some(last), Some(first)) = (lines.last_mut(), answer.next()) {
        last.answer = first.to_owned();
    }
    lines.extend(answer.map(|piece| Line {
        input: String::new(),
        answer: piece.to_owned(),
    }));
    lines
}

/// `text` cut at its line breaks.
fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(input: &str, answer: &str) -> Line {
        Line {
            input: input.to_owned(),
            answer: answer.to_owned(),
        }
    }

    #[test]
    fn the_answer_goes_on_in_the_last_line_of_the_input() {
        assert_eq!(lines("The cat", " sleeps"), [line("The cat", " sleeps")]);
        assert_eq!(
            lines("One.\nThe ", "cat sleeps.\n\nThe"),
            [
                line("One.", ""),
                line("The ", "cat sleeps."),
                line("", ""),
                line("", "The"),
            ]
        );
        assert_eq!(
            lines("One.\n", "Two."),
            [line("One.", ""), line("", "Two.")]
        );
    }

    #[test]
    fn the_line_breaks_of_windows_leave_nothing_behind() {
        assert_eq!(
            lines("One.\r\nThe", " cat.\r\nTwo\r"),
            [line("One.", ""), line("The", " cat."), line("", "Two")]
        );
    }
}
