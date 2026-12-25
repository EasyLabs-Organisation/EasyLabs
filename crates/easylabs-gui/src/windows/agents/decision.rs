//! The decision on the proposal shown: "Accept" and "Reject…", with what stands in the way.
//!
//! It stands along the bottom of the window, below the part that scrolls, so that nobody has to
//! look for it. In a window too low for both it follows the proposal and scrolls with the rest.

use super::diff::Difference;
use super::view::{allowed, button, difference_of};
use super::{Act, AgentsFacts, AgentsWindow, Deed, Focus};
use crate::UiTexts;
use easylabs_egui_kit::theme::proportions::PINNED_LEAVES_CONTROLS;
use easylabs_egui_kit::{Sign, fit, page, primary_button, status_line, theme};
use easylabs_ir::file_name_key;
use easylabs_workbench::{AgentChange, AgentFileState, AgentProposal, ProjectSession};
use egui::{Id, Label, Response, Ui, UiBuilder};

/// The proposal the person decides on.
struct Asked<'a> {
    proposal: &'a AgentProposal,
    /// The project it is for.
    open: &'a ProjectSession,
    /// Its number in the list, if several wait.
    number: Option<usize>,
}

impl<'a> Asked<'a> {
    /// The proposal shown in `window`, if there is one.
    fn of(window: &'a AgentsWindow, facts: &AgentsFacts<'a>) -> Option<Self> {
        let open = allowed(facts)?;
        let info = window.info.as_ref()?.as_ref().ok()?;
        let chosen = window.chosen.as_ref()?;
        let mut waiting = info.proposals.iter().enumerate();
        let (at, proposal) = waiting.find(|(_, one)| one.id == *chosen)?;
        Some(Self {
            proposal,
            open,
            number: (info.proposals.len() > 1).then_some(at + 1),
        })
    }
}

/// Where the height the decision was drawn with last is kept.
fn height_id() -> Id {
    Id::unique("easylabs.agents.decision_height")
}

/// The height the decision was drawn with last, wherever it stood; at first a guess.
fn height(ui: &Ui) -> f32 {
    let known: Option<f32> = ui.data(|data| data.get_temp(height_id()));
    known.unwrap_or_else(|| PINNED_LEAVES_CONTROLS * theme(ui).metrics().min_interactive)
}

/// The height the part that scrolls may have so that the decision stands below it. `None` if
/// there is nothing to decide, or too little room for both.
pub(super) fn room_above(ui: &Ui, window: &AgentsWindow, facts: &AgentsFacts<'_>) -> Option<f32> {
    Asked::of(window, facts)?;
    let above = ui.available_height() - ui.spacing().item_spacing.y - height(ui);
    let least = PINNED_LEAVES_CONTROLS * theme(ui).metrics().min_interactive;
    (above >= least).then_some(above)
}

/// Draws the decision below the part that scrolls, in the room [`room_above`] left for it.
pub(super) fn below(
    ui: &mut Ui,
    window: &AgentsWindow,
    facts: &AgentsFacts<'_>,
    acts: &mut Vec<Act>,
) {
    let mut place = ui.available_rect_before_wrap();
    place.set_height(height(ui));
    // In a place of its own: a window grows with what is drawn in it and stays so. A decision
    // that got higher is drawn once more at once, in the room it needs then.
    let mut strip = ui.new_child(UiBuilder::new().max_rect(place));
    show(&mut strip, window, facts, acts);
    ui.advance_cursor_after_rect(place);
}

/// Draws the decision on the proposal shown, if there is one, and keeps in mind how high it is.
pub(super) fn show(
    ui: &mut Ui,
    window: &AgentsWindow,
    facts: &AgentsFacts<'_>,
    acts: &mut Vec<Act>,
) {
    let Some(asked) = Asked::of(window, facts) else {
        return;
    };
    // The same ids wherever it stands: a button keeps the keyboard focus when the window gets
    // lower. The buttons for another proposal are other ones, and do not take the focus over.
    let id = Id::unique("easylabs.agents.decision").with(&asked.proposal.id);
    let shown = ui.scope_builder(UiBuilder::new().scope_id(id), |ui| {
        ui.separator();
        decide(ui, window, facts.texts, &asked, acts);
    });
    let now = shown.response.rect.height();
    if !ui.is_sizing_pass() && (height(ui) - now).abs() > 0.5 {
        ui.data_mut(|data| data.insert_temp(height_id(), now));
        fit::settle(ui.ctx(), "the decision on a proposal got another height");
    }
}

