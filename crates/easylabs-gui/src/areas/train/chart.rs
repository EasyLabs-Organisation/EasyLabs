//! The pane of the run: where it is, how long it takes, what came of it or how it ended, and its
//! loss curve with a sentence for people who cannot see the curve. What can be done with the run
//! stands right above the curve, and what explains the curve below it. The curve stays where it
//! is when the run ends: what a finished run came to takes the place of its progress.

use super::curve::Column;
use super::first_answer::LINES_KEPT;
use super::known::Offered;
use super::limits::with_way;
use super::live::{End, Eta, LiveRun, Trend};
use super::offer::{Help, Offer, offer_ui};
use super::parts::TrainParts;
use super::recipe::{heading, note};
use super::source::RunPhase;
use super::state::{Away, Fix, JobOutcome, Load, Problem, Shown, ShownView, StopKind, TrainState};
use super::text;
use super::words::{self, words_ui};
use crate::areas::loss_axis;
use crate::texts::{OTHER_BLOCKS, OTHER_DEVICE, OTHER_ENGINE};
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::chart::{AxisTitles, chart_frame, chart_size, round_ticks, view_start};
use easylabs_egui_kit::page;
use easylabs_egui_kit::theme::proportions::CHART_TICKS;
use easylabs_egui_kit::{
    ActionButton, CardContent, Icon, Severity, Sign, ViewState, a11y, message_card,
    message_card_with, progress_row, state_view, status_line, theme,
};
use easylabs_theme::Role;
use easylabs_workbench::{ActionId, Arrangement, CoreFailure, RunId, learning_rate};
use egui::accesskit::Role as A11yRole;
use egui::{
    Align2, FontId, Label, Painter, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, TextStyle, Ui,
    vec2,
};
use std::f64::consts::LN_2;

/// How large the sign of a problem is at the top of a step whose loss is no number.
const SIGN_SIZE: f32 = 6.0;

/// The share of its first loss that a run has to come down to for it to be said that its model
/// has learned.
const LEARNED_SHARE: f64 = 0.9;

/// What the person did in the pane this frame, and what became of the offer.
enum Act {
    Pause,
    Resume(RunId),
    Reconnect(RunId),
    LetGo,
    GiveUp(RunId),
    TryOut(RunId),
    Evaluate(RunId),
    Fix(Fix),
    Offer(Help),
    /// The button of the offer is scrolled out of view.
    OfferOutOfView,
    LookUp(&'static str),
    Dismiss,
    LogAxis(bool),
}

/// What comes next in the area. Its button stands out, and no other one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NextStep {
    /// To settle what becomes of the recipe, which could not be saved: the card about it says how.
    Recipe,
    /// A new run of the recipe.
    Start,
    /// What this card offers first.
    Fix(CardOf),
    /// To connect to the run on screen, which is on another machine.
    Reconnect,
    /// To go on with the run on screen, which stopped on its way.
    Resume,
    /// To try the model of the run on screen, which did all its steps.
    TryOut,
}

/// What a card in the pane of the run is about. There can be several at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CardOf {
    /// A start, a continue or a stop that failed.
    Problem,
    /// How the run on screen ended.
    End,
    /// The losses of the run that are no numbers.
    Loss,
}

/// What comes next: what can be done with the run on screen. Once the recipe or its graph is
/// changed, it is a run of them.
pub(super) fn next_step(state: &TrainState, ctx: &AreaContext<'_>) -> NextStep {
    if state.recipe_undecided().is_some() {
        return NextStep::Recipe;
    }
    if state.computes() || state.can_save_recipe(ctx) || state.saves_first(ctx) {
        return NextStep::Start;
    }
    let problem = state.problem.as_ref();
    if problem.is_some_and(|problem| !problem.fixes.is_empty()) {
        return NextStep::Fix(CardOf::Problem);
    }
    let Some(Shown {
        run,
        view: ShownView::Ready(live),
    }) = &state.shown
    else {
        return NextStep::Start;
    };
    let ended = state.ended.as_ref().filter(|(ended, _)| ended == run);
    // Their cards always offer something.
    if let Some((_, JobOutcome::GoesOn(_) | JobOutcome::Lost)) = ended {
        return NextStep::Fix(CardOf::End);
    }
    let failure = failure_code(run, live, state);
    let fixes = run_fixes(live, run, failure.unwrap_or_default(), state, ctx);
    if failure.is_some() && !fixes.is_empty() {
        return NextStep::Fix(CardOf::End);
    }
    // A loss that is no number has a card without a failure too.
    let mut each = fixes.iter();
    if each.any(|fix| matches!(fix, Fix::LowerLearningRate { .. })) {
        return NextStep::Fix(CardOf::Loss);
    }
    if state.shows_result() {
        return NextStep::TryOut;
    }
    if state.is_elsewhere(run) && state.reconnect_blocked(run, ctx).is_none() {
        return NextStep::Reconnect;
    }
    let goes_on = failure.is_none()
        && phase_of(state, run, live).can_resume()
        && !state.is_elsewhere(run)
        && state.resume_blocked(run, ctx).is_none();
    if goes_on {
        NextStep::Resume
    } else {
        NextStep::Start
    }
}

/// The code of the error `run` ended with, if its card says so and offers the ways out of it.
fn failure_code<'a>(run: &RunId, live: &'a LiveRun, state: &'a TrainState) -> Option<&'a str> {
    let ended = state.ended.as_ref().filter(|(ended, _)| ended == run);
    match (ended.map(|(_, outcome)| outcome), live.end()) {
        (Some(JobOutcome::GoesOn(_) | JobOutcome::Lost), _) => None,
        (Some(JobOutcome::Failed(failure)), _) => Some(failure.code.as_str()),
        (_, Some(End::Failed { code, .. })) => Some(code.as_str()),
        _ => None,
    }
}

/// Draws the pane of the run.
pub(super) fn run_ui(ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
    let mut acts = Vec::new();
    state.keys.follow(ctx.shortcuts);
    // Asked for here: while the parts draw they are not in the state.
    let offer = state.offer(ctx);
    state.known.offers = offer.as_ref().map_or(Offered::Nothing, |offer| offer.has);
    ScrollArea::vertical()
        .id_salt("train.run")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            view_start(ui);
            state.with_parts(|parts, state| {
                body(ui, state, parts, offer.as_ref(), ctx, &mut acts);
            });
        });
    for act in acts {
        match act {
            Act::Pause => state.stop(StopKind::Pause, ctx),
            Act::Resume(run) => state.ask_resume(run, ctx),
            Act::Reconnect(run) => state.ask_reconnect(run, ctx),
            Act::LetGo => state.stop(StopKind::LetGo, ctx),
            Act::GiveUp(run) => state.ask_give_up(run, ctx),
            Act::TryOut(run) => {
                // Not left to the next look at the window: where it is open already, it takes the
                // run while it is drawn in this very frame.
                state.parts.first_answer.give_way();
                ctx.state.try_out_run = Some(run);
                ctx.request(ShellRequest::Run(ActionId::OpenTryOut));
            }
            Act::Evaluate(run) => ctx.request(ShellRequest::EvaluateRun(run)),
            Act::Fix(fix) => state.apply_fix(&fix, ctx),
            Act::Offer(help) => state.take_offer(help, ctx),
            // Then the pane of the recipe says it too: somewhere there is a button to see.
            Act::OfferOutOfView => state.known.offers = Offered::Nothing,
            Act::LookUp(term) => ctx.request(ShellRequest::ShowTerm(term.to_owned())),
            Act::Dismiss => state.problem = None,
            Act::LogAxis(on) => state.log_axis = on,
        }
    }
}

