//! The pane of the recipe: what the run learns with, on which device, within which
//! limits, and the button that starts it.
//!
//! The simple arrangement shows what a beginner needs, the dataset and the steps. Everything else
//! stands behind one line ([`super::more`]), which the expert arrangement opens. Every value keeps
//! its text when it is refused and says why below it, and what is refused is never folded away.

use super::chart::{NextStep, next_step, side_card};
use super::choice_box::choice_box;
use super::dataset::MOMENT_MS;
use super::kind::{kind_ui, uses_slot};
use super::known::Offered;
use super::more::more_fold;
use super::number;
use super::params::params_ui;
use super::parts::TrainPart;
use super::recipe_file::{FileAct, not_saved_ui};
use super::spot::{Spot, WantedSpot};
use super::state::{Load, Origin, Setup, TrainState};
use super::text;
use super::words::{self, words_ui};
use crate::areas::block_names::{self, BlockNames, shown_id};
use crate::areas::design::{block_summary, shown_graph_name};
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_api::{DeviceInfo, Source};
use easylabs_egui_kit::{
    ActionButton, FieldState, FieldView, Icon, Severity, Sign, ViewState, a11y, fit, page,
    param_field, state_view, status_line, theme,
};
use easylabs_i18n::Language;
use easylabs_ir::{DeviceChoice, Limits, SafetyProfile};
use easylabs_workbench::{
    Acceptance, ActionId, Arrangement, BlockInfo, BlockSlot, FieldState as FormState, LearningRate,
    Msg, ProjectInfo, RecipeField, learning_rate, parse_decimal, with_learning_rate,
};
use egui::{Id, Label, Response, RichText, ScrollArea, TextStyle, Ui, UiBuilder};
use std::time::Duration;

/// What the person did in the pane this frame.
enum Act {
    Start,
    UseCpu,
    ReadDevices,
    Save,
    /// The start that waits is not wanted any more.
    TakeBack,
    File(FileAct),
    LookUp(&'static str),
}

/// The fields of the recipe that stand in the fold of the further settings, beside the learning
/// rate.
const FOLDED: [RecipeField; 5] = [
    RecipeField::Seed,
    RecipeField::Batch,
    RecipeField::CheckpointEvery,
    RecipeField::Graph,
    RecipeField::Data,
];

/// The blocks whose choice stands there too.
pub(super) const SLOTS: [BlockSlot; 3] =
    [BlockSlot::Loss, BlockSlot::Optimizer, BlockSlot::Schedule];

/// What the strip with the start button needs to know.
struct Foot<'a> {
    /// Why no run can start now, as the key of the reason.
    blocked: Option<&'static str>,
    /// Whether the start is here, and not in the pane of the run.
    starts: bool,
    /// Whether the pane of the run says it all beside a button of its own: here is then only the
    /// button.
    said: bool,
    /// What the button says while a run starts or computes, as a key.
    going: Option<&'static str>,
    /// Whether the start is what comes next, so that its button stands out.
    main: bool,
    /// The sentence that says that the graph on screen is saved first, if it is, and the key
    /// of what the button then says.
    save_first: Option<(&'a str, &'static str)>,
    /// Whether a start waits that can be taken back.
    waits: bool,
    /// The way out of what blocks the start, where there is one to name.
    way: Option<&'a str>,
    /// Whether the recipe has something to save.
    can_save: bool,
    /// What names the key that starts a run, if one does.
    key: Option<&'a str>,
}

impl TrainState {
    /// The sentence that says that the graph on screen is saved before a run starts, and the key
    /// of what the button then says; none if there is nothing to save.
    pub(super) fn save_first(&self, ctx: &AreaContext<'_>) -> Option<(String, &'static str)> {
        if !self.saves_first(ctx) {
            return None;
        }
        // What goes to another machine is known only after the save, and is looked at first.
        let (line, button) = if self.parts.place.machine().is_some() {
            (
                "train.recipe.save_first_elsewhere",
                "train.recipe.save_graph",
            )
        } else {
            ("train.recipe.save_first", "train.recipe.save_and_start")
        };
        let graph = shown_graph_name(ctx.unsaved_graph.as_deref().unwrap_or_default());
        Some((ctx.texts.format(line, &[("graph", &graph)]), button))
    }

