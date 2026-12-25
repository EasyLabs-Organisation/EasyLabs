//! Drawing the window "Agents": the proposals first, then what agents may see, how one is
//! connected, and what agents asked for. What an agent is stands in the settings, beside the
//! button that opens the window. Nothing is done here; what the person asks for is collected as
//! [`Act`]s.

use super::diff::{Difference, Piece};
use super::{Act, AgentsFacts, AgentsWindow, Deed, Focus, decision, foreign};
use crate::UiTexts;
use crate::areas::library::shown::visible;
use easylabs_egui_kit::{
    ActionButton, CardContent, Severity, Sign, focus, message_card, page, progress_row,
    status_line, theme, window_head,
};
use easylabs_theme::Role;
use easylabs_workbench::{
    AgentCall, AgentChange, AgentFileState, AgentProposal, AgentRelease, AgentSender, AgentsInfo,
    BrokenOffChange, CoreFailure, ProjectSession,
};
use egui::{Button, Frame, Label, Response, RichText, ScrollArea, Ui};
use std::borrow::Cow;
use std::collections::BTreeSet;

/// The most characters shown of what an agent writes about its proposal.
const MOST_SUMMARY: usize = 600;

/// The most characters shown of a name.
const MOST_NAME: usize = 60;

/// How many proposals are in view in their list before it scrolls.
const ROWS: f32 = 6.0;

/// The most requests listed.
const MOST_CALLS: usize = 100;

/// The head of the window, with its cross, and the button that stays above the part that
/// scrolls.
pub(super) fn head(
    ui: &mut Ui,
    window: &AgentsWindow,
    facts: &AgentsFacts<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = facts.texts;
    let title = texts.text("agents.title");
    let cross = window_head(ui, &title, &texts.text("window_placeholder.close"));
    if cross.clicked() {
        acts.push(Act::CloseWindow);
    }
    if window.focus == Some(Focus::Top) {
        // Reading starts with the window, so "Look again" cannot take the focus yet.
        cross.request_focus();
    }
    let ready = allowed(facts).is_some() && window.reading.is_none() && !window.writes();
    page::button_row(ui, |ui| {
        let again = ui.add_enabled(ready, Button::new(texts.text("agents.look_again")));
        // It was off while everything was read, and lost the keyboard with that.
        let is_free = ui.memory(|memory| memory.focused().is_none());
        let is_next = window.focus == Some(Focus::LookAgain) && is_free;
        if is_next && focus::by_keyboard(ui.ctx()) {
            again.request_focus();
        }
        if again.clicked() {
            acts.push(Act::LookAgain);
        }
        // Beside the button, so that nothing below moves for the moment it takes.
        if let Some((deed, _)) = &window.doing {
            page::hint(ui, &texts.text(deed.task()));
        }
    });
}

/// Everything that scrolls below the buttons. `decide` says whether the decision on a proposal
/// is among it.
pub(super) fn body(
    ui: &mut Ui,
    window: &AgentsWindow,
    facts: &AgentsFacts<'_>,
    decide: bool,
    acts: &mut Vec<Act>,
) {
    let texts = facts.texts;
    if facts.project.is_none() {
        status_line(ui, Sign::Hint, &texts.text("agents.no_project"));
        return;
    }
    if allowed(facts).is_none() {
        status_line(ui, Sign::Attention, &texts.text("agents.read_only"));
        if button(ui, true, &texts.text("agents.approve")).clicked() {
            acts.push(Act::Approve);
        }
        return;
    }
    // One place whatever is in it: the controls below keep who they are, and the focus.
    ui.push_id("came_of_it", |ui| {
        if let Some(done) = &window.done {
            status_line(ui, Sign::Done, done);
        }
        if let Some(problem) = &window.problem {
            let content = card(texts, problem.title, &problem.failure, &problem.id);
            message_card(ui, &content);
        }
    });
    match &window.info {
        None => {
            progress_row(ui, &texts.text("agents.reading"), None, false);
        }
        Some(Err(failure)) => {
            let content = card(texts, "agents.failed.read", failure, "");
            ui.push_id("unread", |ui| message_card(ui, &content));
            // Whatever cannot be read, agents may still be reading: they can always be shut out.
            if button(ui, !window.writes(), &texts.text("agents.keep_out")).clicked() {
                acts.push(Act::Do(Deed::Close));
            }
        }
        Some(Ok(info)) => {
            let busy = window.writes();
            broken_off(ui, texts, &info.broken_off, busy, acts);
            proposals(ui, window, facts, info, decide, acts);
            access(ui, window, facts, info, acts);
            if info.released.is_some() {
                connect(ui, texts, info, acts);
            }
            calls(ui, texts, &info.calls);
        }
    }
}

