//! Training with LoRA: the model stays as it is and a small addition learns.
//! It changes `Recipe::adapter`.
//!
//! What is adapted is chosen by what it does ([`AdapterChoice`]); the targets themselves are
//! made from the graph once it is read, also anew when the recipe gets another graph. Names of
//! tensors, the scale and the list of matrices stand in the expert arrangement. How many
//! numbers train is what the core counts ([`super::known`]), never a guess of the window.

use super::chart::{explained_card, side_card};
use super::choice_box::choice_box;
use super::known::{Answer, Known, belongs_to_adapter, is_about_recipe};
use super::limits::profile_way;
use super::number;
use super::parts::TrainPart;
use super::recipe::note;
use super::state::{JobOutcome, Setup, TrainState};
use super::text;
use crate::areas::block_names::{self, BlockNames, shown_id};
use crate::areas::data::size_text;
use crate::areas::part::AreaPart;
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::{
    CardContent, FieldState, FieldView, Severity, Sign, page, param_field, slider, status_line,
    theme,
};
use easylabs_ir::{
    BlockId, Event, Graph, LoraSpec, LoraTarget, Recipe, RunFileKind, SafetyProfile,
};
use easylabs_workbench::{
    AdapterChoice, Arrangement, CoreFailure, Milestone, RecipeCheck, RunId, parse_decimal,
    usual_adapter, usual_alpha,
};
use egui::{RadioButton, Slider, Ui};

/// Whether the window offers this kind of training ([`super::kind`]).
pub(super) const OFFERED: bool = true;

/// The highest rank the slider gives where the profile sets no bound; a higher one can be
/// typed in the expert arrangement.
const SLIDER_RANK: u32 = 64;

/// A number as it is typed, kept while the recipe states `value`.
#[derive(Debug, Clone)]
struct Typed {
    text: String,
    value: f64,
    /// Whether the text is refused; `value` is then the one before it.
    refused: bool,
}

/// What the log of a run says about its adapter.
#[derive(Debug)]
struct Seen {
    run: RunId,
    /// The numbers that train and those that stay.
    numbers: Option<(u64, u64)>,
    /// The file of the trained adapter and its size.
    file: Option<(String, u64)>,
}

/// The targets the choice of a person gave for one graph.
#[derive(Debug)]
struct Fitted {
    graph: String,
    choice: AdapterChoice,
    targets: Vec<LoraTarget>,
}

/// The settings of this kind of training. Its place in the recipe is below the choice of the
/// kind, while the recipe is of this kind.
#[derive(Debug, Default)]
pub(super) struct LoraPart {
    rank: Option<Typed>,
    alpha: Option<Typed>,
    fitted: Option<Fitted>,
    seen: Option<Seen>,
    /// The run that finished last, until it is known whether it had an adapter.
    finished: Option<RunId>,
}

/// What the person did in the section this frame.
enum Act {
    /// The targets, as one step for undo.
    Targets(Vec<LoraTarget>),
    /// The targets while a name is typed.
    Typing(Vec<LoraTarget>),
    /// The rank, while it is moved or typed.
    Rank(u32),
    Alpha(f64),
    /// What was moved or typed is one step.
    Done,
    CheckAgain,
}

/// Fills the adapter of the recipe with careful values: the user chose this kind. The targets
/// come with the graph ([`LoraPart::fit`]).
pub(super) fn choose(recipe: &mut Recipe, ctx: &AreaContext<'_>) {
    recipe.adapter = Some(usual_adapter(max_rank(ctx)));
}

/// The highest rank the profile in effect allows.
fn max_rank(ctx: &AreaContext<'_>) -> u32 {
    ctx.state
        .project
        .as_ref()
        .and_then(|open| open.info.profile.profile())
        .unwrap_or(SafetyProfile::Learning)
        .beginner_bounds()
        .max_adapter_rank
}