    /// What names the key that starts a run, for the button that does the same; none without one.
    pub(super) fn start_key(&self, texts: &UiTexts) -> Option<String> {
        let key = self.keys.of(ActionId::StartRun, texts)?;
        Some(texts.format("train.recipe.start_key", &[("key", &key)]))
    }
}

impl Setup {
    /// Takes the learning rate of the schedule into the text of its field, if the field holds
    /// another one. That also counts while the field is folded away: a rate no run can learn
    /// with keeps the start back and opens the fold.
    fn follow_lr(&mut self, blocks: &[BlockInfo], language: Language) {
        let known = learning_rate(&self.form.recipe().schedule, blocks);
        let current = known.value();
        if known == LearningRate::Unknown || current == self.lr_shown {
            return;
        }
        self.lr_text = current
            .map(|value| number::editable(value, language))
            .unwrap_or_default();
        self.lr_shown = current;
        self.lr_typed = false;
        // The rate can come from the settings of the schedule, which take any number.
        self.lr_refused = current.is_some_and(|rate| rate <= 0.0 || !rate.is_finite());
    }

    /// Whether something in the fold of the further settings is refused; `problems` is what the
    /// check of the whole recipe found, the texts of its fields included.
    fn refused_in_fold(&self, problems: &[(String, Msg)], blocks: &[BlockInfo]) -> bool {
        let named = |field: &str| {
            FOLDED.iter().any(|folded| folded.name() == field)
                || SLOTS.iter().any(|slot| field.starts_with(slot.name()))
        };
        self.lr_refused
            || learning_rate(&self.form.recipe().schedule, blocks) == LearningRate::Missing
            || problems.iter().any(|(field, _)| named(field))
    }

    /// Takes the learning rate typed into its field into the schedule of the recipe, if it
    /// can be read and differs; says whether the text is refused.
    pub(super) fn flush_lr(&mut self, blocks: &[BlockInfo], language: Language) {
        let schedule = &self.form.recipe().schedule;
        let known = learning_rate(schedule, blocks);
        if known == LearningRate::Unknown || known.value() != self.lr_shown {
            // No field, or the field does not show the recipe as it is now (it was not
            // drawn since the recipe changed): nothing was typed for it.
            self.lr_typed = false;
            return;
        }
        match parse_decimal(&self.lr_text, language) {
            Ok(value) if value.is_finite() && value > 0.0 => {
                self.lr_refused = false;
                self.lr_typed = false;
                if known.value() != Some(value) {
                    let changed = with_learning_rate(schedule, value);
                    self.form.set_block(BlockSlot::Schedule, changed);
                    self.lr_shown = Some(value);
                }
            }
            _ => self.lr_refused = true,
        }
    }

    /// Whether the run would learn with a loss that does not take the right answers its data
    /// gives, the numbers of tokens.
    pub(super) fn loss_refused(&self, blocks: &[BlockInfo]) -> bool {
        let recipe = self.form.recipe();
        uses_slot(recipe, BlockSlot::Loss)
            && blocks
                .iter()
                .any(|block| block.refuses_tokens && block.spec.id == recipe.loss.id)
    }
}

/// A heading of a part of the pane, as a heading for assistive technology.
pub(super) fn heading(ui: &mut Ui, text: &str) {
    page::heading(ui, text);
}

/// A quiet line of explanation.
pub(super) fn note(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).weak()).wrap());
}

/// A choice few people need, as a fold: its line, `now`, says what applies, and the `hint`
/// stands inside. It is open from the start if the recipe `asks` for something else than usual,
/// and as long as `open_now` says that the person has to see it.
pub(super) fn later_choice(
    ui: &mut Ui,
    id: &'static str,
    (now, hint): (&str, Option<&str>),
    asks: bool,
    open_now: bool,
    add: impl FnOnce(&mut Ui),
) {
    let shown = page::fold_header(ui, RichText::new(now).strong())
        .id_salt((id, "later"))
        .default_open(asks)
        .open(open_now.then_some(true))
        .show(ui, |ui| {
            if let Some(hint) = hint {
                page::hint(ui, hint);
            }
            add(ui);
        });
    a11y::name(ui.ctx(), shown.header_response.id, now, None);
    ui.add_space(theme(ui).metrics().gap_m);
}