/// The open project, if the person approved it.
pub(super) fn allowed<'f>(facts: &AgentsFacts<'f>) -> Option<&'f ProjectSession> {
    facts
        .project
        .filter(|open| open.info.profile.profile().is_some())
}

/// A button whose label wraps where the window is too narrow for it.
pub(super) fn button(ui: &mut Ui, enabled: bool, label: &str) -> Response {
    ui.add_enabled(enabled, Button::new(label).wrap())
}

/// The card for `failure` under the headline `title`, about the proposal `id` if there is
/// one. A part that needs a value only the message holds is left out: the technical details
/// show that message.
fn card(texts: &UiTexts, title: &str, failure: &CoreFailure, id: &str) -> CardContent {
    let explained = texts.general().explain(&failure.code, &[("id", id)]);
    let part = |text: String| {
        if text.contains("[missing") {
            String::new()
        } else {
            text
        }
    };
    CardContent {
        severity: Severity::Error,
        title: texts.text(title),
        what: part(explained.what),
        why: part(explained.why),
        fix: part(explained.fix),
        code: failure.code.clone(),
        technical: visible(&failure.message, true),
        actions: Vec::new(),
    }
}

/// A moment as people read it, in the time of the computer ([`UiTexts::moment`]). Anything else is
/// a text from a file, and is shown as one.
fn moment(text: &str, texts: &UiTexts) -> String {
    let shown = texts.moment(text);
    if shown == text {
        foreign::short(text, MOST_NAME)
    } else {
        shown
    }
}

/// Changes that were broken off by the end of the program, each with the way back.
fn broken_off(
    ui: &mut Ui,
    texts: &UiTexts,
    changes: &[BrokenOffChange],
    busy: bool,
    acts: &mut Vec<Act>,
) {
    for broken in changes {
        ui.push_id(("broken_off", &broken.id), |ui| {
            page::heading(ui, &texts.text("interrupted_change.title"));
            page::hint(ui, &texts.text("interrupted_change.hint"));
            for file in &broken.written {
                let file = foreign::short(file, MOST_SUMMARY);
                page::fact(ui, &texts.text("agents.file"), &file, true);
            }
            match &broken.sha256 {
                Ok(sha256) => {
                    if button(ui, !busy, &texts.text("agents.undo")).clicked() {
                        acts.push(Act::Do(Deed::Undo {
                            id: broken.id.clone(),
                            sha256: sha256.clone(),
                            written: broken.written.clone(),
                        }));
                    }
                }
                Err(failure) => {
                    let content = card(texts, "agents.not_undoable", failure, &broken.id);
                    message_card(ui, &content);
                }
            }
        });
        ui.separator();
    }
}

/// The proposals that wait: a list if there are several, and the one shown, with the decision on
/// it if `decide` says so.
fn proposals(
    ui: &mut Ui,
    window: &AgentsWindow,
    facts: &AgentsFacts<'_>,
    info: &AgentsInfo,
    decide: bool,
    acts: &mut Vec<Act>,
) {
    let texts = facts.texts;
    if info.proposals.is_empty() {
        if info.released.is_some() {
            page::heading(ui, &texts.text("agents.proposals"));
            page::hint(ui, &texts.text("agents.none_waits"));
            ui.separator();
        }
        return;
    }
    let count = u64::try_from(info.proposals.len()).unwrap_or(u64::MAX);
    page::heading(ui, &texts.shell().plural("agents_waiting", count, &[]));
    if info.more {
        status_line(ui, Sign::Attention, &texts.text("agents.more_wait"));
    }
    if info.proposals.len() > 1 {
        let height = ROWS * (ui.spacing().interact_size.y + ui.spacing().item_spacing.y);
        ScrollArea::vertical()
            .id_salt("easylabs.agents.list")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (at, proposal) in info.proposals.iter().enumerate() {
                    let shown = window.chosen.as_ref() == Some(&proposal.id);
                    ui.push_id(("proposal", &proposal.id), |ui| {
                        // Two proposals for one file can be as old as each other.
                        let line = format!("{}. {}", at + 1, proposal_line(texts, proposal));
                        let row = ui.add(Button::selectable(shown, line).wrap());
                        if row.clicked() {
                            acts.push(Act::Show(proposal.id.clone()));
                        }
                    });
                }
            });
    }
    if let Some(proposal) = window.proposal(info) {
        ui.push_id(("shown", &proposal.id), |ui| {
            one_proposal(ui, window, texts, proposal, acts);
        });
    }
    if decide {
        decision::show(ui, window, facts, acts);
    }
    ui.separator();
}