/// Accepting and rejecting. A reason why accepting is not possible stands above the buttons.
fn decide(
    ui: &mut Ui,
    window: &AgentsWindow,
    texts: &UiTexts,
    asked: &Asked<'_>,
    acts: &mut Vec<Act>,
) {
    let proposal = asked.proposal;
    let busy = window.writes();
    let change = proposal.change.as_ref().ok();
    if let Some(number) = asked.number {
        let number = number.to_string();
        let which = texts.format("agents.number", &[("number", number.as_str())]);
        ui.add(Label::new(which).wrap());
    }
    if window.asked_reject.as_ref() == Some(&proposal.id) {
        status_line(ui, Sign::Attention, &texts.text("agents.reject_question"));
        page::button_row(ui, |ui| {
            let keep = button(ui, true, &texts.text("agents.reject_no"));
            if window.focus == Some(Focus::Keep) {
                keep.request_focus();
                keep.scroll_to_me(None);
            }
            if pressed(&keep) {
                acts.push(Act::Keep);
            }
            let reject = button(ui, !busy, &texts.text("agents.reject_yes"));
            if pressed(&reject) {
                acts.push(Act::Do(Deed::Reject {
                    id: proposal.id.clone(),
                    sha256: change.map(|change| change.sha256.clone()),
                }));
            }
        });
        return;
    }
    let blocked = change.and_then(|change| blocked(change, asked.open));
    if let Some(reason) = blocked {
        status_line(ui, Sign::Attention, &texts.text(reason));
    }
    // What was not shown is not accepted.
    let difference = change.and_then(|change| difference_of(window, proposal, change));
    if let Some(difference) = difference {
        for (key, count) in [
            ("agents_unseen", difference.left()),
            ("agents_unseen_ends", difference.cut_short()),
        ] {
            if count > 0 {
                let count = u64::try_from(count).unwrap_or(u64::MAX);
                let missing = texts.shell().plural(key, count, &[]);
                status_line(ui, Sign::Attention, &missing);
            }
        }
    }
    let seen = difference.is_some_and(Difference::all_shown);
    page::button_row(ui, |ui| {
        if let Some(change) = change {
            let label = texts.text("agents.accept");
            let ready = blocked.is_none() && seen && !busy;
            let accept = ui
                .add_enabled_ui(ready, |ui| primary_button(ui, &label))
                .inner;
            if pressed(&accept) {
                acts.push(Act::Do(Deed::Accept {
                    id: proposal.id.clone(),
                    sha256: change.sha256.clone(),
                }));
            }
        }
        let reject = button(ui, !busy, &texts.text("agents.reject"));
        if window.focus == Some(Focus::Reject) {
            reject.request_focus();
        }
        if pressed(&reject) {
            acts.push(Act::AskReject(proposal.id.clone()));
        }
    });
    if change.is_some() && blocked.is_none() {
        page::hint(ui, &texts.text("agents.accept_hint"));
    }
}

/// Whether `button` was pressed on purpose. The second click of a double click was not: it is
/// for the button that stood there a moment ago, and would decide on the next proposal.
fn pressed(button: &Response) -> bool {
    button.clicked() && !button.double_clicked() && !button.triple_clicked()
}

/// Why `change` cannot be accepted now, as the key of a text.
fn blocked(change: &AgentChange, open: &ProjectSession) -> Option<&'static str> {
    let is_open = open
        .graph
        .as_ref()
        .is_some_and(|graph| file_name_key(graph) == file_name_key(&change.file));
    if change.state == AgentFileState::ChangedSince {
        Some("agents.blocked.changed_since")
    } else if is_open && open.unsaved {
        Some("agents.blocked.unsaved")
    } else {
        None
    }
}
