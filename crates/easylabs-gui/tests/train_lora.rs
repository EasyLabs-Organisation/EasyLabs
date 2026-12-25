//! Adapting a model with LoRA in the recipe: what is adapted, the rank and the scale, how many
//! numbers train, what is refused at its place, and what a run says about its adapter.

mod common;
mod train_support;

use easylabs_api::{BlockKind, BlockSpec, GradientCheck};
use easylabs_egui_kit::testing::assert_named;
use easylabs_gui::areas::TrainArea;
use easylabs_i18n::Language;
use easylabs_ir::{Event, Graph, LoraSpec, LoraTarget, Recipe, RunFileKind};
use easylabs_workbench::{
    Acceptance, AdapterMatrix, BlockInfo, CoreFailure, CoreMethod, FakeCoreBuilder, FakeLora,
    FakeStart, JobEnd, JobMessage, Milestone, RecipeCheck, RunId, StartChoice, StartOrigin,
};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;
use train_support::{Lab, Setup, checkpoint, standard, started, step, unfolded_lab as lab};

const LORA: &str = "Adapt with LoRA";
const QUERY_VALUE: &str = "Query and value of the attention";
const ALL_LINEAR: &str = "All linear layers";

/// A graph with one node of each of `blocks`.
fn graph(blocks: &[&str]) -> Graph {
    let nodes: Vec<String> = blocks
        .iter()
        .enumerate()
        .map(|(index, block)| format!(r#"{{"id": "n{index}", "block": "{block}"}}"#))
        .collect();
    let text = format!(
        r#"{{"schema_version": 1, "name": "main", "nodes": [{}],
            "outputs": [{{"node": "n0", "port": "out"}}]}}"#,
        nodes.join(", ")
    );
    Graph::from_json(text.as_bytes()).unwrap()
}

/// The run `old-a` of the graph of the recipe.
fn run() -> StartChoice {
    StartChoice {
        origin: StartOrigin::Run {
            run: RunId::new("old-a"),
            created_utc: None,
            graph: Some("graphs/main.json".to_owned()),
            steps: vec![100],
            last_loss: None,
            token_ids: None,
        },
        blocked: None,
    }
}

/// One matrix of 32 × 32 for each target, in a model of 1,000 numbers.
fn counted(recipe: &Recipe) -> RecipeCheck {
    let adapter = recipe.adapter.as_ref();
    let targets = adapter.map_or(0, |adapter| adapter.targets.len());
    let matrix = AdapterMatrix {
        parameter: "n0/query".to_owned(),
        rows: 32,
        cols: 32,
    };
    let rank = adapter.map_or(0, |adapter| adapter.rank);
    RecipeCheck {
        trainable: matrix.trained_numbers(rank) * targets as u64,
        frozen: 1_000,
        adapter_matrices: vec![matrix; targets],
    }
}

/// A setup with a model of `blocks`, one run to start from, and a check that is `lora`.
fn with(blocks: &'static [&'static str], lora: FakeLora) -> Setup {
    with_core(move |builder| {
        builder
            .graph("graphs/main.json", graph(blocks))
            .graph("graphs/other.json", graph(&["std.linear", "std.head"]))
            .fake_start(FakeStart {
                choices: Some(vec![run()]),
                ..FakeStart::default()
            })
            .fake_lora(lora)
    })
}

fn with_core(change: impl FnOnce(FakeCoreBuilder) -> FakeCoreBuilder + 'static) -> Setup {
    Setup {
        core: Some(Box::new(change)),
        ..Setup::default()
    }
}

/// A transformer whose numbers are counted.
fn transformer() -> Setup {
    let blocks = &["std.attention", "std.ffn", "std.head"];
    with(blocks, FakeLora::computed(|recipe| Ok(counted(recipe))))
}

