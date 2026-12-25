//! What a run starts from: every state of the choice in the recipe, why something cannot be
//! chosen, what does not fit the recipe, and the way on from a finished run.

mod common;
mod models_support;
mod train_support;

use easylabs_egui_kit::testing::assert_named;
use easylabs_i18n::Language;
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, Event, EventLog, SCHEMA_VERSION, SafetyProfile,
    StartWeights,
};
use easylabs_workbench::{
    Area, CoreFailure, CoreMethod, DatasetInfo, FakeCoreBuilder, FakeLora, FakeStart, JobEnd,
    JobMessage, LearnedIds, ModelInfo, RecipeCheck, RunId, SplitIntegrity, StartChoice,
    StartOrigin,
};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use models_support::{TestEntry, catalog, with_models};
use std::sync::Arc;
use train_support::{
    ATTIC, Lab, Setup, attic, interrupted, standard, started, step, unfolded_lab as lab,
};

const FROM_RUN: &str = "From a run";

/// The run `name` with checkpoints after the steps 50 and 100 of the graph of the recipe.
fn run(name: &str) -> StartChoice {
    StartChoice {
        origin: StartOrigin::Run {
            run: RunId::new(name),
            created_utc: Some("2026-12-22T08:00:00Z".to_owned()),
            graph: Some("graphs/main.json".to_owned()),
            steps: vec![50, 100],
            last_loss: Some(0.5),
            token_ids: None,
        },
        blocked: None,
    }
}

/// `choice`, closed with `code`.
fn closed(choice: StartChoice, code: &str) -> StartChoice {
    StartChoice {
        blocked: Some(CoreFailure::other(code, "not now")),
        ..choice
    }
}

/// The run `name` of the graph `graph`.
fn run_of(name: &str, graph: &str) -> StartChoice {
    let mut choice = run(name);
    if let StartOrigin::Run { graph: known, .. } = &mut choice.origin {
        *known = Some(graph.to_owned());
    }
    choice
}

fn model(name: &str) -> StartChoice {
    StartChoice {
        origin: StartOrigin::Model(ModelInfo {
            name: name.to_owned(),
            source: "https://example.org/tiny".to_owned(),
            revision: "rev7".to_owned(),
            bytes: 2048,
        }),
        blocked: None,
    }
}

/// A setup whose core offers `choices` and finds that every recipe fits.
fn offering(choices: Vec<StartChoice>) -> Setup {
    with_core(move |builder| offer(builder, choices))
}

/// `builder` with the core of [`offering`].
fn offer(builder: FakeCoreBuilder, choices: Vec<StartChoice>) -> FakeCoreBuilder {
    builder
        .fake_start(FakeStart {
            choices: Some(choices),
            ..FakeStart::default()
        })
        .fake_lora(FakeLora::fixed(RecipeCheck::default()))
}

fn with_core(change: impl FnOnce(FakeCoreBuilder) -> FakeCoreBuilder + 'static) -> Setup {
    Setup {
        core: Some(Box::new(change)),
        ..Setup::default()
    }
}

/// A finished run called `name` as the list of runs shows it.
fn finished(name: &str) -> (easylabs_gui::areas::RunEntry, EventLog) {
    let (mut entry, mut log) = interrupted(name, 100);
    entry.phase = easylabs_gui::areas::RunPhase::Finished;
    entry.resumable = false;
    log.events.push(Event::Finished {
        step: 100,
        loss: 1.0,
    });
    (entry, log)
}

fn from_run(name: &str, step: Option<u64>) -> Option<StartWeights> {
    Some(StartWeights::Run {
        run: name.to_owned(),
        step,
    })
}

impl Lab {
    fn radio_is_on(&self, name: &str) -> bool {
        self.harness
            .get_by_role_and_label(Role::RadioButton, name)
            .accesskit_node()
            .toggled()
            == Some(Toggled::True)
    }

