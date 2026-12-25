//! Training with preference pairs (DPO): the model learns from a better and a worse answer.
//! It changes `Recipe::preference`.
//!
//! Whatever the core would refuse about such a run stands in this section before anybody
//! starts it. What the recipe itself shows is said at once; the rest is what the check of the
//! recipe says ([`super::known`]), and a start waits for that answer.

use super::chart::{failure_card, side_card};
use super::dataset::Reading;
use super::kind_lora::{self, graph_of};
use super::known::{Answer, Known, belongs_to_pairs, is_not_offered};
use super::limits::profile_way;
use super::number;
use super::pair_view::{before_and_now, live_on_screen, step_by_step};
use super::parts::TrainPart;
use super::recipe::note;
use super::state::{JobOutcome, TrainState, project_of};
use super::text;
use crate::areas::part::AreaPart;
use crate::dialogs::profile_key;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    FieldState, FieldView, Severity, Sign, ViewState, a11y, page, param_field, slider, state_view,
    status_line, theme,
};
use easylabs_ir::{PreferenceSpec, Recipe, SafetyProfile};
use easylabs_workbench::{
    ActionId, Area, Arrangement, Milestone, Msg, RunId, TaskId, parse_decimal,
};
use egui::{Checkbox, Label, RichText, Slider, Ui};
use std::sync::Arc;

/// Whether the window offers this kind of training ([`super::kind`]).
pub(super) const OFFERED: bool = true;

/// How closely the model is held to what it was when somebody chooses this kind.
const USUAL_BETA: f64 = 0.1;
/// How far one step of the slider moves β.
const BETA_STEP: f64 = 0.05;
/// How many datasets are named at once.
const NAMES_SHOWN: usize = 3;
/// The block that spreads a model over experts; pairs are not offered for it.
const ROUTER: &str = "std.moe_router";
/// One line of a file with pairs.
const LINE_OF_PAIRS: &str = r#"{"prompt": "...", "chosen": "...", "rejected": "..."}"#;

/// β as it is typed, kept while the recipe states `value`.
#[derive(Debug)]
struct Typed {
    text: String,
    value: f64,
    /// Whether the text is refused; `value` is then the one before it.
    refused: bool,
}

/// The settings of this kind of training. Its place in the recipe is below the choice of the
/// kind, while the recipe is of this kind.
#[derive(Default)]
pub(super) struct DpoPart {
    /// Whether the area was in front in the last frame.
    in_front: bool,
    /// The names of the datasets that hold pairs.
    pairs: Reading<Vec<String>>,
    beta: Option<Typed>,
}

/// What the person did in the section this frame.
enum Act {
    AddPairs,
    ReadPairs,
    /// With an adapter, or without one.
    Adapter(bool),
    /// β, while it is moved or typed.
    Beta(f64),
    /// β as it is when somebody chooses this kind.
    UsualBeta,
    /// What was moved or typed is one step.
    Done,
    CheckAgain,
}

/// Fills the preferences of the recipe with careful values: the user chose this kind. With an
/// adapter the model itself stays as it is, whatever the profile asks for.
pub(super) fn choose(recipe: &mut Recipe, ctx: &AreaContext<'_>) {
    recipe.preference = Some(PreferenceSpec { beta: USUAL_BETA });
    kind_lora::choose(recipe, ctx);
    if let Some(open) = &ctx.state.project {
        // A pair is two rows of a batch.
        let most = open.info.limits.training.max_batch / 2;
        recipe.batch = recipe.batch.min(most.max(1));
    }
}

/// The profile in effect, or the strictest one while that is open.
fn profile_of(ctx: &AreaContext<'_>) -> SafetyProfile {
    ctx.state
        .project
        .as_ref()
        .and_then(|open| open.info.profile.profile())
        .unwrap_or(SafetyProfile::Learning)
}

/// Whether β can be `beta` at all.
fn is_usable(beta: f64) -> bool {
    beta.is_finite() && beta > 0.0
}

/// Whether `profile` allows `beta`.
fn is_allowed(beta: f64, profile: SafetyProfile) -> bool {
    let bounds = profile.beginner_bounds();
    (bounds.beta_min..=bounds.beta_max).contains(&beta)
}