/// Draws the pane of the recipe: the start button in a strip that stays in view, above it
/// the recipe in sections, the settings few people need behind a fold.
pub(super) fn recipe_ui(ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
    let mut acts = Vec::new();
    state.settle_not_saved();
    // A start can wait for the recipe itself. That is said, and can be taken back, here too.
    let waits = state.start_waits();
    let has_start = ctx.state.project.is_some() && (state.setup.is_some() || waits);
    let blocked = has_start.then(|| state.start_blocked(ctx));
    // While a group has no run of its own yet, or none any more, its next one is about to start.
    let going = match blocked.flatten() {
        Some("train.blocked.running") if state.job.is_some() => Some("train.recipe.running"),
        Some("train.blocked.running" | "seed_group.window.going_on") => {
            Some("train.recipe.starting")
        }
        _ => None,
    };
    let save_first = state.save_first(ctx).filter(|_| going.is_none());
    // The card about a recipe that was not saved has the ways to save it.
    let can_save = state.can_save_recipe(ctx) && state.recipe_undecided().is_none();
    // What can be done with the run on screen comes first, until something is changed, and then,
    // with nothing to learn from, adding a text. Their button stands out, not this one. Nor does
    // it where the pane of the run says what is missing for the first run.
    let beside = state.known.offered != Offered::Nothing;
    // Until the runs are read nobody knows whether the start belongs there. Here it would come and
    // go again at once.
    let unplaced = !waits && state.start_has_no_place_yet(ctx.services.clock.now_ms());
    if unplaced {
        ctx.request(ShellRequest::WakeAfter(Duration::from_millis(MOMENT_MS)));
    }
    // In the place of the run to come that pane has the start itself. A second one here would only
    // ask which of the two is meant.
    let starts = state.known.offered != Offered::Start && !unplaced;
    let step = next_step(state, ctx);
    let next = step == NextStep::Start && !beside;
    // While a run computes, nobody has to add a text.
    state.known.starts_next = next && going.is_none();
    let goes = going.is_some() && step != NextStep::Recipe;
    let main = (goes || next) && !state.parts.data.has_none();
    // What helps stands below the reason.
    let way = blocked
        .flatten()
        .and_then(|reason| state.way_out(reason, ctx));
    // What goes to another machine stands beside the button that sends it.
    let sends = state.parts.place.sends_line(ctx.texts);
    let sends = sends.filter(|_| starts);
    state.keys.follow(ctx.shortcuts);
    let key = state.start_key(ctx.texts);
    // Without a dataset the pane of the run speaks of that, not of what this button does.
    let said = beside && (blocked.flatten().is_some() || !state.parts.data.has_none());
    // Without the start and without anything else to do there is no strip.
    let strip = blocked.filter(|_| starts || waits || can_save);
    let foot = |blocked| Foot {
        blocked,
        starts,
        said,
        going,
        main,
        save_first: save_first
            .as_ref()
            .map(|(line, button)| (line.as_str(), *button)),
        waits,
        way: way.as_deref(),
        can_save,
        key: key.as_deref(),
    };
    // In a tall pane the start button stays in view at the bottom; in a short one that
    // strip would leave too little room for the recipe, so it follows the recipe instead.
    let line = ui.text_style_height(&TextStyle::Body);
    let pinned = ui.available_height() >= line * FOOTER_PANE_LINES;
    if let Some(blocked) = strip.filter(|_| pinned) {
        page::footer(ui, "train.recipe.start", |ui| {
            sends_ui(ui, sends.as_deref());
            start_ui(ui, &foot(blocked), ctx.texts, &mut acts);
        });
    }
    ScrollArea::vertical()
        .id_salt("train.recipe")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            body(ui, state, blocked.flatten(), ctx, &mut acts);
            if let Some(blocked) = strip.filter(|_| !pinned) {
                ui.add_space(theme(ui).metrics().gap_m);
                sends_ui(ui, sends.as_deref());
                start_ui(ui, &foot(blocked), ctx.texts, &mut acts);
            }
            fit::keep_focus_in_view(ui);
        });
    for act in acts {
        match act {
            Act::Start => state.ask_start(ctx),
            Act::TakeBack => state.take_back_start(ctx),
            Act::UseCpu => {
                if let Some(setup) = &mut state.setup {
                    setup.form.set_device(DeviceChoice::Cpu);
                }
            }
            Act::ReadDevices => state.read_devices(),
            Act::Save => {
                state.save_recipe(false, ctx);
            }
            Act::File(act) => state.act_on_file(&act, ctx),
            Act::LookUp(term) => ctx.request(ShellRequest::ShowTerm(term.to_owned())),
        }
    }
}

