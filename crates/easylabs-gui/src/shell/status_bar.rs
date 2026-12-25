//! The status bar: messages of the window and one quiet line. On its left stands one thing, what
//! the window said last or else what goes on: a task that runs in the background with its progress
//! and a way to cancel it; on its right how many proposals of agents wait, a newer version of
//! EasyLabs once one was found, and in the free arrangement the limits of the project with the
//! button that changes them and the command line of the last action, ready to copy. The simple view
//! shows the limits only while they stop the person: while the project may only be read, and where
//! a limit is in the way. The line keeps its height whatever it says. Several tasks at once have a
//! row each above it, and so has a single one where the line has no room for it. What stays the
//! same, such as the language and the version, stands in the settings and in the window "About
//! EasyLabs".

use super::{Intent, button_height, button_width, right_row, text_width, wrapping_row};
use crate::UiTexts;
use easylabs_egui_kit::{
    ActionButton, Icon, a11y, fit, page, progress_bar, progress_row, small_button, theme,
};
use easylabs_theme::Role as ColorRole;
use easylabs_update::Version;
use easylabs_workbench::TaskId;
use egui::accesskit::Role;
use egui::{
    Align, Frame, Label, Layout, Rect, RichText, TextStyle, TextWrapMode, Ui, UiBuilder, pos2, vec2,
};
use std::collections::BTreeMap;

/// One background task as the status bar shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskLine {
    /// The task.
    pub id: TaskId,
    /// What it does, translated.
    pub label: String,
    /// How far, from 0 to 1, if known.
    pub progress: Option<f32>,
    /// Whether it can be cancelled now.
    pub cancellable: bool,
    /// Whether a cancel was asked for.
    pub cancelling: bool,
}

impl TaskLine {
    /// Whether its "Cancel" is there.
    fn offers_cancel(&self) -> bool {
        self.cancellable && !self.cancelling
    }

    /// What it does and, once a cancel was asked for, that it ends.
    fn says(&self, texts: &UiTexts) -> String {
        if !self.cancelling {
            return self.label.clone();
        }
        // A name of work can end in "…", and no colon follows that.
        let name = self.label.trim_end_matches(['…', ' ']);
        format!("{name}: {}", texts.text("shell.cancelling"))
    }

    /// The width its bar and its "Cancel" take in the quiet line.
    fn width(&self, ui: &Ui, texts: &UiTexts) -> f32 {
        let cancel = if self.offers_cancel() {
            let label = texts.text("action.cancel");
            ui.spacing().item_spacing.x + button_width(ui, &label, false)
        } else {
            0.0
        };
        TASK_BAR + cancel
    }
}

/// The command line of the last action, or the note that stands for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandShown {
    /// A line to copy.
    Line(String),
    /// Why there is no line, translated.
    Note(String),
}

/// The button that changes the limits of the open project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeApproval {
    /// There is none: no project is open, it is not approved yet, which its card offers, or no
    /// limit is in the way of a person who works in the simple view.
    Hidden,
    /// It can be pressed.
    Ready,
    /// A run goes on, which keeps the limits it started with: it says so and cannot be
    /// pressed.
    RunGoesOn,
}

