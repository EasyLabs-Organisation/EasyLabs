//! Training with preference pairs: what the kind means, what it needs, every reason why such a
//! run cannot start before anybody starts it, how close the model is held to what it was, and
//! what such a run shows of itself.

mod agents_support;
mod common;
mod design_support;
mod train_support;

use easylabs_egui_kit::testing::assert_named;
use easylabs_i18n::Language;
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, Event, Graph, LoraSpec, LoraTarget, Measure,
    PreferenceSpec, Recipe, RunFileKind, SCHEMA_VERSION, SafetyProfile, StartWeights,
};
use easylabs_workbench::{
    Area, CoreFailure, CoreMethod, DatasetInfo, FakeCoreBuilder, FakeLora, FakePreference,
    FakeSeedGroups, JobEnd, JobMessage, Milestone, PreferenceInfo, RecipeCheck, SplitIntegrity,
};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use train_support::{
    ATTIC, Lab, Setup, attic, checkpoint, standard, started, step, unfolded_lab as lab,
};

const KIND: &str = "Adapt with preferences (DPO)";
const READABLE: &str = "Checked: the model can read your pairs.";
const BLOCKED: &str = "Something is still missing for adapting with preferences.";

/// The dataset `name` with the parts `parts` of 2 KB.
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
                    file: format!("data/{name}/{part}.jsonl"),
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

/// A graph that reads bytes, with a layer an adapter can be added to and a node of `block`.
fn graph(block: &str) -> Graph {
    let text = format!(
        r#"{{"schema_version": 1, "name": "main", "nodes": [
            {{"id": "ids", "block": "std.input_ids", "params": {{"vocab": 256, "context": 16}}}},
            {{"id": "layer", "block": "std.linear"}},
            {{"id": "other", "block": "{block}"}}],
            "outputs": [{{"node": "layer", "port": "out"}}]}}"#
    );
    Graph::from_json(text.as_bytes()).unwrap()
}

/// What the core says of the datasets that hold pairs.
fn pairs(names: &[&str]) -> FakePreference {
    FakePreference {
        datasets: Some(
            names
                .iter()
                .map(|name| PreferenceInfo {
                    dataset: (*name).to_owned(),
                    splits: Vec::new(),
                })
                .collect(),
        ),
    }
}

/// A core with a text, a dataset of pairs with a part held back, and a check that finds that
/// every recipe fits.
fn ready(builder: FakeCoreBuilder) -> FakeCoreBuilder {
    let lines = DatasetFormat::JsonLines;
    builder
        .graph("graphs/main.json", graph("std.relu"))
        .dataset(dataset("story", DatasetFormat::Text, &["train"]))
        .dataset(dataset("answers", lines, &["train", "validation"]))
        .fake_preference(pairs(&["answers"]))
        .fake_lora(FakeLora::fixed(RecipeCheck::default()))
}

fn setup(core: impl FnOnce(FakeCoreBuilder) -> FakeCoreBuilder + 'static) -> Setup {
    Setup {
        core: Some(Box::new(core)),
        ..Setup::default()
    }
}

/// `recipe` with everything a run on pairs needs.
fn on_pairs(recipe: Recipe) -> Recipe {
    Recipe {
        data: "data/answers.json".to_owned(),
        start: Some(StartWeights::Run {
            run: "old".to_owned(),
            step: None,
        }),
        adapter: Some(LoraSpec {
            rank: 8,
            alpha: 16.0,
            targets: vec![LoraTarget {
                tensor: "*/weight".to_owned(),
                block: None,
            }],
        }),
        preference: Some(PreferenceSpec { beta: 0.1 }),
        ..recipe
    }
}

/// A window whose recipe is [`on_pairs`], then changed by `change`.
fn pairs_lab(test: &str, setup: Setup, change: impl FnOnce(&mut Recipe)) -> Lab {
    lab(test, setup, |core, recipe| {
        let mut recipe = on_pairs(recipe);
        change(&mut recipe);
        standard(core, recipe)
    })
}

