//! What a run learns from: a dataset of the project, chosen by its name. It changes
//! `Recipe::data`; the path of the file itself stays under "Advanced".
//!
//! Every dataset is listed. One a run of this recipe would certainly refuse cannot be
//! chosen and says why ([`data_misfit`]); chosen elsewhere, it keeps the start off with the
//! same reason. What is not known (the graph cannot be read, a file is long) is left to the
//! check at the start and keeps nothing off.
//!
//! The datasets and the graph are read in the background each time the area comes to the
//! front, since files are added in the area Data and models change in the area Design. The
//! list read before stays on screen meanwhile. Where there is only one dataset, and it suits,
//! there is nothing to choose: a recipe that names none learns from it.

use super::chart::{failure_card, side_card};
use super::kind::Kind;
use super::known::Known;
use super::parts::TrainPart;
use super::recipe::note;
use super::spot::Spot;
use super::state::{TrainState, project_of};
use super::text;
use crate::areas::data::{dataset_label, size_text};
use crate::areas::part::AreaPart;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    ActionButton, Icon, Severity, Sign, ViewState, a11y, page, state_view, status_line, theme,
};
use easylabs_ir::{DatasetFormat, Graph, Recipe, resolve_in_project};
use easylabs_workbench::{
    Area, Arrangement, Core, CoreFailure, DatasetInfo, EvaluationChoice, ExampleFacts, Misfit, Msg,
    ProjectInfo, TRAINING_PART, TaskContext, TaskHandle, TaskId, TaskPoll, TokenInput, WbError,
    data_misfit, pairs_misfit, training_part_misfit,
};
use egui::{Label, RadioButton, Response, Ui};
use std::sync::Arc;
use std::time::Duration;

/// How many datasets are shown at once; the others are behind a fold.
const SHOWN_AT_ONCE: usize = 6;
/// How many entries of a dataset of examples are looked at.
const ENTRIES_LOOKED_AT: usize = 256;
/// For how long the first reading of the datasets keeps the start out of sight, in milliseconds.
/// Mostly it has ended by then. A large text is read for longer, and nobody has to wait for that.
pub(super) const MOMENT_MS: u64 = 500;

/// Something read in the background, and read again later: what was read last stays until
/// the new answer is there.
pub(super) struct Reading<T> {
    task: Option<TaskHandle<T>>,
    pub(super) value: Option<T>,
    pub(super) failure: Option<CoreFailure>,
}

impl<T> Default for Reading<T> {
    fn default() -> Self {
        Self {
            task: None,
            value: None,
            failure: None,
        }
    }
}

impl<T> Reading<T> {
    /// Waits for `task` from now on; a reading before it is given up.
    pub(super) fn start(&mut self, task: TaskHandle<T>) {
        self.cancel();
        self.task = Some(task);
    }

    pub(super) fn cancel(&mut self) {
        if let Some(task) = self.task.take() {
            task.cancel();
        }
    }

    /// Takes the answer if it arrived.
    pub(super) fn poll(&mut self) {
        let Some(task) = &self.task else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(Ok(value)) => {
                self.value = Some(value);
                self.failure = None;
            }
            TaskPoll::Done(Err(failure)) if !failure.is_cancelled() => {
                self.value = None;
                self.failure = Some(failure);
            }
            TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => {}
        }
        self.task = None;
    }

    pub(super) fn is_running(&self) -> bool {
        self.task.is_some()
    }

    /// Gives the reading up if `id` is its task.
    pub(super) fn cancel_if(&mut self, id: TaskId) -> bool {
        let is_it = self.task.as_ref().is_some_and(|task| task.id() == id);
        if is_it {
            self.cancel();
        }
        is_it
    }
}

/// A dataset of the project and what its first entries say, if they are examples.
struct Offered {
    dataset: DatasetInfo,
    examples: Option<ExampleFacts>,
}