/// What the status bar shows.
pub struct StatusFacts<'a> {
    /// The texts of the window.
    pub texts: &'a UiTexts,
    /// The tasks running.
    pub tasks: &'a [TaskLine],
    /// Messages of the window, the oldest first.
    pub notices: &'a [String],
    /// The message of the core behind a notice, in English, by the text of the notice. It
    /// stands folded away below it.
    pub notice_details: &'a BTreeMap<String, String>,
    /// What the window said last, for example why an action cannot run, as long as it concerns
    /// somebody.
    pub flash: Option<&'a str>,
    /// Whether the window said that after the first of the tasks began, or in the step that began
    /// it. What was said before gives way to a task in the quiet line.
    pub flash_is_news: bool,
    /// Whether a run goes on.
    pub run_goes_on: bool,
    /// The safety profile of the open project, translated, where it is to be seen.
    pub profile: Option<String>,
    /// The button beside the profile.
    pub change_approval: ChangeApproval,
    /// How many proposals of agents wait for the person, if there are any in a project they
    /// opened to agents. Only then the button for them is there.
    pub proposals: Option<usize>,
    /// How many changes of agents were broken off half way, if any were, also in a project
    /// that is not open to agents. Only then the button for them is there.
    pub broken_off: Option<usize>,
    /// The command line of the last action, where it is to be seen.
    pub command: Option<&'a CommandShown>,
    /// Whether that command computes files that lack what the window shows.
    pub command_lacks_changes: bool,
    /// Whether EasyLabs asks for updates at start (the person switched that on); the
    /// status bar then says so instead of plain "offline".
    pub asks_at_start: bool,
    /// The newer version of EasyLabs the last check found. Only then the button for it is there.
    pub newer: Option<&'a Version>,
}

/// Draws the status bar at the bottom of the window. Returns how high its rows of the running
/// tasks are, which come and go by themselves: nothing while a single task stands in the quiet
/// line.
pub fn status_bar(ui: &mut Ui, facts: &StatusFacts<'_>, intents: &mut Vec<Intent>) -> f32 {
    let texts = facts.texts;
    let theme = theme(ui);
    let metrics = *theme.metrics();
    let frame = Frame::new()
        .fill(theme.color(ColorRole::HeaderBg))
        .inner_margin(theme.margin_xy(metrics.gap_m, metrics.gap_xs));
    // When EasyLabs uses the network stays the same while a person works. It is told on demand:
    // to a screen reader with the bar, and to the pointer on the word that nothing goes on.
    let offline = texts.text(if facts.asks_at_start {
        "shell.offline_asks"
    } else {
        "shell.offline"
    });
    fit::bottom_strip(ui, "easylabs.status", frame, |ui| {
        a11y::named_scope(
            ui,
            Role::Region,
            &texts.text("shell.status_bar"),
            Some(&offline),
            |ui| {
                let line = QuietLine::of(ui, facts);
                let top = ui.cursor().top();
                if line.task.is_none() {
                    tasks(ui, facts, intents);
                }
                let of_tasks = ui.cursor().top() - top;
                notices(ui, facts, intents);
                status_line(ui, facts, &line, &offline, intents);
                if facts.command_lacks_changes {
                    let line = texts.text("shell.command_saved_only");
                    ui.add(Label::new(RichText::new(line).weak()).wrap());
                }
                of_tasks
            },
        )
        .inner
    })
}

fn tasks(ui: &mut Ui, facts: &StatusFacts<'_>, intents: &mut Vec<Intent>) {
    if facts.tasks.is_empty() {
        return;
    }
    let texts = facts.texts;
    a11y::named_scope(ui, Role::Group, &texts.text("shell.running"), None, |ui| {
        for task in facts.tasks {
            let label = task.says(texts);
            ui.push_id(("easylabs.task", task.id.0), |ui| {
                if progress_row(ui, &label, task.progress, task.offers_cancel()) {
                    intents.push(Intent::CancelTask(task.id));
                }
            });
        }
    });
    ui.separator();
}

/// The bar and the "Cancel" of `task` in the quiet line, behind the words that say what it does.
/// Those may give way to a message for a while: the bar says it to a pointer and to a screen
/// reader as well.
fn task_in_line(ui: &mut Ui, task: &TaskLine, texts: &UiTexts, intents: &mut Vec<Intent>) {
    let label = task.says(texts);
    a11y::named_scope(ui, Role::Group, &texts.text("shell.running"), None, |ui| {
        ui.push_id(("easylabs.task", task.id.0), |ui| {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
            progress_bar(ui, &label, task.progress, TASK_BAR).on_hover_text(label.as_str());
            if task.offers_cancel() && ui.button(texts.text("action.cancel")).clicked() {
                intents.push(Intent::CancelTask(task.id));
            }
        });
    });
}

