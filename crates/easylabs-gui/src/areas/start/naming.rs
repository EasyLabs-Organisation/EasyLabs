//! The question before a project is made: what it is to be called. It goes into the folder
//! all projects go to; whoever wants this one elsewhere chooses another place. What there is to
//! know about the template beyond its tile stands here too, folded away.

use super::text::visible_line;
use crate::areas::folders::{Place, PlaceChoice, named_beside};
use crate::dialogs::{NameField, run_question_id, take_forward};
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::{ActionButton, Sign, a11y, dialog_frame, fit, page, status_line, theme};
use easylabs_workbench::{Difficulty, TaskId, TemplateInfo};
use egui::accesskit::Role as A11yRole;
use egui::{Context, Id, Label, Ui};
use std::collections::BTreeSet;
use std::path::Path;

/// How wide the question is where the window has the room.
const WIDTH: f32 = 460.0;

/// The short name of a template with this `title`: what stands before a colon or a bracket, as
/// in "Tiny network: which letter comes next?". Its tile and a project from it are called so.
pub fn short_title(title: &str) -> &str {
    let short = title.split([':', '(']).next().unwrap_or_default().trim();
    if short.is_empty() { title } else { short }
}

/// The key of the name of `difficulty`.
fn difficulty_key(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::Beginner => "templates.beginner",
        Difficulty::Intermediate => "templates.intermediate",
        Difficulty::Advanced => "templates.advanced",
    }
}

/// What the person decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Make the project.
    Make,
    /// Make none.
    Cancel,
}

/// The question about one project, with what was answered so far.
pub struct Naming {
    template: TemplateInfo,
    field: NameField,
    /// The place chosen for this project instead of the folder all projects go to.
    elsewhere: Option<Place>,
    choice: PlaceChoice,
    /// Whether the project is trained as soon as it is open.
    trains: bool,
}

impl Naming {
    /// The question about a project from `template`.
    pub fn new(template: TemplateInfo) -> Self {
        Self {
            template,
            field: NameField::default(),
            elsewhere: None,
            choice: PlaceChoice::default(),
            trains: false,
        }
    }

    /// A project from `template` that is called `name` without a question and trained as soon
    /// as it is open. Whoever is asked after all, because it could not be made, finds the name
    /// proposed.
    pub fn first(template: TemplateInfo, name: String) -> Self {
        let mut naming = Self::new(template);
        naming.field.propose(name);
        naming.trains = true;
        naming
    }

    /// Puts the question on screen once more, with what was answered.
    pub fn ask_again(mut self) -> Self {
        self.field.ask_again();
        self
    }

    /// The template the project starts from.
    pub fn template(&self) -> &TemplateInfo {
        &self.template
    }

    /// The name of the project; empty while there is none.
    pub fn name(&self) -> &str {
        self.field.name()
    }

    /// Whether the project is trained as soon as it is open.
    pub fn trains(&self) -> bool {
        self.trains
    }

    /// The folder the folder of the project is made in: `usual`, the one all projects go to,
    /// unless another was chosen.
    pub fn parent<'a>(&'a self, usual: &'a Path) -> &'a Path {
        self.elsewhere
            .as_ref()
            .map_or(usual, |place| place.folder.as_path())
    }

    /// Withdraws the dialog for another place, if it is open.
    pub fn withdraw(&self) {
        self.choice.withdraw();
    }

    /// Cancels the background task `task` if the question started it; `true` if it did.
    pub fn cancel(&self, task: TaskId) -> bool {
        self.choice.cancel(task)
    }

