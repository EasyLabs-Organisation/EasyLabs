//! The question about unsaved changes, before the window or the project closes or another
//! graph takes the place of the open one.

use crate::UiTexts;
use easylabs_egui_kit::fit::fitted;
use easylabs_egui_kit::{a11y, dialog_frame, primary_button};
use egui::accesskit::Role as A11yRole;
use egui::{Context, Id, Label};

/// What the user answered to the question about unsaved changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedAnswer {
    /// No answer yet.
    Open,
    /// Save, then go on.
    Save,
    /// Go on without saving.
    Discard,
    /// Stay.
    Cancel,
}

/// Draws the question about unsaved changes.
pub fn unsaved_ui(ctx: &Context, texts: &UiTexts) -> UnsavedAnswer {
    unsaved_question_ui(ctx, texts, 0, None)
}

/// Draws the question about unsaved changes numbered `question`. Every question is a
/// modal of its own, so that a question asked again starts anew. "Keep working" has the
/// focus first, so that Enter alone never drops or writes anything. `graph` is the name of the
/// open graph if the question is asked because another one takes its place.
pub fn unsaved_question_ui(
    ctx: &Context,
    texts: &UiTexts,
    question: u64,
    graph: Option<&str>,
) -> UnsavedAnswer {
    let (title, [text, save, discard, stay]) = match graph {
        Some(name) => (
            texts.format("design.files.leave_title", &[("name", name)]),
            [
                "design.files.leave_hint",
                "design.files.leave_save",
                "design.files.leave_discard",
                "design.files.stay",
            ],
        ),
        None => (
            texts.text("unsaved.title"),
            [
                "unsaved.text",
                "unsaved.save",
                "unsaved.discard",
                "unsaved.cancel",
            ],
        ),
    };
    let text = texts.text(text);
    let mut answer = UnsavedAnswer::Open;
    let id = super::unsaved_dialog_id(question);
    let forward = super::take_forward(ctx, id);
    let question = egui::Modal::new(id).frame(dialog_frame(ctx));
    let modal = question.show(ctx, |ui| {
        if forward {
            ui.ctx().move_to_top(ui.layer_id());
        }
        ui.set_max_width(super::question_width(ctx));
        a11y::named_scope(ui, A11yRole::Dialog, &title, Some(&text), |ui| {
            // With large text or a long name the explanation scrolls and the answers stay in
            // view.
            fitted(
                ui,
                "unsaved",
                |ui| {
                    ui.heading(&title);
                    ui.add(Label::new(&text).wrap());
                },
                |ui| {
                    ui.separator();
                    // In a narrow window the answers go on in a new row. The safe one stands
                    // first and has the focus, the one that keeps the work is the filled one, at
                    // the end.
                    ui.horizontal_wrapped(|ui| {
                        let cancel = ui.button(texts.text(stay));
                        if cancel.clicked() {
                            answer = UnsavedAnswer::Cancel;
                        }
                        if first_frame(ui.ctx(), id) || forward {
                            cancel.request_focus();
                        }
                        if ui.button(texts.text(discard)).clicked() {
                            answer = UnsavedAnswer::Discard;
                        }
                        if primary_button(ui, &texts.text(save)).clicked() {
                            answer = UnsavedAnswer::Save;
                        }
                    });
                },
            );
        });
    });
    if answer == UnsavedAnswer::Open && modal.should_close() {
        answer = UnsavedAnswer::Cancel;
    }
    answer
}

/// Whether the dialog `id` is drawn for the first time; notes that it was.
pub(super) fn first_frame(ctx: &Context, id: Id) -> bool {
    let key = id.with("easylabs.shown");
    ctx.data_mut(|data| {
        let shown = data.get_temp::<bool>(key).is_some();
        data.insert_temp(key, true);
        !shown
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_egui_kit::testing::{harness_with_settings, test_settings};
    use easylabs_egui_kit::{TextSize, ThemeSettings};
    use easylabs_i18n::Language;
    use easylabs_theme::{Scale, ThemeKind};
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable as _;

    /// A long name of a graph and large text make the question higher than a small window. The
    /// explanation scrolls then, not the answers.
    #[test]
    fn the_answers_stay_in_view_however_long_the_question_is() {
        let texts = UiTexts::new(Language::De).unwrap();
        let answers = [
            "design.files.stay",
            "design.files.leave_discard",
            "design.files.leave_save",
        ]
        .map(|key| texts.text(key));
        let settings = ThemeSettings {
            text_size: TextSize::new(200).unwrap(),
            ..test_settings(ThemeKind::Dark, Scale::default())
        };
        let mut harness = harness_with_settings(settings, [480.0, 360.0], (), move |ui, ()| {
            let graph = "a_graph_with_a_rather_long_name_of_its_own";
            let _ = unsaved_question_ui(ui.ctx(), &texts, 0, Some(graph));
        });
        harness.run_steps(4);
        let window = harness.ctx.content_rect();
        for answer in &answers {
            let button = harness.get_by_role_and_label(Role::Button, answer).rect();
            assert!(window.contains_rect(button), "{answer} at {button:?}");
        }
    }
}
