//! The file that was chosen, before it is taken in: its size, and whether a part of it is held
//! back for checking. The form stands in the list pane, where the file was asked for and where
//! the progress follows.

use super::ChosenFile;
use super::hold_out::{Share, share_ui};
use super::safe_text::own_name;
use super::view::size_text;
use crate::UiTexts;
use easylabs_egui_kit::{Sign, a11y, page, primary_button, status_line, theme};
use easylabs_workbench::{HoldOut, dataset_name};
use egui::Ui;
use std::path::PathBuf;

/// A file about to be taken in, and what the person set for it.
pub(super) struct FileDraft {
    pub(super) path: PathBuf,
    bytes: u64,
    /// Whether a part is held back for checking.
    hold_back: bool,
    share: Share,
}

/// What the person did in the form.
pub(super) enum Act {
    Take,
    OtherFile,
    Discard,
}

impl FileDraft {
    /// The draft for the file `chosen`, with what was set for the file chosen before.
    pub(super) fn of(chosen: ChosenFile, before: Option<Self>) -> Self {
        let (hold_back, share) = before.map_or((true, Share::default()), |before| {
            (before.hold_back, before.share)
        });
        Self {
            path: chosen.path,
            bytes: chosen.bytes,
            hold_back,
            share,
        }
    }

    /// The part to hold back, if one is.
    pub(super) fn hold_out(&self) -> Option<HoldOut> {
        self.hold_back.then(|| self.share.hold_out())
    }

    /// The name the dataset of the file gets.
    pub(super) fn dataset_name(&self) -> String {
        dataset_name(&self.path)
    }

    /// The arguments of the command line that say the same.
    pub(super) fn arguments(&self) -> Vec<(String, String)> {
        let named = |name: &str, value: String| (name.to_owned(), value);
        if self.hold_back {
            vec![
                named("held-out", self.share.percent.to_string()),
                named("seed", self.share.seed.to_string()),
            ]
        } else {
            vec![named("held-out", "0".to_owned())]
        }
    }

    /// What a screen reader hears once the file is chosen.
    pub(super) fn said(&self, texts: &UiTexts) -> String {
        texts.format("data.add.chosen", &[("file", &own_name(&self.path))])
    }

    /// Draws the form. The button that takes the file in takes the keyboard focus if `focus`.
    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        focus: bool,
        expert: bool,
        texts: &UiTexts,
    ) -> Option<Act> {
        let gap = theme(ui).metrics().gap_s;
        let title = texts.format("data.add.title", &[("file", &own_name(&self.path))]);
        page::section(ui, "add_file", &title, None, |ui| {
            let size = size_text(self.bytes, texts);
            page::fact(ui, &texts.text("data.detail.col_size"), &size, false);
            ui.add_space(gap);
            let label = texts.text("data.hold_out.switch");
            let percent = self.share.percent.to_string();
            let why = texts.format("data.hold_out.why", &[("percent", &percent)]);
            let switch = ui.checkbox(&mut self.hold_back, label.as_str());
            a11y::name(ui.ctx(), switch.id, &label, Some(&why));
            if self.hold_back {
                page::hint(ui, &why);
            } else {
                status_line(ui, Sign::Attention, &texts.text("data.hold_out.off"));
            }
            ui.add_space(gap);
            ui.add_enabled_ui(self.hold_back, |ui| {
                share_ui(ui, "add_file.advanced", &mut self.share, expert, texts);
            });
            ui.add_space(gap);
            page::button_row(ui, |ui| {
                let mut act = None;
                let take = primary_button(ui, &texts.text("data.add.take"));
                if focus {
                    take.request_focus();
                    take.scroll_to_me(None);
                }
                if take.clicked() {
                    act = Some(Act::Take);
                }
                if ui.button(texts.text("data.import.try_other")).clicked() {
                    act = Some(Act::OtherFile);
                }
                if ui.button(texts.text("data.add.discard")).clicked() {
                    act = Some(Act::Discard);
                }
                act
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(name: &str) -> ChosenFile {
        ChosenFile {
            path: PathBuf::from(name),
            bytes: 9,
        }
    }

    #[test]
    fn a_tenth_is_held_back_unless_the_person_says_otherwise() {
        let mut draft = FileDraft::of(chosen("story.txt"), None);
        assert_eq!(draft.hold_out(), Some(HoldOut::default()));
        let pairs = |draft: &FileDraft| {
            let named = |(name, value): (String, String)| format!("{name}={value}");
            draft.arguments().into_iter().map(named).collect::<Vec<_>>()
        };
        assert_eq!(pairs(&draft), ["held-out=10", "seed=0"]);
        draft.hold_back = false;
        assert_eq!(draft.hold_out(), None);
        assert_eq!(pairs(&draft), ["held-out=0"]);
    }

    #[test]
    fn another_file_keeps_what_was_set() {
        let mut before = FileDraft::of(chosen("story.txt"), None);
        before.share.percent = 25;
        before.share.seed = 7;
        let after = FileDraft::of(chosen("other.txt"), Some(before));
        assert_eq!(after.path, PathBuf::from("other.txt"));
        let expected = HoldOut {
            seed: 7,
            per_mille: 250,
        };
        assert_eq!(after.hold_out(), Some(expected));
    }
}