fn notices(ui: &mut Ui, facts: &StatusFacts<'_>, intents: &mut Vec<Intent>) {
    for (index, notice) in facts.notices.iter().enumerate() {
        ui.push_id(("easylabs.notice", index), |ui| {
            ui.scope_builder(right_row(ui, button_height(ui)), |ui| {
                let dismiss = facts.texts.text("shell.dismiss");
                if ui.add(ActionButton::new(&dismiss).quiet()).clicked() {
                    intents.push(Intent::DismissNotice(index));
                }
                wrapping_row(ui, |ui| ui.add(Label::new(notice.as_str()).wrap()));
            });
            if let Some(details) = facts.notice_details.get(notice) {
                let title = facts.texts.text("error_part.details");
                page::fold(ui, "details", &title, false, |ui| {
                    ui.add(Label::new(RichText::new(details.as_str()).monospace()).wrap());
                });
            }
        });
    }
}

/// The least room the command line takes; with less left for it, it is not shown.
const COMMAND_ROOM: f32 = 160.0;

/// The room kept for what the window says, in lines of text. Before it has less, what stands
/// on the right gives way.
const SAID_LINES: f32 = 6.0;

/// The room kept for what the window says.
fn room_kept(ui: &Ui) -> f32 {
    SAID_LINES * ui.text_style_height(&TextStyle::Body)
}

/// The width of the bar that shows in the quiet line how far a task is: that of the run in the
/// header.
const TASK_BAR: f32 = 80.0;

/// What stands in the quiet line beside what is said. It is known before anything above the line
/// is drawn.
struct QuietLine<'a> {
    /// The name of the profile, where it is to be seen.
    profile: Option<String>,
    /// The buttons at its right end, from left to right.
    actions: Vec<Action>,
    /// The one task that runs, where there is room for its bar. A row for it would move
    /// everything above the status bar as it comes and once more as it goes.
    task: Option<&'a TaskLine>,
    /// The width the bar of that task and its "Cancel" take, with the space beside them.
    of_task: f32,
    /// The width that the buttons and the task leave for all else.
    beside: f32,
}

impl<'a> QuietLine<'a> {
    fn of(ui: &Ui, facts: &StatusFacts<'a>) -> Self {
        let texts = facts.texts;
        let space = ui.spacing().item_spacing.x;
        let profile = facts
            .profile
            .as_ref()
            .map(|profile| texts.format("shell.profile", &[("profile", profile.as_str())]));
        let actions = actions(facts, profile.as_deref());
        let of_actions: f32 = actions.iter().map(|action| action.width(ui) + space).sum();
        let free = ui.available_width() - of_actions;
        let task = match facts.tasks {
            [task] => Some((task, task.width(ui, texts) + space)),
            _ => None,
        };
        let task = task.filter(|(_, width)| free - width >= room_kept(ui));
        let of_task = task.map_or(0.0, |(_, width)| width);
        Self {
            profile,
            actions,
            task: task.map(|(task, _)| task),
            of_task,
            beside: free - of_task,
        }
    }
}

