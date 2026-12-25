//! What a run starts from: random numbers, a checkpoint of another run, or a model of the
//! project. It changes `Recipe::start`.
//!
//! What is chosen is not kept anywhere: it is what the recipe says, so undo, redo and a recipe
//! read from a file need no care. Every run and every model of the project is listed. One a
//! run cannot start from now cannot be chosen and says why. Whether the choice fits the rest
//! of the recipe is checked by the core ([`super::known`]); until it has answered, nothing
//! keeps the start off.
//!
//! Under a finished run stands the shortest way on: one click starts the recipe once more,
//! from what that run learned.

use super::chart::{explained_card, failure_card, side_card};
use super::choice_box::choice_box;
use super::dataset::Reading;
use super::known::{
    Answer, Known, belongs_to_adapter, belongs_to_pairs, is_about_recipe, is_not_offered,
};
use super::limits::profile_way;
use super::parts::TrainPart;
use super::recipe::{later_choice, note};
use super::source::RunPhase;
use super::spot::Spot;
use super::state::{JobOutcome, TrainState, project_of};
use super::text;
use crate::areas::compare::created_text;
use crate::areas::data::size_text;
use crate::areas::part::AreaPart;
use crate::names::ListedRuns;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    CardContent, Severity, Sign, ViewState, a11y, page, state_view, status_line,
};
use easylabs_ir::{Recipe, SafetyProfile, StartWeights};
use easylabs_workbench::{
    ActionId, Area, Arrangement, CoreFailure, LearnedIds, Milestone, ModelInfo, Msg, RunId,
    StartChoice, StartOrigin, TaskId,
};
use egui::{RadioButton, Response, Ui};
use std::sync::Arc;

/// How many runs or models are shown at once; the others are behind a fold.
const SHOWN_AT_ONCE: usize = 4;

/// The code of a run that computed another model than the recipe names.
const OTHER_GRAPH: &str = "EL-CORE-132";
/// The code of a library model under a profile that does not start from one.
const LIBRARY_MODEL: &str = "EL-CORE-139";

/// The three things a run can start from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// Random numbers.
    New,
    Run,
    Model,
}

impl Source {
    const ALL: [Self; 3] = [Self::New, Self::Run, Self::Model];

    /// Whether it is offered to someone whose project has `among` of it: a model only if there
    /// is one, in the project, in the recipe or to load from the library. The first two are
    /// always offered: every project gets runs sooner or later.
    fn is_offered(self, among: &[&StartChoice], recipe: &Recipe, library_has_models: bool) -> bool {
        self != Self::Model
            || !among.is_empty()
            || Self::of(recipe) == Self::Model
            || library_has_models
    }

    /// What `recipe` starts from.
    fn of(recipe: &Recipe) -> Self {
        match &recipe.start {
            None => Self::New,
            Some(StartWeights::Run { .. }) => Self::Run,
            Some(StartWeights::Model { .. }) => Self::Model,
        }
    }

    /// Whether `choice` belongs under this heading.
    fn has(self, choice: &StartChoice) -> bool {
        match choice.origin {
            StartOrigin::Run { .. } => self == Self::Run,
            StartOrigin::Model(_) => self == Self::Model,
        }
    }

    /// The keys of its name and of the sentence that explains it.
    fn keys(self) -> (&'static str, &'static str) {
        match self {
            Self::New => ("start_weights.new", "start_weights.new_hint"),
            Self::Run => ("start_weights.run", "start_weights.run_hint"),
            Self::Model => ("start_weights.model", "start_weights.model_hint"),
        }
    }

    /// The key of the reason why it cannot be chosen: there is nothing, or nothing open.
    fn closed(self, empty: bool) -> &'static str {
        match (self, empty) {
            (Self::Model, true) => "start_weights.no_models",
            (Self::Model, false) => "start_weights.no_open_model",
            (_, true) => "start_weights.no_runs",
            (_, false) => "start_weights.no_open_run",
        }
    }
}

