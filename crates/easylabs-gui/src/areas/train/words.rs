//! The technical words of the area, each with its way to the glossary.

use crate::UiTexts;
use easylabs_egui_kit::a11y;
use egui::{Label, RichText, Ui};

/// A technical word: its entry in the glossary and the key of the word as the area writes it.
pub(super) type Word = (&'static str, &'static str);

pub(super) const LOSS: Word = ("loss", "train.words.loss");
pub(super) const LOSS_CURVE: Word = ("loss-curve", "train.words.loss_curve");
pub(super) const STEP: Word = ("step", "train.words.step");
pub(super) const SEED: Word = ("seed", "train.words.seed");
pub(super) const LEARNING_RATE: Word = ("learning-rate", "train.words.learning_rate");
pub(super) const BATCH: Word = ("batch", "train.words.batch");
pub(super) const CHECKPOINT: Word = ("checkpoint", "train.words.checkpoint");
pub(super) const OPTIMIZER: Word = ("optimizer", "train.words.optimizer");
pub(super) const SCHEDULE: Word = ("learning-rate-schedule", "train.words.schedule");

/// Draws `words` as links into the glossary, on one line where they fit; gives the entry of
/// the one that was clicked.
pub(super) fn words_ui(ui: &mut Ui, words: &[Word], texts: &UiTexts) -> Option<&'static str> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.add(
            Label::new(RichText::new(texts.text("train.words.look_up")).weak()).selectable(false),
        );
        for (entry, key) in words {
            let word = texts.text(key);
            let link = ui.link(&word);
            let name = texts.format("train.words.link", &[("word", &word)]);
            a11y::name(ui.ctx(), link.id, &name, None);
            if link.clicked() {
                clicked = Some(*entry);
            }
        }
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_has_its_entry_in_the_glossary() {
        let catalog = easylabs_learn::Catalog::builtin().unwrap();
        for (entry, _) in [
            LOSS,
            LOSS_CURVE,
            STEP,
            SEED,
            LEARNING_RATE,
            BATCH,
            CHECKPOINT,
            OPTIMIZER,
            SCHEDULE,
        ] {
            for language in [easylabs_i18n::Language::En, easylabs_i18n::Language::De] {
                assert!(catalog.term(entry, language).is_some(), "{entry}");
            }
        }
    }
}