/// Whether the graph of `recipe`, if it is read, spreads its work over experts.
fn has_router(recipe: &Recipe, known: &Known) -> bool {
    graph_of(recipe, known)
        .is_some_and(|graph| graph.nodes.iter().any(|node| node.block.as_str() == ROUTER))
}

/// The place of the slider that is closest to `beta`, for a slider that begins at `least`.
fn on_slider(beta: f64, least: f64) -> f64 {
    let place = least + ((beta - least) / BETA_STEP).round() * BETA_STEP;
    (place * 100.0).round() / 100.0
}

/// What the kind means, by one pair, and the name of the method.
fn example_ui(ui: &mut Ui, texts: &UiTexts) {
    page::subheading(ui, &texts.text("dpo.example"));
    note(ui, &texts.text("dpo.example_prompt"));
    status_line(ui, Sign::Done, &texts.text("dpo.example_chosen"));
    status_line(ui, Sign::Problem, &texts.text("dpo.example_rejected"));
    ui.add_space(theme(ui).metrics().gap_xs);
    page::hint(ui, &texts.text("dpo.method"));
}

/// Whether the model itself stays as it is, to choose where the profile leaves the choice.
fn adapter_ui(ui: &mut Ui, recipe: &Recipe, ctx: &AreaContext<'_>, acts: &mut Vec<Act>) {
    let texts = ctx.texts;
    let profile = profile_of(ctx);
    let needed = profile.beginner_bounds().preference_needs_adapter;
    let mut on = recipe.adapter.is_some();
    let (sign, key) = match (needed, on) {
        (true, true) => (Sign::Done, "dpo.adapter_needed"),
        (true, false) => (Sign::Attention, "dpo.adapter_missing"),
        (false, true) => (Sign::Done, "dpo.adapter_on"),
        (false, false) => (Sign::Hint, "dpo.adapter_off"),
    };
    let line = texts.format(key, &[("profile", &texts.text(profile_key(profile)))]);
    let label = texts.text("dpo.adapter");
    let ticked = ui.add_enabled(!(needed && on), Checkbox::new(&mut on, label.as_str()));
    a11y::name(ui.ctx(), ticked.id, &label, Some(&line));
    status_line(ui, sign, &line);
    if ticked.changed() {
        acts.push(Act::Adapter(on));
    }
}

impl DpoPart {
    fn read_pairs(&mut self, ctx: &AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let task = ctx
            .tasks
            .spawn(Msg::new("dpo.task_pairs"), true, move |task| {
                core.preference_datasets(&project, task)
            });
        self.pairs.start(task);
    }

    /// The text refused in the field of β, while the recipe states `beta`.
    fn refused_text(&self, beta: f64) -> Option<&str> {
        self.beta
            .as_ref()
            .filter(|typed| typed.refused && typed.value == beta)
            .map(|typed| typed.text.as_str())
    }

    /// Whether the recipe itself shows that its preferences would be refused, whatever its
    /// graph is.
    fn is_refused(
        &self,
        recipe: &Recipe,
        preference: &PreferenceSpec,
        ctx: &AreaContext<'_>,
    ) -> bool {
        let beta = preference.beta;
        let profile = profile_of(ctx);
        let needed = profile.beginner_bounds().preference_needs_adapter;
        self.refused_text(beta).is_some()
            || !is_usable(beta)
            || !is_allowed(beta, profile)
            || (needed && recipe.adapter.is_none())
    }

    /// Everything a run on pairs needs, each with whether it is there.
    fn needs_ui(
        &self,
        ui: &mut Ui,
        recipe: &Recipe,
        known: &Known,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) {
        let texts = ctx.texts;
        page::subheading(ui, &texts.text("dpo.needs"));
        let (sign, key) = if recipe.start.is_some() {
            (Sign::Done, "dpo.start_chosen")
        } else {
            (Sign::Attention, "dpo.start_missing")
        };
        status_line(ui, sign, &texts.text(key));
        self.pairs_ui(ui, recipe, known, texts, acts);
        adapter_ui(ui, recipe, ctx, acts);
        if has_router(recipe, known) {
            let line = texts.format("dpo.router", &[("block", ROUTER)]);
            status_line(ui, Sign::Attention, &line);
        }
    }