impl Lab {
    fn is_on(&self, role: Role, name: &str) -> bool {
        self.harness
            .get_by_role_and_label(role, name)
            .accesskit_node()
            .toggled()
            == Some(Toggled::True)
    }

    fn is_open(&self, role: Role, name: &str) -> bool {
        !common::control(&self.harness, role, name)
            .accesskit_node()
            .is_disabled()
    }

    fn can_start(&self) -> bool {
        self.is_open(Role::Button, "Start training")
    }

    fn choose(&mut self, role: Role, name: &str) {
        self.harness
            .get_by_role_and_label(role, name)
            .scroll_to_me();
        self.harness.run();
        self.harness.get_by_role_and_label(role, name).click();
        common::wait_until_idle(&mut self.harness);
    }

    /// Goes to the area Data and back, so that what may have changed is looked at again.
    fn come_back(&mut self) {
        common::press(&mut self.harness, Modifiers::CTRL, Key::Num3);
        common::press(&mut self.harness, Modifiers::CTRL, Key::Num4);
    }

    /// The recipe of the run started last.
    fn started_with(&self) -> Recipe {
        let calls = self.calls();
        let (recipe, _) = calls.starts.last().expect("a run was started");
        recipe.clone()
    }

    fn beta(&self) -> Option<f64> {
        self.started_with()
            .preference
            .map(|preference| preference.beta)
    }
}

fn measured(step: u64, values: &[(&str, f64)]) -> JobMessage {
    JobMessage::Event(Event::Measures {
        step,
        values: values
            .iter()
            .map(|(name, value)| Measure {
                name: (*name).to_owned(),
                value: *value,
            })
            .collect(),
    })
}

fn reference() -> JobMessage {
    JobMessage::Event(Event::File {
        step: 0,
        kind: RunFileKind::PreferenceReference,
        file: "reference.safetensors".to_owned(),
        sha256: "0".repeat(64),
        bytes: 128,
    })
}

#[test]
fn the_kind_is_explained_with_a_pair_and_its_words_at_first_use() {
    for (language, texts) in [
        (
            Language::En,
            [
                "You show the model two answers to a question",
                "Question: What is an atom?",
                "Preferred: An atom is the smallest building block",
                "Rejected: That is complicated",
                "Direct Preference Optimization",
                "β is the Greek letter beta.",
                READABLE,
            ],
        ),
        (
            Language::De,
            [
                "Du zeigst dem Modell zu einer Frage zwei Antworten",
                "Frage: Was ist ein Atom?",
                "Bevorzugt: Ein Atom ist der kleinste Baustein",
                "Abgelehnt: Das ist kompliziert",
                "Direct Preference Optimization",
                "β ist der griechische Buchstabe Beta.",
                "Geprüft: Das Modell kann deine Paare lesen.",
            ],
        ),
    ] {
        let setup = Setup {
            language,
            ..setup(ready)
        };
        let lab = pairs_lab(&format!("pairs-explained-{language:?}"), setup, |_| {});
        for text in texts {
            lab.expect(text);
        }
        assert_named(&lab.harness);
    }
}

#[test]
fn choosing_the_kind_adds_careful_values_and_is_one_step() {
    let mut lab = lab("pairs-chosen", setup(ready), |core, recipe| {
        let ready = on_pairs(recipe);
        let plain = Recipe {
            adapter: None,
            preference: None,
            batch: 64,
            ..ready
        };
        standard(core, plain)
    });
    assert!(lab.is_on(Role::RadioButton, "Train normally"));
    assert!(!lab.can_start(), "pairs are nothing to train normally with");
    lab.expect(
        "A model learns from them only if you choose “Adapt with preferences (DPO)” under “Kind of \
         training”.",
    );
    lab.choose(Role::RadioButton, KIND);
    lab.expect("Holds pairs of a preferred and a rejected answer.");
    lab.expect(READABLE);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.is_on(Role::RadioButton, "Train normally"), "one step");
    lab.choose(Role::RadioButton, KIND);
    lab.click("Start training");
    let recipe = lab.started_with();
    assert_eq!(recipe.preference, Some(PreferenceSpec { beta: 0.1 }));
    let adapter = recipe.adapter.expect("the model itself stays as it is");
    assert!(!adapter.targets.is_empty());
    assert_eq!(recipe.batch, 32, "a pair is two rows of a batch");
}

