//! What a run learns from, chosen by name: every state of the choice, why a dataset does not
//! suit the model, and the way from the area Data to a training without a path.

mod common;
mod train_support;

use easylabs_egui_kit::testing::assert_named;
use easylabs_gui::areas::TrainAbilities;
use easylabs_gui::{
    AreaContext, AreaView, Areas, CoreDatasets, DataArea, FileDialogs, ShellRequest,
};
use easylabs_i18n::Language;
use easylabs_ir::{DatasetFormat, DatasetManifest, DatasetSplit, Graph, Recipe, SCHEMA_VERSION};
use easylabs_workbench::{
    Area, Core, CoreFailure, CoreMethod, DatasetInfo, FakeCore, FakeCoreBuilder, HoldOut, PaneKind,
    SplitIntegrity, TaskContext,
};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, Ui, ViewportCommand};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use train_support::{Lab, RECIPE_FILE, Setup, TestSource, lab, standard};

/// The dataset `name`, described by `data/<name>.json`, with the parts `parts` of 2 KB.
fn dataset(name: &str, format: DatasetFormat, parts: &[&str]) -> DatasetInfo {
    DatasetInfo {
        file: format!("data/{name}.json"),
        manifest: DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: name.to_owned(),
            title: None,
            format,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: parts
                .iter()
                .map(|part| DatasetSplit {
                    name: (*part).to_owned(),
                    file: format!("data/{name}/{part}.txt"),
                    sha256: "ab".repeat(32),
                    bytes: 2048,
                })
                .collect(),
        },
        splits: parts
            .iter()
            .map(|part| ((*part).to_owned(), SplitIntegrity::Verified))
            .collect(),
    }
}

fn text(name: &str) -> DatasetInfo {
    dataset(name, DatasetFormat::Text, &["train", "validation"])
}

/// What makes the source of a window from its core and the recipe of its project.
type MakeSource = fn(Arc<FakeCore>, Recipe) -> TestSource;

/// A graph whose token input knows `vocab` tokens and reads 16 of them.
fn graph(vocab: u32) -> Graph {
    let nodes = format!(
        r#"{{"id": "ids", "block": "std.input_ids",
            "params": {{"vocab": {vocab}, "context": 16}}}}"#
    );
    let text = format!(
        r#"{{"schema_version": 1, "name": "main", "nodes": [{nodes}],
            "outputs": [{{"node": "ids", "port": "out"}}]}}"#
    );
    Graph::from_json(text.as_bytes()).unwrap()
}

/// A setup whose core has a model of `vocab` tokens and `datasets`.
fn with(vocab: u32, datasets: Vec<DatasetInfo>) -> Setup {
    with_core(move |builder| {
        datasets
            .into_iter()
            .fold(builder.graph("graphs/main.json", graph(vocab)), |b, d| {
                b.dataset(d)
            })
    })
}

fn with_core(change: impl FnOnce(FakeCoreBuilder) -> FakeCoreBuilder + 'static) -> Setup {
    Setup {
        core: Some(Box::new(change)),
        ..Setup::default()
    }
}

impl Lab {
    /// Whether the dataset `name` is the one chosen.
    fn is_chosen(&self, name: &str) -> bool {
        self.harness
            .get_by_role_and_label(Role::RadioButton, name)
            .accesskit_node()
            .toggled()
            == Some(Toggled::True)
    }

    fn can_choose(&self, name: &str) -> bool {
        !self
            .harness
            .get_by_role_and_label(Role::RadioButton, name)
            .accesskit_node()
            .is_disabled()
    }

    fn can_start(&self) -> bool {
        !common::control(&self.harness, Role::Button, "Start training")
            .accesskit_node()
            .is_disabled()
    }