/// What was read for a recipe: its graph with what it takes in, and whether its file is there.
struct ModelRead {
    /// `None` if the graph has no single input of tokens.
    input: Option<TokenInput>,
    graph: Arc<Graph>,
    /// The file of the dataset the recipe named then, if it is not there.
    gone: Option<String>,
}

/// The choice of the dataset. Its place in the recipe is above the basic settings.
#[derive(Default)]
pub(super) struct DatasetPart {
    /// Whether the area was in front in the last frame.
    in_front: bool,
    datasets: Reading<Vec<Offered>>,
    /// The graph at the path `graph`.
    model: Reading<ModelRead>,
    /// The graph file `model` was asked of.
    graph: Option<String>,
    /// The dataset to put into the recipe once the recipe is read.
    wanted: Option<String>,
    /// Whether the datasets were read since it was last looked whether there is only one.
    look_for_only: bool,
    /// When the last reading of the datasets began, by the clock of the window.
    began_ms: u64,
}

/// What the person did in the section this frame.
enum Act {
    Choose(String),
    Add,
    ReadAgain,
}

impl DatasetPart {
    /// The file of the graph the recipe names holds another graph now: it is read again.
    pub(super) fn graph_replaced(&mut self) {
        self.graph = None;
    }

    /// Whether the datasets are read and there is none.
    pub(super) fn has_none(&self) -> bool {
        self.datasets.value.as_ref().is_some_and(Vec::is_empty)
    }

    /// Whether the datasets are read for the first time since a moment ago, so that nothing is
    /// known of them yet at `now_ms`.
    pub(super) fn is_first_read(&self, now_ms: u64) -> bool {
        self.datasets.value.is_none() && self.datasets.is_running() && self.began_just_now(now_ms)
    }