fn body(
    ui: &mut Ui,
    state: &TrainState,
    parts: &mut TrainParts,
    offer: Option<&Offer>,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let gap = theme(ui).metrics().gap_m;
    if let Some(problem) = &state.problem {
        problem_card(ui, problem, state, ctx, acts);
        ui.add_space(gap);
    }
    if state.starting.is_some() {
        state_view(
            ui,
            ViewState::Working {
                label: &texts.text("train.run.starting"),
                progress: None,
                cancel: false,
            },
        );
        return;
    }
    let now = ctx.services.clock.now_ms();
    if let Some(job) = &state.job {
        let stopping = job.stop.is_some();
        run_title(ui, &job.run, RunPhase::Running, state, texts);
        parts.run_ui(ui, state, ctx);
        let left = eta_text(job.live.eta(now, &state.timing), texts);
        standing(ui, |ui| progress(ui, &job.live, Some(&left), texts));
        // While another machine gets its files or is out of reach, silence means nothing.
        let may_speak = job.away.as_ref().is_none_or(Away::is_computing);
        let quiet = job.live.silent_for(now, &state.timing);
        if let Some(quiet) = quiet.filter(|_| may_speak) {
            let content = CardContent {
                severity: Severity::Warning,
                title: texts.text("train.silent.title"),
                what: texts.format(
                    "train.silent.what",
                    &[("time", &text::duration(texts, quiet))],
                ),
                why: texts.text("train.silent.why"),
                fix: texts.text("train.silent.fix"),
                code: String::new(),
                technical: String::new(),
                actions: vec![texts.text("train.run.pause")],
            };
            if side_card(ui, &content) == Some(0) {
                acts.push(Act::Pause);
            }
        }
        page::button_row(ui, |ui| {
            let pause = texts.text("train.run.pause");
            let button = ActionButton::new(&pause).icon(Icon::Pause);
            let hint = texts.text("train.run.pause_note");
            if explained_button(ui, !stopping, button, &pause, &hint) {
                acts.push(Act::Pause);
            }
            if job.away.is_some() {
                let let_go = texts.text("train_place.let_go");
                let button = ActionButton::new(&let_go);
                let hint = texts.text("train_place.let_go_note");
                if explained_button(ui, !stopping, button, &let_go, &hint) {
                    acts.push(Act::LetGo);
                }
            }
            // Before the first checkpoint there is nothing to try out yet.
            if job.live.checkpoint().is_some() {
                try_out_button(ui, &job.live, &job.run, false, texts, acts);
            }
        });
        curve_part(ui, &job.live, &job.run, true, state, ctx, acts);
        if job.stop == Some(StopKind::LetGo) {
            note(ui, &texts.text("train_place.letting_go"));
        } else if stopping {
            note(ui, &texts.text("train.run.stopping"));
        }
        run_facts(ui, &job.live, &job.run, RunPhase::Running, state, ctx);
        parts.curve_ui(ui, state, ctx);
        ui.add_space(gap);
        about_curve(ui, &job.live, state, ctx, acts);
        return;
    }
    let Some(shown) = &state.shown else {
        if let Some(offer) = offer {
            let title = texts.text("train.run.empty_title");
            let (help, in_view) = offer_ui(ui, &title, offer);
            acts.extend(help.map(Act::Offer));
            if !in_view {
                acts.push(Act::OfferOutOfView);
            }
            return;
        }
        // Runs that are there and none of them chosen is not the same as no run at all, and a
        // list that was not read to its end does not say that there is none.
        let some = matches!(state.runs, Load::Stopped | Load::Failed(_))
            || state.listed().is_some_and(|runs| !runs.is_empty());
        if !some && state.listed().is_none() {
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
        let (title, hint) = if some {
            ("train.run.none_chosen_title", "train.run.none_chosen_hint")
        } else {
            ("train.run.empty_title", "train.run.empty_hint")
        };
        state_view(
            ui,
            ViewState::Empty {
                title: &texts.text(title),
                hint: &texts.text(hint),
                action: None,
            },
        );
        return;
    };
    match &shown.view {
        ShownView::Loading(_) => {
            state_view(
                ui,
                ViewState::Loading {
                    label: &texts.text("train.run.loading"),
                    progress: None,
                    cancel: false,
                },
            );
        }
        ShownView::Failed(failure) => {
            let content = failure_card(
                texts,
                Severity::Error,
                texts.text("train.problem.log_failed"),
                failure,
                Vec::new(),
            );
            message_card(ui, &content);
            // A run that never began has no log, and can be on a machine that is gone.
            give_up_button(ui, state, &shown.run, ctx, acts);
        }
        ShownView::Ready(live) => {
            let phase = phase_of(state, &shown.run, live);
            let elsewhere = state.is_elsewhere(&shown.run);
            run_title(ui, &shown.run, phase, state, texts);
            parts.run_ui(ui, state, ctx);
            standing(ui, |ui| match result(live, &shown.run, state, ctx) {
                Some((sign, line, advice)) => {
                    status_line(ui, sign, &line);
                    if let Some(advice) = advice {
                        page::hint(ui, &advice);
                    }
                }
                None => progress(ui, live, None, texts),
            });
            let outcome = state
                .ended
                .as_ref()
                .filter(|(run, _)| *run == shown.run)
                .map(|(_, outcome)| outcome);
            if let Some(outcome) = outcome {
                outcome_card(ui, outcome, live, &shown.run, state, ctx, acts);
            } else if let Some(End::Failed { .. }) = live.end() {
                run_failure_card(ui, live, &shown.run, state, ctx, acts);
            }
            // The card of a run that was let go of has the button already.
            let connects = elsewhere && !matches!(outcome, Some(JobOutcome::GoesOn(_)));
            let next = next_step(state, ctx);
            // Each button is added to the row itself: inside a `Ui` of its own it would be offered
            // only the rest of the line and break its text there instead of going to the next.
            page::button_row(ui, |ui| {
                if connects {
                    let open = state.reconnect_blocked(&shown.run, ctx).is_none();
                    let connect = ActionButton::new(&texts.text("train_place.connect"));
                    let connect = if next == NextStep::Reconnect {
                        connect.primary()
                    } else {
                        connect
                    };
                    if ui.add_enabled(open, connect).clicked() {
                        acts.push(Act::Reconnect(shown.run.clone()));
                    }
                }
                give_up_button(ui, state, &shown.run, ctx, acts);
                if phase.can_resume() && !elsewhere {
                    let open = state.resume_blocked(&shown.run, ctx).is_none();
                    let resume =
                        ActionButton::new(&texts.text("train.run.resume")).icon(Icon::Play);
                    let resume = if next == NextStep::Resume {
                        resume.primary()
                    } else {
                        resume
                    };
                    if ui.add_enabled(open, resume).clicked() {
                        acts.push(Act::Resume(shown.run.clone()));
                    }
                }
                let main = next == NextStep::TryOut;
                try_out_button(ui, live, &shown.run, main, texts, acts);
                // What a run learned shows only on data it has not seen.
                let ready = live.checkpoint().is_some()
                    && !matches!(phase, RunPhase::Running | RunPhase::Damaged);
                let evaluate = ActionButton::new(&texts.text("train.run.evaluate"));
                if ui.add_enabled(ready, evaluate).clicked() {
                    acts.push(Act::Evaluate(shown.run.clone()));
                }
            });
            curve_part(ui, live, &shown.run, false, state, ctx, acts);
            parts.first_answer.ui(ui, &shown.run, texts);
            if phase.can_resume() {
                let line = match (state.resume_blocked(&shown.run, ctx), live.checkpoint()) {
                    (Some(reason), _) => texts.text(reason),
                    (None, Some(step)) => texts.format(
                        "train.run.resume_from",
                        &[("step", &text::count(texts, step))],
                    ),
                    (None, None) => texts.text("train.run.resume_from_start"),
                };
                note(ui, &line);
            }
            run_facts(ui, live, &shown.run, phase, state, ctx);
            parts.curve_ui(ui, state, ctx);
            ui.add_space(gap);
            about_curve(ui, live, state, ctx, acts);
        }
    }
}

/// The phase of a run not running here, as far as the list and its log say. What the list said
/// before it is read again does not count: the run may have ended since.
pub(super) fn phase_of(state: &TrainState, run: &RunId, live: &LiveRun) -> RunPhase {
    if let Some(entry) = state
        .runs
        .ready()
        .and_then(|runs| runs.iter().find(|entry| entry.run == *run))
    {
        return entry.phase;
    }
    match live.end() {
        Some(End::Finished { .. }) => RunPhase::Finished,
        Some(End::Failed { .. }) => RunPhase::Failed,
        Some(End::Cancelled) => RunPhase::Cancelled,
        None => RunPhase::Interrupted,
    }
}

/// Draws what `add` says of how the run stands, in a place at least as high as its progress. What
/// comes below, the curve above all, then stays where it is when the run ends.
fn standing(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let bar = theme(ui).metrics().min_interactive;
    let line = ui.text_style_height(&TextStyle::Body);
    let height = line + ui.spacing().item_spacing.y + bar;
    ui.scope(|ui| {
        ui.set_min_height(height);
        add(ui);
    });
}

/// What the losses of a finished run say, `first` at its first step and `last` at its last: the
/// sign and the key of the sentence, or nothing where they cannot be compared. A run that builds
/// on what was learned before it (`builds_on`) begins with a low loss, so it is not judged by how
/// far the loss fell.
fn result_key(first: f64, last: f64, builds_on: bool) -> Option<(Sign, &'static str)> {
    if !(first.is_finite() && last.is_finite() && first > 0.0) {
        return None;
    }
    Some(if builds_on {
        (Sign::Done, "train.result.changed")
    } else if last <= LEARNED_SHARE * first {
        (Sign::Done, "train.result.fell")
    } else if last < first {
        (Sign::Attention, "train.result.barely")
    } else {
        (Sign::Attention, "train.result.rose")
    })
}

/// The key of the sentence experts read in place of the one with `key`: what was measured and on
/// what, without what it may mean.
fn measured_key(key: &'static str) -> &'static str {
    match key {
        "train.result.fell" => "train.result.fell_measured",
        "train.result.barely" => "train.result.barely_measured",
        other => other,
    }
}

/// What came of `run` in one sentence, and what may help next as far as the end of its curve says
/// so. Only for a run that finished: one that stopped on its way shows how far it came. Nothing
/// for a run on pairs either, whose loss begins at the same value whatever the model can do.
fn result(
    live: &LiveRun,
    run: &RunId,
    state: &TrainState,
    ctx: &AreaContext<'_>,
) -> Option<(Sign, String, Option<String>)> {
    let texts = ctx.texts;
    let finished = matches!(live.end(), Some(End::Finished { .. }));
    if !finished || live.last_step() <= 1 || live.pairs().is_some() {
        return None;
    }
    let (first, last) = (live.first_loss()?, live.last_loss()?);
    // Nobody can say here what a run did before the first step that is known of it.
    let is_whole = live.curve().steps().is_some_and(|(from, _)| from <= 1);
    let began_anew = state
        .known
        .detail_of(run)
        .is_some_and(|detail| detail.manifest.start.is_none());
    let (sign, key) = result_key(first, last, !(is_whole && began_anew))?;
    let key = if ctx.settings.workspace.arrangement == Arrangement::Expert {
        measured_key(key)
    } else {
        key
    };
    let line = texts.format(
        key,
        &[
            ("first", &text::value(texts, first)),
            ("last", &text::value(texts, last)),
        ],
    );
    let advice = match live.ended() {
        Some(Trend::Falling) => Some("train.result.advice_falling"),
        Some(Trend::Flat) => Some("train.result.advice_flat"),
        Some(Trend::Rising) => Some("train.result.advice_rising"),
        Some(Trend::NotFinite(_)) | None => None,
    };
    Some((sign, line, advice.map(|key| texts.text(key))))
}

/// The name and the state of the run. Pointed at, it shows the name the run has in its files,
/// where the window calls it otherwise.
fn run_title(ui: &mut Ui, run: &RunId, phase: RunPhase, state: &TrainState, texts: &UiTexts) {
    // Without a job of this window a run may still compute on another machine.
    let phase_text = if phase != RunPhase::Running && state.may_be_there(run) {
        texts.text("train_place.phase_there")
    } else {
        texts.text(phase.key())
    };
    let called = state.names.name_in_sentence(run.as_str(), texts);
    let line = texts.format(
        "train.run.title",
        &[("run", &called), ("phase", &phase_text)],
    );
    let place = ui.scope(|ui| heading(ui, &line)).response.rect;
    let file = text::visible_line(run.as_str());
    if called != file {
        // The text takes the pointer for itself, to be selected: the tip belongs to a place
        // over it, which takes no click.
        let id = ui.make_persistent_id("train.run.title");
        ui.interact(place, id, Sense::hover()).on_hover_text(file);
    }
}

/// What the run computes with, on one line for experts: its device, its learning rate and its
/// seed, as far as they are known. Everybody reads that the end of its log is missing.
fn run_facts(
    ui: &mut Ui,
    live: &LiveRun,
    run: &RunId,
    phase: RunPhase,
    state: &TrainState,
    ctx: &AreaContext<'_>,
) {
    let texts = ctx.texts;
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    let mut facts = Vec::new();
    if let Some(device) = live.device().filter(|_| expert) {
        facts.push(texts.format(
            "train.run.device",
            &[("device", &text::visible_line(device))],
        ));
    }
    if let Some(rate) = live.learning_rate().filter(|_| expert) {
        // Only a run that is computed has a learning rate now.
        let key = if phase == RunPhase::Running {
            "train.run.lr_now"
        } else {
            "train.run.lr_last"
        };
        facts.push(texts.format(key, &[("rate", &text::value(texts, rate))]));
    }
    if let Some(recorded) = state.known.detail_of(run).filter(|_| expert) {
        let seed = recorded.recipe.seed.to_string();
        facts.push(texts.format("train.run.seed", &[("seed", &seed)]));
    }
    if live.torn_tail() {
        facts.push(texts.text("train.run.torn_tail"));
    }
    if !facts.is_empty() {
        note(ui, &facts.join(" · "));
    }
}

/// The bar of the steps done with their number, and what is said about the time `left` of a
/// run that goes on.
fn progress(ui: &mut Ui, live: &LiveRun, left: Option<&str>, texts: &UiTexts) {
    let step = text::count(texts, live.last_step());
    let mut label = match live.total_steps() {
        Some(total) => texts.format(
            "train.run.progress",
            &[("step", &step), ("total", &text::count(texts, total))],
        ),
        None => texts.format("train.run.progress_open", &[("step", &step)]),
    };
    if let Some(left) = left {
        label.push_str(" · ");
        label.push_str(left);
    }
    progress_row(ui, &label, live.progress(), false);
}

/// The words for the time left, or why it is not known.
fn eta_text(eta: Eta, texts: &UiTexts) -> String {
    match eta {
        Eta::Done => texts.text("train.eta.done"),
        Eta::Left(ms) if ms < 60_000 => texts.text("train.eta.left_under_minute"),
        Eta::Left(ms) => texts.format("train.eta.left", &[("time", &text::duration(texts, ms))]),
        Eta::Stalled { quiet_ms } => texts.format(
            "train.eta.stalled",
            &[("time", &text::duration(texts, quiet_ms))],
        ),
        Eta::Unknown => texts.text("train.eta.unknown"),
    }
}

/// "Try it", usable once the run has a checkpoint. As the `main` button it stands out.
fn try_out_button(
    ui: &mut Ui,
    live: &LiveRun,
    run: &RunId,
    main: bool,
    texts: &UiTexts,
    acts: &mut Vec<Act>,
) {
    let ready = live.checkpoint().is_some();
    let button = ActionButton::new(&texts.text("train.run.try_out")).icon(Icon::Chat);
    let button = if main { button.primary() } else { button };
    if ui.add_enabled(ready, button).clicked() {
        acts.push(Act::TryOut(run.clone()));
    }
}

/// Adds `button`, called `label`, and says what it does in `hint`: when it is pointed at, and to
/// assistive technology. `true` if it was clicked.
pub(super) fn explained_button(
    ui: &mut Ui,
    enabled: bool,
    button: ActionButton,
    label: &str,
    hint: &str,
) -> bool {
    let button = ui.add_enabled(enabled, button);
    a11y::name(ui.ctx(), button.id, label, Some(hint));
    // Each of the two shows only while the button is on, or off.
    let button = button.on_hover_text(hint).on_disabled_hover_text(hint);
    button.clicked()
}

/// A card for a failure of the core: explained from its code where the texts know it,
/// with its message under the technical details.
pub(super) fn failure_card(
    texts: &UiTexts,
    severity: Severity,
    title: String,
    failure: &CoreFailure,
    actions: Vec<String>,
) -> CardContent {
    let card = explained_card(texts, severity, title, failure, &[], actions);
    match texts.other_blocks(&failure.code, "train") {
        Some((what, why, fix)) => CardContent {
            what,
            why,
            fix,
            ..card
        },
        None => card,
    }
}

/// The same card for a failure of which the caller knows some fields: the names the
/// explanation uses, with their values. A part that needs a value the caller does not know is
/// said in general, or left out, unless the area has words of its own that do without it.
pub(super) fn explained_card(
    texts: &UiTexts,
    severity: Severity,
    title: String,
    failure: &CoreFailure,
    fields: &[(&str, &str)],
    actions: Vec<String>,
) -> CardContent {
    let own = texts.without_values(&failure.code);
    let (what, why, fix) = own.unwrap_or_else(|| {
        let explained = texts.general().explain(&failure.code, fields);
        let whole = |part: String| (explained.known && !part.contains("[missing")).then_some(part);
        let what = whole(explained.what).unwrap_or_else(|| {
            texts.format(
                "train.problem.general",
                &[("code", &text::visible_line(&failure.code))],
            )
        });
        let fix = whole(explained.fix);
        (
            what,
            whole(explained.why).unwrap_or_default(),
            fix.unwrap_or_else(|| texts.text("train.problem.general_fix")),
        )
    });
    CardContent {
        severity,
        title,
        what,
        why,
        fix,
        code: text::visible_line(&failure.code),
        technical: text::visible_line(&failure.message),
        actions,
    }
}

/// A card beside the button for what comes next ([`next_step`]): none of its own stands out.
pub(super) fn side_card(ui: &mut Ui, content: &CardContent) -> Option<usize> {
    message_card_with(ui, content, false)
}

/// The label of the button of `fix`, which says whether the next run starts with it
/// ([`TrainState::restarts`]).
fn fix_label(fix: &Fix, state: &TrainState, texts: &UiTexts) -> String {
    let restarts = state.restarts(fix);
    texts.text(match fix {
        Fix::UseCpu { .. } if restarts => "train.fix.use_cpu_restart",
        Fix::UseCpu { .. } => "train.fix.use_cpu",
        Fix::LowerLearningRate { .. } if restarts => "train.fix.lower_lr_restart",
        Fix::LowerLearningRate { .. } => "train.fix.lower_lr",
        Fix::Resume(_) => "train.fix.resume",
        Fix::Reconnect(_) => "train_place.connect",
        Fix::ReloadRuns => "train.fix.reload",
        Fix::ShowGraph => "train.fix.show_graph",
    })
}

/// A card of the area for a problem of starting, continuing or stopping.
fn problem_card(
    ui: &mut Ui,
    problem: &Problem,
    state: &TrainState,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let mut labels: Vec<String> = problem
        .fixes
        .iter()
        .map(|fix| fix_label(fix, state, texts))
        .collect();
    labels.push(texts.text("train.problem.dismiss"));
    let content = failure_card(
        texts,
        Severity::Error,
        texts.text(problem.title),
        &problem.failure,
        labels,
    );
    let content = with_way(content, &problem.failure, ctx);
    let main = next_step(state, ctx) == NextStep::Fix(CardOf::Problem);
    match message_card_with(ui, &content, main) {
        Some(index) if index < problem.fixes.len() => {
            acts.push(Act::Fix(problem.fixes[index].clone()));
        }
        Some(_) => acts.push(Act::Dismiss),
        None => {}
    }
}

/// The fixes that may help with a run that stopped with an error of the code `code` or a bad
/// loss.
fn run_fixes(
    live: &LiveRun,
    run: &RunId,
    code: &str,
    state: &TrainState,
    ctx: &AreaContext<'_>,
) -> Vec<Fix> {
    let mut fixes = Vec::new();
    if [OTHER_BLOCKS, OTHER_DEVICE, OTHER_ENGINE].contains(&code) {
        // The run is refused every time, whatever the recipe on screen says.
        return fixes;
    }
    // With another recipe on screen the next run would not be this one once more.
    let again = state.has_recipe_of_run();
    let bad_loss = live.curve().not_finite().0 > 0;
    let has_lr = state.setup.as_ref().is_some_and(|setup| {
        let schedule = &setup.form.recipe().schedule;
        learning_rate(schedule, ctx.blocks).value().is_some()
    });
    if bad_loss && has_lr {
        fixes.push(Fix::LowerLearningRate { again });
    }
    if live.device().is_some_and(|device| device != "cpu") {
        fixes.push(Fix::UseCpu { again });
    }
    // A run that has to be connected to first has a button for that below the card.
    if live.checkpoint().is_some() && !state.is_elsewhere(run) {
        fixes.push(Fix::Resume(run.clone()));
    }
    fixes
}

/// Shows `content`, which is `about` the run, with the buttons of `fixes`.
fn card_with_fixes(
    ui: &mut Ui,
    about: CardOf,
    mut content: CardContent,
    fixes: &[Fix],
    state: &TrainState,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let labels = fixes.iter().map(|fix| fix_label(fix, state, ctx.texts));
    content.actions = labels.collect();
    let main = next_step(state, ctx) == NextStep::Fix(about);
    if let Some(index) = message_card_with(ui, &content, main)
        && let Some(fix) = fixes.get(index)
    {
        acts.push(Act::Fix(fix.clone()));
    }
}

/// The button that asks whether to give `run` up on its machine, if something of it may be
/// there.
fn give_up_button(
    ui: &mut Ui,
    state: &TrainState,
    run: &RunId,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    if !state.is_elsewhere(run) {
        return;
    }
    let open = state.reconnect_blocked(run, ctx).is_none();
    let button = ActionButton::new(&ctx.texts.text("train_place.give_up"));
    if ui.add_enabled(open, button).clicked() {
        acts.push(Act::GiveUp(run.clone()));
    }
}

/// What lies behind `failure`, below its card, if the core names it and the texts explain it.
fn cause_card(ui: &mut Ui, failure: &CoreFailure, texts: &UiTexts) {
    let Some(cause) = &failure.cause else {
        return;
    };
    let explained = texts.explained(cause);
    if !explained.known {
        return;
    }
    ui.add_space(theme(ui).metrics().gap_s);
    let content = CardContent {
        severity: Severity::Info,
        title: texts.text("train_place.cause"),
        what: explained.what,
        why: explained.why,
        fix: explained.fix,
        code: text::visible_line(cause),
        // The card above has the whole message.
        technical: String::new(),
        actions: Vec::new(),
    };
    message_card(ui, &content);
}

/// How the job that ran here ended.
fn outcome_card(
    ui: &mut Ui,
    outcome: &JobOutcome,
    live: &LiveRun,
    run: &RunId,
    state: &TrainState,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    match outcome {
        JobOutcome::Finished | JobOutcome::Cleared | JobOutcome::Stopped(_) => {}
        // Below it stands how the run itself ended, if that was with an error.
        JobOutcome::NotConnected(failure) => {
            let content = failure_card(
                texts,
                Severity::Error,
                texts.text("train_place.connect_failed"),
                failure,
                Vec::new(),
            );
            message_card(ui, &with_way(content, failure, ctx));
            if matches!(live.end(), Some(End::Failed { .. })) {
                ui.add_space(theme(ui).metrics().gap_s);
            }
        }
        JobOutcome::GoesOn(failure) => {
            let content = failure_card(
                texts,
                Severity::Info,
                texts.text("train_place.goes_on"),
                failure,
                Vec::new(),
            );
            let fixes = [Fix::Reconnect(run.clone())];
            card_with_fixes(ui, CardOf::End, content, &fixes, state, ctx, acts);
            cause_card(ui, failure, texts);
            return;
        }
        JobOutcome::Failed(failure) => {
            let fixes = run_fixes(live, run, &failure.code, state, ctx);
            let content = failure_card(
                texts,
                Severity::Error,
                texts.text("train.problem.run_failed"),
                failure,
                Vec::new(),
            );
            let content = with_way(content, failure, ctx);
            card_with_fixes(ui, CardOf::End, content, &fixes, state, ctx, acts);
            return;
        }
        JobOutcome::Lost => {
            let content = CardContent {
                severity: Severity::Error,
                title: texts.text("train.lost.title"),
                what: texts.format(
                    "train.lost.what",
                    &[("step", &text::count(texts, live.last_step()))],
                ),
                why: texts.text("train.lost.why"),
                fix: texts.text("train.lost.fix"),
                code: String::new(),
                technical: String::new(),
                actions: Vec::new(),
            };
            let mut fixes: Vec<Fix> = run_fixes(live, run, "", state, ctx)
                .into_iter()
                .filter(|fix| matches!(fix, Fix::Resume(_)))
                .collect();
            fixes.push(Fix::ReloadRuns);
            card_with_fixes(ui, CardOf::End, content, &fixes, state, ctx, acts);
            return;
        }
    }
    if let Some(End::Failed { .. }) = live.end() {
        run_failure_card(ui, live, run, state, ctx, acts);
    }
}

/// The error a run reported in its log.
fn run_failure_card(
    ui: &mut Ui,
    live: &LiveRun,
    run: &RunId,
    state: &TrainState,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let Some(End::Failed {
        step,
        code,
        message,
    }) = live.end()
    else {
        return;
    };
    let texts = ctx.texts;
    let failure = CoreFailure::other(code.clone(), message.clone());
    let content = failure_card(
        texts,
        Severity::Error,
        texts.format(
            "train.problem.failed_at",
            &[("step", &text::count(texts, *step))],
        ),
        &failure,
        Vec::new(),
    );
    let mut content = with_way(content, &failure, ctx);
    content.technical = text::visible_line(message);
    let fixes = run_fixes(live, run, code, state, ctx);
    card_with_fixes(ui, CardOf::End, content, &fixes, state, ctx, acts);
}

/// The curve: the warning about losses that are not numbers above it, its summary in words
/// below it.
fn curve_part(
    ui: &mut Ui,
    live: &LiveRun,
    run: &RunId,
    goes_on: bool,
    state: &TrainState,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let (bad, first) = live.curve().not_finite();
    if let Some((step, kind)) = first {
        let content = CardContent {
            severity: Severity::Warning,
            title: texts.text("train.not_finite.title"),
            what: texts.general().plural(
                "losses_not_finite",
                bad,
                &[
                    ("step", &text::count(texts, step)),
                    ("kind", &texts.text(kind.key())),
                ],
            ),
            why: texts.text("train.not_finite.why"),
            fix: texts.text("train.not_finite.fix"),
            code: String::new(),
            technical: String::new(),
            actions: Vec::new(),
        };
        // The card about the error the run ended with, above this one, offers it already.
        let above = failure_code(run, live, state)
            .map(|code| run_fixes(live, run, code, state, ctx))
            .unwrap_or_default();
        let fixes: Vec<Fix> = run_fixes(live, run, "", state, ctx)
            .into_iter()
            .filter(|fix| matches!(fix, Fix::LowerLearningRate { .. }) && !above.contains(fix))
            .collect();
        card_with_fixes(ui, CardOf::Loss, content, &fixes, state, ctx, acts);
    }
    let summary = summary(live, texts);
    // A run on pairs begins at the same loss, whatever the model: ln 2.
    let start = live.pairs().map(|_| Guide {
        value: LN_2,
        label: texts.text("dpo.curve.line"),
    });
    let guide = start.as_ref();
    curve(ui, live, goes_on, state.log_axis, guide, &summary, texts);
    // What the lines above the curve say already is not said twice: what came of the run, and at
    // which step it is.
    if goes_on || result(live, run, state, ctx).is_none() {
        ui.add(Label::new(now_line(live, texts).unwrap_or(summary)).wrap());
    }
}

/// What explains the curve: what the loss means and how it changed, the words to look up,
/// and behind a fold how the curve is drawn.
fn about_curve(
    ui: &mut Ui,
    live: &LiveRun,
    state: &TrainState,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    if let Some(line) = loss_note(live, texts) {
        ui.add(Label::new(line).wrap());
    }
    if live.pairs().is_some() {
        page::hint(ui, &texts.text("dpo.curve.line_help"));
    }
    if let Some(term) = words_ui(ui, &[words::LOSS, words::LOSS_CURVE], texts) {
        acts.push(Act::LookUp(term));
    }
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    page::fold(
        ui,
        "train.curve.advanced",
        &texts.text("train.curve.advanced"),
        expert,
        |ui| {
            let mut log = state.log_axis;
            if ui
                .checkbox(&mut log, texts.text("train.curve.log_axis"))
                .changed()
            {
                acts.push(Act::LogAxis(log));
            }
        },
    );
}

/// What the loss of the run means, where it began and where it stands; nothing before the
/// first step.
fn loss_note(live: &LiveRun, texts: &UiTexts) -> Option<String> {
    let first = text::value(texts, live.first_loss()?);
    let meaning = texts.text(if live.pairs().is_some() {
        "train.loss_note.pairs"
    } else {
        "train.loss_note.meaning"
    });
    let way = match live.last_loss() {
        Some(last) if live.last_step() > 1 => texts.format(
            "train.loss_note.way",
            &[
                ("first", &first),
                ("last", &text::value(texts, last)),
                ("step", &text::count(texts, live.last_step())),
            ],
        ),
        _ => texts.format("train.loss_note.start", &[("first", &first)]),
    };
    Some(format!("{meaning} {way}"))
}

/// One sentence about the run for people who cannot see its curve.
pub(super) fn summary(live: &LiveRun, texts: &UiTexts) -> String {
    let step = text::count(texts, live.last_step());
    match live.end() {
        Some(End::Finished { loss }) => {
            return texts.format(
                "train.summary.finished",
                &[("step", &step), ("loss", &text::value(texts, *loss))],
            );
        }
        Some(End::Failed { step, code, .. }) => {
            return texts.format(
                "train.summary.failed",
                &[
                    ("step", &text::count(texts, *step)),
                    ("code", &text::visible_line(code)),
                ],
            );
        }
        Some(End::Cancelled) => {
            return texts.format("train.summary.stopped", &[("step", &step)]);
        }
        None => {}
    }
    let Some((loss, trend)) = loss_and_trend(live, texts) else {
        return texts.text("train.summary.no_steps");
    };
    match live.total_steps() {
        Some(total) => texts.format(
            "train.summary.step_total",
            &[
                ("step", &step),
                ("total", &text::count(texts, total)),
                ("loss", &loss),
                ("trend", &trend),
            ],
        ),
        None => texts.format(
            "train.summary.step",
            &[("step", &step), ("loss", &loss), ("trend", &trend)],
        ),
    }
}

/// The last loss of the run and where the losses go, in words; nothing before the first step.
fn loss_and_trend(live: &LiveRun, texts: &UiTexts) -> Option<(String, String)> {
    let loss = text::value(texts, live.last_loss()?);
    let trend = texts.text(match live.trend() {
        Some(Trend::Falling) => "train.trend.falling",
        Some(Trend::Rising) => "train.trend.rising",
        Some(Trend::Flat) => "train.trend.flat",
        Some(Trend::NotFinite(_)) => "train.trend.not_finite",
        None => "train.trend.unknown",
    });
    Some((loss, trend))
}

/// How a run stands that has not come to an end, for below its curve: the step stands above it.
fn now_line(live: &LiveRun, texts: &UiTexts) -> Option<String> {
    if live.end().is_some() {
        return None;
    }
    let (loss, trend) = loss_and_trend(live, texts)?;
    let args = [("loss", loss.as_str()), ("trend", trend.as_str())];
    Some(texts.format("train.summary.now", &args))
}

/// How many lines of body text under the curve are kept in view with it where the pane is
/// tall enough: its summary and the first answer of the model, each with the gap before it.
fn lines_below(ui: &Ui) -> f32 {
    let gap = theme(ui).metrics().item_gap;
    let lines = 1.0 + LINES_KEPT;
    lines + lines * gap / ui.text_style_height(&TextStyle::Body)
}

/// Whether `title` has room above the axis of a chart `width` wide, whose frame writes it in the
/// small font and keeps a gap to both edges.
fn title_fits(ui: &Ui, title: &str, width: f32) -> bool {
    let theme = theme(ui);
    let font = FontId::proportional(theme.fonts().small);
    let color = theme.color(Role::TextMuted);
    let text = ui.fonts_mut(|fonts| fonts.layout_no_wrap(title.to_owned(), font, color));
    text.size().x + 2.0 * theme.metrics().gap_s <= width
}

/// The vertical place of `value` on the axis, from 0 (bottom) to 1 (top).
fn place(value: f64, low: f64, high: f64, log: bool) -> Option<f32> {
    let (value, low, high) = if log {
        if value <= 0.0 {
            return None;
        }
        (value.log10(), low.log10(), high.log10())
    } else {
        (value, low, high)
    };
    let span = high - low;
    let share = if span > 0.0 {
        (value - low) / span
    } else {
        0.5
    };
    share.is_finite().then_some(share.clamp(0.0, 1.0) as f32)
}

/// A value worth comparing the whole curve with: a dashed line across the plot.
struct Guide {
    /// Its place on the axis of the loss.
    value: f64,
    /// What it is, written at the line.
    label: String,
}

impl Guide {
    /// Draws the line at the height `y` of `plot` with its label at its right end, above the
    /// line where there is room.
    fn draw(&self, ui: &Ui, painter: &Painter, plot: Rect, y: f32) {
        let theme = theme(ui);
        let metrics = theme.metrics();
        let stroke = Stroke::new(metrics.stroke, theme.color(Role::Text));
        let ends = [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)];
        painter.extend(Shape::dashed_line(
            &ends,
            stroke,
            metrics.gap_s,
            metrics.gap_xs,
        ));
        let font = FontId::proportional(theme.fonts().small);
        let above = y - plot.top() > font.size + 2.0 * metrics.gap_xs;
        let (align, shift) = if above {
            (Align2::RIGHT_BOTTOM, -metrics.gap_xs)
        } else {
            (Align2::RIGHT_TOP, metrics.gap_xs)
        };
        let place = Pos2::new(plot.right(), y + shift);
        painter.text(place, align, &self.label, font, stroke.color);
    }
}

/// The step at which the axis of a run that goes on ends: the axis holds the next of 10, 20, 50,
/// 100, … steps from `first` on that has room for `last`, but never more than the run is to do.
fn end_of_steps(first: u64, last: u64, total: Option<u64>) -> u64 {
    let before = first.saturating_sub(1);
    let shown = last.saturating_sub(before);
    let round = (1_u32..)
        .flat_map(|power| {
            let ten = 10_u64.checked_pow(power);
            [1, 2, 5].map(|factor| ten.and_then(|ten| ten.checked_mul(factor)))
        })
        .map_while(|steps| steps)
        .find(|steps| *steps >= shown)
        .unwrap_or(shown);
    let end = before.saturating_add(round);
    match total {
        Some(total) if total >= last => end.min(total),
        _ => end,
    }
}

/// Draws the curve with its axes: the loss up, the steps across, round values on both, and
/// the `guide` if there is one, which the axis then always reaches. It is one image for
/// assistive technology, named by the summary.
///
/// The axis of the loss ends at round values, and that of the steps too while the run `goes_on`.
/// The grid, the numbers and what is drawn already then stay where they are for many steps,
/// instead of moving with each of them.
fn curve(
    ui: &mut Ui,
    live: &LiveRun,
    goes_on: bool,
    log: bool,
    guide: Option<&Guide>,
    summary: &str,
    texts: &UiTexts,
) {
    let title = texts.text("train.curve.title");
    a11y::named_scope(ui, A11yRole::Image, &title, Some(summary), |ui| {
        let theme = theme(ui);
        let size = chart_size(ui, lines_below(ui));
        let mut steps = live.curve().steps();
        if goes_on {
            let total = live.total_steps();
            steps = steps.map(|(first, last)| (first, end_of_steps(first, last, total)));
        }
        let range = live.curve().range(log).map(|(low, high)| match guide {
            Some(guide) => loss_axis::span(low.min(guide.value), high.max(guide.value), log),
            None => loss_axis::span(low, high, log),
        });
        let ticks = range.map_or_else(Vec::new, |(low, high)| {
            loss_axis::ticks(low, high, log, texts)
        });
        let widest = ticks
            .iter()
            .map(|(_, label)| label.as_str())
            .max_by_key(|label| label.chars().count())
            .unwrap_or_default();
        let up = if log {
            texts.text("train.curve.axis_loss_log")
        } else {
            // What it was measured on and which way is good, as far as there is room.
            ["train.curve.axis_loss_data", "train.curve.axis_loss_long"]
                .into_iter()
                .map(|key| texts.text(key))
                .find(|title| title_fits(ui, title, size.x))
                .unwrap_or_else(|| texts.text("train.curve.axis_loss"))
        };
        let across = texts.text("train.curve.axis_step");
        let frame = chart_frame(
            ui,
            size,
            AxisTitles {
                across: &across,
                up: &up,
            },
            widest,
        );
        let (Some((from, to)), Some((low, high))) = (steps, range) else {
            frame.note(&texts.text("train.curve.nothing"));
            return;
        };
        let plot = frame.plot;
        let painter = &frame.painter;
        for (value, label) in &ticks {
            if let Some(share) = place(*value, low, high, log) {
                frame.value_mark(plot.bottom() - share * plot.height(), label);
            }
        }
        if to > from {
            for step in round_ticks(from as f64, to as f64, CHART_TICKS, 1.0) {
                let share = (step - from as f64) / (to - from) as f64;
                let x = plot.left() + plot.width() * share as f32;
                frame.across_mark(x, &text::count(texts, step as u64));
            }
        } else {
            frame.across_mark(plot.left(), &text::count(texts, from));
        }
        if let Some(guide) = guide
            && let Some(share) = place(guide.value, low, high, log)
        {
            guide.draw(ui, painter, plot, plot.bottom() - share * plot.height());
        }
        let column_width = theme.metrics().stroke.max(1.0);
        let count = (plot.width() / column_width).max(1.0) as usize;
        let columns = live.curve().columns(from, to, count);
        let x_of = |column: &Column| {
            plot.left() + plot.width() * column.index as f32 / (count.max(2) - 1) as f32
        };
        let y_of = |value: f64| {
            place(value, low, high, log).map(|share| plot.bottom() - share * plot.height())
        };
        let muted = theme.color(Role::TextMuted);
        let line = Stroke::new(
            theme.metrics().strong_stroke,
            theme.plot_series().first().copied().unwrap_or(muted),
        );
        // A step without a finite value is marked by a line in the colour of a problem
        // with the sign of a problem at its top, so that it does not rest on colour alone.
        let danger = Stroke::new(theme.metrics().stroke, theme.color(Sign::Problem.role()));
        let sign_size = SIGN_SIZE.min(plot.height() / 4.0);
        let mut before: Option<(Column, Pos2)> = None;
        for column in &columns {
            let x = x_of(column);
            let mark = &column.mark;
            if mark.not_finite > 0 || (log && mark.not_positive > 0) {
                painter.line_segment(
                    [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
                    danger,
                );
                let place = Rect::from_center_size(
                    Pos2::new(x, plot.top() + sign_size / 2.0),
                    vec2(sign_size, sign_size),
                );
                painter.rect_filled(place, 0.0, theme.color(Role::InsetBg));
                painter.extend(Sign::Problem.shapes(place, danger));
            }
            let low_y = if log {
                y_of(mark.low_positive)
            } else {
                y_of(mark.low)
            };
            if let (Some(top), Some(bottom)) = (y_of(mark.high), low_y)
                && (top - bottom).abs() > theme.metrics().hairline
            {
                painter.line_segment([Pos2::new(x, top), Pos2::new(x, bottom)], line);
            }
            let end = if mark.finite > 0 {
                y_of(mark.end).map(|y| Pos2::new(x, y))
            } else {
                None
            };
            if let (Some(point), Some((previous, at))) = (end, &before)
                && column.joins(previous)
            {
                painter.line_segment([*at, point], line);
            }
            before = end.map(|point| (*column, point));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::train::number::NotFinite;

    #[test]
    fn a_value_that_cannot_be_placed_has_no_place() {
        assert_eq!(place(-1.0, 0.1, 10.0, true), None);
        assert_eq!(place(f64::NAN, 0.0, 1.0, false), None);
        assert_eq!(place(1.0, 1.0, 1.0, false), Some(0.5));
        assert_eq!(place(10.0, 1.0, 100.0, true), Some(0.5));
    }

    #[test]
    fn the_axis_of_the_steps_of_a_run_that_goes_on_ends_at_a_round_number() {
        for (last, end) in [(1, 10), (10, 10), (11, 20), (21, 50), (51, 100), (101, 200)] {
            assert_eq!(end_of_steps(1, last, None), end, "{last}");
        }
        // It never promises more than the run is to do.
        assert_eq!(end_of_steps(1, 60, Some(80)), 80);
        assert_eq!(end_of_steps(1, 60, Some(5_000)), 100);
        // What a run did before it went on from a checkpoint may be unknown.
        assert_eq!(end_of_steps(5_001, 5_012, Some(9_000)), 5_020);
        // A run that does more than was said keeps an axis with room for it.
        assert_eq!(end_of_steps(1, 60, Some(50)), 100);
        assert_eq!(end_of_steps(1, u64::MAX, None), u64::MAX);
    }

    #[test]
    fn every_kind_of_value_that_is_no_number_has_a_name() {
        let texts = UiTexts::new(easylabs_i18n::Language::De).unwrap();
        for kind in [
            NotFinite::Nan,
            NotFinite::PlusInfinity,
            NotFinite::MinusInfinity,
        ] {
            assert!(!texts.text(kind.key()).contains("[missing"));
        }
    }

    /// What a failure carries only in its message is missing in the explanation of its code. The
    /// card says such a failure in words of its own instead of naming nothing but the code.
    #[test]
    fn a_failure_whose_values_are_not_known_is_said_in_words() {
        for language in [easylabs_i18n::Language::En, easylabs_i18n::Language::De] {
            let texts = UiTexts::new(language).unwrap();
            for code in ["EL-CORE-013", "EL-CORE-016", "EL-CORE-026"] {
                let failure = CoreFailure::other(code, "the message of the core");
                let title = String::new();
                let card = explained_card(&texts, Severity::Error, title, &failure, &[], vec![]);
                assert!(!card.what.contains(code), "{language:?}: {}", card.what);
                for part in [&card.what, &card.why, &card.fix] {
                    let whole = !part.is_empty() && !part.contains(['[', '{']);
                    assert!(whole, "{language:?}, {code}: {part}");
                }
                assert_eq!(card.code, code);
                assert_eq!(card.technical, "the message of the core");
            }
        }
    }

    #[test]
    fn the_time_left_is_not_about_less_than_a_minute() {
        for (language, short, long) in [
            (
                easylabs_i18n::Language::En,
                "Less than a minute left.",
                "About 2 min left.",
            ),
            (
                easylabs_i18n::Language::De,
                "Noch weniger als eine Minute.",
                "Restzeit: etwa 2 Min.",
            ),
        ] {
            let texts = UiTexts::new(language).unwrap();
            assert_eq!(eta_text(Eta::Left(59_999), &texts), short);
            assert!(eta_text(Eta::Left(120_000), &texts).starts_with(long));
        }
    }

    #[test]
    fn a_finished_run_is_judged_by_how_far_its_loss_fell() {
        let judged = |first, last| result_key(first, last, false);
        let (fell, barely, rose) = (
            Some((Sign::Done, "train.result.fell")),
            Some((Sign::Attention, "train.result.barely")),
            Some((Sign::Attention, "train.result.rose")),
        );
        assert_eq!(judged(2.0, 0.5), fell);
        assert_eq!(judged(2.0, 1.8), fell, "a tenth less is enough");
        assert_eq!(judged(2.0, 1.9), barely);
        assert_eq!(judged(2.0, 2.0), rose);
        assert_eq!(judged(2.0, 3.0), rose);
        for (first, last) in [
            (0.0, 1.0),
            (-1.0, -2.0),
            (f64::NAN, 1.0),
            (2.0, f64::INFINITY),
        ] {
            assert_eq!(judged(first, last), None, "{first} to {last}");
        }
    }

    /// A run that goes on from what another one learned begins with a low loss. It is not called
    /// one that hardly learned.
    #[test]
    fn a_run_that_builds_on_another_one_is_not_judged() {
        for last in [0.1, 0.49, 0.9] {
            let said = result_key(0.5, last, true);
            assert_eq!(said, Some((Sign::Done, "train.result.changed")), "{last}");
        }
        assert_eq!(result_key(0.0, 0.5, true), None);
    }

    #[test]
    fn one_step_without_a_number_is_one_step() {
        let texts = UiTexts::new(easylabs_i18n::Language::De).unwrap();
        let said = |count| {
            texts.general().plural(
                "losses_not_finite",
                count,
                &[("step", "7"), ("kind", "NaN")],
            )
        };
        assert!(said(1).starts_with("1 Schritt hat"), "{}", said(1));
        assert!(said(3).starts_with("3 Schritte haben"), "{}", said(3));
    }
}