    fn choose(&mut self, name: &str) {
        self.harness
            .get_by_role_and_label(Role::RadioButton, name)
            .scroll_to_me();
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::RadioButton, name)
            .click();
        common::wait_until_idle(&mut self.harness);
    }

    /// The dataset file of every run started so far.
    fn learned_from(&self) -> Vec<String> {
        self.calls()
            .starts
            .iter()
            .map(|(recipe, _)| recipe.data.clone())
            .collect()
    }

    fn area(&self) -> Area {
        self.harness.state().state().area
    }

    /// Steps frames until `done` says so, without waiting for the window to rest: a call of the
    /// core that is held back keeps it busy.
    #[track_caller]
    fn step_until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let since = Instant::now();
        while !done(self) {
            assert!(since.elapsed() < common::PATIENCE, "never: {what}");
            self.harness.step();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The person chooses a text of their own in the recipe, and the core takes its time with
    /// it: until the test lets the import go on.
    #[track_caller]
    fn begin_to_add_a_text(&mut self) {
        let core = Arc::clone(&self.source.core);
        core.hold(CoreMethod::ImportDataset);
        let add = "Add a text file…";
        common::control(&self.harness, Role::Button, add).scroll_to_me();
        self.harness.run();
        common::control(&self.harness, Role::Button, add).click();
        self.step_until("the text is being taken in", |_| {
            core.calls(CoreMethod::ImportDataset) == 1
        });
    }
}

/// Takes the text "My story.txt" in at once, as the area Data does as soon as the person chose
/// the file.
struct TakesIn;

impl AreaView for TakesIn {
    fn area(&self) -> Area {
        Area::Data
    }

    fn pane_ui(&mut self, _ui: &mut Ui, _pane: PaneKind, _ctx: &mut AreaContext<'_>) {}

    fn add_text_to_train(&mut self, file: Option<PathBuf>, ctx: &mut AreaContext<'_>) {
        assert_eq!(file, None, "the person chooses the file");
        let project = &ctx.state.project.as_ref().unwrap().info;
        let story = Path::new("My story.txt");
        let task = TaskContext::detached();
        let core = &ctx.services.core;
        let added = core.import_dataset(project, story, Some(HoldOut::default()), &task);
        let data = added.unwrap().dataset.file;
        ctx.request(ShellRequest::LearnFrom { data });
    }
}

/// Without a dataset there is one sentence and one thing to do. What the recipe names is of no
/// help then, but nothing is known against it either: the core decides at the start.
#[test]
fn without_a_dataset_there_is_one_sentence_and_the_button_to_add_a_text() {
    let lab = lab("dataset-none", Setup::default(), standard);
    lab.expect("There is nothing to learn from yet.");
    assert!(!lab.shows("data/tiny.json"));
    assert!(!lab.shows("Choose a dataset"));
    common::control(&lab.harness, Role::Button, "Add a text file…");
    assert!(lab.can_start());
    assert_named(&lab.harness);
}

#[test]
fn a_text_added_from_the_recipe_is_chosen_there_and_the_area_stays() {
    let setup = Setup {
        stand_in: Some(Box::new(TakesIn)),
        ..with(256, Vec::new())
    };
    let mut lab = lab("dataset-added", setup, standard);
    lab.expect("There is nothing to learn from yet.");
    lab.click("Add a text file…");
    assert_eq!(lab.harness.state().state().area, Area::Train);
    assert!(lab.is_chosen("my_story"));
    let row = lab
        .harness
        .get_by_role_and_label(Role::RadioButton, "my_story");
    assert!(row.is_focused(), "the keyboard goes along");
    lab.expect("Suits the model.");
    lab.click("Start training");
    assert_eq!(lab.learned_from(), ["data/my_story.json"]);
}

/// How much there is to learn from says enough; into which parts a dataset is divided, the area
/// Data shows, and here only experts see it.
#[test]
fn one_dataset_that_suits_is_shown_with_its_size() {
    let experts = Setup {
        expert: true,
        ..with(256, vec![text("tiny")])
    };
    let experts = lab("dataset-one-expert", experts, standard);
    experts.expect("Parts: train, validation · ");

    let mut lab = lab("dataset-one", with(256, vec![text("tiny")]), standard);
    assert!(lab.is_chosen("tiny"));
    lab.expect(" to learn from");
    assert!(!lab.shows("Parts:"));
    lab.expect("Suits the model.");
    assert_named(&lab.harness);
    lab.click("Start training");
    assert_eq!(lab.learned_from(), ["data/tiny.json"]);
}

/// A dataset can have a title beside its name. That is what the simple view calls it; experts
/// read the name, which files and commands use.
#[test]
fn the_simple_view_calls_a_dataset_by_its_title() {
    let setup = |expert: bool| {
        let mut titled = text("tiny");
        titled.manifest.title = Some("Example sentences".to_owned());
        Setup {
            expert,
            ..with(256, vec![titled])
        }
    };
    let experts = lab("dataset-title-expert", setup(true), standard);
    assert!(experts.is_chosen("tiny"));
    assert!(!experts.shows("Example sentences"));

    let mut lab = lab("dataset-title", setup(false), standard);
    assert!(lab.is_chosen("Example sentences"));
    assert_named(&lab.harness);
    lab.click("Start training");
    assert_eq!(lab.learned_from(), ["data/tiny.json"]);
}

#[test]
fn another_dataset_is_chosen_by_name_and_taken_back_in_one_step() {
    let setup = with(256, vec![text("notes"), text("tiny")]);
    let mut lab = lab("dataset-several", setup, standard);
    assert!(lab.is_chosen("tiny") && !lab.is_chosen("notes"));
    lab.choose("notes");
    assert!(lab.is_chosen("notes") && !lab.is_chosen("tiny"));
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
    assert!(lab.is_chosen("tiny"), "one step back");
    lab.choose("notes");
    lab.click("Start training");
    assert_eq!(lab.learned_from(), ["data/notes.json"]);
}

#[test]
fn a_dataset_is_chosen_with_the_keyboard_alone() {
    let setup = with(256, vec![text("notes"), text("tiny")]);
    let mut lab = lab("dataset-keys", setup, standard);
    let focused = |lab: &Lab| {
        lab.harness
            .get_by_role_and_label(Role::RadioButton, "notes")
            .is_focused()
    };
    for _ in 0..200 {
        if focused(&lab) {
            break;
        }
        lab.harness.key_press(Key::Tab);
        lab.harness.run();
    }
    assert!(focused(&lab), "Tab reaches the dataset");
    lab.harness.key_press(Key::Space);
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.is_chosen("notes"));
}