/// The choice of what a run starts from. Its place in the recipe is above the kind of
/// training.
#[derive(Default)]
pub(super) struct StartPart {
    /// Whether the area was in front in the last frame.
    in_front: bool,
    /// The runs, the newest first, and the models.
    choices: Reading<Vec<StartChoice>>,
    /// The runs of them with their names.
    runs: ListedRuns,
    /// The profile the choices were read under.
    profile: Option<SafetyProfile>,
    /// Whether the choices changed since they were read.
    stale: bool,
    /// The finished run the person wants to go on from.
    wish: Option<RunId>,
    /// The run that finished last, until it is known what it started from.
    finished: Option<RunId>,
}

/// What the person did in the section this frame.
enum Act {
    From(Option<StartWeights>),
    TakeGraph(String),
    OpenLibrary,
    ReadAgain,
    CheckAgain,
}

/// What the window calls the run or the model `start` means, safe to show: one of `runs` as their
/// list does.
fn name_of(start: &StartWeights, runs: &ListedRuns, texts: &UiTexts) -> String {
    match start {
        StartWeights::Run { run, .. } => runs.name(run, texts),
        StartWeights::Model { name } => text::visible_line(name),
    }
}

/// [`name_of`] for a sentence that says "run" before the name.
fn name_after_run(start: &StartWeights, runs: &ListedRuns, texts: &UiTexts) -> String {
    match start {
        StartWeights::Run { run, .. } => runs.name_in_sentence(run, texts),
        StartWeights::Model { .. } => name_of(start, runs, texts),
    }
}

/// Why nothing can start from `choice` now, in one line; none if something can.
fn reason(choice: &StartChoice, ctx: &AreaContext<'_>) -> Option<String> {
    let failure = choice.blocked.as_ref()?;
    let texts = ctx.texts;
    Some(match failure.code.as_str() {
        "EL-CORE-005" => texts.text("start_weights.blocked_busy"),
        "EL-CORE-130" => texts.text("start_weights.blocked_no_checkpoint"),
        "EL-CORE-133" => texts.text("start_weights.blocked_adapter"),
        LIBRARY_MODEL => format!(
            "{} {}",
            texts.text("start_weights.blocked_profile"),
            library_way(ctx)
        ),
        code => texts.format(
            "start_weights.blocked_other",
            &[("code", &text::visible_line(code))],
        ),
    })
}

/// What helps where the profile starts from no library model: a freer profile, if the project
/// may get one, else a run of its own.
fn library_way(ctx: &AreaContext<'_>) -> String {
    let project = ctx.state.project.as_ref().map(|open| &open.info);
    project
        .and_then(|project| {
            profile_way(project, ctx, |profile| {
                profile.beginner_bounds().library_models_allowed
            })
        })
        .unwrap_or_else(|| ctx.texts.text("start_weights.own_run"))
}

/// "Checkpoint after step 100 · last loss 0.42 · 22 Dec 2026, 08:00".
fn about_run(
    created_utc: Option<&str>,
    steps: &[u64],
    last_loss: Option<f64>,
    texts: &UiTexts,
) -> String {
    let mut parts = Vec::new();
    if let Some(step) = steps.last() {
        parts.push(texts.format(
            "start_weights.at_step",
            &[("step", &text::count(texts, *step))],
        ));
    }
    if let Some(loss) = last_loss {
        parts.push(texts.format("start_weights.loss", &[("loss", &text::value(texts, loss))]));
    }
    if let Some(created) = created_utc {
        parts.push(created_text(created, texts));
    }
    parts.join(" · ")
}

/// "270.0 MB · Version 12fd25f77366".
fn about_model(model: &ModelInfo, texts: &UiTexts) -> String {
    texts.format(
        "start_weights.about_model",
        &[
            ("size", &size_text(model.bytes, texts)),
            ("revision", &text::visible_line(&model.revision)),
        ],
    )
}

impl StartPart {
    fn read(&mut self, ctx: &AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        self.stale = false;
        self.profile = project.profile.profile();
        let core = Arc::clone(&ctx.services.core);
        let task = ctx
            .tasks
            .spawn(Msg::new("start_weights.task_choices"), true, move |task| {
                core.start_choices(&project, task)
            });
        self.choices.start(task);
    }