#[test]
fn what_is_missing_is_said_before_the_start() {
    type Change = fn(&mut Recipe);
    let cases: [(&str, Change, &str, &str); 5] = [
        (
            "start",
            |recipe| recipe.start = None,
            "A model that has already learned something is missing.",
            "This kind of training changes a model that has already learned something.",
        ),
        (
            "adapter",
            |recipe| recipe.adapter = None,
            "The safety profile “Learning” needs the addition",
            BLOCKED,
        ),
        (
            "text",
            |recipe| "data/story.json".clone_into(&mut recipe.data),
            "The choice of a dataset with pairs is missing.",
            "The selected dataset does not suit.",
        ),
        (
            "beta",
            |recipe| recipe.preference = Some(PreferenceSpec { beta: 3.0 }),
            "The safety profile “Learning” only allows values from 0.05 to 2.",
            BLOCKED,
        ),
        (
            "router",
            |_| {},
            "This model spreads its work over several experts (block std.moe_router).",
            BLOCKED,
        ),
    ];
    for (name, change, reason, blocked) in cases {
        let setup = setup(move |builder| {
            let builder = ready(builder);
            if name == "router" {
                builder.graph("graphs/main.json", graph("std.moe_router"))
            } else {
                builder
            }
        });
        let lab = pairs_lab(&format!("pairs-missing-{name}"), setup, change);
        lab.expect(reason);
        lab.expect(blocked);
        assert!(!lab.can_start(), "{name}");
        assert!(!lab.shows(READABLE), "{name}");
        assert_named(&lab.harness);
    }
}

#[test]
fn whatever_the_core_refuses_is_a_card_before_the_start() {
    let mut lab = pairs_lab("pairs-refused", setup(ready), |_| {});
    assert!(lab.can_start());
    let core = Arc::clone(&lab.source.core);
    let mut again = false;
    for code in [
        "EL-CORE-150",
        "EL-CORE-151",
        "EL-CORE-152",
        "EL-CORE-153",
        "EL-CORE-154",
        "EL-CORE-155",
        "EL-WORKER-018",
        "EL-WORKER-019",
    ] {
        let failure = CoreFailure::other(code, "the details");
        core.set_failure(CoreMethod::CheckRecipe, Some(failure));
        if again {
            lab.click("Check again");
        } else {
            lab.come_back();
            common::wait_until_idle(&mut lab.harness);
            again = true;
        }
        lab.expect("The run cannot start like this");
        lab.expect(BLOCKED);
        let explained = lab.harness.state().texts().general().explain(code, &[]);
        assert!(explained.known, "{code}");
        lab.expect(&explained.what);
        lab.expect(&explained.fix);
        assert!(!lab.can_start(), "{code}");
        assert!(lab.calls().starts.is_empty());
    }
    assert_named(&lab.harness);
    core.set_failure(CoreMethod::CheckRecipe, None);
    lab.click("Check again");
    lab.expect(READABLE);
    assert!(lab.can_start());
}

#[test]
fn a_start_waits_until_the_pairs_are_checked() {
    let mut lab = pairs_lab("pairs-checking", setup(ready), |_| {});
    let core = Arc::clone(&lab.source.core);
    core.hold(CoreMethod::CheckRecipe);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num3);
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Num4);
    for _ in 0..3 {
        lab.harness.step();
    }
    lab.expect("EasyLabs checks whether the model can read your pairs…");
    lab.expect("One moment: EasyLabs is still checking");
    assert!(!lab.can_start());
    core.release(CoreMethod::CheckRecipe);
    common::wait_until_idle(&mut lab.harness);
    lab.expect(READABLE);
    assert!(lab.can_start());
}