#[test]
fn a_dataset_that_does_not_suit_stays_in_sight_and_says_why() {
    let lines = vec![r#"{"ids":[1,2],"target":[2,3]}"#.to_owned()];
    let setup = with_core(move |builder| {
        builder
            .graph("graphs/main.json", graph(29))
            .dataset(dataset("tiny", DatasetFormat::JsonLines, &["train"]))
            .dataset_preview("tiny", "train", lines)
            .dataset(text("story"))
            .dataset(dataset("apart", DatasetFormat::Text, &["validation"]))
    });
    let lab = lab("dataset-misfit", setup, standard);
    lab.expect("Suits the model.");
    assert!(!lab.can_choose("story") && !lab.can_choose("apart"));
    lab.expect("it knows only 29 different numbers");
    lab.expect("It has no part “train”");
    assert!(lab.can_start(), "the one chosen suits");
}

#[test]
fn a_dataset_that_does_not_suit_but_is_in_the_recipe_keeps_the_start_off() {
    let mut lab = lab("dataset-blocked", with(29, vec![text("tiny")]), standard);
    assert!(lab.is_chosen("tiny"));
    assert!(!lab.can_start());
    lab.expect("The selected dataset does not suit.");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    assert!(lab.learned_from().is_empty(), "the shortcut starts nothing");
}

#[test]
fn a_graph_that_cannot_be_read_keeps_nothing_off() {
    let setup = with_core(|builder| builder.dataset(text("tiny")));
    let lab = lab("dataset-unknown", setup, standard);
    lab.expect("EasyLabs checks at the start whether it suits the model.");
    assert!(lab.can_start());
}

#[test]
fn datasets_that_cannot_be_read_are_a_card_and_are_read_again() {
    let setup = with_core(|builder| {
        builder.dataset(text("tiny")).fail(
            CoreMethod::Datasets,
            CoreFailure::other("EL-DATA-011", "the folder data cannot be read"),
        )
    });
    let mut lab = lab("dataset-failed", setup, standard);
    lab.expect("The datasets could not be read");
    assert!(lab.can_start(), "the core decides at the start");
    let core = Arc::clone(&lab.source.core);
    core.set_failure(CoreMethod::Datasets, None);
    core.hold(CoreMethod::Datasets);
    lab.harness
        .get_by_role_and_label(Role::Button, "Read the datasets again")
        .click();
    lab.harness.step();
    lab.harness.step();
    lab.expect("Reading the datasets…");
    core.release(CoreMethod::Datasets);
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.is_chosen("tiny"));
}

