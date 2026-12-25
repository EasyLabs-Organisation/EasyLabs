//! The whole way of a person who opens EasyLabs for the first time, in one window on the real
//! core and the real worker: the language, a project from the template the window suggests, a
//! training, a try, a text of one's own with a part held back, a training with it, its
//! measure, two runs side by side, a third run that goes on from the first with an adapter
//! (LoRA), an export; then the window closes, and a new one finds everything again.
//!
//! The test clicks only what the window offers at that moment, and finds it by the key of its
//! text, so that a sentence may be worded anew. What it reads from the core only checks what
//! the window did. Each step has tests of its own, which look closer.
//!
//! That day has three runs, so it sets a few steps in the recipe. Only the shortest way, one
//! click to a trained model, trains as long as the recipe of the template says, and reads what
//! the model then writes.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::real::{RECIPE, few_steps, live_core, set_steps};
use common::{WIDE, harness_with, home, scratch_folder, wait_until_idle};
use easylabs_gui::{
    App, Areas, CompareArea, CoreDatasets, CoreGraphStore, CoreRunGraphs, CoreTemplates, DataArea,
    DesignArea, FileDialogs, NoFonts, Services, StartArea, UiTexts,
};
use easylabs_i18n::Language;
use easylabs_ir::{Recipe, SafetyProfile, StartWeights};
use easylabs_workbench::{Area, Core, Dialog, ProjectInfo, RunId, RunState, TaskContext};
use egui::accesskit::{Role, Toggled};
use egui::{ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// How long the window may take for what the real worker computes; only a bound for a
/// test that fails, never a reason to pass.
const PATIENCE: Duration = Duration::from_secs(120);

/// The same for a run as long as the recipe of its template says.
const WHOLE_RUN: Duration = Duration::from_secs(600);

/// What the person calls the project.
const PROJECT: &str = "My first model";

type Window = Harness<'static, App>;

/// The dialogs of the system. Each question gets the answer that belongs to its title; a
/// question nobody expects is cancelled.
struct Answers {
    /// The text of the person.
    story: PathBuf,
    /// The empty folder for the exported model.
    export: PathBuf,
    texts: UiTexts,
}

impl FileDialogs for Answers {
    fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        let export = self
            .texts
            .format("export.window.choose_folder", &[("run", "")]);
        title
            .starts_with(export.trim_end())
            .then(|| self.export.clone())
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        Some(self.story.clone())
    }
}

fn english() -> UiTexts {
    UiTexts::new(Language::En).unwrap()
}

/// A window on `core`, wired as the program wires it.
fn window(core: &Arc<dyn Core>, scratch: &Path) -> Window {
    let areas = Areas::standard()
        .with(Box::new(StartArea::with_templates(Arc::new(
            CoreTemplates::new(Arc::clone(core)),
        ))))
        .with(Box::new(DataArea::with_source(Arc::new(
            CoreDatasets::new(Arc::clone(core)),
        ))))
        .with(Box::new(DesignArea::with_store(Arc::new(
            CoreGraphStore::new(Arc::clone(core)),
        ))))
        .with(Box::new(CompareArea::with_graphs(Arc::new(
            CoreRunGraphs::new(Arc::clone(core)),
        ))));
    let answers = Answers {
        story: scratch.join("My story.txt"),
        export: scratch.join("my-model"),
        texts: english(),
    };
    let services = Services::new(Arc::clone(core), home(scratch))
        .with_files(Arc::new(answers))
        .with_fonts(Arc::new(NoFonts))
        .with_system_language(Language::De);
    harness_with(services, areas, WIDE)
}

fn shows(harness: &Window, part: &str) -> bool {
    harness.query_all_by_label_contains(part).next().is_some()
}

/// Steps frames until `done` says so.
#[track_caller]
fn until(harness: &mut Window, what: &str, done: impl Fn(&Window) -> bool) {
    until_within(harness, PATIENCE, what, done);
}