/// A window whose area has the runs of the core itself, which also keeps their records, with
/// the recipe set to go on from a run with LoRA. The run it starts plays `script`.
fn lab_of_the_core(test: &str, script: Vec<(u64, JobMessage)>) -> Lab {
    let setup = Setup {
        steps: 1,
        stand_in: Some(Box::new(TrainArea::new())),
        ..with_core(|builder| {
            builder
                .graph("graphs/main.json", graph(&["std.attention", "std.head"]))
                .fake_start(FakeStart {
                    choices: Some(vec![run()]),
                    ..FakeStart::default()
                })
                .fake_lora(FakeLora::computed(|recipe| Ok(counted(recipe))))
                .run_script(script)
        })
    };
    let mut lab = lab(test, setup, standard);
    lab.choose("From a run");
    lab.choose(LORA);
    lab
}

/// How a core answers for a run whose folder it made and whose record it has not written yet.
fn no_record_yet() -> CoreFailure {
    CoreFailure::other("EL-CORE-006", "the project has no run \"run-1\"")
}

fn target(block: &str, tensor: &str) -> LoraTarget {
    LoraTarget {
        tensor: tensor.to_owned(),
        block: Some(block.into()),
    }
}

impl Lab {
    fn is_on(&self, name: &str) -> bool {
        self.harness
            .get_by_role_and_label(Role::RadioButton, name)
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

    /// Clicks the control `name` of the kind `role`.
    fn press(&mut self, role: Role, name: &str) {
        self.harness
            .get_by_role_and_label(role, name)
            .scroll_to_me();
        self.harness.run();
        self.harness.get_by_role_and_label(role, name).click();
        common::wait_until_idle(&mut self.harness);
    }

    fn choose(&mut self, name: &str) {
        self.press(Role::RadioButton, name);
    }

    /// Replaces the text of the field `name` by `text`.
    fn type_into(&mut self, name: &str, text: &str) {
        self.harness
            .get_by_role_and_label(Role::TextInput, name)
            .scroll_to_me();
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::TextInput, name)
            .focus();
        self.harness.run();
        self.harness.key_press_modifiers(common::CTRL, Key::A);
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::TextInput, name)
            .type_text(text);
        self.harness.run();
        common::press(&mut self.harness, Modifiers::NONE, Key::Tab);
        common::wait_until_idle(&mut self.harness);
    }

    /// The adapter of the only run started so far.
    fn started_with(&self) -> LoraSpec {
        let calls = self.calls();
        assert_eq!(calls.starts.len(), 1);
        calls.starts[0].0.adapter.clone().unwrap()
    }
}

#[test]
fn lora_begins_with_the_query_and_the_value_and_says_how_much_trains() {
    let mut lab = lab("lora-usual", transformer(), standard);
    assert!(!lab.shows("The addition (LoRA)"));
    lab.choose(LORA);
    // An addition needs something it is added to.
    lab.expect("Choose a run above under “What to start from?”.");
    lab.expect("This kind of training changes a model that has already learned something.");
    assert!(!lab.can_start());
    lab.choose("From a run");
    assert!(lab.is_on(QUERY_VALUE));
    // Two matrices, each 8 · (32 + 32).
    lab.expect("Trains 1,024 of 2,024 numbers (50.59 %).");
    assert_named(&lab.harness);
    // What a beginner does not need stands nowhere.
    assert!(!lab.shows("Your own targets") && !lab.shows("Strength (alpha)"));
    lab.click("Start training");
    assert_eq!(
        lab.started_with(),
        LoraSpec {
            rank: 8,
            alpha: 16.0,
            targets: vec![
                target("std.attention", "*/query"),
                target("std.attention", "*/value"),
            ],
        }
    );
}

#[test]
fn without_attention_every_linear_layer_is_adapted() {
    let blocks = &["std.linear", "std.head"];
    let setup = with(blocks, FakeLora::computed(|recipe| Ok(counted(recipe))));
    let mut lab = lab("lora-no-attention", setup, standard);
    lab.choose(LORA);
    lab.choose("From a run");
    assert!(lab.is_on(ALL_LINEAR));
    assert!(!lab.is_open(Role::RadioButton, QUERY_VALUE));
    lab.expect("This model has no attention.");
    lab.click("Start training");
    assert_eq!(
        lab.started_with().targets,
        [target("std.linear", "*/weight")]
    );
}