    /// Follows what the runs are called. The run the recipe starts from is named among them too:
    /// it may be gone from the project, and is told apart from those that are there.
    fn name_runs(&mut self, state: &TrainState, texts: &UiTexts) {
        let runs = self.choices.value.iter().flatten().filter_map(run_of);
        let start = state
            .setup
            .as_ref()
            .and_then(|setup| match &setup.form.recipe().start {
                Some(StartWeights::Run { run, .. }) => Some(run.as_str()),
                _ => None,
            });
        self.runs.follow(runs.chain(start), texts);
    }

    /// The choice `start` means, if it is among those read.
    fn meant(&self, start: &StartWeights) -> Option<&StartChoice> {
        self.choices
            .value
            .iter()
            .flatten()
            .find(|choice| choice.origin.is_meant_by(start))
    }

    /// The choice that is the run `run`.
    fn of_run(&self, run: &RunId) -> Option<&StartChoice> {
        self.meant(&StartWeights::Run {
            run: run.as_str().to_owned(),
            step: None,
        })
    }

    /// The first of `source` a run can start from: one that computed the graph of `recipe`
    /// if there is one.
    fn first_open(&self, source: Source, recipe: &Recipe) -> Option<StartWeights> {
        let open = || {
            self.choices
                .value
                .iter()
                .flatten()
                .filter(move |choice| source.has(choice) && choice.is_open())
        };
        open()
            .find(|choice| graph_of(choice) == Some(recipe.graph.as_str()))
            .or_else(|| open().next())
            .map(|choice| choice.origin.weights(None))
    }

    /// Whether the choice of `run` needs a look before `recipe` starts from it: it computed
    /// another graph, or learned numbers where the recipe reads text.
    fn needs_a_look(choice: &StartChoice, recipe: &Recipe, known: &Known) -> bool {
        graph_of(choice) != Some(recipe.graph.as_str())
            || (known.learns_text && ids_of(choice).is_some())
    }

    /// Puts the run the person wants to go on from into the recipe, as one step for undo, and
    /// starts it unless something needs a look first.
    fn go_on(&mut self, run: &RunId, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        let Some(choice) = self.of_run(run).filter(|choice| choice.is_open()) else {
            return;
        };
        let Some(setup) = &mut state.setup else {
            return;
        };
        // What a run on another machine sends is looked at before it starts.
        let look =
            Self::needs_a_look(choice, setup.form.recipe(), &state.known) || state.known.elsewhere;
        let start = choice.origin.weights(None);
        let graph = graph_of(choice).map(str::to_owned);
        setup.form.adjust(|recipe| {
            recipe.start = Some(start);
            if let Some(graph) = graph {
                recipe.graph = graph;
            }
        });
        if look {
            // The person asked for this choice, so it opens.
            state.show.ask(Spot::Start);
            let called = self.runs.name(run.as_str(), ctx.texts);
            let line = ctx.texts.format("start_weights.taken", &[("run", &called)]);
            ctx.request(ShellRequest::Announce(line));
        } else {
            ctx.request(ShellRequest::Run(ActionId::StartRun));
        }
    }

    /// Draws the sources offered with their runs and models, or why there is no choice.
    fn body(
        &self,
        ui: &mut Ui,
        recipe: &Recipe,
        state: &TrainState,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) {
        let texts = ctx.texts;
        if let Some(failure) = &self.choices.failure {
            let content = failure_card(
                texts,
                Severity::Error,
                texts.text("start_weights.failed"),
                failure,
                vec![texts.text("start_weights.read_again")],
            );
            if side_card(ui, &content) == Some(0) {
                acts.push(Act::ReadAgain);
            }
            return;
        }
        let Some(all) = &self.choices.value else {
            if self.choices.is_running() {
                state_view(
                    ui,
                    ViewState::Loading {
                        label: &texts.text("start_weights.loading"),
                        progress: None,
                        cancel: false,
                    },
                );
            } else {
                note(ui, &texts.text("start_weights.stopped"));
                if ui.button(texts.text("start_weights.read_again")).clicked() {
                    acts.push(Act::ReadAgain);
                }
            }
            return;
        };
        for source in Source::ALL {
            let among: Vec<&StartChoice> = all.iter().filter(|choice| source.has(choice)).collect();
            if source.is_offered(&among, recipe, state.library_has_models) {
                let radio = self.source_ui(ui, source, &among, recipe, ctx, acts);
                if Source::of(recipe) == source {
                    state.show.at(Spot::Start, ui, &radio);
                }
            }
        }
        if let Some(start) = &recipe.start {
            self.verdict_ui(ui, start, recipe, &state.known, ctx, acts);
        }
    }