    /// Whether the recipe names a dataset with pairs, and where to get one.
    fn pairs_ui(
        &self,
        ui: &mut Ui,
        recipe: &Recipe,
        known: &Known,
        texts: &UiTexts,
        acts: &mut Vec<Act>,
    ) {
        if let Some(failure) = &self.pairs.failure {
            if is_not_offered(failure) {
                status_line(ui, Sign::Hint, &texts.text("dpo.pairs_unknown"));
                return;
            }
            let content = failure_card(
                texts,
                Severity::Error,
                texts.text("dpo.pairs_failed"),
                failure,
                vec![texts.text("dpo.pairs_again")],
            );
            if side_card(ui, &content) == Some(0) {
                acts.push(Act::ReadPairs);
            }
            return;
        }
        let running = self.pairs.is_running();
        let names = self.pairs.value.as_deref();
        if known.holds_pairs(&recipe.data) == Some(true) {
            let name = std::path::Path::new(&recipe.data)
                .file_stem()
                .map(|stem| text::visible_line(&stem.to_string_lossy()))
                .unwrap_or_default();
            let line = texts.format("dpo.pairs_chosen", &[("name", &name)]);
            status_line(ui, Sign::Done, &line);
            if known.holds_back == Some(false) {
                let button = texts.text("data.hold_out.start");
                let line = texts.format("dpo.none_held_out", &[("button", &button)]);
                status_line(ui, Sign::Hint, &line);
            }
        } else if let Some(names) = names.filter(|names| !names.is_empty()) {
            let line = texts.format("dpo.pairs_choose", &[("names", &names_line(names, texts))]);
            status_line(ui, Sign::Attention, &line);
        } else if running {
            state_view(
                ui,
                ViewState::Loading {
                    label: &texts.text("dpo.pairs_loading"),
                    progress: None,
                    cancel: false,
                },
            );
        } else if names.is_some() {
            status_line(ui, Sign::Attention, &texts.text("dpo.pairs_none"));
            if ui.button(texts.text("dpo.pairs_add")).clicked() {
                acts.push(Act::AddPairs);
            }
        } else {
            note(ui, &texts.text("dpo.pairs_stopped"));
            if ui.button(texts.text("dpo.pairs_again")).clicked() {
                acts.push(Act::ReadPairs);
            }
        }
    }

    /// How closely the model is held to what it was: a slider over the values that make sense
    /// for a beginner, and what is wrong with the value there is.
    fn beta_ui(&self, ui: &mut Ui, beta: f64, ctx: &AreaContext<'_>, acts: &mut Vec<Act>) {
        let texts = ctx.texts;
        let language = texts.language();
        let written = |value: f64| number::editable(value, language);
        let shown = written(beta);
        let usual = written(USUAL_BETA);
        page::subheading(ui, &texts.text("dpo.beta_title"));
        let range = SafetyProfile::Learning.beginner_bounds();
        let (least, most) = (range.beta_min, range.beta_max);
        let on_it = is_allowed(beta, SafetyProfile::Learning);
        if on_it {
            // The slider rounds the value it is given, so it gets one it leaves alone: only
            // what the person moves changes the recipe.
            let place = on_slider(beta, least);
            let mut moved = place;
            let control = Slider::new(&mut moved, least..=most)
                .step_by(BETA_STEP)
                .max_decimals(2)
                .text(texts.text("dpo.beta"));
            let response = slider(ui, control, &shown);
            if (moved - place).abs() > BETA_STEP / 2.0 {
                acts.push(Act::Beta(moved));
            }
            if response.drag_stopped() || response.lost_focus() {
                acts.push(Act::Done);
            }
        }
        if ctx.settings.workspace.explanations {
            page::hint(ui, &texts.format("dpo.beta_hint", &[("usual", &usual)]));
        }
        let profile = profile_of(ctx);
        let wrong = self
            .refused_text(beta)
            .or((!is_usable(beta)).then_some(shown.as_str()));
        if let Some(wrong) = wrong {
            let line = texts.format("dpo.beta_refused", &[("text", &text::visible_line(wrong))]);
            status_line(ui, Sign::Attention, &line);
        } else if !is_allowed(beta, profile) {
            let bounds = profile.beginner_bounds();
            let line = texts.format(
                "dpo.beta_outside",
                &[
                    ("beta", &shown),
                    ("profile", &texts.text(profile_key(profile))),
                    ("min", &written(bounds.beta_min)),
                    ("max", &written(bounds.beta_max)),
                ],
            );
            status_line(ui, Sign::Attention, &line);
            let project = ctx.state.project.as_ref().map(|open| &open.info);
            let way = project
                .and_then(|project| profile_way(project, ctx, |profile| is_allowed(beta, profile)));
            if let Some(way) = way {
                status_line(ui, Sign::Hint, &way);
            }
        } else if !on_it {
            let line = texts.format(
                "dpo.beta_typed",
                &[
                    ("beta", &shown),
                    ("min", &written(least)),
                    ("max", &written(most)),
                ],
            );
            note(ui, &line);
        }
        if !on_it || wrong.is_some() {
            let label = texts.format("dpo.beta_reset", &[("usual", &usual)]);
            if ui.button(label).clicked() {
                acts.push(Act::UsualBeta);
            }
        }
    }