#[test]
fn a_check_that_fails_itself_keeps_nothing_off() {
    let setup = setup(|builder| {
        ready(builder).fail(
            CoreMethod::CheckRecipe,
            CoreFailure::other("EL-WORKER-001", "the worker did not start"),
        )
    });
    let lab = pairs_lab("pairs-check-failed", setup, |_| {});
    assert!(!lab.shows("The run cannot start like this"));
    assert!(lab.can_start(), "the core decides at the start");
}

#[test]
fn a_project_without_pairs_leads_to_adding_some() {
    let setup = setup(|builder| ready(builder).fake_preference(pairs(&[])));
    let mut lab = pairs_lab("pairs-none", setup, |recipe| {
        "data/story.json".clone_into(&mut recipe.data);
    });
    lab.expect("A dataset with pairs is missing.");
    lab.click("Add a file with pairs…");
    assert_eq!(lab.harness.state().state().area, Area::Data);
}

#[test]
fn the_datasets_with_pairs_are_named() {
    let names = ["answers", "b", "c", "d", "e"];
    let setup = setup(move |builder| ready(builder).fake_preference(pairs(&names)));
    let lab = pairs_lab("pairs-named", setup, |recipe| {
        "data/story.json".clone_into(&mut recipe.data);
    });
    lab.expect("answers, b, c and 2 more");
}

#[test]
fn looking_for_pairs_shows_that_it_goes_on_and_that_it_failed() {
    let setup = setup(|builder| {
        ready(builder).fail(
            CoreMethod::PreferenceDatasets,
            CoreFailure::other("EL-CORE-901", "the folder data cannot be read"),
        )
    });
    let mut lab = pairs_lab("pairs-search", setup, |_| {});
    lab.expect("Looking for datasets with pairs failed");
    lab.expect("EL-CORE-901");
    assert_named(&lab.harness);
    let core = Arc::clone(&lab.source.core);
    core.set_failure(CoreMethod::PreferenceDatasets, None);
    core.hold(CoreMethod::PreferenceDatasets);
    let again = "Look again";
    lab.harness
        .get_by_role_and_label(Role::Button, again)
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::Button, again)
        .click();
    lab.harness.step();
    lab.harness.step();
    lab.expect("Looking for the datasets that hold pairs…");
    core.release(CoreMethod::PreferenceDatasets);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Pairs to learn from: you chose the dataset answers.");
}

#[test]
fn a_dataset_that_holds_nothing_back_says_what_will_be_missing() {
    let setup = setup(|builder| {
        ready(builder)
            .dataset(dataset("few", DatasetFormat::JsonLines, &["train"]))
            .fake_preference(pairs(&["answers", "few"]))
    });
    let lab = pairs_lab("pairs-no-part", setup, |recipe| {
        "data/few.json".clone_into(&mut recipe.data);
    });
    lab.expect("This dataset has no unseen data.");
    assert!(lab.can_start());
}

/// The slider has places of 0.05: a value between two of them stays as it is until somebody
/// moves it.
#[test]
fn beta_stays_as_it_is_until_it_is_moved() {
    for (moved, beta) in [(false, 0.12), (true, 0.15)] {
        let mut lab = pairs_lab(&format!("pairs-beta-{moved}"), setup(ready), |recipe| {
            recipe.preference = Some(PreferenceSpec { beta: 0.12 });
        });
        if moved {
            let slider = lab
                .harness
                .get_by_role_and_label(Role::Slider, "Hold on (β)");
            slider.scroll_to_me();
            slider.focus();
            lab.harness.run();
            common::press(&mut lab.harness, Modifiers::NONE, Key::ArrowRight);
        }
        lab.click("Start training");
        assert_eq!(lab.beta(), Some(beta));
    }
}

#[test]
fn a_number_that_is_none_is_refused_and_goes_with_one_click() {
    let setup = Setup {
        expert: true,
        ..setup(ready)
    };
    let mut lab = pairs_lab("pairs-beta-typed", setup, |_| {});
    let field = lab
        .harness
        .get_by_role_and_label(Role::TextInput, "β as a number");
    field.scroll_to_me();
    field.focus();
    field.type_text("x");
    lab.harness.run();
    lab.expect("does not work for β: it has to be a number above 0.");
    lab.expect(BLOCKED);
    assert!(!lab.can_start());
    assert_named(&lab.harness);
    lab.click("Back to 0.1");
    assert!(!lab.shows("does not work for β"));
    lab.expect("\"rejected\"");
    lab.click("Start training");
    assert_eq!(lab.beta(), Some(0.1));
}