    /// One source: its name to choose it, what it means or why it cannot be chosen, and what
    /// is to choose from. Returns the button with its name.
    fn source_ui(
        &self,
        ui: &mut Ui,
        source: Source,
        among: &[&StartChoice],
        recipe: &Recipe,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) -> Response {
        let texts = ctx.texts;
        let (name, hint) = source.keys();
        let (name, hint) = (texts.text(name), texts.text(hint));
        let chosen = Source::of(recipe) == source;
        let open = source == Source::New || among.iter().any(|choice| choice.is_open());
        let closed = (!open).then(|| texts.text(source.closed(among.is_empty())));
        let radio = ui.add_enabled(open || chosen, RadioButton::new(chosen, name.as_str()));
        let description = closed.as_ref().unwrap_or(&hint);
        a11y::name(ui.ctx(), radio.id, &name, Some(description));
        if radio.clicked() && !chosen {
            if source == Source::New {
                acts.push(Act::From(None));
            } else if let Some(start) = self.first_open(source, recipe) {
                acts.push(Act::From(Some(start)));
            }
        }
        if ctx.settings.workspace.explanations {
            page::hint(ui, &hint);
        }
        if let Some(closed) = &closed {
            status_line(ui, Sign::Hint, closed);
        }
        if source == Source::Model && among.is_empty() {
            let label = texts.text("start_weights.open_library");
            if ui.button(label).clicked() {
                acts.push(Act::OpenLibrary);
            }
        }
        // What is closed stays in sight, so that each can say why.
        if (chosen || !open) && !among.is_empty() {
            ui.indent(("train.start", name.as_str()), |ui| {
                self.list_ui(ui, among, recipe, ctx, acts);
            });
        }
        radio
    }

    /// The runs or models of one source.
    fn list_ui(
        &self,
        ui: &mut Ui,
        among: &[&StartChoice],
        recipe: &Recipe,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) {
        let is_chosen = |choice: &StartChoice| {
            recipe
                .start
                .as_ref()
                .is_some_and(|start| choice.origin.is_meant_by(start))
        };
        let in_sight =
            |index: usize, choice: &StartChoice| index < SHOWN_AT_ONCE || is_chosen(choice);
        let names = names(among, &self.runs);
        let mut hidden = Vec::new();
        for (index, (choice, name)) in among.iter().zip(&names).enumerate() {
            if in_sight(index, choice) {
                row_ui(ui, choice, name, is_chosen(choice), recipe, ctx, acts);
            } else {
                hidden.push((*choice, name));
            }
        }
        if !hidden.is_empty() {
            let title = ctx.texts.format(
                "start_weights.more",
                &[("count", &hidden.len().to_string())],
            );
            page::fold(ui, "train.start.more", &title, false, |ui| {
                for (choice, name) in &hidden {
                    row_ui(ui, choice, name, false, recipe, ctx, acts);
                }
            });
        }
    }