    /// What a beginner does not need: β as a number, how many pairs a step learns from, and
    /// how a file with pairs is written.
    fn more_ui(
        &mut self,
        ui: &mut Ui,
        recipe: &Recipe,
        beta: f64,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) {
        let texts = ctx.texts;
        let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
        let title = texts.text("dpo.more");
        page::fold(ui, "train.dpo.more", &title, expert, |ui| {
            self.beta_field(ui, beta, texts, acts);
            let line = texts.format(
                "dpo.batch",
                &[
                    ("count", &text::count(texts, u64::from(recipe.batch))),
                    ("field", &texts.text("train.field.batch")),
                    ("advanced", &texts.text("train.recipe.advanced")),
                ],
            );
            note(ui, &line);
            ui.add_space(theme(ui).metrics().gap_s);
            note(ui, &texts.text("dpo.format"));
            ui.add(Label::new(RichText::new(LINE_OF_PAIRS).monospace()).wrap());
        });
    }

    /// The field for a β the slider does not have.
    fn beta_field(&mut self, ui: &mut Ui, beta: f64, texts: &UiTexts, acts: &mut Vec<Act>) {
        let language = texts.language();
        let typed = self.beta.take().filter(|typed| typed.value == beta);
        let mut shown = typed.as_ref().map_or_else(
            || number::editable(beta, language),
            |typed| typed.text.clone(),
        );
        let refused = typed
            .as_ref()
            .is_some_and(|typed| typed.refused)
            .then(|| texts.format("dpo.beta_refused", &[("text", &text::visible_line(&shown))]));
        let label = texts.text("dpo.beta_number");
        let hint = texts.text("dpo.beta_number_hint");
        let view = FieldView {
            label: &label,
            summary: &hint,
            hint: "",
            state: refused
                .as_deref()
                .map_or(FieldState::Set, FieldState::Invalid),
        };
        let response = param_field(ui, &mut shown, &view);
        self.beta = typed;
        if response.changed {
            let read = parse_decimal(&shown, language)
                .ok()
                .filter(|value| is_usable(*value));
            self.beta = Some(Typed {
                text: shown,
                value: read.unwrap_or(beta),
                refused: read.is_none(),
            });
            if let Some(value) = read {
                acts.push(Act::Beta(value));
            }
        }
        if response.committed {
            acts.push(Act::Done);
        }
    }

