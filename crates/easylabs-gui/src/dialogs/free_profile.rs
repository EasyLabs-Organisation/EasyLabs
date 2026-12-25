//! The question before a run in the free profile, asked anew for every start and resume. A
//! group of runs one after another is one start: it is asked about once.
//!
//! An area asks with [`AreaContext::ask_free_profile`](crate::AreaContext::ask_free_profile)
//! and gets the number of its question. Questions wait in line and are shown one at a
//! time, each with what it is about. The answer goes to the area that asked, once, as a
//! [`FreeProfileReply`] with the number of its question.

use crate::UiTexts;
use easylabs_egui_kit::display::one_line;
use easylabs_egui_kit::fit::fitted;
use easylabs_egui_kit::{a11y, dialog_frame};
use easylabs_workbench::Area;
use egui::accesskit::Role as A11yRole;
use egui::{Context, Label};
use std::sync::atomic::{AtomicU64, Ordering};

/// What the user answered to the question about the free profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreeProfileAnswer {
    /// No answer yet.
    Open,
    /// The free profile may be used for what was asked about: one run or one group of runs.
    Confirm,
    /// It may not; closing the question without an answer means the same.
    Decline,
}

/// The number of one question about the free profile; no two questions share one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FreeProfileAskId(u64);

impl FreeProfileAskId {
    /// A number never handed out before in this program.
    pub(crate) fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What a question about the free profile is about; the question shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeProfileQuestion {
    /// The area that asks; only it hears the answer.
    pub area: Area,
    /// The name of the project.
    pub project: String,
    /// The name of the recipe.
    pub recipe: String,
    /// The run to resume; `None` for a new run.
    pub resume: Option<String>,
}

/// The group of runs a question is about, when it is not about a single run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeProfileGroup {
    /// Its name; `None` for a group still to be made.
    pub name: Option<String>,
    /// How many runs it may still start at most.
    pub runs: usize,
}

/// A question waiting for its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeProfileAsk {
    /// Its number.
    pub id: FreeProfileAskId,
    /// What it is about.
    pub question: FreeProfileQuestion,
    /// The group whose runs the answer counts for; `None` for a single run.
    pub group: Option<FreeProfileGroup>,
}

/// The answer to one question, for the area that asked it. It is handed over once and
/// cannot be copied; [`FreeProfileReply::into_confirmed`] uses it up for the one run
/// or the one group of runs it is about.
#[derive(Debug, PartialEq, Eq)]
pub struct FreeProfileReply {
    id: FreeProfileAskId,
    confirmed: bool,
}

impl FreeProfileReply {
    pub(crate) fn new(id: FreeProfileAskId, confirmed: bool) -> Self {
        Self { id, confirmed }
    }

    /// The number of the question this answers.
    pub fn id(&self) -> FreeProfileAskId {
        self.id
    }

    /// Whether the user allowed the free profile for what was asked about: for one call of
    /// [`Core::start_run`](easylabs_workbench::Core::start_run) or
    /// [`Core::resume_run`](easylabs_workbench::Core::resume_run), or for the runs of one
    /// group until it ends or stops; uses the answer up.
    pub fn into_confirmed(self) -> bool {
        self.confirmed
    }
}

/// What a question about `group` says it is about, with the most runs the answer allows.
fn about_group(texts: &UiTexts, project: &str, recipe: &str, group: &FreeProfileGroup) -> String {
    let count = group.runs.to_string();
    match &group.name {
        None => texts.format(
            "free_profile.about_group",
            &[("project", project), ("recipe", recipe), ("count", &count)],
        ),
        Some(name) => texts.format(
            "free_profile.about_group_resume",
            &[
                ("project", project),
                ("recipe", recipe),
                ("group", &one_line(name)),
                ("count", &count),
            ],
        ),
    }
}

/// Draws the question `ask`, with `more` questions waiting behind it. "Do not allow" has
/// the focus first, so that Enter alone never allows it.
pub fn free_profile_ui(
    ctx: &Context,
    texts: &UiTexts,
    ask: &FreeProfileAsk,
    more: usize,
) -> FreeProfileAnswer {
    let mut answer = FreeProfileAnswer::Open;
    // Every question is a modal of its own, so that focus and state never carry over.
    let id = super::free_profile_dialog_id(ask.id);
    let forward = super::take_forward(ctx, id);
    let question = &ask.question;
    let project = one_line(&question.project).into_owned();
    let recipe = one_line(&question.recipe).into_owned();
    let about = match (&ask.group, &question.resume) {
        (Some(group), _) => about_group(texts, &project, &recipe, group),
        (None, None) => texts.format(
            "free_profile.about_start",
            &[("project", &project), ("recipe", &recipe)],
        ),
        (None, Some(run)) => texts.format(
            "free_profile.about_resume",
            &[
                ("project", &project),
                ("recipe", &recipe),
                ("run", &one_line(&texts.run_in_sentence(run))),
            ],
        ),
    };
    let [title, text, confirm] = match &ask.group {
        None => [
            "free_profile.title",
            "free_profile.text",
            "free_profile.confirm",
        ],
        Some(_) => [
            "free_profile.group_title",
            "free_profile.group_text",
            "free_profile.group_confirm",
        ],
    };
    let title = texts.text(title);
    let question = egui::Modal::new(id).frame(dialog_frame(ctx));
    let modal = question.show(ctx, |ui| {
        if forward {
            ui.ctx().move_to_top(ui.layer_id());
        }
        ui.set_max_width(super::question_width(ctx));
        a11y::named_scope(ui, A11yRole::Dialog, &title, Some(&about), |ui| {
            // With large text the explanation scrolls and the answers stay in view.
            fitted(
                ui,
                "free_profile",
                |ui| {
                    ui.heading(&title);
                    ui.add(Label::new(&about).wrap());
                    ui.add(Label::new(texts.text(text)).wrap());
                },
                |ui| {
                    ui.separator();
                    // In a narrow window the answers go on in a new row.
                    ui.horizontal_wrapped(|ui| {
                        let decline = ui.button(texts.text("free_profile.decline"));
                        if decline.clicked() {
                            answer = FreeProfileAnswer::Decline;
                        }
                        if forward || ui.memory(|memory| memory.focused().is_none()) {
                            decline.request_focus();
                        }
                        if ui.button(texts.text(confirm)).clicked() {
                            answer = FreeProfileAnswer::Confirm;
                        }
                    });
                    // Below the buttons, so that a question arriving behind this one moves nothing the
                    // user is about to click.
                    if more > 0 {
                        let count = more.to_string();
                        ui.add(
                            Label::new(texts.format("free_profile.more", &[("count", &count)]))
                                .wrap(),
                        );
                    }
                },
            );
        });
    });
    if answer == FreeProfileAnswer::Open && modal.should_close() {
        answer = FreeProfileAnswer::Decline;
    }
    answer
}