    /// What is known of `start` with the rest of `recipe`.
    fn verdict_ui(
        &self,
        ui: &mut Ui,
        start: &StartWeights,
        recipe: &Recipe,
        known: &Known,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) {
        let (runs, texts) = (&self.runs, ctx.texts);
        if matches!(start, StartWeights::Model { .. }) {
            status_line(ui, Sign::Hint, &texts.text("start_weights.model_graph"));
        }
        let choice = self.meant(start);
        if choice.is_none() && !self.choices.is_running() {
            let name = name_of(start, runs, texts);
            let line = texts.format("start_weights.gone", &[("name", &name)]);
            status_line(ui, Sign::Attention, &line);
        }
        if let Some(learned) = choice.and_then(ids_of).filter(|_| known.learns_text) {
            status_line(ui, Sign::Attention, &ids_line(start, learned, runs, texts));
        }
        // Why it cannot be chosen stands beside its name already.
        if choice.is_some_and(|choice| !choice.is_open()) {
            return;
        }
        let other_graph = choice
            .and_then(graph_of)
            .filter(|graph| *graph != recipe.graph);
        let card = match known.answer(recipe) {
            Answer::Fits(_) => {
                let name = name_of(start, runs, texts);
                let line = texts.format("start_weights.fits", &[("name", &name)]);
                status_line(ui, Sign::Done, &line);
                return;
            }
            Answer::Checking => {
                note(ui, &texts.text("start_weights.checking"));
                return;
            }
            Answer::Stopped => {
                note(ui, &texts.text("start_weights.check_stopped"));
                if ui.button(texts.text("start_weights.check_again")).clicked() {
                    acts.push(Act::CheckAgain);
                }
                return;
            }
            Answer::Open | Answer::NotOffered => match other_graph {
                Some(graph) => (
                    graph_card(start, graph, recipe, None, runs, ctx),
                    Some(graph),
                ),
                None => return,
            },
            Answer::Refused(failure)
                if belongs_to_adapter(recipe, failure) || belongs_to_pairs(recipe, failure) =>
            {
                return;
            }
            Answer::Refused(failure) => match other_graph {
                Some(graph) if failure.code == OTHER_GRAPH => (
                    graph_card(start, graph, recipe, Some(failure), runs, ctx),
                    Some(graph),
                ),
                _ => (refusal_card(start, recipe, failure, runs, ctx), None),
            },
        };
        let (content, graph) = card;
        if side_card(ui, &content) == Some(0) {
            acts.push(match graph {
                Some(graph) => Act::TakeGraph(graph.to_owned()),
                None => Act::CheckAgain,
            });
        }
    }
}

/// The run `choice` is, by its name in the files; none if it is a model.
fn run_of(choice: &StartChoice) -> Option<&str> {
    match &choice.origin {
        StartOrigin::Run { run, .. } => Some(run.as_str()),
        StartOrigin::Model(_) => None,
    }
}

/// The graph file `choice` was computed with, if it is a run whose recipe can be read.
fn graph_of(choice: &StartChoice) -> Option<&str> {
    match &choice.origin {
        StartOrigin::Run { graph, .. } => graph.as_deref(),
        StartOrigin::Model(_) => None,
    }
}

/// The token ids `choice` learned, if it did.
fn ids_of(choice: &StartChoice) -> Option<&LearnedIds> {
    match &choice.origin {
        StartOrigin::Run { token_ids, .. } => token_ids.as_ref(),
        StartOrigin::Model(_) => None,
    }
}

/// What it means that the recipe reads text and `start` learned the ids `learned`.
fn ids_line(
    start: &StartWeights,
    learned: &LearnedIds,
    runs: &ListedRuns,
    texts: &UiTexts,
) -> String {
    let itself =
        matches!(start, StartWeights::Run { run, .. } if run.as_str() == learned.run.as_str());
    let chosen = name_after_run(start, runs, texts);
    let run = runs.name_in_sentence(learned.run.as_str(), texts);
    let dataset = text::visible_line(&learned.dataset);
    let args = [
        ("chosen", chosen.as_str()),
        ("run", run.as_str()),
        ("dataset", dataset.as_str()),
    ];
    let key = if itself {
        "start_weights.token_ids"
    } else {
        "start_weights.token_ids_before"
    };
    format!(
        "{} {}",
        texts.format(key, &args),
        texts.text("start_weights.token_ids_why")
    )
}

/// The name of the run or the model `choice` in the files of the project.
fn name_in_files(choice: &StartChoice) -> &str {
    match &choice.origin {
        StartOrigin::Run { run, .. } => run.as_str(),
        StartOrigin::Model(model) => model.name.as_str(),
    }
}

/// What the choices of one source are called beside each other: the runs by their names in `runs`,
/// which has them in the same order, the models as in the files.
fn names<'a>(among: &[&'a StartChoice], runs: &'a ListedRuns) -> Vec<&'a str> {
    let listed = runs.names();
    among
        .iter()
        .enumerate()
        .map(|(index, choice)| {
            run_of(choice)
                .and_then(|_| listed.get(index))
                .map_or(name_in_files(choice), String::as_str)
        })
        .collect()
}