/// The least height of the pane, in lines of body text, for which the start button stays
/// in view at its bottom.
const FOOTER_PANE_LINES: f32 = 20.0;

/// What the start sends to another machine, if it does.
fn sends_ui(ui: &mut Ui, sends: Option<&str>) {
    if let Some(sends) = sends {
        status_line(ui, Sign::Hint, sends);
    }
}

/// The start button, first in its row, and why it cannot be used, if it cannot, with the way
/// out where there is one to name. While a run starts or computes, the button says that itself;
/// its shortcut shows when it is pointed at. The recipe can be saved beside it as long as it
/// has something to save. If the graph on screen has to be saved first, a sentence above says so.
/// As long as the project has no run, the pane of the run says that in place of this strip, and
/// as soon as nothing is missing it has the start as well.
fn start_ui(ui: &mut Ui, foot: &Foot<'_>, texts: &UiTexts, acts: &mut Vec<Act>) {
    let label = match (foot.going, foot.save_first) {
        (Some(going), _) => going,
        (None, Some((line, button))) => {
            if !foot.said {
                status_line(ui, Sign::Attention, line);
            }
            button
        }
        (None, None) => "train.recipe.start",
    };
    let icon = match label {
        "train.recipe.save_graph" => Icon::Save,
        _ => Icon::Play,
    };
    // While a project is read, lines above the buttons and buttons beside them come and go. Each
    // button stays the same one all the while: otherwise it would lose the keyboard, and a click
    // that falls into such a moment would not count.
    let own_id = UiBuilder::new().scope_id(Id::unique("easylabs.train.start_row"));
    ui.scope_builder(own_id, |ui| {
        page::button_row(ui, |ui| {
            if foot.starts {
                let start = ActionButton::new(&texts.text(label)).icon(icon);
                let start = if foot.main { start.primary() } else { start };
                let mut start = ui.add_enabled(foot.blocked.is_none(), start);
                if let Some(key) = foot.key {
                    start = start.on_hover_text(key);
                }
                if start.clicked() {
                    acts.push(Act::Start);
                }
            } else {
                ui.skip_ahead_auto_ids(1);
            }
            if !foot.waits {
                ui.skip_ahead_auto_ids(1);
            } else if ui.button(texts.text("train.recipe.take_back")).clicked() {
                acts.push(Act::TakeBack);
            }
            if foot.can_save && ui.button(texts.text("train.recipe.save")).clicked() {
                acts.push(Act::Save);
            }
        });
    });
    if foot.said {
        return;
    }
    if let Some(reason) = foot.blocked.filter(|_| foot.going.is_none()) {
        let sign = match reason {
            "train.blocked.fields"
            | "train.blocked.recipe_changed"
            | "train.blocked.recipe_not_saved"
            | "train_data.blocked_none"
            | "train_data.blocked_misfit"
            | "start_weights.blocked"
            | "start_weights.blocked_missing"
            | "lora.blocked"
            | "dpo.blocked"
            | "seed_group.window.blocked"
            | "train_loss.blocked"
            | "train_place.blocked.seeds"
            | "train_place.blocked.machine"
            | "train_place.blocked.files"
            | "train_params.blocked" => Sign::Attention,
            _ => Sign::Hint,
        };
        status_line(ui, sign, &texts.text(reason));
    }
    if let Some(way) = foot.way {
        status_line(ui, Sign::Hint, way);
    }
}