/// A large text is read for long. After a moment the start is there all the same: nothing is known
/// against it.
#[test]
fn a_long_first_reading_of_the_datasets_hides_the_start_only_for_a_moment() {
    let is_shown = |lab: &Lab| {
        let start = "Start training";
        let mut starts = lab.harness.query_all_by_role_and_label(Role::Button, start);
        starts.next().is_some()
    };
    let mut lab = lab("dataset-long", with(256, vec![text("tiny")]), standard);
    let core = Arc::clone(&lab.source.core);
    let before = core.calls(CoreMethod::Datasets);
    core.hold(CoreMethod::Datasets);
    // A project that is opened once more is read anew.
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    lab.step_until("all but the datasets is read", |lab| {
        let steps = lab
            .harness
            .query_by_role_and_label(Role::TextInput, "Steps");
        let is_read = steps.is_some() && lab.shows("No run yet");
        core.calls(CoreMethod::Datasets) > before && is_read
    });
    lab.harness.run_steps(3);
    assert!(!is_shown(&lab), "what is known in a moment may change it");
    lab.clock.advance(1_000);
    lab.harness.run_steps(3);
    assert!(is_shown(&lab));
    core.release(CoreMethod::Datasets);
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.can_start());
}

#[test]
fn the_datasets_are_read_again_when_the_area_comes_back() {
    let mut lab = lab("dataset-again", with(256, vec![text("tiny")]), standard);
    let core = Arc::clone(&lab.source.core);
    assert_eq!(core.calls(CoreMethod::Datasets), 1);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num3);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    assert_eq!(core.calls(CoreMethod::Datasets), 2);
    assert_eq!(core.calls(CoreMethod::LoadGraph), 2);
}

#[test]
fn many_datasets_keep_the_chosen_one_in_sight() {
    let mut all: Vec<DatasetInfo> = (1..=8).map(|number| text(&format!("d{number}"))).collect();
    all.push(text("tiny"));
    let lab = lab("dataset-many", with(256, all), standard);
    assert!(lab.is_chosen("tiny"), "the last one is shown all the same");
    lab.expect("More datasets (2)");
    let hidden = lab.harness.query_by_role_and_label(Role::RadioButton, "d8");
    assert!(hidden.is_none(), "the fold starts closed");
}

/// The source of a project without a recipe file: nobody chose a dataset yet.
fn without_a_recipe(core: Arc<FakeCore>, recipe: Recipe) -> TestSource {
    TestSource::new(core, recipe).with_abilities(TrainAbilities {
        read_recipes: false,
        all_phases: true,
        resume_with_consent: true,
    })
}

#[test]
fn without_a_recipe_file_the_start_asks_for_a_dataset_by_name() {
    let setup = with(256, vec![text("notes"), text("story")]);
    let mut lab = lab("dataset-choose", setup, without_a_recipe);
    lab.expect("Choose a dataset for the model to learn from.");
    lab.expect("First choose what the model learns from.");
    assert!(!lab.can_start());
    lab.choose("story");
    lab.click("Start training");
    assert_eq!(lab.learned_from(), ["data/story.json"]);
}

/// With one dataset there is nothing to choose: a recipe that names none, or one that is gone,
/// has it already. The person did not do that, so there is nothing to take back or to save.
#[test]
fn the_only_dataset_that_suits_is_chosen_already() {
    for (test, make) in [
        ("dataset-only-no-recipe", without_a_recipe as MakeSource),
        ("dataset-only-gone", standard as MakeSource),
    ] {
        let mut lab = lab(test, with(256, vec![text("story")]), make);
        assert!(lab.is_chosen("story"), "{test}");
        lab.expect("Suits the model.");
        common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
        assert!(lab.is_chosen("story"), "{test}: it is no step to take back");
        lab.click("Start training");
        assert_eq!(lab.learned_from(), ["data/story.json"]);
    }
    let setup = with(256, vec![text("story")]);
    let mut lab = lab("dataset-only-closed", setup, standard);
    assert!(lab.is_chosen("story"));
    lab.request_close();
    assert!(!lab.commands().contains(&ViewportCommand::CancelClose));
}