/// One run or model: what it is called to choose it, what it is, and why it cannot be chosen.
fn row_ui(
    ui: &mut Ui,
    choice: &StartChoice,
    called: &str,
    chosen: bool,
    recipe: &Recipe,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let name = name_in_files(choice);
    let about = match &choice.origin {
        StartOrigin::Run {
            created_utc,
            steps,
            last_loss,
            ..
        } => about_run(created_utc.as_deref(), steps, *last_loss, texts),
        StartOrigin::Model(model) => about_model(model, texts),
    };
    let (shown, file) = (text::visible_line(called), text::visible_line(name));
    let reason = reason(choice, ctx);
    let description = match &reason {
        Some(reason) if about.is_empty() => reason.clone(),
        Some(reason) => format!("{about}. {reason}"),
        None => about.clone(),
    };
    ui.push_id(("train.start.row", name), |ui| {
        let usable = chosen || choice.is_open();
        let radio = ui.add_enabled(usable, RadioButton::new(chosen, shown.as_str()));
        a11y::name(ui.ctx(), radio.id, &shown, Some(&description));
        if radio.clicked() && !chosen {
            acts.push(Act::From(Some(choice.origin.weights(None))));
        }
        if shown != file {
            radio.on_hover_text(file);
        }
        if !about.is_empty() {
            page::hint(ui, &about);
        }
        if let Some(reason) = &reason {
            status_line(ui, Sign::Attention, reason);
        }
        if chosen {
            step_ui(ui, choice, recipe, ctx, acts);
        }
    });
}

/// Which checkpoint of the run chosen, for people who want another than the last one.
fn step_ui(
    ui: &mut Ui,
    choice: &StartChoice,
    recipe: &Recipe,
    ctx: &AreaContext<'_>,
    acts: &mut Vec<Act>,
) {
    let (StartOrigin::Run { steps, .. }, Some(StartWeights::Run { step, .. })) =
        (&choice.origin, &recipe.start)
    else {
        return;
    };
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    if step.is_none() && !(expert && steps.len() > 1) {
        return;
    }
    let texts = ctx.texts;
    let at_step = |step: u64| {
        texts.format(
            "start_weights.at_step",
            &[("step", &text::count(texts, step))],
        )
    };
    let last = texts.text("start_weights.last_step");
    let mut wanted = *step;
    let label = texts.text("start_weights.step");
    let shown = wanted.map_or_else(|| last.clone(), at_step);
    choice_box(ui, "train.start.step", &label, &shown, None, |ui| {
        ui.selectable_value(&mut wanted, None, last.as_str());
        for at in steps.iter().rev() {
            ui.selectable_value(&mut wanted, Some(*at), at_step(*at));
        }
    });
    if wanted != *step {
        acts.push(Act::From(Some(choice.origin.weights(wanted))));
    }
}

/// The card for a run that computed the graph `graph`, not the one of `recipe`, with the
/// button that takes it. `failure` is what the core says to it, if it was asked.
fn graph_card(
    start: &StartWeights,
    graph: &str,
    recipe: &Recipe,
    failure: Option<&CoreFailure>,
    runs: &ListedRuns,
    ctx: &AreaContext<'_>,
) -> CardContent {
    let texts = ctx.texts;
    CardContent {
        severity: failure.map_or(Severity::Warning, |_| Severity::Error),
        title: texts.text("start_weights.other_graph_title"),
        what: texts.format(
            "start_weights.other_graph",
            &[
                ("run", &name_after_run(start, runs, texts)),
                ("theirs", &text::visible_line(graph)),
                ("ours", &text::visible_line(&recipe.graph)),
            ],
        ),
        why: texts.text("start_weights.other_graph_why"),
        fix: texts.text("start_weights.other_graph_fix"),
        code: failure.map_or_else(String::new, |failure| text::visible_line(&failure.code)),
        technical: failure.map_or_else(String::new, |failure| text::visible_line(&failure.message)),
        actions: vec![texts.text("start_weights.take_graph")],
    }
}