/// Draws the recipe. `blocked` says why no run can start, if none can.
fn body(
    ui: &mut Ui,
    state: &mut TrainState,
    blocked: Option<&'static str>,
    ctx: &mut AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let explain = ctx.settings.workspace.explanations;
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    let Some(project) = ctx
        .state
        .project
        .as_ref()
        .map(|session| session.info.clone())
    else {
        return;
    };
    if let Some(act) = not_saved_ui(ui, state.not_saved.as_ref(), texts) {
        acts.push(Act::File(act));
    }
    if state.recipe_read_stopped() {
        let shown = state_view(
            ui,
            ViewState::Empty {
                title: &texts.text("train.recipe.stopped_title"),
                hint: &texts.text("train.recipe.stopped_hint"),
                action: Some(&texts.text("train.recipe.read_file")),
            },
        );
        if shown.action {
            acts.push(Act::File(FileAct::ReadAgain));
        }
        return;
    }
    if state.setup.is_none() {
        state_view(
            ui,
            ViewState::Loading {
                label: &texts.text("train.recipe.loading"),
                progress: None,
                cancel: false,
            },
        );
        return;
    }
    // What everybody needs comes first: what the model learns from, and for how long.
    state.with_parts(|parts, state| parts.data.recipe_ui(ui, state, ctx));
    let Some(setup) = state.setup.as_mut() else {
        return;
    };
    // Which file it is matters to few; that there is none to start from, to everybody.
    let origin = match &setup.origin {
        Origin::File(path) => expert.then(|| {
            texts.format(
                "train.recipe.from_file",
                &[("path", &text::visible_line(path))],
            )
        }),
        Origin::Defaults(None) if project.recipes.is_empty() => {
            Some(texts.text("train.recipe.defaults_no_file"))
        }
        Origin::Defaults(None) => Some(texts.text("train.recipe.defaults_unread")),
        Origin::Defaults(Some(failure)) => Some(texts.format(
            "train.recipe.defaults_failed",
            &[("code", &text::visible_line(&failure.code))],
        )),
    };

    let show = &state.show;
    setup.follow_lr(ctx.blocks, texts.language());
    let problems = setup.form.check(&project.limits);
    let refused = setup.refused_in_fold(&problems, ctx.blocks);
    page::section(
        ui,
        "basics",
        &texts.text("train.recipe.basics"),
        origin.as_deref(),
        |ui| {
            let steps = RecipeField::Steps;
            let problem = problem_of(&problems, steps, texts);
            let field = field_ui(ui, setup, steps, problem, explain, ctx);
            show.at(Spot::Field(steps), ui, &field);
            if let Some(term) = words_ui(ui, &[words::STEP], texts) {
                acts.push(Act::LookUp(term));
            }
        },
    );
    let places = [
        state.show.spot(),
        blocked.and_then(|reason| state.spot_of(reason, ctx)),
    ];
    let open_now =
        refused || state.misses_card() || places.into_iter().flatten().any(Spot::is_further);
    let title = state.more_title(ctx);
    more_fold(ui, &title, expert, open_now, |ui| {
        further_ui(ui, state, &project, &problems, ctx, acts);
    });
}

/// What the check of the whole recipe found about `field`, if it found something.
fn problem_of(problems: &[(String, Msg)], field: RecipeField, texts: &UiTexts) -> Option<String> {
    let mut found = problems.iter();
    let (_, msg) = found.find(|(name, _)| name == field.name())?;
    Some(text::form_message(texts, msg))
}