/// The quiet line: what the window says on the left, what there is to do on the right. Without
/// room for all of it the command line goes first, then the name of the profile, which the
/// button beside it tells as well. Only where the buttons would leave less than the room kept
/// for what is said they take rows of their own. That does not hang on what is said just now:
/// else every other message would make the bar higher or lower, and move all above it.
fn status_line(
    ui: &mut Ui,
    facts: &StatusFacts<'_>,
    line: &QuietLine<'_>,
    offline: &str,
    intents: &mut Vec<Intent>,
) {
    let height = button_height(ui);
    let space = ui.spacing().item_spacing.x;
    let actions = &line.actions;
    let said = Said::of(facts, line.task);
    let of_said = text_width(ui, said.text.as_str(), TextStyle::Body).ceil() + space;
    let kept = room_kept(ui);
    if line.beside < kept && !actions.is_empty() {
        said.show(ui, offline, intents);
        wrapping_row(ui, |ui| {
            for (index, action) in actions.iter().enumerate() {
                if index > 0 && ui.available_size_before_wrap().x < action.width(ui) {
                    page::next_row(ui);
                }
                action.show(ui, intents);
            }
        });
        return;
    }
    // What is left beside the buttons and what is said, for the rest.
    let least = of_said.min(kept);
    let mut room = line.beside - least;
    let profile = line.profile.as_ref().filter(|profile| {
        let width = text_width(ui, profile.as_str(), TextStyle::Body) + space;
        let fits = width <= room;
        if fits {
            room -= width;
        }
        fits
    });
    // The row is drawn as it is read, from left to right, so that Tab goes through its buttons
    // in that order. Each still ends where a row drawn from the right would end it.
    let row = Rect::from_min_size(
        ui.cursor().min,
        vec2(ui.available_size_before_wrap().x, height),
    );
    let command = facts.command.filter(|_| room >= COMMAND_ROOM + space);
    // What is said keeps its whole length as long as the command has enough.
    let of_command = command.map_or(0.0, |_| {
        (room - (of_said - least) - space).max(COMMAND_ROOM)
    });
    let mut end = row.right() - command.map_or(0.0, |_| of_command + space);
    // Where each button ends, the last one first.
    let mut ends = Vec::with_capacity(actions.len());
    for action in actions.iter().rev() {
        ends.push(end);
        end -= action.width(ui) + space;
    }
    let of_profile = profile.map_or(0.0, |profile| {
        text_width(ui, profile.as_str(), TextStyle::Body) + space
    });
    let until = |end: f32| Rect::from_min_max(row.min, pos2(end.max(row.left()), row.bottom()));
    let from_right = Layout::right_to_left(Align::Center);
    ui.scope_builder(UiBuilder::new().max_rect(row), |ui| {
        // As high as with a button in it: nothing above moves when one comes or goes.
        ui.set_min_height(height);
        let left = UiBuilder::new()
            .max_rect(until(end - of_profile))
            .layout(Layout::left_to_right(Align::Center));
        ui.scope_builder(left, |ui| {
            let Some(task) = line.task else {
                said.show(ui, offline, intents);
                return;
            };
            // The bar stands behind the words, and they are cut short before it is.
            let of_words = (ui.available_width() - line.of_task).clamp(0.0, of_said);
            let from_left = Layout::left_to_right(Align::Center);
            ui.allocate_ui_with_layout(vec2(of_words, height), from_left, |ui| {
                said.show(ui, offline, intents);
            });
            task_in_line(ui, task, facts.texts, intents);
        });
        if let Some(profile) = profile {
            let place = UiBuilder::new().max_rect(until(end)).layout(from_right);
            ui.scope_builder(place, |ui| {
                ui.add(Label::new(RichText::new(profile).weak()).selectable(false));
            });
        }
        for (action, end) in actions.iter().zip(ends.iter().rev()) {
            let place = UiBuilder::new().max_rect(until(*end)).layout(from_right);
            ui.scope_builder(place, |ui| action.show(ui, intents));
        }
        if let Some(command) = command {
            let start = pos2(row.right() - of_command, row.top());
            let place = UiBuilder::new()
                .max_rect(Rect::from_min_max(start, row.max))
                .layout(from_right);
            ui.scope_builder(place, |ui| {
                command_line(ui, facts.texts, command, intents);
            });
        }
    });
}

/// The one thing the window says about itself.
struct Said {
    text: String,
    kind: SaidKind,
}

/// What the window says about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaidKind {
    /// What it said last. It stays while the pointer rests on it.
    LastWord,
    /// What goes on.
    Work,
    /// That nothing goes on. It is quiet then, and the pointer finds there when EasyLabs uses the
    /// network.
    Rest,
}