/// The share `part` has in `whole`, in percent.
fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        100.0 * part as f64 / whole as f64
    }
}

/// "trains 512 of 20,512 numbers (2.496 %)" as the arguments of a text.
fn numbers_line(key: &str, trainable: u64, total: u64, texts: &UiTexts) -> String {
    texts.format(
        key,
        &[
            ("trained", &text::count(texts, trainable)),
            ("total", &text::count(texts, total)),
            ("percent", &text::value(texts, percent(trainable, total))),
        ],
    )
}

/// The keys of the name of `choice` and of the sentence that explains it.
fn choice_keys(choice: AdapterChoice) -> (&'static str, &'static str) {
    match choice {
        AdapterChoice::QueryValue => ("lora.query_value", "lora.query_value_hint"),
        AdapterChoice::AllAttention => ("lora.all_attention", "lora.all_attention_hint"),
        AdapterChoice::AllLinear => ("lora.all_linear", "lora.all_linear_hint"),
    }
}

/// The graph of `recipe`, once it is read.
pub(super) fn graph_of<'a>(recipe: &Recipe, known: &'a Known) -> Option<&'a Graph> {
    known
        .graph
        .as_ref()
        .filter(|(path, _)| *path == recipe.graph)
        .map(|(_, graph)| &**graph)
}

impl LoraPart {
    /// Gives the adapter the targets that belong to the graph of the recipe: the usual ones
    /// while it has none, and the same choice again when the recipe got another graph.
    /// Targets a person wrote stay as they are.
    fn fit(&mut self, setup: &mut Setup, known: &Known) {
        let recipe = setup.form.recipe();
        let (Some(adapter), Some(graph)) = (&recipe.adapter, graph_of(recipe, known)) else {
            return;
        };
        let before = self
            .fitted
            .as_ref()
            .filter(|fitted| fitted.graph != recipe.graph && fitted.targets == adapter.targets);
        let choice = if adapter.targets.is_empty() {
            Some(AdapterChoice::usual(graph))
        } else if let Some(before) = before {
            Some(before.choice)
        } else {
            AdapterChoice::of(&adapter.targets, graph)
        };
        let Some(choice) = choice else {
            self.fitted = None;
            return;
        };
        let mut fitted = Fitted {
            graph: recipe.graph.clone(),
            choice,
            targets: choice.targets(graph),
        };
        if fitted.targets.is_empty() {
            fitted.choice = AdapterChoice::usual(graph);
            fitted.targets = fitted.choice.targets(graph);
        }
        if fitted.targets != adapter.targets {
            let targets = fitted.targets.clone();
            setup.complete(|recipe| {
                if let Some(adapter) = &mut recipe.adapter {
                    adapter.targets = targets;
                }
            });
        }
        self.fitted = Some(fitted);
    }

    /// What is adapted, by name; in the expert arrangement also target by target.
    fn targets_ui(
        &self,
        ui: &mut Ui,
        adapter: &LoraSpec,
        graph: Option<&Graph>,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) {
        let texts = ctx.texts;
        page::subheading(ui, &texts.text("lora.targets"));
        let Some(graph) = graph else {
            note(ui, &texts.text("lora.no_graph"));
            return;
        };
        let chosen = AdapterChoice::of(&adapter.targets, graph);
        let mut before = Vec::new();
        for choice in AdapterChoice::ALL {
            let (name, hint) = choice_keys(choice);
            let targets = choice.targets(graph);
            let on = chosen == Some(choice);
            // Why it cannot be chosen: there is no such matrix, or none besides those of the
            // choice above.
            let closed = if targets.is_empty() && choice == AdapterChoice::AllLinear {
                Some("lora.no_matrix")
            } else if targets.is_empty() {
                Some("lora.no_attention")
            } else if targets == before {
                Some("lora.same")
            } else {
                None
            };
            let radio = ui.add_enabled(
                on || closed.is_none(),
                RadioButton::new(on, texts.text(name)),
            );
            if let Some(closed) = closed {
                page::hint(ui, &texts.text(closed));
            } else if ctx.settings.workspace.explanations {
                page::hint(ui, &texts.text(hint));
            }
            if radio.clicked() && !on {
                acts.push(Act::Targets(targets.clone()));
            }
            before = targets;
        }
        if chosen.is_none() && !adapter.targets.is_empty() {
            status_line(ui, Sign::Hint, &texts.text("lora.own_targets"));
        }
        // The last choice is every matrix there is.
        if before.is_empty() && adapter.targets.is_empty() {
            status_line(ui, Sign::Attention, &texts.text("lora.nothing_known"));
        }
    }