    /// Whether the last reading of the datasets began a moment ago at `now_ms`. They are read
    /// each time the area comes to the front and each time a project is opened there.
    pub(super) fn began_just_now(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.began_ms) < MOMENT_MS
    }

    /// Whether the graph `recipe` names is still to be read.
    pub(super) fn is_reading_graph(&self, recipe: &Recipe) -> bool {
        self.model.is_running() || self.graph.as_ref() != Some(&recipe.graph)
    }

    /// As [`put`](Self::put), for a person who waits for it: the dataset takes the keyboard.
    pub(super) fn take(&mut self, file: &str, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        state.show.ask(Spot::Data);
        self.put(file, state, ctx);
    }

    /// Puts the dataset file `file` into the recipe, as one step for undo, and says so.
    pub(super) fn put(&mut self, file: &str, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        self.wanted = Some(file.to_owned());
        self.put_wanted(state);
        // A text added while the area stays in front is not in its list yet.
        let mut listed = self.datasets.value.iter().flatten();
        let known = listed
            .find(|offered| offered.dataset.file == file)
            .map(|offered| {
                let arrangement = ctx.settings.workspace.arrangement;
                dataset_label(&offered.dataset.manifest, arrangement).to_owned()
            });
        if self.in_front
            && known.is_none()
            && let Some(project) = project_of(ctx)
        {
            self.read_datasets(project, ctx);
        }
        let name = known.unwrap_or_else(|| {
            std::path::Path::new(file).file_stem().map_or_else(
                || file.to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            )
        });
        let line = ctx
            .texts
            .format("train_data.taken", &[("name", &text::visible_line(&name))]);
        ctx.request(ShellRequest::Announce(line));
    }

    fn put_wanted(&mut self, state: &mut TrainState) {
        if let Some(setup) = &mut state.setup
            && let Some(file) = self.wanted.take()
        {
            setup.form.adjust(|recipe| recipe.data = file);
        }
    }

    /// Once the datasets and the graph are read, puts the only dataset into a recipe that names
    /// no file or one that is gone, if it is known to suit the model. That is looked at once for
    /// each reading, so it never works against somebody who types a path. The window completes
    /// the recipe by it: there is nothing to take back, and nothing to save before the next start.
    fn choose_only(&mut self, state: &mut TrainState, ctx: &AreaContext<'_>) {
        let Some(setup) = &mut state.setup else {
            return;
        };
        let recipe = setup.form.recipe();
        if !self.look_for_only || self.datasets.is_running() || self.is_reading_graph(recipe) {
            return;
        }
        self.look_for_only = false;
        let (Some([only]), None) = (self.datasets.value.as_deref(), self.chosen(recipe)) else {
            return;
        };
        let suits = self.misfit(recipe, only, &state.known).is_none()
            && self.verdict(recipe, only, &state.known, ctx.texts).0 == Sign::Done;
        // A file that is there and not in the list is damaged or stands somewhere else. It was
        // chosen on purpose, and nobody shall learn from another one without a word.
        let gone = self.read_of(recipe).and_then(|read| read.gone.as_ref());
        if suits && gone == Some(&recipe.data) {
            let file = only.dataset.file.clone();
            setup.complete(|recipe| recipe.data = file);
        }
    }

    fn read_datasets(&mut self, project: ProjectInfo, ctx: &mut AreaContext<'_>) {
        let core = Arc::clone(&ctx.services.core);
        let task = ctx
            .tasks
            .spawn(Msg::new("train_data.task_datasets"), true, move |task| {
                read_offered(core.as_ref(), &project, task)
            });
        self.datasets.start(task);
        self.look_for_only = true;
        self.began_ms = ctx.services.clock.now_ms();
        if self.datasets.value.is_none() {
            ctx.request(ShellRequest::WakeAfter(Duration::from_millis(MOMENT_MS)));
        }
    }

    /// Reads the graph `recipe` names, and looks whether the file of its dataset is there: the
    /// disk can be slow, and a frame never waits for it.
    fn read_model(&mut self, project: ProjectInfo, recipe: &Recipe, ctx: &AreaContext<'_>) {
        let core = Arc::clone(&ctx.services.core);
        let (path, data) = (recipe.graph.clone(), recipe.data.clone());
        self.graph = Some(path.clone());
        self.model.value = None;
        let task = ctx
            .tasks
            .spawn(Msg::new("train_data.task_model"), true, move |_| {
                let graph = core.load_graph(&project, &path)?;
                let longest = project.limits.graph.max_text_bytes;
                let there = resolve_in_project(&project.folder, &data, longest)
                    .is_ok_and(|path| path.is_file());
                Ok(ModelRead {
                    input: TokenInput::of(&graph),
                    graph: Arc::new(graph),
                    gone: (!there).then_some(data),
                })
            });
        self.model.start(task);
    }

    /// The graph of `recipe`, if it is read.
    fn read_of(&self, recipe: &Recipe) -> Option<&ModelRead> {
        let asked = self.graph.as_ref() == Some(&recipe.graph) && !self.model.is_running();
        self.model.value.as_ref().filter(|_| asked)
    }

    /// The token input of the graph of `recipe`, if it is known.
    fn input(&self, recipe: &Recipe) -> Option<&TokenInput> {
        self.read_of(recipe)?.input.as_ref()
    }

    /// Tells the other parts what is read of the recipe.
    fn share(&self, state: &mut TrainState) {
        let recipe = state.setup.as_ref().map(|setup| setup.form.recipe());
        let read = recipe.and_then(|recipe| Some((recipe, self.read_of(recipe)?)));
        let graph = read.map(|(recipe, read)| (recipe.graph.clone(), Arc::clone(&read.graph)));
        let chosen = recipe.and_then(|recipe| self.chosen(recipe));
        let learns_text = recipe.is_some_and(|recipe| Kind::of(recipe) != Kind::Dpo)
            && chosen.is_some_and(|chosen| chosen.dataset.manifest.format == DatasetFormat::Text);
        let holds_back = chosen.map(|chosen| {
            let mut splits = chosen.dataset.manifest.splits.iter();
            splits.any(|split| split.name == EvaluationChoice::HELD_OUT)
        });
        state.known.graph = graph;
        state.known.learns_text = learns_text;
        state.known.holds_back = holds_back;
    }

    /// Why a run of `recipe` cannot learn from `offered`, as far as it is known.
    fn misfit(&self, recipe: &Recipe, offered: &Offered, known: &Known) -> Option<Misfit> {
        let dataset = &offered.dataset;
        let pairs = known.holds_pairs(&dataset.file);
        if Kind::of(recipe) == Kind::Dpo {
            return pairs_misfit(dataset, pairs);
        }
        if pairs == Some(true) {
            return training_part_misfit(dataset).or(Some(Misfit::OnlyPairs));
        }
        data_misfit(dataset, offered.examples.as_ref(), self.input(recipe))
    }

    /// The dataset `recipe` names, if it is among those read.
    fn chosen(&self, recipe: &Recipe) -> Option<&Offered> {
        self.datasets
            .value
            .as_ref()?
            .iter()
            .find(|offered| offered.dataset.file == recipe.data)
    }

    /// Draws the datasets, or why there are none to choose from.
    fn body(
        &self,
        ui: &mut Ui,
        recipe: &Recipe,
        state: &TrainState,
        ctx: &AreaContext<'_>,
        acts: &mut Vec<Act>,
    ) {
        let texts = ctx.texts;
        let known = &state.known;
        if let Some(failure) = &self.datasets.failure {
            let content = failure_card(
                texts,
                Severity::Error,
                texts.text("train_data.failed"),
                failure,
                vec![texts.text("train_data.read_again")],
            );
            if side_card(ui, &content) == Some(0) {
                acts.push(Act::ReadAgain);
            }
            return;
        }
        let Some(all) = &self.datasets.value else {
            if self.datasets.is_running() {
                state_view(
                    ui,
                    ViewState::Loading {
                        label: &texts.text("train_data.loading"),
                        progress: None,
                        cancel: false,
                    },
                );
            } else {
                note(ui, &texts.text("train_data.stopped"));
                if ui.button(texts.text("train_data.read_again")).clicked() {
                    acts.push(Act::ReadAgain);
                }
            }
            return;
        };
        if all.is_empty() {
            // One sentence and one thing to do. The file the recipe names is of no help here.
            ui.add(Label::new(texts.text("train_data.empty")).wrap());
            ui.add_space(theme(ui).metrics().gap_s);
            add_button(ui, known.starts_next, texts, acts);
            return;
        }
        let named = !recipe.data.trim().is_empty();
        let chosen = all
            .iter()
            .position(|offered| offered.dataset.file == recipe.data);
        // While the list is read again, a dataset just added is not in it yet.
        if chosen.is_none() && named && !self.datasets.is_running() {
            let line = texts.format(
                "train_data.not_listed",
                &[("file", &text::visible_line(&recipe.data))],
            );
            status_line(ui, Sign::Attention, &line);
        }
        if !named {
            status_line(ui, Sign::Attention, &texts.text("train_data.choose"));
        }
        let mut draw = |ui: &mut Ui, index: usize, offered: &Offered| {
            let row = self.row(ui, offered, recipe, known, chosen == Some(index), ctx);
            // Where none is chosen, the choice begins with the first.
            if chosen.unwrap_or(0) == index {
                state.show.at(Spot::Data, ui, &row);
            }
            if row.clicked() && chosen != Some(index) {
                acts.push(Act::Choose(offered.dataset.file.clone()));
            }
        };
        // The one chosen is always in sight.
        let in_sight = |index: usize| index < SHOWN_AT_ONCE || chosen == Some(index);
        for (index, offered) in all.iter().enumerate().filter(|(index, _)| in_sight(*index)) {
            draw(ui, index, offered);
        }
        let hidden = (0..all.len()).filter(|index| !in_sight(*index)).count();
        if hidden > 0 {
            let title = texts.format("train_data.more", &[("count", &hidden.to_string())]);
            page::fold(ui, "train.dataset.more", &title, false, |ui| {
                for (index, offered) in all.iter().enumerate() {
                    if !in_sight(index) {
                        draw(ui, index, offered);
                    }
                }
            });
        }
        ui.add_space(theme(ui).metrics().gap_xs);
        add_button(ui, false, texts, acts);
    }

    /// One dataset: its name to choose it, its parts, and whether it suits the model. Returns the
    /// button with its name.
    fn row(
        &self,
        ui: &mut Ui,
        offered: &Offered,
        recipe: &Recipe,
        known: &Known,
        chosen: bool,
        ctx: &AreaContext<'_>,
    ) -> Response {
        let texts = ctx.texts;
        let misfit = self.misfit(recipe, offered, known);
        let arrangement = ctx.settings.workspace.arrangement;
        let name = text::visible_line(dataset_label(&offered.dataset.manifest, arrangement));
        let expert = arrangement == Arrangement::Expert;
        let about = about(&offered.dataset, expert, texts);
        let verdict = match &misfit {
            Some(misfit) => Some((Sign::Attention, texts.msg(&misfit.msg()))),
            None => chosen.then(|| self.verdict(recipe, offered, known, texts)),
        };
        let description = match &verdict {
            Some((_, verdict)) => format!("{about}. {verdict}"),
            None => about.clone(),
        };
        ui.push_id(("train.dataset", offered.dataset.file.as_str()), |ui| {
            let usable = chosen || misfit.is_none();
            let radio = ui.add_enabled(usable, RadioButton::new(chosen, name.as_str()));
            a11y::name(ui.ctx(), radio.id, &name, Some(&description));
            page::hint(ui, &about);
            if let Some((sign, verdict)) = &verdict {
                status_line(ui, *sign, verdict);
            }
            radio
        })
        .inner
    }

    /// What is known in favour of the dataset chosen, against which nothing is known.
    fn verdict(
        &self,
        recipe: &Recipe,
        offered: &Offered,
        known: &Known,
        texts: &UiTexts,
    ) -> (Sign, String) {
        if Kind::of(recipe) == Kind::Dpo {
            return match known.holds_pairs(&offered.dataset.file) {
                Some(true) => (Sign::Done, texts.text("dpo.dataset")),
                _ => (Sign::Hint, texts.text("train_data.fit_unknown")),
            };
        }
        let known = self.input(recipe).is_some();
        match (offered.dataset.manifest.format, &offered.examples) {
            (DatasetFormat::Text, _) if known => (Sign::Done, texts.text("train_data.fits")),
            (DatasetFormat::JsonLines, Some(facts)) if known && facts.all => {
                (Sign::Done, texts.text("train_data.fits"))
            }
            (DatasetFormat::JsonLines, Some(facts)) if known && facts.looked_at > 0 => {
                let count = text::count(texts, facts.looked_at);
                let line = texts.format("train_data.fits_so_far", &[("count", &count)]);
                (Sign::Done, line)
            }
            _ => (Sign::Hint, texts.text("train_data.fit_unknown")),
        }
    }
}