impl Said {
    /// What the window said last; without it what goes on, and that it is ready otherwise. `task`
    /// is the one that stands in this line.
    fn of(facts: &StatusFacts<'_>, task: Option<&TaskLine>) -> Self {
        let texts = facts.texts;
        let flash = facts
            .flash
            .filter(|_| task.is_none() || facts.flash_is_news);
        let (text, kind) = if let Some(flash) = flash {
            (flash.to_owned(), SaidKind::LastWord)
        } else if let Some(task) = task {
            (task.says(texts), SaidKind::Work)
        } else if !facts.tasks.is_empty() {
            let running = texts.text("shell.running");
            (format!("{running}: {}", facts.tasks.len()), SaidKind::Work)
        } else if facts.run_goes_on {
            (texts.text("shell.training_runs"), SaidKind::Work)
        } else {
            (texts.text("shell.ready"), SaidKind::Rest)
        };
        Self { text, kind }
    }

    /// Shows it in one line, cut short with "…" where the room ends. The whole of it shows under
    /// the pointer then, and a screen reader always reads it.
    fn show(&self, ui: &mut Ui, offline: &str, intents: &mut Vec<Intent>) {
        let mut text = RichText::new(self.text.as_str());
        if self.kind == SaidKind::Rest {
            text = text.weak();
        }
        let shown = ui.add(Label::new(text).selectable(false).truncate());
        a11y::whole_text(ui.ctx(), shown.id, &self.text);
        match self.kind {
            SaidKind::LastWord if shown.hovered() => intents.push(Intent::MessageUnderPointer),
            SaidKind::Rest => {
                shown.on_hover_text(offline);
            }
            SaidKind::LastWord | SaidKind::Work => {}
        }
    }
}

/// What a button at the right end of the quiet line is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum For {
    /// Changing the approval of the project, beside its profile.
    Approval {
        /// Whether that is possible now.
        ready: bool,
    },
    /// Changes of agents that were broken off half way: it shows the window where they are
    /// undone.
    BrokenOff,
    /// Proposals of agents that wait.
    Proposals,
    /// A newer version of EasyLabs that was found: it leads to it.
    Update,
}

/// A button at the right end of the quiet line.
struct Action {
    kind: For,
    label: String,
    hint: String,
}

impl Action {
    /// The width it takes in one row.
    fn width(&self, ui: &Ui) -> f32 {
        let pictured = matches!(self.kind, For::Approval { .. } | For::Update);
        button_width(ui, &self.label, pictured)
    }

    fn show(&self, ui: &mut Ui, intents: &mut Vec<Intent>) {
        // Its name is never broken into two lines, unless a whole row has no room for it.
        if self.width(ui) <= ui.max_rect().width() {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
        }
        let (button, asks_for) = match self.kind {
            For::Approval { ready } => {
                let button = ActionButton::new(&self.label).icon(Icon::Shield).quiet();
                let button = ui.add_enabled(ready, button);
                a11y::name(ui.ctx(), button.id, &self.label, Some(&self.hint));
                let button = button.on_disabled_hover_text(self.hint.as_str());
                (button, Intent::ApproveProject)
            }
            For::BrokenOff | For::Proposals => (small_button(ui, &self.label), Intent::ShowAgents),
            // News: with a frame, unlike what is always there.
            For::Update => {
                let button = ActionButton::new(&self.label).icon(Icon::Update);
                (ui.add(button), Intent::CheckForUpdates)
            }
        };
        if button.on_hover_text(self.hint.as_str()).clicked() {
            intents.push(asks_for);
        }
    }
}