    /// The rank: a slider, or a field for people who want to type it or whose recipe names
    /// one the slider does not have.
    fn rank_ui(
        &mut self,
        ui: &mut Ui,
        adapter: &LoraSpec,
        expert: bool,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) {
        let texts = ctx.texts;
        let limit = max_rank(ctx);
        let label = texts.text("lora.rank");
        let hint = texts.text("lora.rank_hint");
        let most = limit.min(SLIDER_RANK);
        if !expert && (1..=most).contains(&adapter.rank) {
            let mut rank = adapter.rank;
            let control = Slider::new(&mut rank, 1..=most).text(label);
            let response = slider(ui, control, &adapter.rank.to_string());
            if ctx.settings.workspace.explanations {
                page::hint(ui, &hint);
            }
            if rank != adapter.rank {
                acts.push(Act::Rank(rank));
            }
            if response.drag_stopped() || response.lost_focus() {
                acts.push(Act::Done);
            }
            return;
        }
        let value = f64::from(adapter.rank);
        let typed = self.rank.take().filter(|typed| typed.value == value);
        let mut shown = typed
            .as_ref()
            .map_or_else(|| adapter.rank.to_string(), |typed| typed.text.clone());
        let refused = if typed.as_ref().is_some_and(|typed| typed.refused) || adapter.rank == 0 {
            Some(texts.text("lora.rank_refused"))
        } else if adapter.rank > limit {
            Some(texts.format("lora.rank_over", &[("limit", &limit.to_string())]))
        } else {
            None
        };
        let response = param_field(
            ui,
            &mut shown,
            &field_view(&label, &hint, refused.as_deref()),
        );
        self.rank = typed;
        if response.changed {
            let read = shown.trim().parse::<u32>().ok().filter(|rank| *rank > 0);
            self.rank = Some(Typed {
                text: shown,
                value: read.map_or(value, f64::from),
                refused: read.is_none(),
            });
            if let Some(rank) = read {
                acts.push(Act::Rank(rank));
            }
        }
        if response.committed {
            acts.push(Act::Done);
        }
    }

    /// The scale, for people who want another than the one that goes with the rank.
    fn alpha_ui(
        &mut self,
        ui: &mut Ui,
        adapter: &LoraSpec,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) {
        let texts = ctx.texts;
        let language = texts.language();
        let typed = self
            .alpha
            .take()
            .filter(|typed| typed.value == adapter.alpha);
        let mut shown = typed.as_ref().map_or_else(
            || number::editable(adapter.alpha, language),
            |typed| typed.text.clone(),
        );
        let is_usable = |alpha: f64| alpha.is_finite() && alpha > 0.0;
        let refused = (typed.as_ref().is_some_and(|typed| typed.refused)
            || !is_usable(adapter.alpha))
        .then(|| texts.text("lora.alpha_refused"));
        let label = texts.text("lora.alpha");
        let hint = texts.text("lora.alpha_hint");
        let response = param_field(
            ui,
            &mut shown,
            &field_view(&label, &hint, refused.as_deref()),
        );
        self.alpha = typed;
        if response.changed {
            let read = parse_decimal(&shown, language)
                .ok()
                .filter(|alpha| is_usable(*alpha));
            self.alpha = Some(Typed {
                text: shown,
                value: read.unwrap_or(adapter.alpha),
                refused: read.is_none(),
            });
            if let Some(alpha) = read {
                acts.push(Act::Alpha(alpha));
            }
        }
        if response.committed {
            acts.push(Act::Done);
        }
    }

