//! The pane of the runs of the project: the running one first, then every run the core
//! knows, each with its state and what can be done with it.

use super::chart::side_card;
use super::recipe::note;
use super::source::{RunEntry, RunPhase};
use super::state::{Load, StopKind, TrainState};
use super::text;
use crate::shell::button_height;
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::display::one_line;
use easylabs_egui_kit::{
    ActionButton, CardContent, Icon, Severity, Sign, ViewState, a11y, page, sign, state_view, theme,
};
use easylabs_workbench::{Arrangement, CoreFailure, LeftThere, RunId, RunPlace};
use egui::{Rect, RichText, ScrollArea, TextStyle, TextWrapMode, Ui, UiBuilder, WidgetText, vec2};

/// What the person did in the pane this frame.
enum Act {
    Select(RunId),
    Resume(RunId),
    Reconnect(RunId),
    Pause,
    Reload,
}

/// Draws the pane of the runs.
pub(super) fn jobs_ui(ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
    let mut acts = Vec::new();
    // The pane is low: with parts above the list it scrolls as a whole, so that the list
    // never loses its room to them.
    let room = ui.available_height();
    ScrollArea::vertical()
        .id_salt("train.runs.pane")
        .auto_shrink([false, false])
        .show(ui, |ui| body(ui, room, state, ctx, &mut acts));
    for act in acts {
        match act {
            Act::Select(run) => state.choose_run(run, ctx),
            Act::Resume(run) => state.ask_resume(run, ctx),
            Act::Reconnect(run) => state.ask_reconnect(run, ctx),
            Act::Pause => state.stop(StopKind::Pause, ctx),
            Act::Reload => state.read_runs(ctx),
        }
    }
}

/// The rows: the running run first if the list does not know it yet, then the list with
/// the running run marked as running.
fn rows(state: &TrainState, list: &[RunEntry]) -> Vec<RunEntry> {
    let running = state.job.as_ref().map(|job| &job.run);
    let mut rows = Vec::with_capacity(list.len() + 1);
    if let Some(job) = &state.job
        && !list.iter().any(|entry| entry.run == job.run)
    {
        rows.push(RunEntry {
            run: job.run.clone(),
            phase: RunPhase::Running,
            last_step: Some(job.live.last_step()),
            last_loss: job.live.last_loss(),
            has_checkpoint: job.live.checkpoint().is_some(),
            problem: None,
            resumable: false,
            place: job.away.as_ref().map(|away| RunPlace {
                machine: Some(away.machine.clone()),
                left: LeftThere::Run,
            }),
        });
    }
    for entry in list.iter().rev() {
        let mut entry = entry.clone();
        if Some(&entry.run) == running {
            entry.phase = RunPhase::Running;
            entry.resumable = false;
            if let Some(job) = &state.job {
                entry.last_step = Some(job.live.last_step());
                entry.last_loss = job.live.last_loss();
            }
        }
        rows.push(entry);
    }
    rows
}

/// What of the run of `entry` may be on another machine without this window.
fn left_there(entry: &RunEntry) -> LeftThere {
    match &entry.place {
        Some(place) if entry.phase != RunPhase::Running => place.left,
        _ => LeftThere::Nothing,
    }
}

/// One line about a run, called `name`.
fn line(entry: &RunEntry, name: &str, texts: &UiTexts) -> String {
    let left = left_there(entry);
    let phase = if left == LeftThere::Run {
        "train_place.phase_there"
    } else {
        entry.phase.key()
    };
    let mut parts = vec![text::visible_line(name), texts.text(phase)];
    if left == LeftThere::Files {
        parts.push(texts.text("train_place.phase_files"));
    }
    if let Some(place) = &entry.place {
        let machine = text::machine(place, texts);
        parts.push(texts.format("train_place.on", &[("machine", &machine)]));
    }
    if let Some(step) = entry.last_step {
        parts.push(texts.format("train.runs.step", &[("step", &text::count(texts, step))]));
    }
    if let Some(loss) = entry.last_loss {
        parts.push(texts.format("train.runs.loss", &[("loss", &text::value(texts, loss))]));
    }
    // Said only of a run that has nothing to go on from or to try out, and is over.
    let is_over = entry.phase != RunPhase::Running && left == LeftThere::Nothing;
    if is_over && !entry.has_checkpoint {
        parts.push(texts.text("train.runs.nothing_saved"));
    }
    parts.join(" · ")
}