#[test]
fn a_freer_profile_leaves_the_choice_of_the_adapter() {
    let setup = Setup {
        profile: SafetyProfile::Standard,
        ..setup(ready)
    };
    let mut lab = pairs_lab("pairs-standard", setup, |recipe| {
        recipe.preference = Some(PreferenceSpec { beta: 3.0 });
    });
    let addition = "Leave the model as it is and train an addition (LoRA)";
    lab.expect("β is 3 now. The slider only goes from 0.05 to 2.");
    assert!(lab.is_on(Role::CheckBox, addition) && lab.is_open(Role::CheckBox, addition));
    lab.choose(Role::CheckBox, addition);
    lab.expect("Every number of the model changes now.");
    assert!(lab.can_start());
    lab.click("Start training");
    assert_eq!(lab.started_with().adapter, None);
    assert_eq!(lab.beta(), Some(3.0));
}

#[test]
fn the_learning_profile_keeps_the_adapter() {
    let lab = pairs_lab("pairs-learning", setup(ready), |_| {});
    let addition = "Leave the model as it is and train an addition (LoRA)";
    assert!(lab.is_on(Role::CheckBox, addition) && !lab.is_open(Role::CheckBox, addition));
    lab.expect("It is the only way in the safety profile “Learning”.");
}

#[test]
fn a_run_on_pairs_shows_before_and_now_and_the_line_it_began_at() {
    let mut lab = pairs_lab("pairs-run", setup(ready), |_| {});
    lab.click("Start training");
    lab.send(
        0,
        vec![
            started("run-1", 0),
            reference(),
            measured(
                0,
                &[
                    ("held_out_chosen_share", 0.5),
                    ("held_out_mean_margin", 0.0),
                ],
            ),
        ],
    );
    lab.expect("Before the training: 50%");
    lab.expect("Comes with the next checkpoint.");
    lab.send(
        0,
        vec![
            step(1, std::f64::consts::LN_2),
            measured(1, &[("chosen_share", 0.5), ("reference_share", 0.0)]),
            step(10, 0.4),
            measured(
                10,
                &[
                    ("chosen_share", 1.0),
                    ("reference_share", 1.0),
                    ("held_out_chosen_share", 0.75),
                    ("held_out_mean_margin", 0.3),
                ],
            ),
            checkpoint(10),
        ],
    );
    lab.expect("Before the training: 50%");
    lab.expect("Now, after step 10: 75%");
    lab.expect("The model now picks the answer you prefer more often than before.");
    lab.expect("The dashed line is at ln 2, about 0.693.");
    assert_named(&lab.harness);
    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Finished {
                step: 100,
                loss: 0.4,
            }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    let state = lab.harness.state().state();
    assert!(
        state
            .milestones
            .contains(&Milestone::TrainedWithPreferences)
    );
}

/// An area Design whose graph is not saved until the start asks for it.
struct UnsavedGraph(bool);

impl easylabs_gui::AreaView for UnsavedGraph {
    fn area(&self) -> Area {
        Area::Design
    }

    fn unsaved_graph(&self) -> Option<&str> {
        self.0.then_some("graphs/main.json")
    }

    fn save_for_leaving(
        &mut self,
        _request: easylabs_gui::SaveRequest,
        _ctx: &mut easylabs_gui::AreaContext<'_>,
    ) -> easylabs_gui::SaveState {
        self.0 = false;
        easylabs_gui::SaveState::Saved
    }

    fn pane_ui(
        &mut self,
        _ui: &mut egui::Ui,
        _pane: easylabs_workbench::PaneKind,
        _ctx: &mut easylabs_gui::AreaContext<'_>,
    ) {
    }
}