/// As [`until`], for what may take as long as `patience`.
#[track_caller]
fn until_within(
    harness: &mut Window,
    patience: Duration,
    what: &str,
    done: impl Fn(&Window) -> bool,
) {
    let started = Instant::now();
    while !done(harness) {
        assert!(started.elapsed() < patience, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
        harness.step();
    }
}

/// Steps frames until the window shows `part`.
#[track_caller]
fn until_shown(harness: &mut Window, part: &str) {
    until(harness, part, |harness| shows(harness, part));
}

/// Brings the last control `label` of the kind `role` into view and clicks it. What it needs are
/// a few frames, not a window at rest: every piece of an answer that a model gives by itself
/// after its training wakes the window.
#[track_caller]
fn press_last(harness: &mut Window, role: Role, label: &str) {
    const SCROLLED: usize = 4;
    let last = harness.get_all_by_role_and_label(role, label).last();
    last.unwrap().scroll_to_me();
    harness.run_steps(SCROLLED);
    let last = harness.get_all_by_role_and_label(role, label).last();
    last.unwrap().click();
    harness.step();
}

/// Waits for the control `label` of the kind `role`, which has to be usable, clicks it and
/// draws one frame. More is not awaited: the click may start what takes long.
#[track_caller]
fn click(harness: &mut Window, role: Role, label: &str) {
    until(harness, label, |harness| {
        harness
            .query_all_by_role_and_label(role, label)
            .any(|node| !node.accesskit_node().is_disabled())
    });
    wait_until_idle(harness);
    // There is no other one.
    let _ = common::control(harness, role, label);
    press_last(harness, role, label);
}

/// Goes to the area with the name `key`, with its button in the rail.
#[track_caller]
fn go_to(harness: &mut Window, texts: &UiTexts, key: &str, area: Area) {
    let (areas, name) = (texts.text("shell.areas"), texts.text(key));
    let rail = harness.get_by_role_and_label(Role::Region, &areas);
    rail.get_by_role_and_label(Role::Button, &name).click();
    harness.step();
    wait_until_idle(harness);
    assert_eq!(harness.state().state().area, area);
}

/// What the window calls `run` in a sentence that says "run" before the name. Beside `others`,
/// the other runs of the project, runs of the same minute are told apart by their seconds.
fn name_in_sentence(texts: &UiTexts, run: &RunId, others: &[&RunId]) -> String {
    let alone = texts.run_name(run.as_str());
    let in_sentence = texts.run_in_sentence(run.as_str());
    // What the sentence says itself.
    let word = alone.strip_suffix(in_sentence.as_str()).unwrap();
    let runs = std::iter::once(run).chain(others.iter().copied());
    let runs: Vec<&str> = runs.map(RunId::as_str).collect();
    let names = texts.run_names(&runs);
    names[0].strip_prefix(word).unwrap().to_owned()
}

/// Waits until the window has said that `run`, the one after `before`, is finished after `steps`
/// steps.
#[track_caller]
fn until_said_finished(
    harness: &mut Window,
    texts: &UiTexts,
    run: &RunId,
    before: &[&RunId],
    steps: u64,
) {
    let (run, steps) = (name_in_sentence(texts, run, before), steps.to_string());
    let said = [("run", run.as_str()), ("step", steps.as_str())];
    until_shown(harness, &texts.format("train.announce.finished", &said));
}

/// Starts the recipe on screen, which has `steps` steps, and waits until its run, the one after
/// `before`, is finished and the window has said so.
#[track_caller]
fn train(
    harness: &mut Window,
    texts: &UiTexts,
    core: &Arc<dyn Core>,
    project: &ProjectInfo,
    steps: u64,
    before: &[&RunId],
) -> RunId {
    click(harness, Role::Button, &texts.text("train.recipe.start"));
    let new = || {
        let runs = core.runs(project).unwrap();
        runs.into_iter().find(|run| !before.contains(&&run.run))
    };
    until(harness, "the run finishes", |_| {
        let run = new();
        if let Some(run) = &run {
            let ended_badly = matches!(run.state, RunState::Failed | RunState::Damaged);
            assert!(!ended_badly, "{run:?}");
        }
        run.is_some_and(|run| run.state == RunState::Finished)
    });
    let run = new().unwrap();
    assert!(run.last_loss.unwrap().is_finite());
    assert_eq!(run.last_step, Some(steps));
    until_said_finished(harness, texts, &run.run, before, steps);
    wait_until_idle(harness);
    run.run
}

fn commands(harness: &Window) -> Vec<ViewportCommand> {
    harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default()
}

/// Closes the window with the button of its frame. If the window asks about changes that are
/// not saved, the person saves them.
#[track_caller]
fn close(mut harness: Window, texts: &UiTexts) {
    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    harness.step();
    if commands(&harness).contains(&ViewportCommand::CancelClose) {
        harness.run();
        let save = texts.text("unsaved.save");
        harness.get_by_role_and_label(Role::Button, &save).click();
        until(&mut harness, "the window closes", |harness| {
            commands(harness).contains(&ViewportCommand::Close)
        });
    }
}

/// Forty paragraphs of two lines; no line is there twice.
fn story() -> String {
    let paragraph = |day: u32| {
        format!(
            "On day {day} the fox walked {day} miles along the river.\n\
             There it met {day} frogs and asked them for the way home.\n"
        )
    };
    (1..=40).map(paragraph).collect::<Vec<_>>().join("\n")
}

/// Answers the first question of the window, which then shows the page to begin on.
fn answer_the_first_question(harness: &mut Window, texts: &UiTexts) {
    let dialogs = &harness.state().state().dialogs;
    assert!(dialogs.contains(&Dialog::FirstStart));
    let language = texts.language_name(Language::En);
    click(harness, Role::RadioButton, &language);
    // The computer speaks German; from here on the window speaks what was chosen.
    click(harness, Role::Button, &texts.text("first_start.start"));
    wait_until_idle(harness);
    assert_eq!(harness.state().settings().language, Some(Language::En));

    until_shown(harness, &texts.text("templates.first_title"));
}

/// Answers the first question of the window and makes a project from the template that stands
/// first. Nothing but its name is asked.
fn begin(harness: &mut Window, texts: &UiTexts, core: &Arc<dyn Core>) -> ProjectInfo {
    answer_the_first_question(harness, texts);
    let suggested = core.templates().unwrap().remove(0);
    let title = suggested.title.get(Language::En);
    let create = texts.format("templates.create", &[("title", title)]);
    click(harness, Role::Button, &create);
    // The name the question proposes is marked: what is typed takes its place.
    let field = texts.text("naming.name");
    until_shown(harness, &field);
    harness
        .get_by_role_and_label(Role::TextInput, &field)
        .type_text(PROJECT);
    harness.run();
    click(harness, Role::Button, &texts.text("naming.make"));
    until(harness, "the project is made", |harness| {
        harness.state().state().project.is_some()
    });
    wait_until_idle(harness);
    let open = harness.state().state().project.as_ref().unwrap();
    assert_eq!(open.info.profile.profile(), Some(SafetyProfile::Learning));
    open.info.clone()
}

/// Tries out `run`, which has just finished after `steps` steps, with the input the window
/// suggests.
fn try_out(harness: &mut Window, texts: &UiTexts, run: &RunId, steps: u64) {
    // The button of the run stands below the one in the header of the window.
    press_last(harness, Role::Button, &texts.text("train.run.try_out"));
    // Who comes from a run needs no further click: its model is asked at once.
    until_shown(harness, &texts.text("try_out.answer.cut"));
    let (called, steps) = (texts.run_name(run.as_str()), steps.to_string());
    let of = [("run", called.as_str()), ("step", steps.as_str())];
    until_shown(harness, &texts.format("try_out.answer.of", &of));
    click(
        harness,
        Role::Button,
        &texts.text("window_placeholder.close"),
    );
    wait_until_idle(harness);
    assert!(!harness.state().state().try_out_open);
}

/// Adds the text of the person. Choosing the file is all there is to do: the recipe learns from
/// it then, and the area stays on screen.
fn add_own_text(harness: &mut Window, texts: &UiTexts) {
    click(harness, Role::Button, &texts.text("train_data.add"));
    until(harness, "the text is in the recipe", |harness| {
        harness
            .query_by_role_and_label(Role::RadioButton, "my_story")
            .is_some_and(|row| row.accesskit_node().toggled() == Some(Toggled::True))
    });
    wait_until_idle(harness);
    assert_eq!(harness.state().state().area, Area::Train);
    until_shown(harness, &texts.text("train_data.fits"));
    // A part is held back without a choice of the person, and the area Data says how much.
    go_to(harness, texts, "area.data", Area::Data);
    for entries in ["72", "8"] {
        let amount = [("entries", entries), ("size", "")];
        until_shown(harness, &texts.format("data.hold_out.amount", &amount));
    }
    go_to(harness, texts, "area.train", Area::Train);
    until_shown(harness, &texts.text("train_data.fits"));
}

/// Measures the run the window calls `called`, which has just finished, on the part that was held
/// back. Its button leads there, and nobody has to choose the run or the part.
fn measure(harness: &mut Window, texts: &UiTexts, called: &str) {
    click(harness, Role::Button, &texts.text("train.run.evaluate"));
    wait_until_idle(harness);
    assert_eq!(harness.state().state().area, Area::Compare);
    until_shown(harness, &texts.text("seed_group.held_out"));
    wait_until_idle(harness);
    let part = texts.text("data.part.check");
    let on = [("split", part.as_str()), ("dataset", "my_story")];
    until_shown(harness, &texts.format("evaluate.result.data", &on));
    until_shown(harness, called);
    let accuracy = texts.format("evaluate.result.accuracy", &[("share", "\u{0}")]);
    let (before, _) = accuracy.split_once('\u{0}').unwrap();
    until_shown(harness, before);
    click(harness, Role::Button, &texts.text("evaluate.back"));
    wait_until_idle(harness);
}

/// The text the model of `project` learns from with `recipe`.
fn learned_from(core: &Arc<dyn Core>, project: &ProjectInfo, recipe: &Recipe) -> String {
    let datasets = core.datasets(project, &TaskContext::detached()).unwrap();
    let used = datasets.iter().find(|dataset| dataset.file == recipe.data);
    let splits = &used.unwrap().manifest.splits;
    let train = splits.iter().find(|split| split.name == "train").unwrap();
    std::fs::read_to_string(project.folder.join(&train.file)).unwrap()
}

/// The first answer of a model as the area Train shows it below its title: the input it goes on
/// from and what it wrote, line by line.
fn first_answer(harness: &Window, texts: &UiTexts) -> String {
    let title = texts.text("train.first_answer.title");
    let title = harness.get_by_role_and_label(Role::Heading, &title);
    let place = title.accesskit_node().parent().unwrap();
    let lines: Vec<String> = place
        .children()
        .filter(|line| line.role() == Role::Label)
        .filter_map(|line| line.value())
        .collect();
    lines.join("\n")
}

/// The words of `text`.
fn words(text: &str) -> BTreeSet<&str> {
    text.split(|letter: char| !letter.is_alphabetic())
        .filter(|word| !word.is_empty())
        .collect()
}

/// The shortest way there is: one click after the first question, and a model has learned to
/// write sentences.
#[test]
fn one_click_leads_from_the_first_page_to_a_trained_model() {
    let scratch = scratch_folder("whole-way-one-click");
    let texts = &english();
    let core = live_core(&scratch);
    let mut harness = window(&core, &scratch);
    answer_the_first_question(&mut harness, texts);
    click(
        &mut harness,
        Role::Button,
        &texts.text("templates.train_now"),
    );
    until(&mut harness, "the project is made", |harness| {
        harness.state().state().project.is_some()
    });
    let open = harness.state().state().project.as_ref().unwrap();
    let project = open.info.clone();
    assert_eq!(project.file.name, texts.text("templates.first_name"));
    // The first template trains as long as its recipe says; nobody shortened it for a test.
    let recipe = core.load_recipe(&project, RECIPE).unwrap();
    until_within(&mut harness, WHOLE_RUN, "the run finishes", |_| {
        let runs = core.runs(&project).unwrap();
        for run in &runs {
            let ended_badly = matches!(run.state, RunState::Failed | RunState::Damaged);
            assert!(!ended_badly, "{run:?}");
        }
        runs.iter().any(|run| run.state == RunState::Finished)
    });
    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 1, "one click, one run");
    assert_eq!(runs[0].last_step, Some(recipe.steps));
    until_said_finished(&mut harness, texts, &runs[0].run, &[], recipe.steps);
    wait_until_idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Train);
    // What the model has learned shows without a further click: it goes on from the beginning of
    // a sentence it never read, in whole words of the sentences it learned from.
    until_shown(&mut harness, &texts.text("train.first_answer.said"));
    let written = first_answer(&harness, texts);
    assert!(written.contains(".\n"), "no sentence ends: {written:?}");
    let learned = learned_from(&core, &project, &recipe);
    let known = words(&learned);
    // An answer ends at a number of letters, so its last word may be cut off.
    let (whole, _) = written
        .trim_end_matches('…')
        .rsplit_once(|letter: char| !letter.is_alphabetic())
        .unwrap();
    for word in words(whole) {
        assert!(known.contains(word), "“{word}” is no word: {written:?}");
    }
    close(harness, texts);
}