    fn offers(&self, name: &str) -> bool {
        self.harness
            .query_by_role_and_label(Role::RadioButton, name)
            .is_some()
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

    /// Shows the run whose line in the list begins with `line`.
    fn show_run(&mut self, line: &str) {
        self.harness.get_by_label_contains(line).scroll_to_me();
        self.harness.run();
        self.harness.get_by_label_contains(line).click();
        common::wait_until_idle(&mut self.harness);
    }

    /// What every run started so far starts from, and its graph.
    fn started_from(&self) -> Vec<(Option<StartWeights>, String)> {
        self.calls()
            .starts
            .iter()
            .map(|(recipe, _)| (recipe.start.clone(), recipe.graph.clone()))
            .collect()
    }
}

#[test]
fn a_core_without_starts_shows_no_choice() {
    let lab = lab("start-none", Setup::default(), standard);
    assert!(!lab.shows("What to start from?"));
    assert!(lab.can_start());
}

/// Nobody is sent for a model that is not to be had: the library that ships has none, and one
/// that cannot be loaded is as good as none.
#[test]
fn no_model_is_offered_where_neither_the_project_nor_the_library_has_one() {
    for (name, library) in [("shipped", None), ("held", Some(with_models()))] {
        let setup = Setup {
            library,
            ..offering(Vec::new())
        };
        let lab = lab(&format!("start-no-model-{name}"), setup, standard);
        lab.expect("What to start from?");
        assert!(!lab.offers("Model"), "{name}");
        assert!(!lab.shows("Go to the library"), "{name}");
        assert!(lab.offers("New") && !lab.can_choose(FROM_RUN), "{name}");
        lab.expect("This project has no run yet.");
        assert_named(&lab.harness);
        assert!(lab.can_start(), "{name}");
    }
}

#[test]
fn without_runs_and_models_both_say_why_and_the_library_is_a_click_away() {
    let files = [("model.safetensors", b"numbers".as_slice())];
    let tiny = TestEntry::model("model.tiny", "Tiny model", &files);
    let setup = Setup {
        library: Some(catalog(1, &[tiny])),
        ..offering(Vec::new())
    };
    let mut lab = lab("start-empty", setup, standard);
    lab.expect("What to start from?");
    assert!(lab.radio_is_on("New"));
    assert!(!lab.can_choose(FROM_RUN) && !lab.can_choose("Model"));
    lab.expect("This project has no run yet.");
    lab.expect("This project has no model yet.");
    assert_named(&lab.harness);
    assert!(lab.can_start());
    lab.click("Go to the library");
    assert_eq!(lab.harness.state().state().area, Area::Library);
}

#[test]
fn a_run_is_chosen_and_taken_back_in_one_step() {
    let setup = offering(vec![run("old-b"), run("old-a")]);
    let mut lab = lab("start-run", setup, standard);
    assert!(!lab.shows("old-b"), "the runs show once they are asked for");
    lab.choose(FROM_RUN);
    assert!(lab.radio_is_on(FROM_RUN) && lab.radio_is_on("old-b"));
    lab.expect("Checkpoint after step 100 · last loss 0.5000 · 22 Dec 2026, 08:00");
    lab.expect("Fits: the run starts with the numbers from “old-b”.");
    assert_named(&lab.harness);
    lab.choose("old-a");
    assert!(lab.radio_is_on("old-a") && !lab.radio_is_on("old-b"));
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
    assert!(lab.radio_is_on("old-b"), "one step back");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
    assert!(lab.radio_is_on("New"));
    lab.choose(FROM_RUN);
    lab.click("Start training");
    assert_eq!(lab.started_from()[0].0, from_run("old-b", None));
}

#[test]
fn runs_are_called_by_their_day_and_time() {
    let setup = offering(vec![
        run("run-20261222-080027"),
        run("run-20261222-080005"),
        run("run-20261221-191500"),
    ]);
    let mut lab = lab("start-names", setup, standard);
    lab.choose(FROM_RUN);
    // Two runs of one minute are told apart by their seconds, in the list and wherever else one
    // of them is named.
    assert!(lab.radio_is_on("Run of 22 Dec, 08:00:27"));
    lab.expect("Now: Run of 22 Dec, 08:00:27");
    lab.expect("Fits: the run starts with the numbers from “Run of 22 Dec, 08:00:27”.");
    lab.choose("Run of 22 Dec, 08:00:05");
    lab.expect("Now: Run of 22 Dec, 08:00:05");
    lab.choose("Run of 21 Dec, 19:15");
    lab.expect("Now: Run of 21 Dec, 19:15");
    lab.expect("Fits: the run starts with the numbers from “Run of 21 Dec, 19:15”.");
    assert!(!lab.shows("run-2026"), "a technical name");
    assert_named(&lab.harness);
    lab.click("Start training");
    assert_eq!(
        lab.started_from()[0].0,
        from_run("run-20261221-191500", None)
    );
}

/// What a sentence says of a run that computed another graph names it as the list does.
#[test]
fn a_sentence_about_a_run_calls_it_as_the_list_does() {
    let setup = with_core(|builder| {
        builder
            .fake_start(FakeStart {
                choices: Some(vec![
                    run_of("run-20261222-080027", "graphs/other.json"),
                    run_of("run-20261222-080005", "graphs/other.json"),
                ]),
                ..FakeStart::default()
            })
            .fake_lora(FakeLora::computed(|_| {
                Err(CoreFailure::other("EL-CORE-132", "another graph"))
            }))
    });
    let mut lab = lab("start-names-sentence", setup, standard);
    lab.choose(FROM_RUN);
    lab.choose("Run of 22 Dec, 08:00:05");
    lab.expect("The run of 22 Dec, 08:00:05 computed with the graph graphs/other.json");
}

/// A recipe can name a run that is not in the project any more. It is not called like one of the
/// same minute that is there.
#[test]
fn a_run_that_is_gone_is_not_called_like_one_that_is_there() {
    let setup = offering(vec![run("run-20261222-080027")]);
    let lab = lab("start-gone", setup, |core, mut recipe| {
        recipe.start = from_run("run-20261222-080005", None);
        standard(core, recipe)
    });
    lab.expect(
        "The recipe starts from “Run of 22 Dec, 08:00:05”, but that is not in this project.",
    );
    assert!(lab.offers("Run of 22 Dec, 08:00:27"));
}

#[test]
fn a_run_of_the_same_graph_comes_before_a_newer_one_of_another() {
    let choices = vec![run_of("other", "graphs/other.json"), run("same")];
    let mut lab = lab("start-same-graph", offering(choices), standard);
    lab.choose(FROM_RUN);
    assert!(lab.radio_is_on("same"));
}

#[test]
fn the_start_is_chosen_with_the_keyboard_alone() {
    let mut lab = lab("start-keys", offering(vec![run("old-a")]), standard);
    let focused = |lab: &Lab| {
        lab.harness
            .get_by_role_and_label(Role::RadioButton, FROM_RUN)
            .is_focused()
    };
    for _ in 0..200 {
        if focused(&lab) {
            break;
        }
        lab.harness.key_press(Key::Tab);
        lab.harness.run();
    }
    assert!(focused(&lab), "Tab reaches the choice");
    lab.harness.key_press(Key::Space);
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.radio_is_on("old-a"));
}