#[test]
fn a_choice_that_adds_nothing_to_the_one_above_says_so() {
    let blocks = &["std.attention", "std.head"];
    let setup = with(blocks, FakeLora::computed(|recipe| Ok(counted(recipe))));
    let mut lab = lab("lora-same", setup, standard);
    lab.choose(LORA);
    assert!(!lab.is_open(Role::RadioButton, ALL_LINEAR));
    lab.expect("In this model that is the same as the choice above.");
}

#[test]
fn another_choice_counts_anew_and_everything_is_taken_back_step_by_step() {
    let mut lab = lab("lora-steps", transformer(), standard);
    lab.choose("From a run");
    lab.choose(LORA);
    lab.choose(ALL_LINEAR);
    // Four matrices of the attention and two of the feed-forward layer.
    lab.expect("Trains 3,072 of 4,072 numbers");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.is_on(QUERY_VALUE));
    lab.expect("Trains 1,024 of 2,024 numbers");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows("The addition (LoRA)"), "one step for the kind");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Y);
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.is_on(QUERY_VALUE), "repeated with its targets");
}

#[test]
fn the_rank_is_moved_with_the_keyboard_within_the_profile() {
    let mut lab = lab("lora-rank", transformer(), standard);
    lab.choose("From a run");
    lab.choose(LORA);
    let slider = lab.harness.get_by_role_and_label(Role::Slider, "Rank");
    assert_eq!(slider.accesskit_node().max_numeric_value(), Some(16.0));
    slider.focus();
    lab.harness.run();
    lab.harness.key_press(Key::ArrowRight);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Trains 1,152 of 2,152 numbers");
    lab.click("Start training");
    let adapter = lab.started_with();
    assert_eq!(
        (adapter.rank, adapter.alpha),
        (9, 18.0),
        "alpha goes with it"
    );
}

#[test]
fn a_rank_that_cannot_be_is_refused_at_its_field() {
    let setup = Setup {
        expert: true,
        ..transformer()
    };
    let mut lab = lab("lora-rank-refused", setup, standard);
    lab.choose("From a run");
    lab.choose(LORA);
    lab.type_into("Rank", "0");
    lab.expect("The rank is a whole number from 1.");
    lab.expect("The addition needs a correction.");
    assert!(!lab.can_start());
    lab.type_into("Rank", "17");
    lab.expect("Your safety profile allows at most the rank 16.");
    assert!(!lab.can_start());
    lab.type_into("Rank", "4");
    lab.expect("Trains 512 of 1,512 numbers");
    assert!(lab.can_start());
    assert_named(&lab.harness);
}

#[test]
fn the_expert_arrangement_takes_a_scale_and_targets_of_ones_own() {
    let setup = Setup {
        expert: true,
        ..transformer()
    };
    let mut lab = lab("lora-own", setup, standard);
    lab.choose("From a run");
    lab.choose(LORA);
    lab.unfold("Matrices with an addition (2)");
    lab.expect("n0/query: 32 × 32, 512 numbers learn for it");
    lab.type_into("Strength (alpha)", "none");
    lab.expect("Alpha is a number above 0.");
    assert!(!lab.can_start());
    lab.type_into("Strength (alpha)", "3.5");
    // A scale of one's own stays when the rank changes.
    lab.type_into("Rank", "2");
    lab.unfold("Your own targets");
    lab.click("Remove target 2");
    lab.type_into("Name of the matrix, target 1", "n1/*_weight");
    lab.press(Role::ComboBox, "Block, target 1");
    lab.click("std.ffn");
    lab.expect("The recipe names a choice of its own.");
    lab.click("Start training");
    assert_eq!(
        lab.started_with(),
        LoraSpec {
            rank: 2,
            alpha: 3.5,
            targets: vec![target("std.ffn", "n1/*_weight")],
        }
    );
}