/// The buttons of the pane, what the parts of the area show for the runs, and the list, in a
/// pane `room` high. The header of the pane says already that these are the runs.
///
/// The list reads itself again after every run, and finds what another program did when the person
/// comes to it ([`super::watch`]). A button for that is there for experts, who may watch a run of
/// the command line beside the window, and where the reading was stopped.
fn body(
    ui: &mut Ui,
    room: f32,
    state: &mut TrainState,
    ctx: &mut AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let top = ui.cursor().top();
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    let may_reload = expert || matches!(state.runs, Load::Stopped);
    page::button_row(ui, |ui| {
        if may_reload && ui.button(texts.text("train.runs.reload")).clicked() {
            acts.push(Act::Reload);
        }
        state.with_parts(|parts, state| parts.export.button(ui, state, ctx));
        state.free_space_button(ui, ctx);
        state.removal_button(ui, ctx);
    });
    state.with_parts(|parts, state| {
        for part in parts.all_mut() {
            part.runs_ui(ui, state, ctx);
        }
    });
    let used = ui.cursor().top() - top;
    list_ui(ui, room - used, state, ctx, acts);
}

/// The least number of rows the list shows at once, however much stands above it.
const LEAST_ROWS: f32 = 3.0;

/// What stands on one line of the list. Every line is as high as the others.
enum Line<'a> {
    /// A run, with what can be done with it.
    Run(&'a RunEntry),
    /// Why the run on the line above is damaged.
    Problem(&'a CoreFailure),
}

/// The lines of the list: one for each run, and one more below a run that is damaged.
fn lines(rows: &[RunEntry]) -> Vec<Line<'_>> {
    rows.iter()
        .flat_map(|entry| {
            let problem = entry.problem.as_ref().map(Line::Problem);
            std::iter::once(Line::Run(entry)).chain(problem)
        })
        .collect()
}

/// The runs in the state their list is in, in what is left of the pane, `room` high.
fn list_ui(ui: &mut Ui, room: f32, state: &TrainState, ctx: &AreaContext<'_>, acts: &mut Vec<Act>) {
    let texts = ctx.texts;
    let list = match (state.listed(), &state.runs) {
        (Some(list), _) => list,
        (None, Load::Loading(_) | Load::NotAsked | Load::Ready(_)) => {
            state_view(
                ui,
                ViewState::Loading {
                    label: &texts.text("train.runs.loading"),
                    progress: None,
                    cancel: false,
                },
            );
            return;
        }
        (None, Load::Failed(failure)) => {
            let content = CardContent {
                severity: Severity::Error,
                title: texts.text("train.runs.failed"),
                what: texts.format(
                    "train.problem.general",
                    &[("code", &text::visible_line(&failure.code))],
                ),
                why: String::new(),
                fix: texts.text("train.problem.general_fix"),
                code: text::visible_line(&failure.code),
                technical: text::visible_line(&failure.message),
                actions: vec![texts.text("train.fix.reload")],
            };
            if side_card(ui, &content) == Some(0) {
                acts.push(Act::Reload);
            }
            return;
        }
        (None, Load::Stopped) => &[],
    };
    let rows = rows(state, list);
    // A list that was not read to its end does not say that there is no run.
    let stopped = matches!(state.runs, Load::Stopped);
    if rows.is_empty() && stopped {
        state_view(
            ui,
            ViewState::Empty {
                title: &texts.text("train.runs.stopped_title"),
                hint: &texts.text("train.runs.stopped_hint"),
                action: None,
            },
        );
    } else if rows.is_empty() {
        // That there is no run yet the pane of the run says already, with what to do.
        note(ui, &texts.text("train.runs.empty_hint"));
    } else {
        let chosen = state.chosen_run();
        let lines = lines(&rows);
        // Only the lines in view are drawn, each at the place the height of a line gives it.
        // With another height than they have, all of them would jump while the list scrolls.
        let height = button_height(ui);
        let step = height + ui.spacing().item_spacing.y;
        ScrollArea::vertical()
            .id_salt("train.runs")
            .auto_shrink([false, true])
            .max_height((room - step).max(step * LEAST_ROWS))
            .show_rows(ui, height, lines.len(), |ui, range| {
                for line in &lines[range] {
                    let size = vec2(ui.available_width(), height);
                    let place = Rect::from_min_size(ui.cursor().min, size);
                    ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                        ui.expand_to_include_rect(place);
                        match line {
                            Line::Run(entry) => {
                                let name = state.names.name(entry.run.as_str(), texts);
                                let selected = chosen == Some(&entry.run);
                                row(ui, entry, &name, selected, state, ctx, acts);
                            }
                            Line::Problem(problem) => problem_line(ui, problem, texts),
                        }
                    });
                }
            });
        if stopped {
            note(ui, &texts.text("train.runs.stopped_hint"));
        }
    }
    if let Some(source) = &state.source
        && !source.abilities().all_phases
    {
        note(ui, &texts.text("train.runs.phases_note"));
    }
}

/// What can be done with a run on its line.
struct Offer {
    /// What the button says, for which the line of the run is the rest of the sentence.
    word: String,
    icon: Option<Icon>,
    /// What the button is called where the line is not in sight: with the run in it.
    name: String,
    enabled: bool,
    act: Act,
}