    /// Does what the person did.
    fn act(&mut self, act: Act, state: &mut TrainState) {
        if let Act::CheckAgain = act {
            state.known.check_again();
            return;
        }
        let Some(setup) = &mut state.setup else {
            return;
        };
        let form = &mut setup.form;
        match act {
            Act::Targets(targets) => form.adjust(|recipe| {
                if let Some(adapter) = &mut recipe.adapter {
                    adapter.targets = targets;
                }
            }),
            Act::Typing(targets) => form.adjust_on(|recipe| {
                if let Some(adapter) = &mut recipe.adapter {
                    adapter.targets = targets;
                }
            }),
            Act::Rank(rank) => form.adjust_on(|recipe| {
                if let Some(adapter) = &mut recipe.adapter {
                    // A scale a person chose stays; the usual one goes with the rank.
                    if adapter.alpha == usual_alpha(adapter.rank) {
                        adapter.alpha = usual_alpha(rank);
                    }
                    adapter.rank = rank;
                }
            }),
            Act::Alpha(alpha) => form.adjust_on(|recipe| {
                if let Some(adapter) = &mut recipe.adapter {
                    adapter.alpha = alpha;
                }
            }),
            Act::Done => form.finish_edit(),
            Act::CheckAgain => {}
        }
    }

    /// Whether a number typed is refused while the recipe states another.
    fn is_refused(&self, adapter: &LoraSpec) -> bool {
        let refused = |typed: &Option<Typed>, value: f64| {
            typed
                .as_ref()
                .is_some_and(|typed| typed.refused && typed.value == value)
        };
        refused(&self.rank, f64::from(adapter.rank)) || refused(&self.alpha, adapter.alpha)
    }
}

/// A field called `label` with its help and what is wrong with its text.
fn field_view<'a>(label: &'a str, hint: &'a str, refused: Option<&'a str>) -> FieldView<'a> {
    FieldView {
        label,
        summary: hint,
        hint: "",
        state: refused.map_or(FieldState::Set, FieldState::Invalid),
    }
}