#[test]
fn what_cannot_be_chosen_stays_in_sight_with_its_reason() {
    let choices = vec![
        closed(run("empty"), "EL-CORE-130"),
        closed(run("adapted"), "EL-CORE-133"),
        closed(run("going"), "EL-CORE-005"),
        closed(run("broken"), "EL-IR-900"),
    ];
    let mut lab = lab("start-closed", offering(choices.clone()), standard);
    assert!(!lab.can_choose(FROM_RUN));
    lab.expect("None of your runs can be used right now.");
    lab.expect("This run has no checkpoint yet");
    lab.expect("This run only trained an addition (LoRA)");
    lab.expect("This run is still computing");
    lab.expect("Error code: EL-IR-900");
    assert_named(&lab.harness);

    // Once one is open, the others are still there and still closed.
    lab.source.core.fake_start(|start| {
        let mut all = choices;
        all.push(run("whole"));
        start.choices = Some(all);
    });
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num3);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    common::wait_until_idle(&mut lab.harness);
    lab.choose(FROM_RUN);
    assert!(lab.radio_is_on("whole"), "also behind the first four");
    assert!(!lab.can_choose("empty"));
    lab.expect("This run has no checkpoint yet");
}

/// The window names the way that is open to this project: a freer profile if the project may
/// get one, else a run of its own.
#[test]
fn the_learning_profile_says_why_no_model_can_be_chosen() {
    for (language, name, why, own_run, freer) in [
        (
            Language::En,
            "Model",
            "does not start from a ready-made model",
            "Start from one of your own runs.",
            "Click the name of the project at the top, then “Change limits…”",
        ),
        (
            Language::De,
            "Modell",
            "beginnt kein Lauf mit einem fertigen Modell",
            "Beginne mit einem deiner eigenen Läufe.",
            "Klicke oben auf den Namen des Projekts, dann auf „Grenzen ändern …“",
        ),
    ] {
        for (wish, way, other) in [
            (SafetyProfile::Learning, own_run, freer),
            (SafetyProfile::Standard, freer, own_run),
        ] {
            let setup = Setup {
                language,
                wish: Some(wish),
                ..offering(vec![closed(model("model.tiny"), "EL-CORE-139")])
            };
            let lab = lab(&format!("start-learning-{name}"), setup, standard);
            assert!(!lab.can_choose(name) && !lab.can_choose("model.tiny"));
            lab.expect(why);
            lab.expect(way);
            assert!(!lab.shows(other), "{wish:?}: also shows “{other}”");
        }
    }
}