/// The blocks of a target have the names the area Design gives them, once the project's blocks
/// are read.
#[test]
fn a_target_of_ones_own_names_the_blocks_by_their_titles() {
    let layer = BlockInfo {
        spec: BlockSpec::native("std.ffn", BlockKind::Layer, "Feed-forward", "Two layers."),
        texts: None,
        acceptance: Acceptance::Passed {
            gradient: GradientCheck::NotApplicable,
            values: None,
        },
        file: None,
        refuses_tokens: false,
    };
    let setup = Setup {
        expert: true,
        blocks: vec![layer],
        ..transformer()
    };
    let mut lab = lab("lora-own-title", setup, standard);
    lab.choose("From a run");
    lab.choose(LORA);
    lab.unfold("Your own targets");
    lab.press(Role::ComboBox, "Block, target 1");
    lab.click("Feed-forward");
    let shown = lab
        .harness
        .get_by_role_and_label(Role::ComboBox, "Block, target 1");
    assert_eq!(shown.value().as_deref(), Some("Feed-forward"));
    let about = shown.accesskit_node().description();
    assert_eq!(about.as_deref(), Some("std.ffn"));
    lab.click("Start training");
    let block = lab.started_with().targets[0].block.clone();
    assert_eq!(block, Some("std.ffn".into()));
}

#[test]
fn a_target_that_matches_nothing_is_a_card_in_both_languages() {
    for (language, kind, from, title, what) in [
        (
            Language::En,
            LORA,
            "From a run",
            "This addition does not fit the model",
            "One of the targets matches no matrix of the model.",
        ),
        (
            Language::De,
            "Mit LoRA anpassen",
            "Aus einem Lauf",
            "Diese Ergänzung passt nicht zum Modell",
            "Eines der Ziele trifft keine Matrix des Modells.",
        ),
    ] {
        let refused = || CoreFailure::worker("EL-ENGINE-405", "target 0 (\"*/quer\")", None);
        let blocks = &["std.attention", "std.head"];
        let setup = Setup {
            language,
            ..with(blocks, FakeLora::computed(move |_| Err(refused())))
        };
        let mut lab = lab(&format!("lora-refused-{language:?}"), setup, standard);
        lab.choose(from);
        lab.choose(kind);
        lab.expect(title);
        lab.expect(what);
        assert!(!lab.shows("[missing"));
        assert_named(&lab.harness);
    }
}

#[test]
fn while_the_numbers_are_counted_the_window_says_so() {
    let mut lab = lab("lora-counting", transformer(), standard);
    lab.choose("From a run");
    let core = Arc::clone(&lab.source.core);
    core.hold(CoreMethod::CheckRecipe);
    let radio = lab.harness.get_by_role_and_label(Role::RadioButton, LORA);
    radio.scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::RadioButton, LORA)
        .click();
    for _ in 0..4 {
        lab.harness.step();
    }
    lab.expect("EasyLabs is counting how many numbers learn…");
    assert!(lab.can_start(), "the core decides at the start");
    core.release(CoreMethod::CheckRecipe);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Trains 1,024 of 2,024 numbers");
}

#[test]
fn the_choice_stays_the_same_when_the_recipe_gets_another_graph() {
    let mut other = run();
    if let StartOrigin::Run { graph, .. } = &mut other.origin {
        *graph = Some("graphs/other.json".to_owned());
    }
    let setup = with_core(move |builder| {
        builder
            .graph("graphs/main.json", graph(&["std.attention", "std.head"]))
            .graph("graphs/other.json", graph(&["std.linear", "std.head"]))
            .fake_start(FakeStart {
                choices: Some(vec![other]),
                ..FakeStart::default()
            })
            .fake_lora(FakeLora::computed(|recipe| {
                if recipe.graph == "graphs/other.json" {
                    Ok(counted(recipe))
                } else {
                    Err(CoreFailure::other("EL-CORE-132", "another graph"))
                }
            }))
    });
    let mut lab = lab("lora-other-graph", setup, standard);
    lab.choose(LORA);
    lab.choose("From a run");
    lab.expect("This run trained another model");
    lab.click("Take the graph of this run");
    // That model has no attention, so its layers are adapted instead.
    assert!(lab.is_on(ALL_LINEAR));
    lab.click("Start training");
    let targets = lab.started_with().targets;
    assert_eq!(targets, [target("std.linear", "*/weight")]);
}

