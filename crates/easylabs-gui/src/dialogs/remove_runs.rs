//! Deleting runs: the question before anything goes, the moment in which they go, and why one
//! stayed ([`remove_runs_ui`]).
//!
//! The question names the run as its list does, says that its model and its curve are lost for
//! good, and what stays. Below that stands what follows from it, one line for each thing and only
//! where it is so. "Keep" comes first and has the focus: Enter alone and Escape delete nothing.

use crate::UiTexts;
use crate::areas::{names_line, size_text};
use crate::names::NamedRun;
use easylabs_egui_kit::fit::fitted;
use easylabs_egui_kit::{
    ActionButton, CardContent, Severity, Sign, a11y, dialog_frame, message_card_with, page,
    progress_row, status_line, theme,
};
use easylabs_workbench::{CoreFailure, RunUse};
use egui::accesskit::Role as A11yRole;
use egui::{Context, Id, Label, Ui};

/// The code of a run that is in use. Its usual explanation is about a second job on it.
const IN_USE: &str = "EL-CORE-005";

/// A run that was to go and stayed, and why.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KeptRun {
    /// The run.
    pub(crate) run: NamedRun,
    /// Why it stayed.
    pub(crate) failure: CoreFailure,
}

/// What the dialog shows.
#[derive(Debug, Clone, Copy)]
pub(crate) enum RemoveRunsState<'a> {
    /// The person is asked whether `runs` go; `used` says what follows from it.
    Asking {
        /// The runs.
        runs: &'a [NamedRun],
        /// What has to do with them.
        used: &'a RunUse,
    },
    /// They go now. The question stays as it was, without its answers.
    Removing {
        /// The runs.
        runs: &'a [NamedRun],
        /// What has to do with them.
        used: &'a RunUse,
        /// How far it is, from 0 to 1, if there is a way to say so.
        done: Option<f32>,
    },
    /// Some of them stayed.
    Kept {
        /// Those that stayed; never none.
        kept: &'a [KeptRun],
        /// What became of the others, if there are any.
        others: Option<(Sign, &'a str)>,
    },
}

/// What the person answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoveRunsAnswer {
    /// No answer yet.
    Open,
    /// The runs are deleted.
    Delete,
    /// They stay. The same closes what was said about runs that stayed.
    Keep,
    /// The runs that stayed are to go after all.
    Again,
}