/// The button promises a save and a start. After the save the recipe is checked anew, and the
/// start has to follow that check instead of being given up because of it.
#[test]
fn a_run_on_pairs_starts_after_its_graph_was_saved_and_checked() {
    let setup = Setup {
        stand_in: Some(Box::new(UnsavedGraph(true))),
        ..setup(ready)
    };
    let mut lab = pairs_lab("pairs-save-start", setup, |_| {});
    lab.expect(READABLE);
    lab.click("Save and start");
    assert_eq!(
        lab.calls().starts.len(),
        1,
        "the graph was saved, and no run started"
    );
}

/// The person repairs the graph on screen because the file does not fit. What was found out
/// about the file must not keep the way out shut; a fault of the recipe still does.
#[test]
fn what_the_graph_file_lacks_does_not_keep_a_run_on_pairs_from_saving_the_graph() {
    for code in ["EL-CORE-150", "EL-ENGINE-405"] {
        let setup = Setup {
            stand_in: Some(Box::new(UnsavedGraph(true))),
            ..setup(move |builder| {
                let failure = CoreFailure::other(code, "the details");
                ready(builder).fail(CoreMethod::CheckRecipe, failure)
            })
        };
        let mut lab = pairs_lab(&format!("pairs-old-check-{code}"), setup, |_| {});
        assert!(lab.is_open(Role::Button, "Save and start"), "{code}");
        lab.source.core.set_failure(CoreMethod::CheckRecipe, None);
        lab.click("Save and start");
        assert_eq!(lab.calls().starts.len(), 1, "{code}");
    }
    let router = |builder: FakeCoreBuilder| {
        ready(builder).graph("graphs/main.json", graph("std.moe_router"))
    };
    for (beta, open) in [(0.1, true), (3.0, false)] {
        let setup = Setup {
            stand_in: Some(Box::new(UnsavedGraph(true))),
            ..setup(router)
        };
        let lab = pairs_lab(&format!("pairs-old-router-{open}"), setup, |recipe| {
            recipe.preference = Some(PreferenceSpec { beta });
        });
        assert_eq!(lab.is_open(Role::Button, "Save and start"), open, "{beta}");
    }
}

/// The same for LoRA alone.
#[test]
fn what_the_graph_file_lacks_does_not_keep_a_run_with_lora_from_saving_the_graph() {
    let setup = Setup {
        stand_in: Some(Box::new(UnsavedGraph(true))),
        ..setup(|builder| {
            let failure = CoreFailure::other("EL-ENGINE-405", "the details");
            ready(builder).fail(CoreMethod::CheckRecipe, failure)
        })
    };
    let mut lab = pairs_lab("lora-old-check", setup, |recipe| {
        recipe.preference = None;
        "data/story.json".clone_into(&mut recipe.data);
    });
    assert!(lab.is_open(Role::Button, "Save and start"));
    // The graph saved does not fit either: that is a reason of its own.
    lab.click("Save and start");
    assert!(lab.calls().starts.is_empty());
    assert!(!lab.can_start());
    lab.source.core.set_failure(CoreMethod::CheckRecipe, None);
    lab.come_back();
    lab.click("Start training");
    assert_eq!(lab.calls().starts.len(), 1);
}

/// What the status bar says when a change lets a start that waits lapse.
const CHANGED: &str = "because something was changed after you clicked start";

/// A window whose start on pairs waits: its graph is saved, and the check of the recipe with
/// it is held back.
fn waiting_start(test: &str) -> Lab {
    waiting_start_in(test, setup(ready))
}

/// As [`waiting_start`], in the window of `setup`.
fn waiting_start_in(test: &str, setup: Setup) -> Lab {
    let setup = Setup {
        stand_in: Some(Box::new(UnsavedGraph(true))),
        ..setup
    };
    let mut lab = pairs_lab(test, setup, |_| {});
    lab.source.core.hold(CoreMethod::CheckRecipe);
    common::control(&lab.harness, Role::Button, "Save and start").click();
    lab.step_until("After that the training starts by itself");
    // This sentence makes the strip with the buttons taller, which moves them with the next
    // frame; after it they stay where they are.
    lab.harness.run_steps(3);
    assert!(lab.calls().starts.is_empty(), "the check has not ended");
    lab
}