/// The card for a recipe the core refuses, or for a check that failed itself.
fn refusal_card(
    start: &StartWeights,
    recipe: &Recipe,
    failure: &CoreFailure,
    runs: &ListedRuns,
    ctx: &AreaContext<'_>,
) -> CardContent {
    let texts = ctx.texts;
    let refused = is_about_recipe(&failure.code);
    let (severity, title) = if refused {
        (Severity::Error, "start_weights.refused")
    } else {
        (Severity::Warning, "start_weights.not_checked")
    };
    let name = name_of(start, runs, texts);
    let step = match start {
        StartWeights::Run {
            step: Some(step), ..
        } => text::count(texts, *step),
        _ => String::new(),
    };
    let dataset = std::path::Path::new(&recipe.data)
        .file_stem()
        .map(|stem| text::visible_line(&stem.to_string_lossy()))
        .unwrap_or_default();
    let mut content = explained_card(
        texts,
        severity,
        texts.text(title),
        failure,
        &[
            ("run", &name),
            ("name", &name),
            ("step", &step),
            ("dataset", &dataset),
            ("reason", &texts.text("start_weights.see_details")),
        ],
        vec![texts.text("start_weights.check_again")],
    );
    if failure.code == LIBRARY_MODEL {
        content.fix = library_way(ctx);
    }
    content
}

impl AreaPart<TrainState> for StartPart {
    fn forget(&mut self) {
        self.choices.cancel();
        *self = Self::default();
    }

    fn update(&mut self, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        self.choices.poll();
        if let Some(detail) = self
            .finished
            .as_ref()
            .and_then(|run| state.known.detail_of(run))
        {
            if matches!(detail.recipe.start, Some(StartWeights::Run { .. })) {
                ctx.state.reach(Milestone::StartedFromARun);
            }
            self.finished = None;
        }
        let in_front = ctx.state.area == Area::Train;
        let came = in_front && !self.in_front;
        self.in_front = in_front;
        let (true, Some(project)) = (in_front, project_of(ctx)) else {
            return;
        };
        // Another profile opens and closes the models of the library.
        if came || self.stale || self.profile != project.profile.profile() {
            self.read(ctx);
        }
        self.name_runs(state, ctx.texts);
        if let Some(run) = self.wish.take() {
            self.go_on(&run, state, ctx);
        }
    }

    fn runs_removed(
        &mut self,
        gone: &[RunId],
        _state: &mut TrainState,
        _ctx: &mut AreaContext<'_>,
    ) {
        if let Some(choices) = &mut self.choices.value {
            choices.retain(|choice| match &choice.origin {
                StartOrigin::Run { run, .. } => !gone.contains(run),
                StartOrigin::Model(_) => true,
            });
        }
        self.wish.take_if(|run| gone.contains(run));
        self.finished.take_if(|run| gone.contains(run));
        self.stale = true;
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        self.choices.cancel_if(task)
    }

    fn is_busy(&self) -> bool {
        self.choices.is_running()
    }
}