#[test]
fn a_model_is_chosen_and_says_that_its_graph_does_not_come_with_it() {
    let setup = Setup {
        profile: SafetyProfile::Standard,
        ..offering(vec![model("model.tiny")])
    };
    let mut lab = lab("start-model", setup, standard);
    lab.choose("Model");
    assert!(lab.radio_is_on("model.tiny"));
    lab.expect("2.0 KB · version rev7");
    lab.expect("The graph of this model is not made for you yet.");
    lab.click("Start training");
    let wanted = StartWeights::Model {
        name: "model.tiny".to_owned(),
    };
    assert_eq!(lab.started_from()[0].0, Some(wanted));
}

#[test]
fn choices_that_cannot_be_read_are_a_card_and_are_read_again() {
    for (language, title, again, loading) in [
        (
            Language::En,
            "What a run can start from could not be read",
            "Read the runs and models again",
            "Reading runs and models…",
        ),
        (
            Language::De,
            "Womit ein Lauf beginnen kann, ließ sich nicht lesen",
            "Läufe und Modelle erneut lesen",
            "Läufe und Modelle werden gelesen …",
        ),
    ] {
        let setup = Setup {
            language,
            ..with_core(|builder| {
                builder
                    .fake_start(FakeStart {
                        choices: Some(vec![run("old-a")]),
                        ..FakeStart::default()
                    })
                    .fail(
                        CoreMethod::StartChoices,
                        CoreFailure::other("EL-CORE-901", "the folder runs cannot be read"),
                    )
            })
        };
        let mut lab = lab(&format!("start-failed-{language:?}"), setup, standard);
        lab.expect(title);
        lab.expect("EL-CORE-901");
        let core = Arc::clone(&lab.source.core);
        core.set_failure(CoreMethod::StartChoices, None);
        core.hold(CoreMethod::StartChoices);
        let button = lab.harness.get_by_role_and_label(Role::Button, again);
        button.scroll_to_me();
        lab.harness.run();
        lab.harness
            .get_by_role_and_label(Role::Button, again)
            .click();
        lab.harness.step();
        lab.harness.step();
        lab.expect(loading);
        core.release(CoreMethod::StartChoices);
        common::wait_until_idle(&mut lab.harness);
        assert!(!lab.shows(title));
    }
}