#[test]
fn a_first_day_from_the_language_to_a_window_that_finds_everything_again() {
    let scratch = scratch_folder("whole-way");
    // As the dialogs of the system leave it: a new folder, made in the dialog.
    std::fs::create_dir(scratch.join("my-model")).unwrap();
    std::fs::write(scratch.join("My story.txt"), story()).unwrap();
    let texts = &english();
    let core = live_core(&scratch);
    let mut harness = window(&core, &scratch);

    let project = begin(&mut harness, texts, &core);
    assert_eq!(project.file.name, PROJECT);
    let folder = home(&scratch).root().join("projects").join(PROJECT);
    assert!(folder.join("easylabs.toml").is_file());

    go_to(&mut harness, texts, "area.train", Area::Train);
    until_shown(&mut harness, &texts.text("train_data.fits"));
    // Three runs of a day need no good models. The recipe on screen keeps the steps for them all.
    let recipe = core.load_recipe(&project, RECIPE).unwrap();
    let steps = few_steps(&recipe);
    assert!(steps < recipe.steps, "{steps}");
    set_steps(&mut harness, steps);
    let first = train(&mut harness, texts, &core, &project, steps, &[]);
    try_out(&mut harness, texts, &first, steps);

    add_own_text(&mut harness, texts);
    let second = train(&mut harness, texts, &core, &project, steps, &[&first]);
    let detail = core.run_detail(&project, &second).unwrap();
    assert_eq!(detail.recipe.data, "data/my_story.json");
    assert_eq!(detail.recipe.start, None);

    let names = texts.run_names(&[first.as_str(), second.as_str()]);
    measure(&mut harness, texts, &names[1]);

    // The run that was measured is still chosen; one more click puts the first beside it.
    let chosen = harness.get_by_role_and_label(Role::CheckBox, &names[1]);
    assert_eq!(chosen.accesskit_node().toggled(), Some(Toggled::True));
    click(&mut harness, Role::CheckBox, &names[0]);
    // They learned from different texts. The window says that no winner can be named.
    until_shown(&mut harness, &texts.text("compare.level.not_comparable"));
    until_shown(&mut harness, &texts.text("compare.finding.different_data"));
    wait_until_idle(&mut harness);

    // On from the first run, although the newest one is preselected.
    go_to(&mut harness, texts, "area.train", Area::Train);
    let new = texts.text("start_weights.now_new");
    let usual = texts.text("train_kind.plain");
    let more = texts.text("train.recipe.more");
    let start = texts.format("start_weights.now", &[("from", &new)]);
    let kind = texts.format("train_kind.now", &[("kind", &usual)]);
    for line in [&more, &start, &kind] {
        click(&mut harness, Role::DisclosureTriangle, line);
    }
    let from_run = texts.text("start_weights.run");
    click(&mut harness, Role::RadioButton, &from_run);
    click(&mut harness, Role::RadioButton, &names[0]);
    click(
        &mut harness,
        Role::RadioButton,
        &texts.text("train_kind.lora"),
    );
    wait_until_idle(&mut harness);
    let fits = texts.format("start_weights.fits", &[("name", names[0].as_str())]);
    until_shown(&mut harness, &fits);
    let before = [&first, &second];
    let third = train(&mut harness, texts, &core, &project, steps, &before);
    let detail = core.run_detail(&project, &third).unwrap();
    let from_first = StartWeights::Run {
        run: first.as_str().to_owned(),
        step: Some(steps),
    };
    assert_eq!(detail.manifest.start.unwrap().source, from_first);
    let rank = detail.recipe.adapter.unwrap().rank.to_string();
    until_shown(&mut harness, &texts.format("lora.run", &[("rank", &rank)]));
    let called = name_in_sentence(texts, &first, &[&second, &third]);
    let steps = steps.to_string();
    let began = [("run", called.as_str()), ("step", steps.as_str())];
    until_shown(
        &mut harness,
        &texts.format("start_weights.began_at", &began),
    );

    click(
        &mut harness,
        Role::Button,
        &texts.text("export.window.start"),
    );
    let done = [("step", steps.as_str()), ("folder", "my-model")];
    until_shown(&mut harness, &texts.format("export.done", &done));
    wait_until_idle(&mut harness);
    let weights = std::fs::read(scratch.join("my-model/model.safetensors")).unwrap();
    assert!(!weights.is_empty());

    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 3);
    close(harness, texts);
    drop(core);

    // The next day: a new core and a new window, which know only what is on the disk.
    let core = live_core(&scratch);
    let mut harness = window(&core, &scratch);
    assert!(harness.state().state().dialogs.is_empty());
    until_shown(&mut harness, &texts.text("start.back_title"));
    let go_on = texts.format("start.go_on_project", &[("name", PROJECT)]);
    click(&mut harness, Role::Button, &go_on);
    until(&mut harness, "the project opens", |harness| {
        harness.state().state().project.is_some()
    });
    wait_until_idle(&mut harness);
    let open = harness.state().state().project.as_ref().unwrap();
    assert_eq!(open.info.folder, project.folder);
    assert_eq!(core.runs(&project).unwrap(), runs);

    go_to(&mut harness, texts, "area.compare", Area::Compare);
    for named in texts.run_names(&[first.as_str(), second.as_str(), third.as_str()]) {
        until(&mut harness, &named, |harness| {
            let role = Role::CheckBox;
            let listed = harness.query_by_role_and_label(role, &named);
            listed.is_some()
        });
    }
    go_to(&mut harness, texts, "area.data", Area::Data);
    until_shown(&mut harness, "my_story");
    let datasets = core.datasets(&project, &TaskContext::detached()).unwrap();
    let story = datasets
        .iter()
        .find(|dataset| dataset.manifest.name == "my_story")
        .unwrap();
    let parts: Vec<&str> = story
        .manifest
        .splits
        .iter()
        .map(|split| split.name.as_str())
        .collect();
    assert_eq!(parts, ["train", "validation"]);
    let again = std::fs::read(scratch.join("my-model/model.safetensors")).unwrap();
    assert_eq!(again, weights);

    // What was trained yesterday can go on today. The recipe is the one from yesterday evening,
    // and the line that folds away what few people change names what is set there.
    go_to(&mut harness, texts, "area.train", Area::Train);
    let lora = texts.text("train.recipe.set.lora");
    let more = texts.format("train.recipe.more_with", &[("set", &lora)]);
    click(&mut harness, Role::DisclosureTriangle, &more);
    until(&mut harness, "a run can be built on", |harness| {
        let role = Role::RadioButton;
        let radio = harness.query_by_role_and_label(role, &from_run);
        radio.is_some_and(|radio| !radio.accesskit_node().is_disabled())
    });
    close(harness, texts);
}