/// Draws what a beginner can leave as it is: what the run starts from, the kind of training,
/// several seeds, where it computes, the other fields and blocks, and the limits of the
/// `project`. `problems` is what the check of the whole recipe found.
fn further_ui(
    ui: &mut Ui,
    state: &mut TrainState,
    project: &ProjectInfo,
    problems: &[(String, Msg)],
    ctx: &mut AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let explain = ctx.settings.workspace.explanations;
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    // What a run starts from stands above the kind of training, which sends people up to it.
    state.with_parts(|parts, state| parts.start.recipe_ui(ui, state, ctx));
    kind_ui(ui, state, ctx);
    state.with_parts(|parts, state| parts.seeds.recipe_ui(ui, state, ctx));
    state.with_parts(|parts, state| parts.place.recipe_ui(ui, state, ctx));
    // On another machine the graphics cards of that machine count.
    let cards = state.parts.place.cards();
    let away = cards.is_some();
    // Also after the search was stopped nothing looks for devices any more.
    let devices_failed = !away && matches!(state.devices, Load::Failed(_) | Load::Stopped);
    let devices = cards.or_else(|| state.devices.ready().cloned());
    let Some(setup) = state.setup.as_mut() else {
        return;
    };
    let device_help = texts.text("train.device.help");
    page::section(
        ui,
        "device",
        &texts.text("train.device.title"),
        explain.then_some(device_help.as_str()),
        |ui| {
            let found = Devices {
                found: devices.as_deref(),
                failed: devices_failed,
                away,
            };
            device_ui(ui, setup, &found, ctx, acts);
        },
    );
    let more = texts.text("train.recipe.advanced");
    let hint = texts.text("train.recipe.advanced_hint");
    let refused = setup.refused_in_fold(problems, ctx.blocks);
    let show = &state.show;
    let is_wanted = match show.spot() {
        Some(Spot::LearningRate | Spot::Block(_)) => true,
        Some(Spot::Field(field)) => FOLDED.contains(&field),
        _ => false,
    };
    later_choice(
        ui,
        "train.recipe.advanced",
        (&more, Some(&hint)),
        expert,
        refused || is_wanted,
        |ui| {
            let found = [
                words::SEED,
                words::LEARNING_RATE,
                words::BATCH,
                words::CHECKPOINT,
                words::LOSS,
                words::OPTIMIZER,
                words::SCHEDULE,
            ];
            if let Some(term) = words_ui(ui, &found, texts) {
                acts.push(Act::LookUp(term));
            }
            ui.add_space(theme(ui).metrics().gap_s);
            for field in FOLDED {
                let problem = problem_of(problems, field, texts);
                let shown = field_ui(ui, setup, field, problem, explain, ctx);
                show.at(Spot::Field(field), ui, &shown);
                if field == RecipeField::Seed {
                    lr_ui(ui, setup, show, explain, ctx);
                }
            }
            for slot in SLOTS {
                if !uses_slot(setup.form.recipe(), slot) {
                    continue;
                }
                let spot = Spot::Block(slot);
                match block_ui(ui, setup, slot, explain, ctx) {
                    Some(choice) => show.at(spot, ui, &choice),
                    // Without a choice nothing can come into view.
                    None if show.spot() == Some(spot) => show.forget(),
                    None => {}
                }
                params_ui(ui, setup, slot, &project.limits, expert, ctx);
                for (field, msg) in problems {
                    if field.starts_with(slot.name()) {
                        status_line(ui, Sign::Attention, &text::form_message(texts, msg));
                    }
                }
            }
        },
    );
    limits_ui(ui, &project.limits, project.profile.profile(), ctx);
}

/// One field of the recipe as a parameter field. Returns its input.
fn field_ui(
    ui: &mut Ui,
    setup: &mut Setup,
    field: RecipeField,
    problem: Option<String>,
    explain: bool,
    ctx: &AreaContext<'_>,
) -> Response {
    let texts = ctx.texts;
    let label = texts.text(&format!("train.field.{}", field.name()));
    let summary = if explain {
        texts.text(&format!("train.field_help.{}", field.name()))
    } else {
        String::new()
    };
    let refused = match setup.form.state(field) {
        FormState::Invalid(msg) => Some(text::form_message(texts, msg)),
        _ => problem,
    };
    let mut typed = setup.form.text(field).to_owned();
    let view = FieldView {
        label: &label,
        summary: &summary,
        hint: "",
        state: refused
            .as_deref()
            .map_or(FieldState::Set, FieldState::Invalid),
    };
    let response = param_field(ui, &mut typed, &view);
    if response.changed {
        // A refused text stays in the field with its message; nothing else to do here.
        let _ = setup.form.edit(field, &typed);
    }
    if response.committed {
        setup.form.finish_edit();
    }
    response.response
}