/// The button that takes a text of the person in; the `main` one where that comes next.
fn add_button(ui: &mut Ui, main: bool, texts: &UiTexts, acts: &mut Vec<Act>) {
    let add = ActionButton::new(&texts.text("train_data.add")).icon(Icon::Add);
    let add = if main { add.primary() } else { add };
    if ui.add(add).clicked() {
        acts.push(Act::Add);
    }
}

/// The datasets of `project`, and of those with examples what their first entries say.
fn read_offered(
    core: &dyn Core,
    project: &ProjectInfo,
    task: &TaskContext,
) -> Result<Vec<Offered>, CoreFailure> {
    let datasets = core.datasets(project, task)?;
    let mut all = Vec::with_capacity(datasets.len());
    for dataset in datasets {
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let readable = dataset.manifest.format == DatasetFormat::JsonLines
            && training_part_misfit(&dataset).is_none();
        // A preview that fails says nothing about the dataset: the start checks it.
        let examples = readable
            .then(|| {
                let name = &dataset.manifest.name;
                core.preview_dataset(project, name, TRAINING_PART, ENTRIES_LOOKED_AT)
            })
            .and_then(Result::ok)
            .map(|preview| ExampleFacts::of(&preview));
        all.push(Offered { dataset, examples });
    }
    Ok(all)
}