    /// What the check of the recipe says about the pairs.
    fn check_ui(ui: &mut Ui, recipe: &Recipe, known: &Known, texts: &UiTexts, acts: &mut Vec<Act>) {
        match known.answer(recipe) {
            Answer::Fits(_) => {
                status_line(ui, Sign::Done, &texts.text("dpo.fits"));
            }
            Answer::Checking => note(ui, &texts.text("dpo.checking")),
            Answer::Stopped => {
                note(ui, &texts.text("dpo.check_stopped"));
                if ui.button(texts.text("start_weights.check_again")).clicked() {
                    acts.push(Act::CheckAgain);
                }
            }
            Answer::Refused(failure) if belongs_to_pairs(recipe, failure) => {
                let content = failure_card(
                    texts,
                    Severity::Error,
                    texts.text("dpo.refused"),
                    failure,
                    vec![texts.text("start_weights.check_again")],
                );
                if side_card(ui, &content) == Some(0) {
                    acts.push(Act::CheckAgain);
                }
            }
            // The adapter or what the recipe starts from says it.
            Answer::Refused(_) | Answer::Open | Answer::NotOffered => {}
        }
    }

    /// Does what the person did.
    fn act(&mut self, act: Act, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        match act {
            // The area Data comes to the front and asks for the file.
            Act::AddPairs => ctx.request(ShellRequest::Run(ActionId::ImportDataset)),
            Act::ReadPairs => {
                self.pairs.failure = None;
                self.read_pairs(ctx);
            }
            Act::CheckAgain => state.known.check_again(),
            Act::Adapter(_) | Act::Beta(_) | Act::UsualBeta | Act::Done => {
                let Some(setup) = &mut state.setup else {
                    return;
                };
                match act {
                    Act::Adapter(true) => {
                        setup.form.adjust(|recipe| kind_lora::choose(recipe, ctx));
                    }
                    Act::Adapter(false) => setup.form.adjust(|recipe| recipe.adapter = None),
                    Act::Beta(beta) => setup.form.adjust_on(|recipe| {
                        recipe.preference = Some(PreferenceSpec { beta });
                    }),
                    Act::UsualBeta => {
                        // A text refused in the field goes too.
                        self.beta = None;
                        setup.form.adjust(|recipe| {
                            recipe.preference = Some(PreferenceSpec { beta: USUAL_BETA });
                        });
                    }
                    _ => setup.form.finish_edit(),
                }
            }
        }
    }
}

/// The first of `names`, and how many there are besides.
fn names_line(names: &[String], texts: &UiTexts) -> String {
    let first: Vec<String> = names
        .iter()
        .take(NAMES_SHOWN)
        .map(|name| text::visible_line(name))
        .collect();
    let first = first.join(", ");
    match names.len().saturating_sub(NAMES_SHOWN) {
        0 => first,
        more => texts.format(
            "dpo.pairs_more",
            &[("names", &first), ("count", &more.to_string())],
        ),
    }
}

impl AreaPart<TrainState> for DpoPart {
    fn forget(&mut self) {
        self.pairs.cancel();
        *self = Self::default();
    }

    fn update(&mut self, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        self.pairs.poll();
        let in_front = ctx.state.area == Area::Train;
        if in_front && !self.in_front {
            // A file with pairs may have been added in the area Data.
            self.read_pairs(ctx);
        }
        self.in_front = in_front;
        if state.known.pairs != self.pairs.value {
            state.known.pairs.clone_from(&self.pairs.value);
        }
        state.known.pairs_stale = self.pairs.is_running();
        let of_this_kind = state
            .setup
            .as_ref()
            .is_some_and(|setup| setup.form.recipe().preference.is_some());
        if !of_this_kind {
            self.beta = None;
        }
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        let is_it = self.pairs.cancel_if(task);
        if is_it {
            // What was read before may miss a dataset added since.
            self.pairs.value = None;
        }
        is_it
    }

    fn is_busy(&self) -> bool {
        self.pairs.is_running()
    }
}