impl Lab {
    /// Steps frames until `text` shows, without waiting for the window to rest: a check held
    /// back keeps it busy.
    #[track_caller]
    fn step_until(&mut self, text: &str) {
        let since = std::time::Instant::now();
        while !self.shows(text) {
            assert!(since.elapsed() < common::PATIENCE, "never shows “{text}”");
            self.harness.step();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Clicks the control `name` as soon as there is one, out of view too, without waiting for
    /// the window to rest, as [`Lab::step_until`].
    #[track_caller]
    fn click_meanwhile(&mut self, role: Role, name: &str) {
        let since = std::time::Instant::now();
        while self.harness.query_by_role_and_label(role, name).is_none() {
            assert!(since.elapsed() < common::PATIENCE, "never shows “{name}”");
            self.harness.step();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // A control that has just come may be known by another number from the next frame on,
        // when what stands above it has changed too. A click on the old one is lost.
        self.harness.run_steps(3);
        self.harness
            .get_by_role_and_label(role, name)
            .click_accesskit();
        self.harness.step();
    }

    /// Lets the check go on; no run starts then.
    #[track_caller]
    fn starts_nothing_after_the_check(&mut self) {
        self.source.core.release(CoreMethod::CheckRecipe);
        common::wait_until_idle(&mut self.harness);
        assert!(self.calls().starts.is_empty(), "the wish had lapsed");
    }
}

#[test]
fn a_start_that_waits_says_for_what_and_follows_the_check() {
    let mut lab = waiting_start("pairs-wish-kept");
    assert!(lab.shows("Do not start after all"));
    lab.source.core.release(CoreMethod::CheckRecipe);
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.calls().starts.len(), 1);
}

#[test]
fn a_start_that_waits_can_be_taken_back() {
    let mut lab = waiting_start("pairs-wish-taken-back");
    lab.harness
        .get_by_role_and_label(Role::Button, "Do not start after all")
        .click();
    lab.step_until("No run starts now.");
    // The answer shows in the frame that takes the click, the button is gone in the next one.
    lab.harness.step();
    assert!(!lab.shows("Do not start after all"));
    lab.starts_nothing_after_the_check();
    assert!(lab.can_start());
}

#[test]
fn a_start_that_waits_lapses_when_the_recipe_changes() {
    let mut lab = waiting_start("pairs-wish-changed");
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .focus();
    lab.harness.step();
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .type_text("7");
    lab.step_until(CHANGED);
    lab.starts_nothing_after_the_check();
}

#[test]
fn a_start_that_waits_lapses_when_the_area_is_left() {
    let mut lab = waiting_start("pairs-wish-left");
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Num3);
    lab.step_until("because you left “Train” before everything was ready");
    lab.starts_nothing_after_the_check();
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    assert!(lab.calls().starts.is_empty(), "nor on the way back");
}

#[test]
fn a_start_that_waits_lapses_when_the_seeds_change() {
    let with_groups = setup(|builder| {
        ready(builder).fake_seed_groups(FakeSeedGroups {
            groups: Some(Vec::new()),
        })
    });
    let mut lab = waiting_start_in("pairs-wish-seeds", with_groups);
    lab.click_meanwhile(Role::CheckBox, "Repeat with 3 seeds");
    lab.step_until(CHANGED);
    lab.starts_nothing_after_the_check();
    let groups = lab.source.core.calls(CoreMethod::CreateSeedGroup);
    assert_eq!(groups, 0, "nor a group of runs");
}

#[test]
fn a_start_that_waits_lapses_when_another_machine_is_chosen() {
    let with_attic = setup(|builder| ready(builder).fake_machines(attic()));
    let mut lab = waiting_start_in("pairs-wish-machine", with_attic);
    lab.click_meanwhile(Role::RadioButton, ATTIC);
    lab.step_until(CHANGED);
    lab.starts_nothing_after_the_check();
}

/// The person accepts what an agent proposes while the start waits. The file need not be one
/// the recipe names. The window says too that the proposal was accepted; that no run starts
/// must not get lost beside it.
#[test]
fn a_start_that_waits_lapses_when_a_file_of_the_project_is_replaced() {
    for (kind, file) in [
        ("graph", "graphs/main.json"),
        ("block", "blocks/my.linear.formula"),
    ] {
        let mut lab = waiting_start(&format!("pairs-wish-replaced-{kind}"));
        let mut proposal = agents_support::proposal("a", "helper", 64, "A wider layer.");
        if let Ok(change) = &mut proposal.change {
            file.clone_into(&mut change.file);
        }
        let core = Arc::clone(&lab.source.core);
        assert!(core.add_agent_proposal(&lab.folder, proposal, None));
        lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Comma);
        lab.click_meanwhile(Role::Button, "Show all settings");
        lab.click_meanwhile(Role::Button, agents_support::WAY_IN);
        lab.click_meanwhile(Role::Button, "Accept");
        lab.step_until(CHANGED);
        lab.starts_nothing_after_the_check();
        let notices = lab.harness.state().notices();
        assert!(
            notices.iter().any(|notice| notice.contains(CHANGED)),
            "{notices:?}"
        );
        let said = easylabs_egui_kit::a11y::announcement(&lab.harness.ctx).unwrap_or_default();
        assert!(said.contains(CHANGED), "{said}");
    }
}