/// Every target with its pattern and its block, to change, remove and add; the last one
/// stays, since an adapter needs one.
fn own_targets_ui(
    ui: &mut Ui,
    adapter: &LoraSpec,
    graph: Option<&Graph>,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    page::hint(ui, &texts.text("lora.own_hint"));
    let mut blocks: Vec<&BlockId> = graph
        .iter()
        .flat_map(|graph| graph.nodes.iter().map(|node| &node.block))
        .collect();
    blocks.sort_unstable_by(|one, other| one.as_str().cmp(other.as_str()));
    blocks.dedup();
    let changed = |index: usize, change: &dyn Fn(&mut LoraTarget)| {
        let mut targets = adapter.targets.clone();
        if let Some(target) = targets.get_mut(index) {
            change(target);
        }
        targets
    };
    let any = texts.text("lora.any_block");
    // A target can name a block that the graph does not have.
    let named = adapter
        .targets
        .iter()
        .filter_map(|target| target.block.as_ref());
    let names = BlockNames::new(
        blocks.iter().copied().chain(named),
        ctx.blocks,
        texts.language(),
    );
    for (index, target) in adapter.targets.iter().enumerate() {
        let number = (index + 1).to_string();
        ui.push_id(("train.lora.target", index), |ui| {
            let label = texts.format("lora.pattern", &[("number", &number)]);
            let refused = target
                .tensor
                .is_empty()
                .then(|| texts.text("lora.pattern_empty"));
            let mut pattern = target.tensor.clone();
            let response = param_field(
                ui,
                &mut pattern,
                &field_view(&label, "", refused.as_deref()),
            );
            if response.changed {
                acts.push(Act::Typing(changed(index, &|target| {
                    target.tensor.clone_from(&pattern);
                })));
            }
            if response.committed {
                acts.push(Act::Done);
            }
            let mut block = target.block.clone();
            let label = texts.format("lora.block", &[("number", &number)]);
            let shown = target.block.as_ref().map(|id| names.of(id));
            let shown = shown.as_ref().unwrap_or(&any);
            let id = target.block.as_ref().map(shown_id);
            choice_box(ui, "train.lora.block", &label, shown, id.as_deref(), |ui| {
                ui.selectable_value(&mut block, None, any.as_str());
                for id in &blocks {
                    let chosen = target.block.as_ref() == Some(*id);
                    if block_names::entry(ui, chosen, &names.of(id), id).clicked() {
                        block = Some((*id).clone());
                    }
                }
            });
            if block != target.block {
                acts.push(Act::Targets(changed(index, &|target| {
                    target.block.clone_from(&block);
                })));
            }
            if adapter.targets.len() > 1 {
                let label = texts.format("lora.remove", &[("number", &number)]);
                if ui.button(label).clicked() {
                    let mut targets = adapter.targets.clone();
                    targets.remove(index);
                    acts.push(Act::Targets(targets));
                }
            }
        });
        ui.add_space(theme(ui).metrics().gap_s);
    }
    if ui.button(texts.text("lora.add")).clicked() {
        let mut targets = adapter.targets.clone();
        targets.push(LoraTarget {
            tensor: "*/weight".to_owned(),
            block: None,
        });
        acts.push(Act::Targets(targets));
    }
}

/// How many numbers `recipe` trains, or why that is not known.
fn preview_ui(
    ui: &mut Ui,
    recipe: &Recipe,
    adapter: &LoraSpec,
    known: &Known,
    expert: bool,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    if recipe.start.is_none() {
        status_line(ui, Sign::Attention, &texts.text("lora.needs_start"));
        return;
    }
    match known.answer(recipe) {
        Answer::Fits(check) => {
            let line = numbers_line("lora.trains", check.trainable, check.total(), texts);
            status_line(ui, Sign::Done, &line);
            if expert {
                matrices_ui(ui, check, adapter.rank, texts);
            }
        }
        Answer::Checking => note(ui, &texts.text("lora.counting")),
        Answer::Stopped => {
            note(ui, &texts.text("lora.count_stopped"));
            if ui.button(texts.text("lora.count_again")).clicked() {
                acts.push(Act::CheckAgain);
            }
        }
        Answer::Refused(failure) if belongs_to_adapter(recipe, failure) => {
            let content = refusal_card(adapter, failure, ctx);
            if side_card(ui, &content) == Some(0) {
                acts.push(Act::CheckAgain);
            }
        }
        // What the recipe starts from says it.
        Answer::Refused(_) | Answer::Open | Answer::NotOffered => {}
    }
}

/// Every matrix that is adapted, with its size and the numbers that train for it.
fn matrices_ui(ui: &mut Ui, check: &RecipeCheck, rank: u32, texts: &UiTexts) {
    let title = texts.format(
        "lora.matrices",
        &[("count", &check.adapter_matrices.len().to_string())],
    );
    page::fold(ui, "train.lora.matrices", &title, false, |ui| {
        for matrix in &check.adapter_matrices {
            let line = texts.format(
                "lora.matrix",
                &[
                    ("name", &text::visible_line(&matrix.parameter)),
                    ("rows", &text::count(texts, matrix.rows)),
                    ("cols", &text::count(texts, matrix.cols)),
                    ("trained", &text::count(texts, matrix.trained_numbers(rank))),
                ],
            );
            note(ui, &line);
        }
    });
}