/// Whoever starts what the window chose finds it in the file of the recipe from then on: the
/// command line that the window shows reads that file, and so does the next day.
#[test]
fn a_start_writes_the_dataset_the_window_chose_into_the_recipe() {
    let setup = with(256, vec![text("story")]);
    let mut lab = lab("dataset-only-written", setup, standard);
    let written = |lab: &Lab| {
        let recipes = lab.source.recipes.lock().unwrap();
        recipes[RECIPE_FILE].data.clone()
    };
    assert!(lab.is_chosen("story"));
    assert_eq!(written(&lab), "data/tiny.json", "nobody asked for it yet");
    lab.click("Start training");
    assert_eq!(written(&lab), "data/story.json");
}

/// Experts see the file of the dataset in a field of its own, which says the same as the choice.
#[test]
fn the_field_of_the_file_names_the_only_dataset_too() {
    let setup = Setup {
        expert: true,
        ..with(256, vec![text("story")])
    };
    let lab = lab("dataset-only-field", setup, standard);
    assert!(lab.is_chosen("story"));
    let field = lab
        .harness
        .get_by_role_and_label(Role::TextInput, "Dataset file");
    assert_eq!(field.value().as_deref(), Some("data/story.json"));
}

#[test]
fn the_only_dataset_is_left_to_the_person_if_it_does_not_suit() {
    let lab = lab(
        "dataset-only-misfit",
        with(29, vec![text("story")]),
        standard,
    );
    lab.expect("it knows only 29 different numbers");
    lab.expect("The recipe names the file data/tiny.json");
    assert!(!lab.is_chosen("story") && !lab.can_choose("story"));
}

/// The file of the recipe is there, but not in the list: it is damaged, or it stands elsewhere
/// and the core can read it. Nothing takes its place without a word.
#[test]
fn a_dataset_file_that_is_there_is_not_replaced_by_the_only_dataset() {
    let folder = common::project_folder(&common::scratch_folder("dataset-only-there"));
    std::fs::create_dir_all(folder.join("data")).unwrap();
    std::fs::write(folder.join("data/tiny.json"), "{}").unwrap();
    let setup = Setup {
        folder: Some(folder),
        ..with(256, vec![text("story")])
    };
    let lab = lab("dataset-only-other", setup, standard);
    lab.expect("The recipe names the file data/tiny.json");
    assert!(!lab.is_chosen("story") && lab.can_choose("story"));
}

#[test]
fn the_german_window_says_it_in_german() {
    let setup = Setup {
        language: Language::De,
        ..with(29, vec![text("tiny")])
    };
    let lab = lab("dataset-german", setup, standard);
    lab.expect("Womit das Modell lernt");
    lab.expect("Passt nicht zum Modell");
    lab.expect("Textdatei hinzufügen …");
}

/// The dialogs of the system: the person opens the project, and chooses their text.
struct Chooses {
    project: PathBuf,
    story: PathBuf,
}

impl FileDialogs for Chooses {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        Some(self.project.clone())
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        Some(self.story.clone())
    }
}

/// A window with the areas Data and Train on one core that has `datasets`. Who is asked for a
/// text there chooses "My story.txt".
fn both_areas(test: &str, datasets: Vec<DatasetInfo>) -> Lab {
    let scratch = common::scratch_folder(test);
    let story = scratch.join("My story.txt");
    std::fs::write(&story, "Once upon a time.\n").unwrap();
    let mut lab = lab(test, with(256, datasets), standard);
    let core = Arc::clone(&lab.source.core);
    let gateway: Arc<dyn Core> = Arc::clone(&core) as Arc<dyn Core>;
    common::save_settings(&scratch, |_| {});
    let services = common::services(core, &scratch).with_files(Arc::new(Chooses {
        project: lab.folder.clone(),
        story,
    }));
    let train = easylabs_gui::areas::TrainArea::with_source(
        Arc::clone(&lab.source) as Arc<dyn easylabs_gui::areas::TrainSource>
    );
    let areas = Areas::standard()
        .with(Box::new(DataArea::with_source(Arc::new(
            CoreDatasets::new(gateway),
        ))))
        .with(Box::new(train));
    lab.harness = common::harness_with(services, areas, common::WIDE);
    common::open_project(&mut lab.harness);
    lab
}