/// Draws the dialog as `state` says. With large text and much to say its body scrolls, and its
/// answers stay in view.
pub(crate) fn remove_runs_ui(
    ctx: &Context,
    texts: &UiTexts,
    state: RemoveRunsState<'_>,
) -> RemoveRunsAnswer {
    let mut answer = RemoveRunsAnswer::Open;
    let forward = super::take_forward(ctx, super::run_question_id());
    let (title, said) = match state {
        RemoveRunsState::Asking { runs, used } | RemoveRunsState::Removing { runs, used, .. } => (
            question(runs, texts),
            std::iter::once(what_goes(runs, used, texts))
                .chain(consequences(runs, used, texts).map(|(_, line)| line))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        RemoveRunsState::Kept { kept, others } => (
            stayed(kept.iter().map(|kept| &kept.run), texts),
            others.map(|(_, line)| line.to_owned()).unwrap_or_default(),
        ),
    };
    let modal = egui::Modal::new(Id::unique("easylabs.remove_runs")).frame(dialog_frame(ctx));
    let modal = modal.show(ctx, |ui| {
        if forward {
            ui.ctx().move_to_top(ui.layer_id());
        }
        ui.set_max_width(super::question_width(ctx));
        let spoken = (!said.is_empty()).then_some(said.as_str());
        a11y::named_scope(ui, A11yRole::Dialog, &title, spoken, |ui| {
            answer = fitted(
                ui,
                "remove_runs",
                |ui| match state {
                    RemoveRunsState::Asking { runs, used }
                    | RemoveRunsState::Removing { runs, used, .. } => {
                        question_ui(ui, &title, runs, used, texts);
                    }
                    RemoveRunsState::Kept { kept, others } => kept_ui(ui, kept, others, texts),
                },
                |ui| {
                    ui.separator();
                    match state {
                        RemoveRunsState::Asking { .. } => {
                            let delete = ActionButton::new(&texts.text("remove_runs.delete"));
                            answers_ui(
                                ui,
                                &texts.text("remove_runs.keep"),
                                forward,
                                (delete.primary().danger(), RemoveRunsAnswer::Delete),
                            )
                        }
                        RemoveRunsState::Removing { done, .. } => {
                            progress_row(ui, &texts.text("remove_runs.running"), done, false);
                            RemoveRunsAnswer::Open
                        }
                        RemoveRunsState::Kept { .. } => {
                            let again = ActionButton::new(&texts.text("action.retry"));
                            answers_ui(
                                ui,
                                &texts.text("action.close"),
                                forward,
                                (again, RemoveRunsAnswer::Again),
                            )
                        }
                    }
                },
            );
        });
    });
    // Once they go there is nothing to answer any more.
    let goes_on = matches!(state, RemoveRunsState::Removing { .. });
    if answer == RemoveRunsAnswer::Open && !goes_on && modal.should_close() {
        answer = RemoveRunsAnswer::Keep;
    }
    answer
}

/// The two answers, in a narrow window one below the other: the safe one with the text `keep`,
/// which takes the keyboard with `focus`, then `other` with what it means.
fn answers_ui(
    ui: &mut Ui,
    keep: &str,
    focus: bool,
    other: (ActionButton, RemoveRunsAnswer),
) -> RemoveRunsAnswer {
    let mut answer = RemoveRunsAnswer::Open;
    ui.horizontal_wrapped(|ui| {
        let keep = ui.button(keep);
        if focus {
            keep.request_focus();
        }
        if keep.clicked() {
            answer = RemoveRunsAnswer::Keep;
        }
        let (button, meant) = other;
        if ui.add(button).clicked() {
            answer = meant;
        }
    });
    answer
}

/// What is asked about `runs`.
fn question(runs: &[NamedRun], texts: &UiTexts) -> String {
    match runs {
        [only] => texts.format("remove_runs.title", &[("run", &only.in_sentence)]),
        several => {
            let count = several.len().to_string();
            texts.format("remove_runs.title_many", &[("count", &count)])
        }
    }
}

/// What is lost with `runs` and what stays.
fn what_goes(runs: &[NamedRun], used: &RunUse, texts: &UiTexts) -> String {
    let key = if runs.len() == 1 {
        "remove_runs.text"
    } else {
        "remove_runs.text_many"
    };
    texts.format(key, &[("size", &size_text(used.bytes, texts))])
}

/// The name of the recipe file `path` as people read it: without folder and ending.
fn recipe_name(path: &str) -> String {
    let name = path.strip_prefix("recipes/").unwrap_or(path);
    name.strip_suffix(".json").unwrap_or(name).to_owned()
}

/// What the person has to know besides, only where it is so: what needs one of `runs` to go on,
/// the recipes that begin with one, the runs built on one, a repetition that loses one, and files
/// that stay elsewhere.
fn consequences(
    runs: &[NamedRun],
    used: &RunUse,
    texts: &UiTexts,
) -> impl Iterator<Item = (Sign, String)> {
    let listed = |sign: Sign, key: &str, names: Vec<String>| {
        (!names.is_empty()).then(|| {
            (
                sign,
                texts.format(key, &[("names", &names_line(&names, texts))]),
            )
        })
    };
    let recipes = used.recipes.iter().map(|path| recipe_name(path)).collect();
    let seeds = if runs.len() == 1 {
        "remove_runs.seeds"
    } else {
        "remove_runs.seeds_many"
    };
    [
        // A run is called here as everywhere else, by its day and time.
        listed(
            Sign::Attention,
            "remove_runs.needed",
            texts.run_names(&used.needed_by),
        ),
        listed(Sign::Attention, "remove_runs.recipes", recipes),
        listed(
            Sign::Hint,
            "remove_runs.built_on",
            texts.run_names(&used.built_on_by),
        ),
        (!used.groups.is_empty()).then(|| (Sign::Hint, texts.text(seeds))),
        listed(Sign::Hint, "remove_runs.machines", used.machines.clone()),
    ]
    .into_iter()
    .flatten()
}

/// The question about `runs` with everything that belongs to it, under its `title`.
fn question_ui(ui: &mut Ui, title: &str, runs: &[NamedRun], used: &RunUse, texts: &UiTexts) {
    ui.heading(title);
    if runs.len() > 1 {
        let names: Vec<String> = runs.iter().map(|run| run.name.clone()).collect();
        page::hint(ui, &names_line(&names, texts));
    }
    ui.add(Label::new(what_goes(runs, used, texts)).wrap());
    for (sign, line) in consequences(runs, used, texts) {
        status_line(ui, sign, &line);
    }
}

/// That `runs` were not deleted.
fn stayed<'a>(mut runs: impl ExactSizeIterator<Item = &'a NamedRun>, texts: &UiTexts) -> String {
    let count = runs.len();
    match runs.next() {
        Some(only) if count == 1 => texts.format("remove_runs.kept", &[("run", &only.in_sentence)]),
        _ => texts.format("remove_runs.kept_many", &[("count", &count.to_string())]),
    }
}