/// The learning rate of the schedule.
fn lr_ui(ui: &mut Ui, setup: &mut Setup, show: &WantedSpot, explain: bool, ctx: &AreaContext<'_>) {
    let texts = ctx.texts;
    let language = texts.language();
    let label = texts.text("train.field.learning_rate");
    let known = learning_rate(&setup.form.recipe().schedule, ctx.blocks);
    if known == LearningRate::Unknown {
        ui.add(Label::new(RichText::new(&label)).selectable(false));
        note(ui, &texts.text("train.recipe.lr_unknown"));
        return;
    }
    let summary = if explain {
        texts.text("train.field_help.learning_rate")
    } else {
        String::new()
    };
    let refused = if known == LearningRate::Missing && setup.lr_text.trim().is_empty() {
        Some(texts.text("train.check.learning_rate_missing"))
    } else {
        setup.lr_refused.then(|| {
            texts.format(
                "train.check.learning_rate",
                &[("text", &text::visible_line(&setup.lr_text))],
            )
        })
    };
    let view = FieldView {
        label: &label,
        summary: &summary,
        hint: "",
        state: refused
            .as_deref()
            .map_or(FieldState::Set, FieldState::Invalid),
    };
    let mut typed = setup.lr_text.clone();
    let response = param_field(ui, &mut typed, &view);
    show.at(Spot::LearningRate, ui, &response.response);
    if response.changed {
        setup.lr_text = typed;
        setup.lr_typed = true;
        setup.lr_refused = !matches!(
            parse_decimal(&setup.lr_text, language),
            Ok(value) if value.is_finite() && value > 0.0
        );
    }
    if response.committed {
        setup.flush_lr(ctx.blocks, language);
        setup.form.finish_edit();
    }
}

/// What the window knows of the devices a run can compute on.
struct Devices<'a> {
    /// The devices, once they are known.
    found: Option<&'a [DeviceInfo]>,
    /// Whether they could not be listed, or the search was stopped.
    failed: bool,
    /// Whether they are those of another machine.
    away: bool,
}

/// The choice of the device, with what the window knows of the devices found.
fn device_ui(
    ui: &mut Ui,
    setup: &mut Setup,
    devices: &Devices<'_>,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let has_gpu = devices
        .found
        .is_some_and(|found| found.iter().any(|d| d.kind == DeviceChoice::Gpu));
    let chosen = setup.form.recipe().device;
    let mut wanted = chosen;
    ui.radio_value(
        &mut wanted,
        DeviceChoice::Cpu,
        texts.text("train.device.cpu"),
    );
    ui.add_enabled_ui(has_gpu || chosen == DeviceChoice::Gpu, |ui| {
        ui.radio_value(
            &mut wanted,
            DeviceChoice::Gpu,
            texts.text("train.device.gpu"),
        );
    });
    if wanted != chosen {
        setup.form.set_device(wanted);
    }
    match devices.found {
        None if devices.failed => {
            note(ui, &texts.text("train.device.failed"));
            if ui.button(texts.text("train.device.read_again")).clicked() {
                acts.push(Act::ReadDevices);
            }
        }
        None => note(ui, &texts.text("train.device.looking")),
        Some(found) => {
            for device in found {
                let key = if device.repeats_exactly {
                    "train.device.repeats"
                } else {
                    "train.device.may_differ"
                };
                note(
                    ui,
                    &texts.format(key, &[("name", &text::visible_line(&device.name))]),
                );
            }
            if chosen == DeviceChoice::Gpu && !has_gpu {
                let content = easylabs_egui_kit::CardContent {
                    severity: Severity::Warning,
                    title: texts.text("train.device.no_gpu_title"),
                    what: texts.text(if devices.away {
                        "train_place.no_card"
                    } else {
                        "train.device.no_gpu"
                    }),
                    why: String::new(),
                    fix: texts.text("train.device.no_gpu_fix"),
                    code: String::new(),
                    technical: String::new(),
                    actions: vec![texts.text("train.fix.use_cpu")],
                };
                if side_card(ui, &content) == Some(0) {
                    acts.push(Act::UseCpu);
                }
            }
        }
    }
}