/// "2.0 KB to learn from", and for an `expert` "Parts: train, validation · 2.0 KB to learn
/// from".
fn about(dataset: &DatasetInfo, expert: bool, texts: &UiTexts) -> String {
    let splits = &dataset.manifest.splits;
    let learned_from = splits.iter().find(|split| split.name == TRAINING_PART);
    if let Some(split) = learned_from.filter(|_| !expert) {
        let size = size_text(split.bytes, texts);
        return texts.format("train_data.size", &[("size", &size)]);
    }
    let parts: Vec<String> = splits
        .iter()
        .map(|split| text::visible_line(&split.name))
        .collect();
    let parts = parts.join(", ");
    match learned_from {
        Some(split) => texts.format(
            "train_data.about",
            &[("parts", &parts), ("size", &size_text(split.bytes, texts))],
        ),
        None => texts.format("train_data.about_parts", &[("parts", &parts)]),
    }
}

impl AreaPart<TrainState> for DatasetPart {
    fn forget(&mut self) {
        self.datasets.cancel();
        self.model.cancel();
        *self = Self::default();
    }

    fn update(&mut self, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        self.datasets.poll();
        self.model.poll();
        self.put_wanted(state);
        self.choose_only(state, ctx);
        self.share(state);
        let in_front = ctx.state.area == Area::Train;
        let came = in_front && !self.in_front;
        self.in_front = in_front;
        let (true, Some(project)) = (in_front, project_of(ctx)) else {
            return;
        };
        if came {
            self.read_datasets(project.clone(), ctx);
            self.graph = None;
        }
        // One graph at a time: while a path is typed, the next one waits for the last.
        let recipe = state.setup.as_ref().map(|setup| setup.form.recipe());
        if let Some(recipe) = recipe
            && self.graph.as_ref() != Some(&recipe.graph)
            && !self.model.is_running()
        {
            self.read_model(project, recipe, ctx);
        }
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        self.datasets.cancel_if(task) || self.model.cancel_if(task)
    }