/// As [`both_areas`], with the area Data in front.
fn data_in_front(test: &str, datasets: Vec<DatasetInfo>) -> Lab {
    let mut lab = both_areas(test, datasets);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num3);
    lab
}

/// As [`both_areas`], with the area Train in front.
fn train_in_front(test: &str, datasets: Vec<DatasetInfo>) -> Lab {
    let mut lab = both_areas(test, datasets);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    lab
}

#[test]
fn a_dataset_goes_from_the_area_data_into_the_next_run() {
    let mut lab = data_in_front("dataset-from-data", vec![text("notes"), text("tiny")]);
    lab.click("notes");
    lab.click("Train with this");
    assert_eq!(lab.harness.state().state().area, Area::Train);
    assert!(lab.is_chosen("notes"));
    let row = lab
        .harness
        .get_by_role_and_label(Role::RadioButton, "notes");
    assert!(row.is_focused(), "the keyboard goes along");
    lab.click("Start training");
    assert_eq!(lab.learned_from(), ["data/notes.json"]);
}

#[test]
fn a_dataset_without_a_part_to_learn_from_cannot_be_trained_with() {
    let apart = dataset("apart", DatasetFormat::Text, &["validation"]);
    let mut lab = data_in_front("dataset-no-train", vec![apart]);
    lab.click("apart");
    let button = lab
        .harness
        .get_by_role_and_label(Role::Button, "Train with this");
    assert!(button.accesskit_node().is_disabled());
    lab.expect("It has no part “train”");
}

/// A long text takes its time, and nobody has to wait for it: who went on to something else
/// stays there, and finds the text in the recipe later.
#[test]
fn a_text_taken_in_meanwhile_takes_nobody_away_from_another_area() {
    let mut lab = train_in_front("dataset-meanwhile", Vec::new());
    lab.begin_to_add_a_text();
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Num2);
    lab.step_until("the area Design is in front", |lab| {
        lab.area() == Area::Design
    });
    lab.source.core.release(CoreMethod::ImportDataset);
    lab.step_until("the text is in the recipe", |lab| {
        lab.shows("The next run learns from the dataset my_story.")
    });
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.area(), Area::Design, "nobody asked for another area");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    assert!(lab.is_chosen("my_story"));
    lab.click("Start training");
    assert_eq!(lab.learned_from(), ["data/my_story.json"]);
}

/// A question on screen is answered before the window shows anything else. A text that was asked
/// for before it still ends up where it was to go.
#[test]
fn a_text_taken_in_behind_a_question_is_in_the_recipe_all_the_same() {
    let datasets = vec![text("notes"), text("tiny")];
    let mut lab = train_in_front("dataset-behind-question", datasets);
    lab.choose("notes");
    lab.begin_to_add_a_text();
    lab.request_close();
    lab.step_until("the question about the changes", |lab| {
        lab.shows("Keep working")
    });
    lab.source.core.release(CoreMethod::ImportDataset);
    common::wait_until_idle(&mut lab.harness);
    lab.click("Keep working");
    assert_eq!(lab.area(), Area::Train);
    assert!(lab.is_chosen("my_story"));
}

/// The area Data shows why a text could not be taken in. Who waits for it in the recipe is
/// taken there, who went on to something else only reads where that stands.
#[test]
fn a_text_that_could_not_be_taken_in_is_told_wherever_the_person_is() {
    for (went_on, stays_in) in [(false, Area::Data), (true, Area::Design)] {
        let mut lab = train_in_front("dataset-refused", Vec::new());
        let core = Arc::clone(&lab.source.core);
        let failure = CoreFailure::other("EL-DATA-011", "the disk is full");
        core.set_failure(CoreMethod::ImportDataset, Some(failure));
        lab.begin_to_add_a_text();
        if went_on {
            lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Num2);
            lab.step_until("the area Design is in front", |lab| {
                lab.area() == Area::Design
            });
        }
        core.release(CoreMethod::ImportDataset);
        lab.step_until("the window says that it failed", |lab| {
            lab.shows("The file could not be added. The area “Data” says why.")
        });
        common::wait_until_idle(&mut lab.harness);
        assert_eq!(lab.area(), stays_in, "went on: {went_on}");
    }
}
