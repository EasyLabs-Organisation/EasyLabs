//! What stopped imports, divisions and removals of text left, below the datasets of text: each
//! with its name and the way to remove it. Such a rest holds the name of its dataset, so it is told
//! where the datasets are, and removed from there.
//!
//! Something else of the area that ran into a rest asks for its removal with
//! [`DataArea::clean_wanted`].

use super::in_front;
use super::media::card;
use super::parts::{DataPart, End, look};
use super::safe_text::visible_line;
use super::view::whole;
use super::{DataArea, ImportState, Listing, project_of};
use crate::areas::part::AreaPart;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{Sign, a11y, message_card, progress_row, status_line, theme};
use easylabs_workbench::{ActionFacts, ActionId, Arrangement, CoreFailure, Msg, TaskHandle};
use egui::Ui;
use egui::accesskit::Role as A11yRole;
use std::sync::Arc;

/// The code of a step refused because a stopped one holds the name.
const UNFINISHED: &str = "EL-DATA-019";

/// Whether `failure` says that a stopped step holds the name, so that removing what it left
/// helps.
pub(super) fn is_unfinished(failure: &CoreFailure) -> bool {
    failure.code == UNFINISHED
}

/// The label of the button that removes what is left of `name`.
pub(super) fn clean_label(name: &str, texts: &UiTexts) -> String {
    texts.format("media.window.clean", &[("name", &visible_line(name))])
}

/// What the person did in the part this frame.
enum Act {
    Clean(String),
    CloseFailure,
}

/// What stopped steps on text left.
#[derive(Default)]
pub(super) struct LeftoversPart {
    /// The names whose rests are being removed.
    work: Option<(Vec<String>, TaskHandle<u64>)>,
    /// Why the last removal failed, and of what, if it was one.
    failure: Option<(Option<String>, CoreFailure)>,
}

impl LeftoversPart {
    /// Removes what the stopped steps `names` left. One that cannot be removed does not keep
    /// the others. Once it began, a removal is not stopped.
    fn clean(&mut self, names: Vec<String>, area: &DataArea, ctx: &AreaContext<'_>) {
        if self.work.is_some() {
            return;
        }
        let Some(project) = project_of(ctx) else {
            return;
        };
        self.failure = None;
        let source = Arc::clone(&area.source);
        let about = names.clone();
        let label = Msg::new("media.window.task_clean");
        let task = ctx.tasks.spawn(label, false, move |task| {
            let mut removed = 0_u64;
            let mut failure = None;
            for name in &about {
                match source.remove_unfinished(&project, name, task) {
                    Ok(count) => removed = removed.saturating_add(count),
                    Err(error) => failure = failure.or(Some(error)),
                }
            }
            failure.map_or(Ok(removed), Err)
        });
        self.work = Some((names, task));
    }

    /// What `names` left is gone: `removed` files.
    fn cleaned(
        &mut self,
        names: &[String],
        removed: u64,
        area: &mut DataArea,
        ctx: &mut AreaContext<'_>,
    ) {
        let count = whole(removed, ctx.texts);
        let text = ctx
            .texts
            .format("media.window.cleaned", &[("count", &count)]);
        ctx.request(ShellRequest::Announce(text));
        if let ([name], Some(project)) = (names, project_of(ctx)) {
            ctx.request(ShellRequest::ShowCommand {
                action: ActionId::RemoveMediaLeftovers,
                args: vec![
                    ("project".to_owned(), project.folder.display().to_string()),
                    ("name".to_owned(), name.clone()),
                ],
            });
        }
        // The name is free again: the file that was refused for it can be added now.
        let freed = matches!(&area.import, ImportState::Failed(failure, Some(draft))
            if is_unfinished(failure) && names.contains(&draft.dataset_name()));
        if freed && let ImportState::Failed(_, Some(draft)) = std::mem::take(&mut area.import) {
            if ctx.state.arrangement == Arrangement::Expert {
                area.import = ImportState::Asking(draft);
                area.focus_take = true;
            } else {
                area.import = area.taking(draft, ctx);
            }
        } else {
            area.focus_add = true;
        }
        area.read(ctx);
    }