/// Why runs stayed: a card for each reason, with the runs it holds for. The answers stand below
/// all of them, so no card has one of its own.
fn kept_ui(ui: &mut Ui, kept: &[KeptRun], others: Option<(Sign, &str)>, texts: &UiTexts) {
    let mut codes: Vec<&str> = Vec::new();
    for kept in kept {
        if !codes.contains(&kept.failure.code.as_str()) {
            codes.push(&kept.failure.code);
        }
    }
    for code in codes {
        let same: Vec<&KeptRun> = kept
            .iter()
            .filter(|kept| kept.failure.code == code)
            .collect();
        ui.push_id(code, |ui| {
            message_card_with(ui, &reason_card(&same, code, texts), false);
        });
        if same.len() > 1 {
            let names: Vec<String> = same.iter().map(|kept| kept.run.name.clone()).collect();
            page::hint(ui, &names_line(&names, texts));
        }
        ui.add_space(theme(ui).metrics().gap_s);
    }
    if let Some((sign, line)) = others {
        status_line(ui, sign, line);
    }
}

/// Why the runs `kept` stayed, all for the reason with the code `code`.
fn reason_card(kept: &[&KeptRun], code: &str, texts: &UiTexts) -> CardContent {
    let explained = texts.explained(code);
    let (what, why, fix) = if code == IN_USE {
        let part = |name: &str| texts.text(&format!("remove_runs.in_use.{name}"));
        (part("what"), part("why"), part("fix"))
    } else {
        (explained.what, explained.why, explained.fix)
    };
    let technical: Vec<&str> = kept
        .iter()
        .map(|kept| kept.failure.message.as_str())
        .collect();
    CardContent {
        severity: Severity::Error,
        title: stayed(kept.iter().map(|kept| &kept.run), texts),
        what,
        why,
        fix,
        code: code.to_owned(),
        technical: technical.join("\n"),
        actions: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_egui_kit::testing::{harness_with_settings, test_settings};
    use easylabs_egui_kit::{TextSize, ThemeSettings};
    use easylabs_i18n::Language;
    use easylabs_theme::{Scale, ThemeKind};
    use easylabs_workbench::RunId;
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable as _;

    fn named(texts: &UiTexts, run: &str) -> NamedRun {
        NamedRun {
            run: RunId::new(run),
            name: texts.run_name(run),
            in_sentence: texts.run_in_sentence(run),
        }
    }

    /// Everything that can follow from deleting a run.
    fn much() -> RunUse {
        RunUse {
            bytes: 48 << 20,
            needed_by: vec![
                "run-20261224-080000".to_owned(),
                "group-of-seeds".to_owned(),
            ],
            built_on_by: vec!["run-20261224-093000".to_owned()],
            recipes: vec!["recipes/second.json".to_owned()],
            groups: vec!["group-of-seeds".to_owned()],
            machines: vec!["workshop".to_owned()],
        }
    }

    /// Draws the dialog with large text in a small window, and checks that its `answers` are in
    /// view.
    #[track_caller]
    fn assert_answers_in_view(
        answers: [String; 2],
        mut draw: impl FnMut(&Context) -> RemoveRunsAnswer,
    ) {
        let settings = ThemeSettings {
            text_size: TextSize::new(200).unwrap(),
            ..test_settings(ThemeKind::Dark, Scale::default())
        };
        let mut harness = harness_with_settings(settings, [480.0, 360.0], (), move |ui, ()| {
            let _ = draw(ui.ctx());
        });
        harness.run_steps(4);
        let window = harness.ctx.content_rect();
        for answer in &answers {
            let button = harness.get_by_role_and_label(Role::Button, answer).rect();
            assert!(window.contains_rect(button), "{answer} at {button:?}");
        }
    }

    #[test]
    fn the_answers_stay_in_view_however_much_follows_from_it() {
        let texts = UiTexts::new(Language::De).unwrap();
        let runs: Vec<NamedRun> = (1..=9)
            .map(|day| named(&texts, &format!("run-2026120{day}-015127")))
            .collect();
        let used = much();
        let answers = ["remove_runs.keep", "remove_runs.delete"].map(|key| texts.text(key));
        assert_answers_in_view(answers, move |ctx| {
            let state = RemoveRunsState::Asking {
                runs: &runs,
                used: &used,
            };
            remove_runs_ui(ctx, &texts, state)
        });
    }

    #[test]
    fn the_answers_stay_in_view_when_runs_stayed_for_several_reasons() {
        let texts = UiTexts::new(Language::De).unwrap();
        let kept: Vec<KeptRun> = ["EL-CORE-005", "EL-CORE-193", "EL-CORE-195", "EL-CORE-195"]
            .into_iter()
            .zip(1..)
            .map(|(code, day)| KeptRun {
                run: named(&texts, &format!("run-2026120{day}-015127")),
                failure: CoreFailure::other(code, "why it stayed"),
            })
            .collect();
        let answers = ["action.close", "action.retry"].map(|key| texts.text(key));
        let said = texts.format("remove_runs.gone_many", &[("count", "2")]);
        assert_answers_in_view(answers, move |ctx| {
            let state = RemoveRunsState::Kept {
                kept: &kept,
                others: Some((Sign::Done, said.as_str())),
            };
            remove_runs_ui(ctx, &texts, state)
        });
    }

    /// One reason stands there once, however many runs stayed for it, and in words that fit a run
    /// that is in use.
    #[test]
    fn runs_that_stayed_for_the_same_reason_share_one_card() {
        for language in [Language::En, Language::De] {
            let texts = UiTexts::new(language).unwrap();
            let kept: Vec<KeptRun> = [1, 2]
                .map(|day| KeptRun {
                    run: named(&texts, &format!("run-2026120{day}-015127")),
                    failure: CoreFailure::other(IN_USE, format!("in use: {day}")),
                })
                .to_vec();
            let same: Vec<&KeptRun> = kept.iter().collect();
            let card = reason_card(&same, IN_USE, &texts);
            let count = [("count", "2")];
            assert_eq!(card.title, texts.format("remove_runs.kept_many", &count));
            assert_eq!(card.technical, "in use: 1\nin use: 2");
            assert_eq!(card.what, texts.text("remove_runs.in_use.what"));
            let one = reason_card(&same[..1], IN_USE, &texts);
            assert!(one.title.contains("01:51"), "{}", one.title);
        }
    }

    #[test]
    fn nothing_is_said_that_does_not_follow() {
        let texts = UiTexts::new(Language::En).unwrap();
        let one = [named(&texts, "run-20261223-015127")];
        assert_eq!(consequences(&one, &RunUse::default(), &texts).count(), 0);
        let lines: Vec<(Sign, String)> = consequences(&one, &much(), &texts).collect();
        assert_eq!(lines.len(), 5);
        assert!(lines[0].1.contains("Run of 24 Dec, 08:00, group-of-seeds"));
        assert!(lines[1].1.ends_with("second"), "{}", lines[1].1);
        assert!(
            lines[2].1.contains("Run of 24 Dec, 09:30"),
            "{}",
            lines[2].1
        );
        assert!(lines[4].1.contains("workshop"), "{}", lines[4].1);
    }
}