/// The card for an adapter the core refuses, or for a count that failed itself. The core
/// names the matrix or the target only in its message, so the card points to it there.
fn refusal_card(adapter: &LoraSpec, failure: &CoreFailure, ctx: &AreaContext<'_>) -> CardContent {
    let texts = ctx.texts;
    let (severity, title) = if is_about_recipe(&failure.code) {
        (Severity::Error, "lora.refused")
    } else {
        (Severity::Warning, "lora.not_counted")
    };
    let rank = adapter.rank.to_string();
    let mut content = explained_card(
        texts,
        severity,
        texts.text(title),
        failure,
        &[
            ("rank", &rank),
            ("alpha", &number::editable(adapter.alpha, texts.language())),
            ("reason", &texts.text("start_weights.see_details")),
        ],
        vec![texts.text("lora.count_again")],
    );
    let own = |what: &str| texts.format(what, &[("rank", &rank)]);
    match failure.code.as_str() {
        "EL-CORE-149" => {
            let project = ctx.state.project.as_ref().map(|open| &open.info);
            content.fix = project
                .and_then(|project| {
                    profile_way(project, ctx, |profile| {
                        profile.beginner_bounds().max_adapter_rank >= adapter.rank
                    })
                })
                .unwrap_or_else(|| texts.text("lora.smaller_rank"));
        }
        "EL-ENGINE-402" => {
            content.what = own("lora.narrow");
            content.why = texts.text("lora.narrow_why");
            content.fix = texts.text("lora.narrow_fix");
        }
        "EL-ENGINE-405" => {
            content.what = own("lora.no_match");
            content.why = texts.text("lora.no_match_why");
            content.fix = texts.text("lora.no_match_fix");
        }
        "EL-ENGINE-406" => {
            content.what = own("lora.not_a_matrix");
            content.why = texts.text("lora.not_a_matrix_why");
            content.fix = texts.text("lora.not_a_matrix_fix");
        }
        "EL-ENGINE-407" => {
            content.what = own("lora.too_many");
            content.why = texts.text("lora.too_many_why");
            content.fix = texts.text("lora.too_many_fix");
        }
        _ => {}
    }
    content
}

impl AreaPart<TrainState> for LoraPart {
    fn forget(&mut self) {
        *self = Self::default();
    }

    fn update(&mut self, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        if let Some(setup) = &mut state.setup {
            self.fit(setup, &state.known);
        }
        if let Some(detail) = self
            .finished
            .as_ref()
            .and_then(|run| state.known.detail_of(run))
        {
            if detail.recipe.adapter.is_some() {
                ctx.state.reach(Milestone::TrainedWithAdapter);
            }
            self.finished = None;
        }
    }

    fn runs_removed(
        &mut self,
        gone: &[RunId],
        _state: &mut TrainState,
        _ctx: &mut AreaContext<'_>,
    ) {
        self.seen.take_if(|seen| gone.contains(&seen.run));
        self.finished.take_if(|run| gone.contains(run));
    }
}

impl TrainPart for LoraPart {
    fn recipe_ui(&mut self, ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        let Some(recipe) = state
            .setup
            .as_ref()
            .map(|setup| setup.form.recipe().clone())
        else {
            return;
        };
        let Some(adapter) = &recipe.adapter else {
            return;
        };
        let texts = ctx.texts;
        let explain = ctx.settings.workspace.explanations;
        let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
        let hint = texts.text("lora.hint");
        let mut acts = Vec::new();
        page::section(
            ui,
            "lora",
            &texts.text("lora.title"),
            explain.then_some(hint.as_str()),
            |ui| {
                let gap = theme(ui).metrics().gap_s;
                let graph = graph_of(&recipe, &state.known);
                self.targets_ui(ui, adapter, graph, ctx, &mut acts);
                ui.add_space(gap);
                self.rank_ui(ui, adapter, expert, ctx, &mut acts);
                if expert {
                    self.alpha_ui(ui, adapter, ctx, &mut acts);
                    let title = texts.text("lora.own");
                    page::fold(ui, "train.lora.own", &title, false, |ui| {
                        own_targets_ui(ui, adapter, graph, ctx, &mut acts);
                    });
                }
                ui.add_space(gap);
                preview_ui(ui, &recipe, adapter, &state.known, expert, ctx, &mut acts);
            },
        );
        for act in acts {
            self.act(act, state);
        }
    }