impl TrainPart for StartPart {
    fn recipe_ui(&mut self, ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        if self.choices.failure.as_ref().is_some_and(is_not_offered) {
            return;
        }
        let Some(recipe) = state
            .setup
            .as_ref()
            .map(|setup| setup.form.recipe().clone())
        else {
            return;
        };
        let texts = ctx.texts;
        let hint = texts.text("start_weights.hint");
        let explain = ctx.settings.workspace.explanations;
        let mut acts = Vec::new();
        let from = recipe.start.as_ref().map_or_else(
            || texts.text("start_weights.now_new"),
            |start| name_of(start, &self.runs, texts),
        );
        // What keeps the start off is never folded away.
        let missing =
            recipe.start.is_none() && (recipe.adapter.is_some() || recipe.preference.is_some());
        let is_wanted = state.show.spot() == Some(Spot::Start);
        later_choice(
            ui,
            "start",
            (
                &texts.format("start_weights.now", &[("from", &from)]),
                explain.then_some(hint.as_str()),
            ),
            recipe.start.is_some(),
            is_wanted || missing,
            |ui| self.body(ui, &recipe, state, ctx, &mut acts),
        );
        for act in acts {
            match act {
                Act::From(start) => {
                    if let Some(setup) = &mut state.setup {
                        setup.form.adjust(|recipe| recipe.start = start);
                    }
                }
                Act::TakeGraph(graph) => {
                    if let Some(setup) = &mut state.setup {
                        setup.form.adjust(|recipe| recipe.graph = graph);
                    }
                }
                Act::OpenLibrary => {
                    ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Library)));
                }
                Act::ReadAgain => {
                    self.choices.failure = None;
                    self.read(ctx);
                }
                Act::CheckAgain => state.known.check_again(),
            }
        }
    }

    /// What the run on screen started from, and the way on from a finished one.
    fn curve_ui(&mut self, ui: &mut Ui, state: &TrainState, ctx: &AreaContext<'_>) {
        let Some(run) = state.run_on_screen() else {
            return;
        };
        let texts = ctx.texts;
        let record = state
            .known
            .detail_of(run)
            .and_then(|detail| detail.manifest.start.as_ref());
        if let Some(record) = record {
            let line = match &record.source {
                StartWeights::Run {
                    step: Some(step), ..
                } => texts.format(
                    "start_weights.began_at",
                    &[
                        ("run", &name_after_run(&record.source, &self.runs, texts)),
                        ("step", &text::count(texts, *step)),
                    ],
                ),
                source => {
                    let name = name_of(source, &self.runs, texts);
                    texts.format("start_weights.began", &[("name", &name)])
                }
            };
            note(ui, &line);
        }
        let finished = state
            .listed()
            .and_then(|runs| runs.iter().find(|entry| entry.run == *run))
            .is_some_and(|entry| entry.phase == RunPhase::Finished);
        let (Some(setup), None, true, Some(choice)) =
            (&state.setup, &state.job, finished, self.of_run(run))
        else {
            return;
        };
        if let Some(reason) = reason(choice, ctx) {
            status_line(ui, Sign::Hint, &reason);
            return;
        }
        let look = Self::needs_a_look(choice, setup.form.recipe(), &state.known);
        // The same words as at the start button: the graph on screen is saved first.
        let (label, hint) = if look {
            ("start_weights.take_run", "start_weights.take_run_hint")
        } else if state.known.elsewhere {
            (
                "start_weights.take_run",
                "start_weights.take_run_elsewhere_hint",
            )
        } else if state.saves_first(ctx) {
            (
                "start_weights.save_and_go_on",
                "start_weights.save_and_go_on_hint",
            )
        } else {
            ("start_weights.go_on", "start_weights.go_on_hint")
        };
        let clicked = ui.button(texts.text(label)).clicked();
        note(ui, &texts.text(hint));
        if clicked {
            self.wish = Some(run.clone());
            // The wish is done in the next frame.
            ui.ctx().request_repaint();
        }
    }

    fn start_blocked(&self, state: &TrainState, ctx: &AreaContext<'_>) -> Option<&'static str> {
        let recipe = state.setup.as_ref()?.form.recipe();
        let start = recipe.start.as_ref()?;
        let closed =
            !self.choices.is_running() && self.meant(start).is_some_and(|choice| !choice.is_open());
        let refused = state.standing_refusal(recipe, ctx).is_some_and(|failure| {
            !belongs_to_adapter(recipe, failure) && !belongs_to_pairs(recipe, failure)
        });
        (closed || refused).then_some("start_weights.blocked")
    }

    fn job_ended(
        &mut self,
        run: &RunId,
        outcome: &JobOutcome,
        _state: &mut TrainState,
        _ctx: &mut AreaContext<'_>,
    ) {
        self.stale = true;
        if *outcome == JobOutcome::Finished {
            self.finished = Some(run.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::without_a_project;
    use super::*;

    /// Nothing goes on from a run that is gone, and what it started from nobody can read any more.
    #[test]
    fn a_deleted_run_is_neither_gone_on_from_nor_waited_for() {
        let gone = [RunId::new("gone")];
        without_a_project(|state, ctx| {
            for (run, stays) in [("gone", false), ("other", true)] {
                let mut part = StartPart {
                    wish: Some(RunId::new(run)),
                    finished: Some(RunId::new(run)),
                    ..StartPart::default()
                };
                part.runs_removed(&gone, state, ctx);
                assert_eq!(part.wish.is_some(), stays, "{run}");
                assert_eq!(part.finished.is_some(), stays, "{run}");
            }
        });
    }
}