    /// What runs, why the last removal failed, and the stopped steps.
    fn pane_ui(&self, ui: &mut Ui, area: &DataArea, texts: &UiTexts) -> Option<Act> {
        let gap = theme(ui).metrics().gap_s;
        let mut act = None;
        if self.work.is_some() {
            let label = texts.text("media.window.cleaning");
            a11y::named_scope(ui, A11yRole::Group, &label, None, |ui| {
                progress_row(ui, &label, None, false)
            });
            ui.add_space(gap);
        }
        if let Some((name, failure)) = &self.failure {
            let title = texts.text("media.window.clean_failed");
            let known: Vec<(&str, &str)> =
                name.iter().map(|name| ("dataset", name.as_str())).collect();
            let close = vec![texts.text("media.window.close")];
            let content = card(failure, title, &known, texts, close);
            let closed = ui.push_id("text_clean_failed", |ui| message_card(ui, &content));
            act = closed.inner.map(|_| Act::CloseFailure);
            ui.add_space(gap);
        }
        if !matches!(area.listing, Listing::Ready(_)) {
            return act;
        }
        for name in &area.unusable.unfinished {
            let clean = ui.push_id(("text_unfinished", name), |ui| {
                unfinished_row(ui, name, self.work.is_none(), texts)
            });
            if clean.inner {
                act = Some(Act::Clean(name.clone()));
            }
        }
        act
    }
}

/// What a stopped step on text left, with the way to remove it. `true` when that was chosen.
fn unfinished_row(ui: &mut Ui, name: &str, idle: bool, texts: &UiTexts) -> bool {
    let title = texts.format("data.unusable.unfinished", &[("name", &visible_line(name))]);
    let label = clean_label(name, texts);
    let clicked = a11y::named_scope(ui, A11yRole::Group, &title, None, |ui| {
        status_line(ui, Sign::Attention, &title);
        ui.add_enabled_ui(idle, |ui| ui.button(label.as_str()))
            .inner
            .clicked()
    })
    .inner;
    ui.add_space(theme(ui).metrics().gap_s);
    clicked
}

impl AreaPart<DataArea> for LeftoversPart {
    fn forget(&mut self) {
        // What is being removed goes on to its end: half a removal helps nobody.
        *self = Self::default();
    }

    fn update(&mut self, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        if let Some(name) = area.clean_wanted.take() {
            self.clean(vec![name], area, ctx);
        }
        let Some((names, task)) = self.work.take() else {
            return;
        };
        match look(&task) {
            End::Running(_) => self.work = Some((names, task)),
            End::Done(removed) => self.cleaned(&names, removed, area, ctx),
            End::Failed(failure) => {
                let text = ctx.texts.text("media.window.clean_failed");
                ctx.request(ShellRequest::Announce(text));
                let about = match names.as_slice() {
                    [name] => Some(name.clone()),
                    _ => None,
                };
                self.failure = Some((about, failure));
                area.focus_add = true;
                in_front::list(ctx);
                area.read(ctx);
            }
            End::Cancelled => area.read(ctx),
        }
    }

    /// Removes every rest of text. The rests of media are removed by the part for media, which
    /// is asked next: the answer is `false`.
    fn run_action(
        &mut self,
        action: ActionId,
        area: &mut DataArea,
        ctx: &mut AreaContext<'_>,
    ) -> bool {
        if action == ActionId::RemoveMediaLeftovers && !area.unusable.unfinished.is_empty() {
            self.clean(area.unusable.unfinished.clone(), area, ctx);
        }
        false
    }

    fn facts(&self, area: &DataArea, facts: &mut ActionFacts) {
        let left = area.unusable.unfinished.len();
        if left > 0 {
            *facts.unfinished_media.get_or_insert(0) += left;
        }
    }

    fn is_busy(&self) -> bool {
        self.work.is_some()
    }

    /// Files are removed from the project: the window waits for the end.
    fn is_saving(&self) -> bool {
        self.work.is_some()
    }
}

impl DataPart for LeftoversPart {
    fn list_ui(&mut self, ui: &mut Ui, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        match self.pane_ui(ui, area, ctx.texts) {
            Some(Act::Clean(name)) => self.clean(vec![name], area, ctx),
            Some(Act::CloseFailure) => {
                self.failure = None;
                area.focus_add = true;
            }
            None => {}
        }
    }
}
