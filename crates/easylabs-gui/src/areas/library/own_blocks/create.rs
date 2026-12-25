//! The question about a new block: what it is called and what it does. Both have an answer from
//! the start, so that one click is enough.

use crate::areas::library::words::Words;
use crate::dialogs::{NameField, run_question_id, take_forward};
use easylabs_api::BlockKind;
use easylabs_egui_kit::{ActionButton, Choice, a11y, choice_cards, dialog_frame, fit, page, theme};
use easylabs_workbench::{BlockInfo, NewBlock};
use egui::accesskit::Role as A11yRole;
use egui::{Context, Id, Ui};

/// How wide the question is where the window has the room.
const WIDTH: f32 = 460.0;

/// Something a new block can do, with the keys of its texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Purpose {
    kind: BlockKind,
    title: &'static str,
    text: &'static str,
    /// The name proposed for a block of this kind.
    name: &'static str,
}

/// Everything a new block can do, in the order of [`NewBlock::KINDS`].
const PURPOSES: [Purpose; 4] = [
    Purpose {
        kind: BlockKind::Loss,
        title: "new_block.loss.title",
        text: "new_block.loss.text",
        name: "new_block.loss.name",
    },
    Purpose {
        kind: BlockKind::Layer,
        title: "new_block.layer.title",
        text: "new_block.layer.text",
        name: "new_block.layer.name",
    },
    Purpose {
        kind: BlockKind::Schedule,
        title: "new_block.schedule.title",
        text: "new_block.schedule.text",
        name: "new_block.schedule.name",
    },
    Purpose {
        kind: BlockKind::Optimizer,
        title: "new_block.optimizer.title",
        text: "new_block.optimizer.text",
        name: "new_block.optimizer.name",
    },
];

/// What the person decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Decision {
    /// Make this block.
    Make(NewBlock),
    /// Make none.
    Cancel,
}

/// The question, with what was answered so far.
#[derive(Debug)]
pub(super) struct Question {
    field: NameField,
    purpose: Purpose,
}

impl Default for Question {
    fn default() -> Self {
        Self {
            field: NameField::default(),
            purpose: PURPOSES[0],
        }
    }
}

/// The name proposed for a block of `purpose`: the first that none of `blocks` has.
fn proposed(words: &Words<'_>, purpose: Purpose, blocks: &[BlockInfo]) -> String {
    let name = words.t(purpose.name);
    let is_free = |name: &str| blocks.iter().all(|block| block.spec.title != name);
    let mut number = 1_u32;
    let mut free = name.clone();
    while !is_free(&free) {
        number += 1;
        free = format!("{name} {number}");
    }
    free
}

impl Question {
    /// Draws the question; what the person decided, once they did. `blocks` are those the
    /// project has.
    pub(super) fn ui(
        &mut self,
        window: &Context,
        words: &Words<'_>,
        blocks: &[BlockInfo],
    ) -> Option<Decision> {
        if take_forward(window, run_question_id()) {
            self.field.take_keyboard();
        }
        self.field.propose(proposed(words, self.purpose, blocks));
        let named = !self.field.name().is_empty();
        let title = words.t("new_block.title");
        let mut answer = None;
        let question = egui::Modal::new(Id::unique("easylabs.library.new_block"));
        let modal = question.frame(dialog_frame(window)).show(window, |ui| {
            ui.set_width(fit::dialog_width(window, WIDTH));
            a11y::named_scope(ui, A11yRole::Dialog, &title, None, |ui| {
                let gap = theme(ui).metrics().gap_s;
                let mut entered = false;
                // In a small window the question scrolls and the answers stay in view.
                fit::fitted(
                    ui,
                    "easylabs.library.new_block.room",
                    |ui| {
                        ui.heading(&title);
                        page::hint(ui, &words.t("new_block.hint"));
                        ui.add_space(gap);
                        entered = self.name_ui(ui, words);
                        ui.add_space(gap);
                        self.purpose_ui(ui, words);
                    },
                    |ui| {
                        ui.add_space(gap);
                        page::button_row(ui, |ui| {
                            if ui.button(words.shell("naming.cancel")).clicked() {
                                answer = Some(false);
                            }
                            let make = ActionButton::new(&words.shell("naming.make")).primary();
                            if ui.add_enabled(named, make).clicked() {
                                answer = Some(true);
                            }
                        });
                    },
                );
                if self.field.name().is_empty() == named {
                    // The button for the answer follows what was typed.
                    window.request_repaint();
                }
                if entered {
                    answer = Some(true);
                }
            });
        });
        // A click beside the question is no cancel: it is often the second click on the button that
        // opened it, and a name that is typed already would be lost.
        let beside = modal.backdrop_response.clicked();
        if answer.is_none() && !beside && modal.should_close() {
            answer = Some(false);
        }
        // Every click that chooses or meets nothing takes the keyboard from the name, and that is
        // what the person goes on with.
        if window.memory(|memory| memory.focused().is_none()) {
            self.field.take_keyboard();
        }
        if self.field.wants_keyboard() {
            window.request_repaint();
        }
        let makes = answer?;
        Some(if makes {
            Decision::Make(NewBlock {
                name: self.field.name().to_owned(),
                kind: self.purpose.kind,
                language: words.language(),
            })
        } else {
            Decision::Cancel
        })
    }

    /// Draws the field for the name; `true` when Enter in it was the answer.
    fn name_ui(&mut self, ui: &mut Ui, words: &Words<'_>) -> bool {
        let label = words.t("new_block.name");
        let entered = self.field.ui(ui, "easylabs.library.new_block.name", &label);
        if self.field.name().is_empty() {
            page::hint(ui, &words.t("new_block.empty"));
        }
        entered
    }

    /// Draws what the block can do, to choose from.
    fn purpose_ui(&mut self, ui: &mut Ui, words: &Words<'_>) {
        let label = words.t("new_block.does");
        ui.label(&label);
        let texts = PURPOSES.map(|purpose| (words.t(purpose.title), words.t(purpose.text)));
        let choices: Vec<Choice<'_, Purpose>> = PURPOSES
            .into_iter()
            .zip(&texts)
            .map(|(value, (title, text))| Choice {
                value,
                title,
                text,
                icon: None,
                enabled: true,
            })
            .collect();
        let salt = "easylabs.library.new_block.does";
        choice_cards(ui, salt, &label, &mut self.purpose, &choices);
    }
}

#[cfg(test)]
mod tests {
    use super::PURPOSES;
    use easylabs_workbench::NewBlock;

    #[test]
    fn everything_a_new_block_can_be_is_offered() {
        assert_eq!(PURPOSES.map(|purpose| purpose.kind), NewBlock::KINDS);
    }
}