/// A proposal in the list: only what EasyLabs knows of it, no words of the agent.
fn proposal_line(texts: &UiTexts, proposal: &AgentProposal) -> String {
    let sender = texts.text(match proposal.sender {
        AgentSender::Agent { .. } => "proposal_origin.recorded",
        AgentSender::Unknown => "proposal_origin.not_recorded",
    });
    match &proposal.change {
        Ok(change) => {
            let file = foreign::short(&change.file, MOST_NAME);
            let made = moment(&change.made, texts);
            format!("{file} · {made} · {sender}")
        }
        Err(_) => format!("{} · {sender}", texts.text("agents.unusable")),
    }
}

fn one_proposal(
    ui: &mut Ui,
    window: &AgentsWindow,
    texts: &UiTexts,
    proposal: &AgentProposal,
    acts: &mut Vec<Act>,
) {
    ui.add_space(theme(ui).metrics().gap_s);
    match &proposal.sender {
        AgentSender::Agent { client } => {
            status_line(ui, Sign::Hint, &texts.text("proposal_origin.recorded"));
            page::hint(ui, &texts.text("proposal_origin_hint.recorded"));
            let name = client.as_deref().map_or_else(
                || texts.text("agents.no_name"),
                |client| foreign::short(client, MOST_NAME),
            );
            foreign::quote(ui, &texts.text("agents.calls_itself"), &name);
        }
        AgentSender::Unknown => {
            let sender = texts.text("proposal_origin.not_recorded");
            status_line(ui, Sign::Attention, &sender);
            page::hint(ui, &texts.text("proposal_origin_hint.not_recorded"));
        }
    }
    match &proposal.change {
        Ok(change) => what_changes(ui, window, texts, proposal, change, acts),
        Err(failure) => {
            let content = card(texts, "agents.unusable", failure, &proposal.id);
            message_card(ui, &content);
        }
    }
}

/// What the proposal says and which lines of its file it changes.
fn what_changes(
    ui: &mut Ui,
    window: &AgentsWindow,
    texts: &UiTexts,
    proposal: &AgentProposal,
    change: &AgentChange,
    acts: &mut Vec<Act>,
) {
    let made = if proposal.sender == AgentSender::Unknown {
        "agents.made_as_written"
    } else {
        "agents.made"
    };
    let moment = moment(&change.made, texts);
    page::fact(ui, &texts.text(made), &moment, false);
    let file = foreign::short(&change.file, MOST_SUMMARY);
    page::fact(ui, &texts.text("agents.file"), &file, true);
    if change.state == AgentFileState::New {
        status_line(ui, Sign::Hint, &texts.text("agents.new_file"));
    }
    foreign::quote(
        ui,
        &texts.text("agents.says"),
        &foreign::short(&change.summary, MOST_SUMMARY),
    );
    if let Some(difference) = difference_of(window, proposal, change) {
        lines(ui, texts, difference, acts);
    }
}

/// The difference of `change` as the window shows it, once it is there.
pub(super) fn difference_of<'w>(
    window: &'w AgentsWindow,
    proposal: &AgentProposal,
    change: &AgentChange,
) -> Option<&'w Difference> {
    window
        .difference
        .as_ref()
        .filter(|(id, sha256, _)| *id == proposal.id && *sha256 == change.sha256)
        .map(|(_, _, difference)| difference)
}

/// The lines that change.
fn lines(ui: &mut Ui, texts: &UiTexts, difference: &Difference, acts: &mut Vec<Act>) {
    page::subheading(ui, &texts.text("agents.changes"));
    let counts = texts.format(
        "agents.counts",
        &[
            ("removed", &difference.removed.to_string()),
            ("added", &difference.added.to_string()),
        ],
    );
    ui.add(Label::new(counts).wrap());
    page::hint(ui, &texts.text("agents.legend"));
    let kit = theme(ui);
    Frame::new()
        .fill(kit.color(Role::InsetBg))
        .corner_radius(kit.corner(kit.metrics().radius_s))
        .inner_margin(kit.margin(kit.metrics().gap_s))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (first, pieces) in difference.open() {
                page_of(ui, texts, difference, first, pieces, acts);
            }
        });
    let left = u64::try_from(difference.left()).unwrap_or(u64::MAX);
    if left > 0 {
        let more = texts.shell().plural("agents_left", left, &[]);
        status_line(ui, Sign::Attention, &more);
        if button(ui, true, &texts.text("agents.show_more")).clicked() {
            acts.push(Act::More);
        }
    }
}