    /// Draws the question; what the person decided, once they did. `taken` are the names in
    /// the folder all projects go to.
    pub fn ui(
        &mut self,
        window: &Context,
        ctx: &AreaContext<'_>,
        taken: &BTreeSet<String>,
    ) -> Option<Decision> {
        let choosing = self.choice.is_open();
        if let Some(place) = self.choice.take() {
            self.elsewhere = Some(place);
        }
        // The button for another place cannot be pressed while its dialog is open and so lost
        // the keyboard. The name gets it back: Enter then makes the project.
        let chosen = choosing && !self.choice.is_open();
        if take_forward(window, run_question_id()) || chosen {
            self.field.take_keyboard();
        }
        let texts = ctx.texts;
        let template = self.template.title.get(texts.language());
        let title = texts.format("naming.title", &[("title", template)]);
        let short = short_title(template);
        if self.field.is_new() {
            let free = named_beside(taken, short, &self.template.id);
            self.field.propose(free.name);
        }
        let named = !self.name().is_empty();
        let mut decision = None;
        let question = egui::Modal::new(Id::unique("easylabs.start.naming"));
        let modal = question.frame(dialog_frame(window)).show(window, |ui| {
            ui.set_width(fit::dialog_width(window, WIDTH));
            a11y::named_scope(ui, A11yRole::Dialog, &title, None, |ui| {
                let gap = theme(ui).metrics().gap_s;
                let mut entered = false;
                // In a small window the question scrolls and the answers stay in view.
                fit::fitted(
                    ui,
                    "start.naming",
                    |ui| {
                        ui.heading(&title);
                        ui.add_space(gap);
                        let label = texts.text("naming.name");
                        entered = self.field.ui(ui, "easylabs.start.naming.name", &label);
                        self.place_ui(ui, ctx, taken);
                        ui.add_space(gap);
                        self.about_ui(ui, texts);
                    },
                    |ui| {
                        ui.add_space(gap);
                        page::button_row(ui, |ui| {
                            if ui.button(texts.text("naming.cancel")).clicked() {
                                decision = Some(Decision::Cancel);
                            }
                            let make = ActionButton::new(&texts.text("naming.make")).primary();
                            if ui.add_enabled(named, make).clicked() {
                                decision = Some(Decision::Make);
                            }
                        });
                    },
                );
                if self.name().is_empty() == named {
                    // The button for the answer follows what was typed.
                    window.request_repaint();
                }
                if entered {
                    decision = Some(Decision::Make);
                }
            });
        });
        if decision.is_none() {
            if modal.backdrop_response.clicked() {
                // No cancel: it is often the second click on the button that opened the
                // question, and a name that is typed already would be lost.
                self.field.take_keyboard();
            } else if modal.should_close() {
                decision = Some(Decision::Cancel);
            }
        }
        if self.field.wants_keyboard() {
            window.request_repaint();
        }
        decision
    }

    /// Draws what else there is to know about the template: how much it asks of a person,
    /// whether it learns from own text, what it is and what one learns from it.
    fn about_ui(&self, ui: &mut Ui, texts: &UiTexts) {
        let template = &self.template;
        let salt = ("easylabs.start.naming.about", &template.id);
        page::fold(ui, salt, &texts.text("templates.about"), false, |ui| {
            let level = texts.text(difficulty_key(template.difficulty));
            page::hint(
                ui,
                &texts.format("templates.level", &[("level", level.as_str())]),
            );
            let data = if template.own_text {
                "templates.own_text"
            } else {
                "templates.own_examples"
            };
            page::hint(ui, &texts.text(data));
            ui.add(Label::new(template.explanation.get(texts.language())).wrap());
        });
    }

    /// Draws where the project goes, what it is called if its name is taken there, and the
    /// button for another place.
    fn place_ui(&mut self, ui: &mut Ui, ctx: &AreaContext<'_>, taken: &BTreeSet<String>) {
        let texts = ctx.texts;
        let name = self.name();
        if name.is_empty() {
            page::hint(ui, &texts.text("naming.empty"));
        } else {
            let taken = self.elsewhere.as_ref().map_or(taken, |place| &place.names);
            let free = named_beside(taken, name, &self.template.id);
            let folder = self.parent(ctx.projects_folder).join(&free.folder);
            let folder = visible_line(&folder.to_string_lossy());
            let line = texts.format("naming.folder", &[("folder", folder.as_str())]);
            page::hint(ui, &line);
            if free.name != name {
                let free = visible_line(&free.name);
                let line = texts.format("naming.taken", &[("free", free.as_str())]);
                status_line(ui, Sign::Hint, &line);
            }
        }
        self.choice.refusal_ui(ui, texts);
        let other = egui::Button::new(texts.text("naming.elsewhere"));
        if ui.add_enabled(!self.choice.is_open(), other).clicked() {
            let title = texts.text("naming.choose");
            self.choice.ask(title, &ctx.services.files, ctx.tasks);
        }
    }
}
