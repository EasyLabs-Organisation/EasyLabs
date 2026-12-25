//! What the window "Updates" says where EasyLabs can put a newer version in its own place: what
//! was signed about that version, how far it is with getting it ready, and why it stays the
//! version it is if it does.

use super::{
    Buttons, Choice, Page, changes, download, gap, page_with_button, version_here, what_changed,
};
use crate::UiTexts;
use crate::areas::size_text;
use crate::self_update::Offer;
use easylabs_egui_kit::{CardContent, Severity, message_card, page, progress_row};
use easylabs_update::{InstallError, Note, Progress, Version};
use easylabs_workbench::{CoreFailure, Msg, TaskContext};
use egui::{Label, Ui};

/// What the window says while a version is on its way, and while it is unpacked and tried out.
const LOADING: &str = "update.loading";
const TESTING: &str = "update.testing";

/// Why EasyLabs stays the version it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Why {
    code: String,
    /// The values of the explanation of the code, by name.
    values: Vec<(String, String)>,
    technical: String,
}

impl From<InstallError> for Why {
    fn from(error: InstallError) -> Self {
        Self {
            technical: error.to_string(),
            ..Self::from(&Note::of(&error))
        }
    }
}

impl From<&Note> for Why {
    fn from(note: &Note) -> Self {
        let values = note.fields();
        let technical: Vec<&str> = values.iter().map(|(_, value)| value.as_str()).collect();
        Self {
            code: note.code().to_owned(),
            values: values.to_vec(),
            technical: technical.join("\n"),
        }
    }
}

impl From<CoreFailure> for Why {
    fn from(failure: CoreFailure) -> Self {
        Self {
            code: failure.code,
            values: Vec::new(),
            technical: failure.message,
        }
    }
}

impl Why {
    /// What the person can do now. The download page is only for a release that is ours and that
    /// this EasyLabs cannot use, never for one that may be somebody else's.
    pub(super) fn buttons(&self) -> Buttons {
        match self.code.as_str() {
            "EL-UPDATE-050" | "EL-UPDATE-051" | "EL-UPDATE-052" | "EL-UPDATE-055"
            | "EL-UPDATE-056" | "EL-UPDATE-057" | "EL-UPDATE-075" | "EL-UPDATE-082" => {
                Buttons::News
            }
            "EL-UPDATE-060" | "EL-UPDATE-062" | "EL-UPDATE-063" => Buttons::Nothing,
            _ => Buttons::Retry,
        }
    }
}

/// Reports for the window how far the update `task` is.
pub(super) fn report(task: &TaskContext, progress: Progress) {
    let (step, done, total) = match progress {
        Progress::Looking => (LOADING, 0, None),
        Progress::Loading { done, total } => (LOADING, done, Some(total)),
        Progress::Unpacking { done, total } => (TESTING, done, Some(total)),
        Progress::Trying => (TESTING, 0, None),
    };
    task.report(done, total, Some(Msg::new(step)));
}

/// The newer version on offer, in the words that were signed about it: in view what the person
/// has to know to go on, and the rest behind one line.
pub(super) fn offered(
    ui: &mut Ui,
    texts: &UiTexts,
    title: &str,
    offer: &Offer,
    current: &Version,
    page: Page<'_>,
    choice: &mut Choice,
) {
    let statement = &offer.statement;
    let size = size_text(statement.bytes, texts);
    page::heading(ui, title);
    version_here(ui, texts, current);
    match &offer.by_hand {
        None => {
            let line = texts.format("update.now_hint", &[("size", size.as_str())]);
            ui.add(Label::new(line).wrap());
        }
        Some(why) => {
            let why = Why::from(why.clone());
            let explained = texts.explained_with(&why.code, &why.values);
            gap(ui);
            for text in [explained.what, explained.fix] {
                ui.add(Label::new(text).wrap());
            }
        }
    }
    let by_hand = offer.by_hand.is_some().then_some(page);
    what_changed(ui, texts, by_hand, |ui| {
        let width = ui.available_width();
        changes(ui, texts, &statement.changes, statement.changes_cut);
        if statement.changes_cut && by_hand.is_none() {
            // The sentence above sends the person there.
            page_with_button(ui, texts, page, width, choice);
        }
        let version = statement.version.to_string();
        let line = texts.format(
            "update.signed",
            &[
                ("version", version.as_str()),
                ("size", size.as_str()),
                ("host", page.site),
            ],
        );
        gap(ui);
        page::hint(ui, &line);
    });
}

/// How far `version` is on its way, as the task that gets it ready last said.
pub(super) fn getting_ready(
    ui: &mut Ui,
    texts: &UiTexts,
    version: &Version,
    progress: Option<&easylabs_workbench::Progress>,
) {
    let step = progress.and_then(|progress| progress.note.as_ref());
    let version = version.to_string();
    let label = texts.format(
        step.map_or(LOADING, Msg::key),
        &[("version", version.as_str())],
    );
    let fraction = progress.and_then(easylabs_workbench::Progress::fraction);
    // The window's own button cancels.
    progress_row(ui, &label, fraction, false);
    page::hint(ui, &texts.text("update.loading_hint"));
}

/// The new version lies ready.
pub(super) fn ready(ui: &mut Ui, texts: &UiTexts, title: &str) {
    page::heading(ui, title);
    ui.add(Label::new(texts.text("update.ready_text")).wrap());
}

/// The card that says why EasyLabs stays the version it is.
pub(super) fn stays(ui: &mut Ui, texts: &UiTexts, title: String, why: &Why, page: Page<'_>) {
    let explained = texts.explained_with(&why.code, &why.values);
    // The buttons stand below, with the other buttons of the window.
    let content = CardContent {
        severity: Severity::Warning,
        title,
        what: explained.what,
        why: explained.why,
        fix: explained.fix,
        code: why.code.clone(),
        technical: why.technical.clone(),
        actions: Vec::new(),
    };
    message_card(ui, &content);
    if why.buttons() == Buttons::News {
        download(ui, texts, page, |_| {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever took over the page of the project would have put the wrong program right there.
    #[test]
    fn nobody_is_sent_to_the_page_of_a_release_that_may_not_be_ours() {
        for error in [
            InstallError::NotOurs,
            InstallError::OtherFile,
            InstallError::OtherRelease,
        ] {
            let why = Why::from(error.clone());
            assert_ne!(why.buttons(), Buttons::News, "{error}");
        }
        let detail = String::new;
        for error in [
            InstallError::SelfBuilt,
            InstallError::NewerForm,
            // On a Mac: the page is the way for whoever cannot or does not want to move EasyLabs, or
            // allow it to replace itself.
            InstallError::NotInPlace,
            InstallError::OtherAccount {
                folder: String::new(),
                command: String::new(),
            },
            InstallError::NotAllowed { detail: detail() },
        ] {
            let why = Why::from(error.clone());
            assert_eq!(why.buttons(), Buttons::News, "{error}");
        }
        // The disk image was ours, and may open the next time.
        let closed = InstallError::ImageClosed { detail: detail() };
        assert_eq!(Why::from(closed).buttons(), Buttons::Retry);
    }
}