    fn is_busy(&self) -> bool {
        self.datasets.is_running() || self.model.is_running()
    }
}

impl TrainPart for DatasetPart {
    fn recipe_ui(&mut self, ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        let Some(recipe) = state
            .setup
            .as_ref()
            .map(|setup| setup.form.recipe().clone())
        else {
            return;
        };
        let mut acts = Vec::new();
        page::section(
            ui,
            "dataset",
            &ctx.texts.text("train_data.title"),
            None,
            |ui| self.body(ui, &recipe, state, ctx, &mut acts),
        );
        // It waits for datasets that are still being read, but for nothing else.
        let none = self.datasets.value.as_ref().is_none_or(Vec::is_empty);
        if none && !self.datasets.is_running() && state.show.spot() == Some(Spot::Data) {
            state.show.forget();
        }
        for act in acts {
            match act {
                Act::Choose(file) => {
                    if let Some(setup) = &mut state.setup {
                        setup.form.adjust(|recipe| recipe.data = file);
                    }
                }
                // The area Data asks for the file and takes it in, while this one stays in front.
                Act::Add => ctx.request(ShellRequest::AddTextToTrain { file: None }),
                Act::ReadAgain => {
                    if let Some(project) = project_of(ctx) {
                        self.datasets.failure = None;
                        self.graph = None;
                        self.read_datasets(project, ctx);
                    }
                }
            }
        }
    }

    fn start_blocked(&self, state: &TrainState, _ctx: &AreaContext<'_>) -> Option<&'static str> {
        // While the datasets are read again, what was known of them may be out of date.
        if self.datasets.is_running() {
            return None;
        }
        let recipe = state.setup.as_ref()?.form.recipe();
        self.misfit(recipe, self.chosen(recipe)?, &state.known)
            .map(|_| "train_data.blocked_misfit")
    }
}