/// One page of the difference: the lines of the file in the monospace font, and what EasyLabs
/// says between them in its own, so that no line of the file can pass for it. `first` is the
/// place of the first of `pieces` in `difference`.
fn page_of(
    ui: &mut Ui,
    texts: &UiTexts,
    difference: &Difference,
    first: usize,
    pieces: &[Piece],
    acts: &mut Vec<Act>,
) {
    let mut block: Vec<Cow<'_, str>> = Vec::new();
    for (at, piece) in (first..).zip(pieces) {
        let (key, count) = match piece {
            Piece::Line { text, rest, cut } => {
                if *cut > 0 && difference.is_whole(at) {
                    block.push(Cow::Owned(format!("{text}{rest}")));
                    continue;
                }
                block.push(Cow::Borrowed(text));
                if *cut == 0 {
                    continue;
                }
                ("agents_cut", *cut)
            }
            Piece::Same(lines) => ("agents_same", *lines),
        };
        listing(ui, &mut block);
        let count = u64::try_from(count).unwrap_or(u64::MAX);
        page::hint(ui, &texts.shell().plural(key, count, &[]));
        if matches!(piece, Piece::Line { .. }) {
            let whole = ui.push_id(("whole_line", at), |ui| {
                button(ui, true, &texts.text("agents.show_line"))
            });
            if whole.inner.clicked() {
                acts.push(Act::WholeLine(at));
            }
        }
    }
    listing(ui, &mut block);
}

/// Draws the lines collected in `block`, if there are any, and empties it.
fn listing(ui: &mut Ui, block: &mut Vec<Cow<'_, str>>) {
    if block.is_empty() {
        return;
    }
    ui.add(
        Label::new(RichText::new(block.join("\n")).monospace())
            .wrap()
            .selectable(true),
    );
    block.clear();
}

/// The name of a kind of content and what is in it.
fn release_texts(kind: AgentRelease) -> (&'static str, &'static str) {
    match kind {
        AgentRelease::RunLogs => ("agents.release.logs", "agents.release.logs_hint"),
        AgentRelease::DatasetSamples => ("agents.release.samples", "agents.release.samples_hint"),
    }
}

/// What agents may see. While the project is closed, letting them in is the main step; what they
/// may see besides waits in a fold, which starts open only if something in it is ticked. Once the
/// project is open, every tick holds at once.
fn access(
    ui: &mut Ui,
    window: &AgentsWindow,
    facts: &AgentsFacts<'_>,
    info: &AgentsInfo,
    acts: &mut Vec<Act>,
) {
    let texts = facts.texts;
    page::heading(ui, &texts.text("agents.access"));
    let (sign, state) = match info.released {
        Some(_) => (Sign::Done, "agents.is_open"),
        None => (Sign::Hint, "agents.is_closed"),
    };
    status_line(ui, sign, &texts.text(state));
    page::hint(ui, &texts.text("agents.always"));
    page::hint(ui, &texts.text("agents.goes_on"));
    let busy = window.writes();
    let current = info.released.as_ref().unwrap_or(&window.choice);
    let title = texts.text("agents.besides");
    let ticked = !current.is_empty();
    // Each project has a fold of its own. One for all would stay as closed as a project where
    // nothing is ticked left it, and hide what agents may see of the next one.
    let project = facts.project.map(|open| open.info.folder.as_path());
    let fold = ("easylabs.agents.besides", project);
    page::fold(ui, fold, &title, ticked, |ui| {
        besides(ui, texts, info, current, busy, acts);
    });
    if info.released.is_some() {
        if button(ui, !busy, &texts.text("agents.keep_out")).clicked() {
            acts.push(Act::Do(Deed::Close));
        }
    } else {
        let mut let_in = ActionButton::new(&texts.text("agents.let_in"));
        // Beside a proposal the main step is to accept that.
        if info.proposals.is_empty() {
            let_in = let_in.primary();
        }
        if ui.add_enabled(!busy, let_in).clicked() {
            acts.push(Act::Do(Deed::Open(window.choice.clone())));
        }
    }
}