/// What can be done now with the run of `entry`, which is called `name`.
fn offer(entry: &RunEntry, name: &str, state: &TrainState, ctx: &AreaContext<'_>) -> Option<Offer> {
    let texts = ctx.texts;
    let name = text::visible_line(name);
    let named = |key: &str| texts.format(key, &[("run", &name)]);
    // Another program may compute a run of the project, too. Only the one of this window is paused
    // from here.
    let own = state.job.as_ref().filter(|job| job.run == entry.run);
    if let Some(job) = own {
        Some(Offer {
            word: texts.text("train.run.pause"),
            icon: Some(Icon::Pause),
            name: named("train.runs.pause"),
            enabled: job.stop.is_none(),
            act: Act::Pause,
        })
    } else if left_there(entry) != LeftThere::Nothing
        && state.reconnect_blocked(&entry.run, ctx).is_none()
    {
        Some(Offer {
            word: texts.text("train_place.connect"),
            icon: None,
            name: named("train_place.connect_named"),
            enabled: true,
            act: Act::Reconnect(entry.run.clone()),
        })
    } else if entry.resumable && state.resume_blocked(&entry.run, ctx).is_none() {
        Some(Offer {
            word: texts.text("train.run.resume"),
            icon: Some(Icon::Play),
            name: named("train.runs.resume"),
            enabled: true,
            act: Act::Resume(entry.run.clone()),
        })
    } else {
        None
    }
}

/// One run on one line: a button that shows the run, which is called `name`, cut with "…" where
/// the room ends and whole on hover, and after it what can be done with the run.
fn row(
    ui: &mut Ui,
    entry: &RunEntry,
    name: &str,
    selected: bool,
    state: &TrainState,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let metrics = *theme(ui).metrics();
    let offer = offer(entry, name, state, ctx);
    // The room the action takes: as wide as it was last time it was drawn, so that the
    // button that shows the run leaves exactly that room; a first guess from its text.
    let width_id = ui
        .scope_id()
        .with(("train.runs.action_width", entry.run.as_str()));
    let action_width = offer.as_ref().map_or(0.0, |offer| {
        ui.data(|data| data.get_temp::<f32>(width_id))
            .unwrap_or_else(|| {
                let word = WidgetText::from(offer.word.as_str());
                let word = word.into_galley(
                    ui,
                    Some(TextWrapMode::Extend),
                    f32::INFINITY,
                    TextStyle::Button,
                );
                let spacing = ui.spacing();
                let icon = offer.icon.map_or(0.0, |_| {
                    ui.text_style_height(&TextStyle::Body) + spacing.icon_spacing
                });
                word.size().x + icon + spacing.button_padding.x * 2.0
            })
            + metrics.gap_s
    });
    let line = line(entry, name, texts);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = metrics.gap_s;
        let width = (ui.available_width() - action_width).max(metrics.min_interactive);
        // The button gets a room of exactly its width, so that its text is cut there.
        let size = vec2(width, metrics.min_interactive);
        let shown = ui
            .allocate_ui(size, |ui| {
                ui.add(
                    // The growing atom after the text keeps the text at the start.
                    egui::Button::selectable(selected, (line.as_str(), egui::Atom::grow()))
                        .min_size(size)
                        .truncate(),
                )
            })
            .inner;
        // Its files have another name where the window calls it by its moment.
        let file = text::visible_line(entry.run.as_str());
        let file = (name != file).then_some(file);
        let tip = match &file {
            Some(file) => format!("{line}\n{file}"),
            None => line.clone(),
        };
        let shown = shown.on_hover_text(tip);
        a11y::name(ui.ctx(), shown.id, &line, file.as_deref());
        if shown.clicked() {
            acts.push(Act::Select(entry.run.clone()));
        }
        if let Some(offer) = offer {
            let button = ActionButton::new(&offer.word);
            let button = match offer.icon {
                Some(icon) => button.icon(icon),
                None => button,
            };
            let button = ui.add_enabled(offer.enabled, button);
            ui.data_mut(|data| data.insert_temp(width_id, button.rect.width()));
            // The tip is the whole name: nothing is left to describe.
            let button = button.on_hover_text(&offer.name);
            a11y::name(ui.ctx(), button.id, &offer.name, None);
            if button.clicked() {
                acts.push(offer.act);
            }
        }
    });
}

/// Why the run on the line above is damaged, on one line as well: cut with "…" where the room
/// ends and whole on hover.
fn problem_line(ui: &mut Ui, problem: &CoreFailure, texts: &UiTexts) {
    let line = texts.format(
        "train.runs.damaged",
        &[("code", &text::visible_line(&problem.code))],
    );
    let color = theme(ui).color(Sign::Problem.role());
    ui.horizontal(|ui| {
        sign(ui, Sign::Problem);
        page::elided(ui, RichText::new(one_line(&line)).color(color));
    });
}
