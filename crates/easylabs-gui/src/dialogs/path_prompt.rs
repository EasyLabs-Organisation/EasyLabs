//! A field for a path, for windows that do not show the file dialog of the system.

use crate::{PathPrompt, UiTexts};
use easylabs_egui_kit::{a11y, dialog_frame, line_field, primary_button};
use egui::accesskit::Role as A11yRole;
use egui::{Context, Id};
use std::path::PathBuf;

/// A question for a path on screen, with what is typed so far.
#[derive(Debug)]
pub struct PromptOnScreen {
    /// The question of the waiting task.
    pub prompt: PathPrompt,
    /// What is typed.
    pub text: String,
    /// The field still has to take the keyboard focus.
    pub focus_pending: bool,
}

/// The path in `text`, as a person typed or pasted it: without the space around it, and
/// without the quotation marks the Explorer of Windows puts around a path it copies.
pub(crate) fn typed_path(text: &str) -> &str {
    let text = text.trim();
    let bare = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'));
    bare.map_or(text, str::trim)
}

/// Draws the question for a path; `Some(answer)` once the user answered (`None` inside
/// means cancelled).
pub fn path_prompt_ui(
    ctx: &Context,
    texts: &UiTexts,
    shown: &mut PromptOnScreen,
) -> Option<Option<PathBuf>> {
    let mut answer = None;
    let label = texts.text("prompt.path");
    let title = shown.prompt.title.clone();
    let question = egui::Modal::new(Id::unique("easylabs.path_prompt")).frame(dialog_frame(ctx));
    let modal = question.show(ctx, |ui| {
        ui.set_width(easylabs_egui_kit::fit::dialog_width(ctx, 460.0));
        a11y::named_scope(ui, A11yRole::Dialog, &title, None, |ui| {
            ui.heading(&title);
            let field = ui.add(
                line_field(&mut shown.text)
                    .id_salt("easylabs.path_prompt.field")
                    .hint_text(label.as_str())
                    .desired_width(f32::INFINITY),
            );
            // A hint is not a name: the field is named by what it asks for.
            a11y::name(ctx, field.id, &label, Some(&title));
            if shown.focus_pending {
                field.request_focus();
                shown.focus_pending = false;
            }
            let entered =
                field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                let path = typed_path(&shown.text).to_owned();
                if ui.button(texts.text("prompt.cancel")).clicked() {
                    answer = Some(None);
                }
                let open = ui
                    .add_enabled_ui(!path.is_empty(), |ui| {
                        primary_button(ui, &texts.text("prompt.open"))
                    })
                    .inner;
                if (open.clicked() || entered) && !path.is_empty() {
                    answer = Some(Some(PathBuf::from(&path)));
                }
                // Enter takes the keyboard from the field, also while there is no path yet.
                shown.focus_pending |= entered && path.is_empty();
            });
        });
    });
    if answer.is_none() {
        if modal.backdrop_response.clicked() {
            // No cancel: it is often the second click on the button that opened the question,
            // and a path that is typed already would be lost.
            shown.focus_pending = true;
        } else if modal.should_close() {
            answer = Some(None);
        }
    }
    if shown.focus_pending {
        ctx.request_repaint();
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::typed_path;

    #[test]
    fn a_path_copied_in_the_explorer_comes_without_its_quotation_marks() {
        for (text, path) in [
            (r#""C:\My texts\A story.txt""#, r"C:\My texts\A story.txt"),
            (
                r"  C:\Projects\My first model ",
                r"C:\Projects\My first model",
            ),
            ("/srv/a \"b\"", "/srv/a \"b\""),
            (r#" "" "#, ""),
            ("\"", "\""),
        ] {
            assert_eq!(typed_path(text), path, "{text}");
        }
    }
}