    /// The rank and the numbers of a run with an adapter, and the file of the adapter.
    fn curve_ui(&mut self, ui: &mut Ui, state: &TrainState, ctx: &AreaContext<'_>) {
        let Some(run) = state.run_on_screen() else {
            return;
        };
        let Some(adapter) = state
            .known
            .detail_of(run)
            .and_then(|detail| detail.recipe.adapter.as_ref())
        else {
            return;
        };
        let texts = ctx.texts;
        let mut line = texts.format("lora.run", &[("rank", &adapter.rank.to_string())]);
        let seen = self.seen.as_ref().filter(|seen| seen.run == *run);
        if let Some((trainable, frozen)) = seen.and_then(|seen| seen.numbers) {
            let total = trainable.saturating_add(frozen);
            line.push_str(" · ");
            line.push_str(&numbers_line("lora.run_trains", trainable, total, texts));
        }
        note(ui, &line);
        if let Some((file, bytes)) = seen.and_then(|seen| seen.file.as_ref()) {
            let line = texts.format(
                "lora.file",
                &[
                    ("file", &text::visible_line(file)),
                    ("size", &size_text(*bytes, texts)),
                ],
            );
            status_line(ui, Sign::Done, &line);
        }
    }

    fn start_blocked(&self, state: &TrainState, ctx: &AreaContext<'_>) -> Option<&'static str> {
        let recipe = state.setup.as_ref()?.form.recipe();
        let adapter = recipe.adapter.as_ref()?;
        let refused = self.is_refused(adapter)
            || adapter.rank > max_rank(ctx)
            || state
                .standing_refusal(recipe, ctx)
                .is_some_and(|failure| belongs_to_adapter(recipe, failure));
        refused.then_some("lora.blocked")
    }

    fn event(&mut self, run: &RunId, event: &Event) {
        if self.seen.as_ref().is_none_or(|seen| seen.run != *run) {
            self.seen = Some(Seen {
                run: run.clone(),
                numbers: None,
                file: None,
            });
        }
        let Some(seen) = &mut self.seen else {
            return;
        };
        match event {
            Event::Parameters {
                trainable, frozen, ..
            } => seen.numbers = Some((*trainable, *frozen)),
            Event::File {
                kind: RunFileKind::Adapter,
                file,
                bytes,
                ..
            } => seen.file = Some((file.clone(), *bytes)),
            _ => {}
        }
    }

    fn job_ended(
        &mut self,
        run: &RunId,
        outcome: &JobOutcome,
        _state: &mut TrainState,
        _ctx: &mut AreaContext<'_>,
    ) {
        if *outcome == JobOutcome::Finished {
            self.finished = Some(run.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::without_a_project;
    use super::*;

    /// The numbers and the file of an addition are gone with its run, and whether it had one nobody
    /// can read any more.
    #[test]
    fn what_the_log_of_a_run_said_goes_with_it() {
        let gone = [RunId::new("gone")];
        without_a_project(|state, ctx| {
            for (run, stays) in [("gone", false), ("other", true)] {
                let mut part = LoraPart {
                    seen: Some(Seen {
                        run: RunId::new(run),
                        numbers: Some((512, 20_000)),
                        file: None,
                    }),
                    finished: Some(RunId::new(run)),
                    ..LoraPart::default()
                };
                part.runs_removed(&gone, state, ctx);
                assert_eq!(part.seen.is_some(), stays, "{run}");
                assert_eq!(part.finished.is_some(), stays, "{run}");
            }
        });
    }
}