/// Dialogs that choose these folders, one after another.
struct Folders(Mutex<VecDeque<PathBuf>>);

impl easylabs_gui::FileDialogs for Folders {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        self.0.lock().unwrap().pop_front()
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }
}

/// The next project has a recipe of the same name with the same content: it is another one
/// all the same, and nobody clicked start there.
#[test]
fn a_start_that_waits_lapses_when_the_project_changes() {
    let scratch = common::scratch_folder("pairs-wish-projects");
    let [first, second] = ["first", "second"].map(|name| scratch.join(name));
    let folders = VecDeque::from([first.clone(), second.clone()]);
    let dialogs = Folders(Mutex::new(folders));
    let setup = Setup {
        folder: Some(first),
        services: Some(Box::new(|services| services.with_files(Arc::new(dialogs)))),
        ..setup(ready)
    };
    let mut lab = waiting_start_in("pairs-wish-project", setup);
    common::create_project_in(&lab.source.core, &second);
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    lab.step_until("because the project was closed before everything was ready");
    assert!(!lab.shows("Do not start after all"));
    lab.starts_nothing_after_the_check();
    lab.expect("because the project was closed before everything was ready");
    let open = lab.harness.state().state().project.as_ref();
    assert_eq!(open.map(|open| &open.info.folder), Some(&second));
}

/// The button that stops the check stands in the status bar, as for every task there.
#[test]
fn a_start_that_waits_lapses_when_its_check_is_stopped() {
    let mut lab = waiting_start("pairs-wish-stopped");
    common::settle(&mut lab.harness, "only the check goes on", |app| {
        app.running_tasks() == ["start_weights.task_check"]
    });
    lab.click("Cancel");
    lab.expect("No run was started, because the recipe could not be checked.");
    lab.starts_nothing_after_the_check();
    assert!(lab.can_start());
}

#[test]
fn a_start_that_waits_lapses_when_the_check_finds_something() {
    let setup = Setup {
        stand_in: Some(Box::new(UnsavedGraph(true))),
        ..setup(ready)
    };
    let mut lab = pairs_lab("pairs-wish-refused", setup, |_| {});
    // The graph file fitted, the graph on screen does not.
    let failure = CoreFailure::other("EL-CORE-150", "the details");
    let core = Arc::clone(&lab.source.core);
    core.set_failure(CoreMethod::CheckRecipe, Some(failure));
    lab.click("Save and start");
    assert!(lab.calls().starts.is_empty());
    lab.expect("The run cannot start like this");
    lab.expect("No run was started. Something is still missing");
    core.set_failure(CoreMethod::CheckRecipe, None);
    lab.click("Check again");
    assert!(lab.calls().starts.is_empty(), "the wish had lapsed");
    assert!(lab.can_start());
}