/// What agents may see only if the person ticks it; `current` is ticked now.
fn besides(
    ui: &mut Ui,
    texts: &UiTexts,
    info: &AgentsInfo,
    current: &BTreeSet<AgentRelease>,
    busy: bool,
    acts: &mut Vec<Act>,
) {
    for kind in AgentRelease::ALL {
        let (name, about) = release_texts(kind);
        let mut on = current.contains(&kind);
        // Not greyed out for the moment a tick takes: that would take the focus from it.
        let tick = egui::Checkbox::new(&mut on, texts.text(name));
        if ui.add(tick).changed() && !busy {
            let mut kinds: BTreeSet<AgentRelease> = current.clone();
            if on {
                kinds.insert(kind);
            } else {
                kinds.remove(&kind);
            }
            acts.push(if info.released.is_some() {
                Act::Do(Deed::Open(kinds))
            } else {
                Act::Choose(kinds)
            });
        }
        page::hint(ui, &texts.text(about));
    }
    if info.released.is_some() {
        page::hint(ui, &texts.text("agents.when_open"));
    }
}

/// How the program of an agent finds this project.
fn connect(ui: &mut Ui, texts: &UiTexts, info: &AgentsInfo, acts: &mut Vec<Act>) {
    ui.separator();
    let title = texts.text("agents.connect");
    page::fold(
        ui,
        "easylabs.agents.connect",
        &title,
        info.calls.is_empty(),
        |ui| {
            let Some(entry) = &info.entry else {
                status_line(ui, Sign::Attention, &texts.text("agents.no_program"));
                return;
            };
            ui.add(Label::new(texts.text("agents.connect_how")).wrap());
            let kit = theme(ui);
            Frame::new()
                .fill(kit.color(Role::InsetBg))
                .corner_radius(kit.corner(kit.metrics().radius_s))
                .inner_margin(kit.margin(kit.metrics().gap_s))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        Label::new(RichText::new(visible(entry, true)).monospace())
                            .wrap()
                            .selectable(true),
                    );
                });
            if button(ui, true, &texts.text("agents.copy_entry")).clicked() {
                acts.push(Act::Copy(entry.clone()));
            }
        },
    );
}

/// What agents asked for, the newest first.
fn calls(ui: &mut Ui, texts: &UiTexts, calls: &[AgentCall]) {
    if calls.is_empty() {
        return;
    }
    ui.separator();
    let title = texts.text("agents.calls");
    page::fold(ui, "easylabs.agents.calls", &title, false, |ui| {
        page::hint(ui, &texts.text("agents.calls_hint"));
        for call in calls.iter().rev().take(MOST_CALLS) {
            let tool = call.tool.as_ref().map_or_else(
                || texts.text("agents.no_tool"),
                |tool| foreign::short(tool, MOST_NAME),
            );
            let end = match &call.refused {
                None => texts.text("agents.answered"),
                Some(code) => {
                    let code = foreign::short(code, MOST_NAME);
                    texts.format("agents.refused", &[("code", code.as_str())])
                }
            };
            let name = call.client.as_ref().map_or_else(
                || texts.text("agents.no_name"),
                |client| foreign::short(client, MOST_NAME),
            );
            let time = moment(&call.time, texts);
            let line = format!("{time} · {tool} · {end}");
            ui.horizontal_wrapped(|ui| {
                ui.add(Label::new(line).wrap());
                ui.add(Label::new(RichText::new(name).monospace().weak()).wrap());
            });
        }
        let older = calls.len().saturating_sub(MOST_CALLS);
        if older > 0 {
            let older = u64::try_from(older).unwrap_or(u64::MAX);
            page::hint(ui, &texts.shell().plural("agents_older", older, &[]));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_i18n::Language;

    #[test]
    fn a_moment_is_read_by_people_and_a_made_up_one_stays_a_text() {
        let known = "2026-12-19T15:30:12Z";
        let german = UiTexts::new(Language::De).unwrap();
        let english = UiTexts::new(Language::En).unwrap();
        assert_eq!(moment(known, &german), "19.12.2026, 15:30");
        let moment = |text: &str| moment(text, &english);
        assert_eq!(moment(known), "19 Dec 2026, 15:30");
        assert_eq!(moment("yesterday"), "yesterday");
        assert_eq!(
            moment("2026-12-19T15:30:12\n"),
            "2026-12-19T15:30:12[U+000A]"
        );
        assert_eq!(moment("[Approved!]T15:30:1Z"), "[Approved!]T15:30:1Z");
        assert_eq!(moment(&"9".repeat(99)).chars().count(), MOST_NAME + 1);
    }
}