/// The buttons at the right end of the quiet line, from left to right. `profile` says which
/// profile the project has.
fn actions(facts: &StatusFacts<'_>, profile: Option<&str>) -> Vec<Action> {
    let texts = facts.texts;
    let mut actions = Vec::new();
    // A run keeps the limits it started with: while one goes on the button says so.
    let about = match facts.change_approval {
        ChangeApproval::Hidden => None,
        ChangeApproval::Ready => Some((true, "approve.change_hint")),
        ChangeApproval::RunGoesOn => Some((false, "approve.change_blocked")),
    };
    if let Some((ready, about)) = about {
        let about = texts.text(about);
        actions.push(Action {
            kind: For::Approval { ready },
            label: texts.text("approve.change_button"),
            hint: match profile {
                Some(profile) => format!("{profile}. {about}"),
                None => about,
            },
        });
    }
    for (kind, key, hint, count) in [
        (
            For::BrokenOff,
            "agents_broken_off",
            "agents.broken_off_hint",
            facts.broken_off,
        ),
        (
            For::Proposals,
            "agents_status",
            "agents.status_hint",
            facts.proposals,
        ),
    ] {
        if let Some(count) = count {
            let count = u64::try_from(count).unwrap_or(u64::MAX);
            actions.push(Action {
                kind,
                label: texts.shell().plural(key, count, &[]),
                hint: texts.text(hint),
            });
        }
    }
    if let Some(newer) = facts.newer {
        let version = newer.to_string();
        actions.push(Action {
            kind: For::Update,
            label: texts.format("update.to", &[("version", version.as_str())]),
            hint: texts.text("update.to_hint"),
        });
    }
    actions
}

fn command_line(ui: &mut Ui, texts: &UiTexts, command: &CommandShown, intents: &mut Vec<Intent>) {
    let title = texts.text("shell.command_line");
    match command {
        CommandShown::Line(line) => {
            // The line is written for the shell of this system; it says so, so that it is
            // not pasted into another (Windows `cmd.exe` reads quotes differently).
            let shell = texts.text(match easylabs_workbench::Shell::native() {
                easylabs_workbench::Shell::PowerShell => "shell.shell_powershell",
                easylabs_workbench::Shell::Posix => "shell.shell_posix",
            });
            let written_for = texts.format("shell.command_for", &[("shell", shell.as_str())]);
            let description = format!("{line} {written_for}");
            a11y::named_scope(ui, Role::Group, &title, Some(&description), |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let copy = ui
                        .button(texts.text("shell.copy"))
                        .on_hover_text(written_for.as_str());
                    if copy.clicked() {
                        intents.push(Intent::CopyCommand);
                    }
                    ui.add(Label::new(RichText::new(line.as_str()).monospace()).truncate());
                });
            });
        }
        CommandShown::Note(note) => {
            // Cut with "…" where the room ends; the whole note shows on hover, under the
            // name of the place it stands for.
            let response = ui.add(
                Label::new(RichText::new(note.as_str()).weak())
                    .truncate()
                    .show_tooltip_when_elided(false),
            );
            a11y::name(ui.ctx(), response.id, note, Some(&title));
            response.on_hover_text(format!("{title}: {note}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ChangeApproval, Said, SaidKind, StatusFacts, TaskLine};
    use crate::UiTexts;
    use easylabs_i18n::Language;
    use easylabs_workbench::TaskId;
    use std::collections::BTreeMap;

    /// What was said before the task in the line began concerns nobody any more. What is said
    /// while it runs is read first.
    #[test]
    fn a_message_from_before_a_task_gives_way_to_it() {
        let texts = UiTexts::new(Language::En).unwrap();
        let details = BTreeMap::new();
        let tasks = [TaskLine {
            id: TaskId(7),
            label: "Downloading stories…".to_owned(),
            progress: Some(0.4),
            cancellable: true,
            cancelling: false,
        }];
        let said = |flash_is_news: bool| {
            let facts = StatusFacts {
                texts: &texts,
                tasks: &tasks,
                notices: &[],
                notice_details: &details,
                flash: Some("Saved."),
                flash_is_news,
                run_goes_on: false,
                profile: None,
                change_approval: ChangeApproval::Hidden,
                proposals: None,
                broken_off: None,
                command: None,
                command_lacks_changes: false,
                asks_at_start: false,
                newer: None,
            };
            let said = Said::of(&facts, tasks.first());
            (said.text, said.kind)
        };
        let of_the_task = ("Downloading stories…".to_owned(), SaidKind::Work);
        assert_eq!(said(false), of_the_task);
        assert_eq!(said(true), ("Saved.".to_owned(), SaidKind::LastWord));
    }
}
