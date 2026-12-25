//! A list that can be long: an old folder may hold thousands of files, and each of them many
//! fields. Only a part is drawn; a button shows the next one.

use super::super::text::visible_line;
use super::words::{Words, in_brackets};
use crate::areas::data::whole;
use easylabs_egui_kit::{page, theme};
use egui::{Label, RichText, Ui};

/// How many lines are shown at first, and how many more each time.
const STEP: usize = 100;

/// One line of a list. Texts of old files stand in it with their hidden characters written
/// out; what the import says is put into the language of the window when it is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Line {
    /// The path of a file, above what is said about it.
    File(String),
    /// The path of a file, below the reason that holds for it.
    Named(String),
    /// Why, as the import says it.
    Why(String),
    /// Why a file was not even copied, as the import says it.
    NotCopied(String),
    /// A field and its value.
    Field { name: String, value: String },
    /// The new files made of a file; may be none.
    Made(Vec<String>),
    /// A problem with a file: the code and the message of its error.
    Problem { code: String, message: String },
}

impl Line {
    pub(super) fn file(path: &str) -> Self {
        Self::File(visible_line(path))
    }

    pub(super) fn named(path: &str) -> Self {
        Self::Named(visible_line(path))
    }

    pub(super) fn why(reason: &str) -> Self {
        Self::Why(visible_line(reason))
    }

    pub(super) fn field(name: &str, value: &str) -> Self {
        Self::Field {
            name: visible_line(name),
            value: visible_line(value),
        }
    }

    fn ui(&self, ui: &mut Ui, words: &Words<'_>) {
        match self {
            Self::File(path) => {
                ui.add_space(theme(ui).metrics().gap_xs);
                ui.add(Label::new(RichText::new(path).monospace().strong()).wrap());
            }
            Self::Named(path) => {
                ui.add(Label::new(RichText::new(path).monospace()).wrap());
            }
            Self::Why(reason) => {
                ui.add_space(theme(ui).metrics().gap_xs);
                ui.add(Label::new(words.reason(reason)).wrap());
            }
            Self::NotCopied(reason) => {
                let reason = words.reason(reason);
                let text = words.f("done.not_copied", &[("reason", &reason)]);
                ui.add(Label::new(text).wrap());
            }
            Self::Field { name, value } => {
                page::fact(ui, &words.field(name), &words.value(value), true);
            }
            Self::Made(files) if files.is_empty() => {
                page::hint(ui, &words.t("done.files_none"));
            }
            Self::Made(files) => {
                ui.add(Label::new(RichText::new(files.join(", ")).monospace()).wrap());
            }
            Self::Problem { code, message } => {
                ui.add(Label::new(problem(code, words)).wrap());
                page::hint(ui, &format!("{code}: {message}"));
            }
        }
    }
}

/// What the error `code` of one file means, where its explanation needs no value: a report
/// holds the values only in the message.
fn problem(code: &str, words: &Words<'_>) -> String {
    let general = words.window.general();
    let needs = general.error_placeholders(code);
    if needs.is_some_and(|names| names.iter().all(|name| name == "code")) {
        general.explain(code, &[]).what
    } else {
        words.t("done.problem")
    }
}

/// A list and how much of it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Lines {
    all: Vec<Line>,
    shown: usize,
    /// The button that shows more was used: it stands elsewhere now and keeps the focus.
    keep_focus: bool,
}

impl Lines {
    pub(super) fn new(all: Vec<Line>) -> Self {
        Self {
            all,
            shown: STEP,
            keep_focus: false,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, words: &Words<'_>) {
        for line in self.all.iter().take(self.shown) {
            line.ui(ui, words);
        }
        let left = self.all.len().saturating_sub(self.shown);
        if left == 0 {
            return;
        }
        let next = u64::try_from(left.min(STEP)).unwrap_or(u64::MAX);
        let next = whole(next, words.window);
        let more = ui.button(words.f("page.more", &[("count", &next)]));
        if std::mem::take(&mut self.keep_focus) {
            more.request_focus();
        }
        if more.clicked() {
            self.shown = self.shown.saturating_add(STEP);
            self.keep_focus = true;
        }
    }
}

/// `field` of a new file, without the path of the file in front of it, and that path if the
/// entry is about the file as a whole.
pub(super) fn place_line(field: &str, value: &str, file: &mut String) -> Line {
    if let Some(path) = in_brackets(field) {
        path.clone_into(file);
        return Line::file(path);
    }
    let inside = field
        .strip_prefix(file.as_str())
        .and_then(|rest| rest.strip_prefix(": "));
    Line::field(inside.unwrap_or(field), value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_stands_below_the_file_it_is_in() {
        let mut file = String::new();
        let entries = [
            ("(graphs/a.json)", "2 texts"),
            ("graphs/a.json: nodes[0].params.b", "<home>/letters"),
            ("graphs/b.json: name", "x\u{202e}y"),
        ];
        let lines: Vec<Line> = entries
            .iter()
            .map(|(field, value)| place_line(field, value, &mut file))
            .collect();
        assert_eq!(
            lines,
            [
                Line::file("graphs/a.json"),
                Line::field("nodes[0].params.b", "<home>/letters"),
                Line::Field {
                    name: "graphs/b.json: name".to_owned(),
                    value: "x[U+202E]y".to_owned(),
                },
            ]
        );
    }
}