#[test]
fn a_run_of_another_graph_says_what_does_not_fit_and_its_graph_is_a_click_away() {
    let setup = with_core(|builder| {
        builder
            .fake_start(FakeStart {
                choices: Some(vec![run_of("other", "graphs/other.json")]),
                ..FakeStart::default()
            })
            .fake_lora(FakeLora::computed(|recipe| {
                if recipe.graph == "graphs/other.json" {
                    Ok(RecipeCheck::default())
                } else {
                    Err(CoreFailure::other("EL-CORE-132", "another graph"))
                }
            }))
    });
    let mut lab = lab("start-other-graph", setup, standard);
    lab.choose(FROM_RUN);
    lab.expect("This run trained another model");
    lab.expect("computed with the graph graphs/other.json, your recipe names graphs/main.json");
    lab.expect("What the run starts from does not fit.");
    assert!(!lab.can_start());
    assert_named(&lab.harness);
    lab.click("Take the graph of this run");
    lab.expect("Fits: the run starts with the numbers from “other”.");
    lab.click("Start training");
    assert_eq!(
        lab.started_from(),
        [(from_run("other", None), "graphs/other.json".to_owned())]
    );
}

#[test]
fn a_check_that_fails_itself_keeps_nothing_off_and_is_repeated() {
    let setup = with_core(|builder| {
        builder
            .fake_start(FakeStart {
                choices: Some(vec![run("old-a")]),
                ..FakeStart::default()
            })
            .fake_lora(FakeLora::fixed(RecipeCheck::default()))
            .fail(
                CoreMethod::CheckRecipe,
                CoreFailure::other("EL-WORKER-001", "the worker did not start"),
            )
    });
    let mut lab = lab("start-check-failed", setup, standard);
    lab.choose(FROM_RUN);
    lab.expect("EasyLabs could not check whether this fits");
    assert!(lab.can_start(), "the core decides at the start");
    let core = Arc::clone(&lab.source.core);
    core.set_failure(CoreMethod::CheckRecipe, None);
    lab.click("Check again");
    lab.expect("Fits: the run starts with the numbers from “old-a”.");
}

#[test]
fn only_what_a_check_depends_on_asks_for_another_one() {
    let mut lab = lab("start-checks", offering(vec![run("old-a")]), standard);
    let core = Arc::clone(&lab.source.core);
    assert_eq!(
        core.calls(CoreMethod::CheckRecipe),
        0,
        "a new model needs none"
    );
    lab.choose(FROM_RUN);
    assert_eq!(core.calls(CoreMethod::CheckRecipe), 1);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
    common::press(&mut lab.harness, Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.radio_is_on("old-a"));
    assert_eq!(core.calls(CoreMethod::CheckRecipe), 1);
}

#[test]
fn the_expert_arrangement_names_a_checkpoint() {
    let setup = Setup {
        expert: true,
        ..offering(vec![run("old-a")])
    };
    let mut lab = lab("start-step", setup, standard);
    lab.choose(FROM_RUN);
    let field = "Checkpoint the run starts from";
    lab.harness
        .get_by_role_and_label(Role::ComboBox, field)
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::ComboBox, field)
        .click();
    lab.harness.run();
    lab.click("Checkpoint after step 50");
    lab.click("Start training");
    assert_eq!(lab.started_from()[0].0, from_run("old-a", Some(50)));
}

