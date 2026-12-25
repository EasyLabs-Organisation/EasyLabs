//! Freeing the space of a finished run: the question before its older checkpoints go, the moment
//! in which they go, and why they stayed ([`free_space_ui`]).
//!
//! The title says how much space that frees. As with every question about deleting, "Keep" comes
//! first and has the focus: Enter alone and Escape delete nothing.

use super::remove_runs::{KeptRun, RemoveRunsAnswer, answers_ui, delete_dialog, reason_card};
use crate::UiTexts;
use crate::areas::{names_line, size_text};
use crate::names::NamedRun;
use easylabs_egui_kit::{
    ActionButton, CardContent, Sign, message_card_with, progress_row, status_line,
};
use easylabs_workbench::SpareCheckpoints;
use egui::{Context, Label, Ui};

/// What the dialog shows.
#[derive(Debug, Clone, Copy)]
pub(crate) enum FreeSpaceState<'a> {
    /// The person is asked whether the checkpoints go that `run` can spare.
    Asking {
        /// The run.
        run: &'a NamedRun,
        /// What goes and what stays.
        spare: &'a SpareCheckpoints,
    },
    /// They go now. The question stays as it was, without its answers.
    Removing {
        /// The run.
        run: &'a NamedRun,
        /// What goes and what stays.
        spare: &'a SpareCheckpoints,
    },
    /// They stayed, and why.
    Kept(&'a KeptRun),
}

/// Draws the dialog as `state` says.
pub(crate) fn free_space_ui(
    ctx: &Context,
    texts: &UiTexts,
    state: FreeSpaceState<'_>,
) -> RemoveRunsAnswer {
    let (title, goes, stays) = match state {
        FreeSpaceState::Asking { run, spare } | FreeSpaceState::Removing { run, spare } => (
            texts.format(
                "free_space.title",
                &[("size", &size_text(spare.bytes, texts))],
            ),
            what_goes(run, spare, texts),
            what_stays(spare, texts),
        ),
        FreeSpaceState::Kept(_) => (texts.text("free_space.kept"), String::new(), None),
    };
    let said = match &stays {
        Some(stays) => format!("{goes} {stays}"),
        None => goes.clone(),
    };
    let body = |ui: &mut Ui| {
        if let FreeSpaceState::Kept(kept) = state {
            let reason = reason_card(&[kept], &kept.failure.code, texts);
            let title = title.clone();
            message_card_with(ui, &CardContent { title, ..reason }, false);
            return;
        }
        ui.heading(&title);
        ui.add(Label::new(&goes).wrap());
        if let Some(stays) = &stays {
            status_line(ui, Sign::Hint, stays);
        }
    };
    let answers = |ui: &mut Ui, focus: bool| match state {
        FreeSpaceState::Asking { .. } => {
            let delete = ActionButton::new(&texts.text("remove_runs.delete"));
            let delete = delete.primary().danger();
            let keep = texts.text("remove_runs.keep");
            answers_ui(ui, &keep, focus, (delete, RemoveRunsAnswer::Delete))
        }
        FreeSpaceState::Removing { .. } => {
            progress_row(ui, &texts.text("remove_runs.running"), None, false);
            RemoveRunsAnswer::Open
        }
        FreeSpaceState::Kept(_) => {
            let again = ActionButton::new(&texts.text("action.retry"));
            let close = texts.text("action.close");
            answers_ui(ui, &close, focus, (again, RemoveRunsAnswer::Again))
        }
    };
    let goes_on = matches!(state, FreeSpaceState::Removing { .. });
    delete_dialog(ctx, "free_space", (&title, &said), goes_on, body, answers)
}

/// What is lost of `run` and what stays.
fn what_goes(run: &NamedRun, spare: &SpareCheckpoints, texts: &UiTexts) -> String {
    texts.format(
        "free_space.text",
        &[
            ("count", &spare.files.len().to_string()),
            ("all", &spare.all.to_string()),
            ("run", &run.in_sentence),
        ],
    )
}

/// The older checkpoints that stay as well, if there are any.
fn what_stays(spare: &SpareCheckpoints, texts: &UiTexts) -> Option<String> {
    if spare.begun_with.is_empty() {
        return None;
    }
    let steps: Vec<String> = spare.begun_with.iter().map(u64::to_string).collect();
    let steps = names_line(&steps, texts);
    Some(texts.format("free_space.begun_with", &[("steps", &steps)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_i18n::Language;
    use easylabs_workbench::RunId;

    /// The question says how much goes, and of what stays only what is so.
    #[test]
    fn the_question_names_what_goes_and_what_stays() {
        for (language, count, step) in [
            (Language::En, "3 of 5 checkpoints", "step 20"),
            (Language::De, "3 von 5 Checkpoints", "Schritt 20"),
        ] {
            let texts = UiTexts::new(language).unwrap();
            let id = "run-20261223-015127";
            let run = NamedRun {
                run: RunId::new(id),
                name: texts.run_name(id),
                in_sentence: texts.run_in_sentence(id),
            };
            let file = |step| format!("runs/{id}/checkpoints/part1/step{step}.safetensors");
            let spare = SpareCheckpoints {
                bytes: 72 << 20,
                files: [10, 30, 40].map(file).to_vec(),
                all: 5,
                begun_with: vec![20],
            };
            let goes = what_goes(&run, &spare, &texts);
            assert!(goes.contains(count) && goes.contains("01:51"), "{goes}");
            let stays = what_stays(&spare, &texts).unwrap();
            assert!(stays.ends_with(step), "{stays}");
            let spare = SpareCheckpoints {
                begun_with: Vec::new(),
                ..spare
            };
            assert_eq!(what_stays(&spare, &texts), None);
        }
    }
}