#[test]
fn a_run_says_its_rank_its_numbers_and_where_its_adapter_is() {
    let event = |event: Event| (0, JobMessage::Event(event));
    let script = vec![
        (0, started("run-1", 0)),
        event(Event::Parameters {
            step: 0,
            trainable: 1_024,
            frozen: 1_000,
        }),
        (0, step(1, 0.5)),
        (0, checkpoint(1)),
        event(Event::File {
            step: 1,
            kind: RunFileKind::Adapter,
            file: "adapter/step1.safetensors".to_owned(),
            sha256: "0".repeat(64),
            bytes: 4_096,
        }),
        event(Event::Finished { step: 1, loss: 0.5 }),
        (0, JobMessage::Ended(JobEnd::Finished)),
    ];
    let mut lab = lab_of_the_core("lora-run", script);
    lab.click("Start training");
    // The stand-in core plays the script of a run when it is told to.
    assert_eq!(lab.source.core.pump(), 7);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("LoRA, rank 8 · trains 1,024 of 2,024 numbers (50.59 %)");
    lab.expect("Learned addition saved: adapter/step1.safetensors, 4.0 KB");
    let milestones = &lab.harness.state().state().milestones;
    assert!(milestones.contains(&Milestone::TrainedWithAdapter));
    assert!(milestones.contains(&Milestone::StartedFromARun));
}

/// A core writes the record of a new run right before it reports the start.
#[test]
fn a_run_says_its_rank_as_soon_as_its_record_is_written() {
    let mut lab = lab_of_the_core("lora-record", vec![(1_000, started("run-1", 0))]);
    let core = Arc::clone(&lab.source.core);
    core.set_failure(CoreMethod::RunDetail, Some(no_record_yet()));
    lab.click("Start training");
    lab.harness.run_steps(3);
    // The window does not ask in every frame.
    assert_eq!(core.calls(CoreMethod::RunDetail), 1);
    assert!(!lab.shows("LoRA, rank 8"));

    core.set_failure(CoreMethod::RunDetail, None);
    lab.clock.advance(1_000);
    assert_eq!(core.pump(), 1);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("LoRA, rank 8");
    lab.harness.run_steps(3);
    assert_eq!(core.calls(CoreMethod::RunDetail), 2);
}

#[test]
fn a_record_that_cannot_be_read_while_the_run_computes_is_read_at_its_end() {
    let finished = JobMessage::Event(Event::Finished { step: 1, loss: 0.5 });
    let script = vec![
        (0, started("run-1", 0)),
        (0, step(1, 0.5)),
        (1_000, finished),
        (1_000, JobMessage::Ended(JobEnd::Finished)),
    ];
    let mut lab = lab_of_the_core("lora-record-late", script);
    let core = Arc::clone(&lab.source.core);
    core.set_failure(CoreMethod::RunDetail, Some(no_record_yet()));
    lab.click("Start training");
    assert_eq!(core.pump(), 2);
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(core.calls(CoreMethod::RunDetail), 2);
    assert!(!lab.shows("LoRA, rank 8"));

    core.set_failure(CoreMethod::RunDetail, None);
    lab.clock.advance(1_000);
    assert_eq!(core.pump(), 2);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("LoRA, rank 8");
    // The way through the program counts such a run too.
    let milestones = &lab.harness.state().state().milestones;
    assert!(milestones.contains(&Milestone::TrainedWithAdapter));
}