impl TrainPart for DpoPart {
    fn recipe_ui(&mut self, ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        let Some(recipe) = state
            .setup
            .as_ref()
            .map(|setup| setup.form.recipe().clone())
        else {
            return;
        };
        let Some(preference) = &recipe.preference else {
            return;
        };
        let texts = ctx.texts;
        let explain = ctx.settings.workspace.explanations;
        let hint = texts.text("dpo.hint");
        let mut acts = Vec::new();
        page::section(
            ui,
            "dpo",
            &texts.text("dpo.title"),
            explain.then_some(hint.as_str()),
            |ui| {
                let gap = theme(ui).metrics().gap_m;
                if explain {
                    example_ui(ui, texts);
                    ui.add_space(gap);
                }
                self.needs_ui(ui, &recipe, &state.known, ctx, &mut acts);
                // The reasons above come first; the check would only say one of them again.
                let clear = recipe.start.is_some()
                    && !self.is_refused(&recipe, preference, ctx)
                    && !has_router(&recipe, &state.known)
                    && state.known.holds_pairs(&recipe.data) != Some(false);
                if clear {
                    Self::check_ui(ui, &recipe, &state.known, texts, &mut acts);
                }
                ui.add_space(gap);
                self.beta_ui(ui, preference.beta, ctx, &mut acts);
                self.more_ui(ui, &recipe, preference.beta, ctx, &mut acts);
            },
        );
        for act in acts {
            self.act(act, state, ctx);
        }
    }

    fn run_ui(&mut self, ui: &mut Ui, state: &TrainState, ctx: &AreaContext<'_>) {
        if let Some(pairs) = live_on_screen(state).and_then(|live| live.pairs()) {
            before_and_now(ui, pairs, ctx.texts);
        }
    }

    fn curve_ui(&mut self, ui: &mut Ui, state: &TrainState, ctx: &AreaContext<'_>) {
        if let Some(live) = live_on_screen(state)
            && let Some(pairs) = live.pairs()
        {
            step_by_step(ui, live, pairs, ctx);
        }
    }

    fn start_blocked(&self, state: &TrainState, ctx: &AreaContext<'_>) -> Option<&'static str> {
        let recipe = state.setup.as_ref()?.form.recipe();
        let preference = recipe.preference.as_ref()?;
        if self.is_refused(recipe, preference, ctx) {
            return Some("dpo.blocked");
        }
        // The rest is about the graph file. With changes on screen that it lacks, it is
        // replaced before the start and looked at again then.
        if state.saves_first(ctx) {
            return None;
        }
        let refused = has_router(recipe, &state.known)
            || state
                .standing_refusal(recipe, ctx)
                .is_some_and(|failure| belongs_to_pairs(recipe, failure));
        if refused {
            return Some("dpo.blocked");
        }
        (state.known.answer(recipe) == Answer::Checking).then_some("dpo.blocked_checking")
    }

    fn job_ended(
        &mut self,
        _run: &RunId,
        outcome: &JobOutcome,
        state: &mut TrainState,
        ctx: &mut AreaContext<'_>,
    ) {
        let on_pairs = live_on_screen(state).is_some_and(|live| live.pairs().is_some());
        if *outcome == JobOutcome::Finished && on_pairs {
            ctx.state.reach(Milestone::TrainedWithPreferences);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A β between two places of the slider stays as it is until somebody moves it.
    #[test]
    fn the_place_on_the_slider_is_one_the_slider_does_not_round() {
        for (beta, place) in [
            (0.05, 0.05),
            (0.1, 0.1),
            (0.12, 0.1),
            (0.15, 0.15),
            (2.0, 2.0),
        ] {
            assert_eq!(on_slider(beta, 0.05), place, "{beta}");
        }
        for step in 0..40 {
            let place = on_slider(0.05 + f64::from(step) * BETA_STEP, 0.05);
            assert_eq!(on_slider(place, 0.05), place);
        }
    }

    #[test]
    fn beta_is_a_number_over_zero_inside_what_the_profile_allows() {
        for beta in [0.0, -0.1, f64::NAN, f64::INFINITY] {
            assert!(!is_usable(beta), "{beta}");
        }
        assert!(is_allowed(USUAL_BETA, SafetyProfile::Learning));
        assert!(!is_allowed(0.04, SafetyProfile::Learning));
        assert!(!is_allowed(2.5, SafetyProfile::Learning));
        assert!(is_allowed(2.5, SafetyProfile::Standard));
    }
}