#[test]
fn a_run_that_learned_ready_numbers_says_what_that_means_for_text() {
    let mut learned = run("old-b");
    if let StartOrigin::Run { token_ids, .. } = &mut learned.origin {
        *token_ids = Some(LearnedIds {
            run: RunId::new("old-a"),
            dataset: "digits".to_owned(),
        });
    }
    let text = DatasetInfo {
        file: "data/tiny.json".to_owned(),
        manifest: DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: "tiny".to_owned(),
            title: None,
            format: DatasetFormat::Text,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: vec![DatasetSplit {
                name: "train".to_owned(),
                file: "data/tiny/train.txt".to_owned(),
                sha256: "ab".repeat(32),
                bytes: 2048,
            }],
        },
        splits: vec![("train".to_owned(), SplitIntegrity::Verified)],
    };
    let setup = with_core(move |builder| {
        builder
            .fake_start(FakeStart {
                choices: Some(vec![learned, run("text")]),
                ..FakeStart::default()
            })
            .fake_lora(FakeLora::fixed(RecipeCheck::default()))
            .dataset(text)
    });
    let (entry, log) = finished("old-b");
    let mut lab = lab("start-token-ids", setup, |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(100))
    });
    lab.choose(FROM_RUN);
    lab.expect("The run old-b builds on the run old-a. That one learned from ready-made numbers");
    lab.expect("a number from 0 to 255");
    assert!(lab.can_start(), "the ids may have been bytes");
    lab.choose("text");
    assert!(!lab.shows("ready-made numbers"));

    // The way on from that run does not start by itself then: it is to be looked at.
    lab.show_run("old-b · ");
    lab.click("Take into the recipe");
    assert!(lab.radio_is_on("old-b"));
    assert!(lab.started_from().is_empty());
}

#[test]
fn one_click_trains_on_from_a_finished_run() {
    let (entry, log) = finished("old-a");
    let setup = offering(vec![run("old-a")]);
    let mut lab = lab("start-go-on", setup, |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(100))
    });
    // It is the newest run, so it is on screen without a click in the list.
    lab.expect("Run old-a: finished");
    lab.expect("Starts a new run with your recipe right away.");
    assert_named(&lab.harness);
    lab.click("Train on from here");
    assert_eq!(
        lab.started_from(),
        [(from_run("old-a", None), "graphs/main.json".to_owned())]
    );
    assert!(lab.radio_is_on("old-a"), "the recipe says so too");

    // When that run is done, what can be started from is read again.
    let core = Arc::clone(&lab.source.core);
    let read = core.calls(CoreMethod::StartChoices);
    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Finished {
                step: 100,
                loss: 0.1,
            }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(core.calls(CoreMethod::StartChoices), read + 1);
}

/// What a finished run makes possible stays folded: nothing moves under the hand that is on a
/// setting, and nothing opens by itself when the person comes back. A click on its line does.
#[test]
fn a_run_that_finishes_unfolds_nothing_and_moves_no_setting() {
    let steps = |lab: &Lab| {
        lab.harness
            .get_by_role_and_label(Role::TextInput, "Steps")
            .rect()
            .top()
    };
    let choices = [FROM_RUN, "Adapt with LoRA"];
    let setup = offering(vec![run("run-1")]);
    let mut lab = train_support::lab("start-first-finished", setup, standard);
    lab.open_more();
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(99, 0.2)]);
    let top = steps(&lab);
    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Finished {
                step: 100,
                loss: 0.1,
            }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    lab.expect("run-1 · finished");
    lab.expect("What to start from? Now: new, with random numbers");
    assert!(choices.iter().all(|name| !lab.offers(name)));
    assert!((steps(&lab) - top).abs() < 0.5, "the setting moved");

    for key in [Key::Num1, Key::Num4] {
        common::press(&mut lab.harness, Modifiers::CTRL, key);
    }
    lab.expect("What to start from? Now: new, with random numbers");
    assert!(choices.iter().all(|name| !lab.offers(name)));
    lab.unfold("What to start from? Now: new, with random numbers");
    lab.unfold("Kind of training: Train normally");
    assert!(choices.iter().all(|name| lab.offers(name)));
}