/// The choice of the block of one slot, among the blocks of its kind that passed their
/// checks, by their titles, those of the project first; what the one chosen does, and what to do
/// about a loss that does not suit the data. Returns the choice, if there is one.
fn block_ui(
    ui: &mut Ui,
    setup: &mut Setup,
    slot: BlockSlot,
    explain: bool,
    ctx: &AreaContext<'_>,
) -> Option<Response> {
    let texts = ctx.texts;
    let label = texts.text(&format!("train.block.{}", slot.name()));
    let current = setup.form.block(slot).clone();
    let mut choices: Vec<&BlockInfo> = ctx
        .blocks
        .iter()
        .filter(|block| {
            block.spec.kind == slot.kind() && matches!(block.acceptance, Acceptance::Passed { .. })
        })
        .collect();
    // Whoever wrote a block looks for it here.
    choices.sort_by_key(|block| !block.is_own());
    if choices.is_empty() {
        ui.add(Label::new(RichText::new(&label)).selectable(false));
        note(
            ui,
            &texts.format(
                "train.block.none_read",
                &[("block", &text::visible_line(current.id.as_str()))],
            ),
        );
        return None;
    }
    let mut picked = None;
    // The one in use has its name even where it is none of the choices.
    let listed = choices.iter().map(|block| &block.spec.id);
    let names = BlockNames::new(listed.chain([&current.id]), ctx.blocks, texts.language());
    let salt = ("train.block", slot.name());
    let id = shown_id(&current.id);
    let shown = names.of(&current.id);
    let choice = choice_box(ui, salt, &label, &shown, Some(&id), |ui| {
        for block in &choices {
            let id = &block.spec.id;
            let mut name = names.of(id);
            if block.is_own() {
                name = texts.format("train.block.own", &[("block", &name)]);
            }
            if block.refuses_tokens {
                name = texts.format("train_loss.in_list", &[("block", &name)]);
            }
            if block_names::entry(ui, *id == current.id, &name, id).clicked() {
                picked = Some(id.clone());
            }
        }
    });
    if let Some(id) = picked {
        setup.use_block(slot, &id, ctx.blocks);
    }
    let used = &setup.form.block(slot).id;
    let Some(block) = ctx.blocks.iter().find(|block| block.spec.id == *used) else {
        return Some(choice);
    };
    if explain {
        page::hint(ui, &block_summary(block, texts.language()));
    }
    if block.refuses_tokens {
        let advice = match &block.spec.source {
            Source::Formula(_) => "train_loss.formula",
            Source::Native | Source::Script(_) => "train_loss.script",
        };
        status_line(ui, Sign::Attention, &texts.text(advice));
    }
    Some(choice)
}

/// The limits the profile in effect sets for a run of this project, as a section.
fn limits_ui(ui: &mut Ui, limits: &Limits, profile: Option<SafetyProfile>, ctx: &AreaContext<'_>) {
    let texts = ctx.texts;
    let name = texts.text(match profile {
        Some(SafetyProfile::Learning) => "profile.learning",
        Some(SafetyProfile::Standard) => "profile.standard",
        Some(SafetyProfile::Free) => "profile.free",
        None => "train.limits.read_only",
    });
    let title = texts.format("train.limits.title", &[("profile", &name)]);
    page::section(ui, "limits", &title, None, |ui| {
        if profile == Some(SafetyProfile::Free) {
            note(ui, &texts.text("train.limits.free"));
            return;
        }
        let count = |value: u64| text::count(texts, value);
        ui.add(
            Label::new(texts.format(
                "train.limits.training",
                &[
                    ("steps", &count(limits.training.max_steps)),
                    ("batch", &count(u64::from(limits.training.max_batch))),
                    ("parameters", &count(limits.training.max_parameters)),
                ],
            ))
            .wrap(),
        );
        ui.add(
            Label::new(texts.format(
                "train.limits.worker",
                &[
                    ("percent", &limits.worker.cpu_percent.to_string()),
                    ("memory", &count(u64::from(limits.worker.memory_mib))),
                ],
            ))
            .wrap(),
        );
        page::hint(ui, &texts.text("profile_note.cap"));
    });
}