/// The way on from a run asks for the card itself, so that opens it at once.
#[test]
fn the_first_finished_run_put_into_the_recipe_is_shown_there_at_once() {
    let setup = offering(vec![run_of("run-1", "graphs/other.json")]);
    let mut lab = train_support::lab("start-first-taken", setup, standard);
    lab.click("Start training");
    lab.send(
        0,
        vec![
            started("run-1", 0),
            JobMessage::Event(Event::Finished {
                step: 100,
                loss: 0.1,
            }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.offers(FROM_RUN));
    lab.click("Take into the recipe");
    assert!(lab.radio_is_on(FROM_RUN) && lab.radio_is_on("run-1"));
    assert_eq!(lab.calls().starts.len(), 1, "it is to be looked at first");
}

/// An area Design whose graph is not saved until a start asks for it.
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

/// The way on from a run saves the graph too, so it says so as the start button does.
#[test]
fn training_on_from_a_run_says_that_the_graph_is_saved_first() {
    let (entry, log) = finished("old-a");
    let setup = Setup {
        stand_in: Some(Box::new(UnsavedGraph(true))),
        ..offering(vec![run("old-a")])
    };
    let mut lab = lab("start-go-on-saves", setup, |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(100))
    });
    lab.show_run("old-a · ");
    assert!(!lab.shows("Starts a new run with your recipe right away."));
    lab.expect("They are saved first, then a new run starts with your recipe.");
    assert_named(&lab.harness);
    lab.click("Save and train on from here");
    assert_eq!(
        lab.started_from(),
        [(from_run("old-a", None), "graphs/main.json".to_owned())]
    );
    assert!(!lab.shows("Save and train on from here"));
}

/// What goes to another machine is shown before it goes there. So with one chosen the way on
/// from a run neither starts nor saves anything: it fills in the recipe.
#[test]
fn with_another_machine_chosen_a_finished_run_is_only_put_into_the_recipe() {
    for unsaved in [false, true] {
        let (entry, log) = finished("old-a");
        let setup = Setup {
            stand_in: Some(Box::new(UnsavedGraph(unsaved))),
            ..with_core(|builder| offer(builder, vec![run("old-a")]).fake_machines(attic()))
        };
        let test = format!("start-go-on-elsewhere-{unsaved}");
        let mut lab = lab(&test, setup, |core, recipe| {
            standard(core, recipe).with_run(entry, log, Some(100))
        });
        lab.choose(ATTIC);
        lab.show_run("old-a · ");
        assert!(!lab.shows("Train on from here") && !lab.shows("Save and train on"));
        lab.expect("The recipe then shows what is sent to the machine, and you start there.");
        assert_named(&lab.harness);
        lab.click("Take into the recipe");
        lab.expect("The next run starts with the numbers from “old-a”. Look at the recipe");
        assert!(lab.radio_is_on("old-a") && lab.radio_is_on(ATTIC));
        assert!(lab.started_from().is_empty(), "nothing went there unseen");
        if unsaved {
            lab.click("Save the graph");
            assert!(
                lab.started_from().is_empty(),
                "the save starts nothing either"
            );
        }
        lab.click("Start training");
        assert_eq!(lab.calls().machines, ["Attic"]);
        assert_eq!(
            lab.started_from(),
            [(from_run("old-a", None), "graphs/main.json".to_owned())]
        );
    }
}

#[test]
fn a_finished_run_of_another_graph_is_put_into_the_recipe_to_be_looked_at() {
    let (entry, log) = finished("other");
    let setup = offering(vec![run_of("other", "graphs/other.json")]);
    let mut lab = lab("start-take-run", setup, |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(100))
    });
    lab.show_run("other · ");
    lab.click("Take into the recipe");
    assert!(lab.started_from().is_empty());
    assert!(lab.radio_is_on("other"));
    lab.click("Start training");
    assert_eq!(
        lab.started_from(),
        [(from_run("other", None), "graphs/other.json".to_owned())]
    );
}

#[test]
fn a_finished_run_with_an_adapter_says_why_nothing_starts_from_it() {
    let (entry, log) = finished("adapted");
    let setup = offering(vec![closed(run("adapted"), "EL-CORE-133")]);
    let mut lab = lab("start-adapted", setup, |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(100))
    });
    lab.show_run("adapted · ");
    lab.expect("This run only trained an addition (LoRA)");
    assert!(!lab.shows("Train on from here"));
}
