//! What other areas ask of the area Train: a start of a project that was just made to be trained,
//! of the graph on screen in the area Design, and of the runs that are missing beside earlier ones;
//! and a block the person wrote in the next run.

mod common;
mod train_support;

use easylabs_api::{BlockKind, BlockSpec, GradientCheck, ParamKind, ParamSpec};
use easylabs_gui::{AreaContext, AreaView, SaveRequest, SaveState, ShellRequest};
use easylabs_ir::{BlockId, Event, ParamValue, PreferenceSpec, Recipe, SCHEMA_VERSION};
use easylabs_workbench::{
    Acceptance, Area, BlockInfo, CoreFailure, CoreMethod, FakeSeedGroups, JobEnd, JobMessage,
    PaneKind,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use train_support::{Lab, Setup, TestSource, lab, recipe, standard};

const ASK: &str = "Ask the window";
const READ: &str = "Read the blocks again";

/// What the recipe says while a start waits, and what the window says when it lapses because
/// something could not be read.
const WAITS: &str = "After that the training starts by itself.";
const UNCHECKED: &str = "No run was started, because the recipe could not be checked.";

/// The button that takes a start back that waits.
const TAKE_BACK: &str = "Do not start after all";

/// What the window says instead of a start if the recipe trains another graph than the one on
/// screen.
const OTHER: &str = "Your recipe trains another graph right now.";

/// An area Design with a button that asks the window for `request`, and one that has it read the
/// blocks of the project again.
struct Asks {
    request: ShellRequest,
    /// Whether the graph on screen has changes that its file lacks.
    unsaved: bool,
}

impl AreaView for Asks {
    fn area(&self) -> Area {
        Area::Design
    }

    fn unsaved_graph(&self) -> Option<&str> {
        self.unsaved.then_some("graphs/main.json")
    }

    fn save_for_leaving(&mut self, _: SaveRequest, _: &mut AreaContext<'_>) -> SaveState {
        self.unsaved = false;
        SaveState::Saved
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        if pane != PaneKind::Graph {
            return;
        }
        if ui.button(ASK).clicked() {
            ctx.request(self.request.clone());
        }
        if ui.button(READ).clicked() {
            ctx.request(ShellRequest::ReadBlocksAgain);
        }
    }
}

/// The schedule of the recipe, as a project whose blocks are read lists it.
fn constant() -> BlockInfo {
    let rate = ParamSpec::required("lr", ParamKind::Float, "The learning rate.");
    BlockInfo {
        spec: BlockSpec {
            params: vec![rate],
            ..BlockSpec::native("std.constant", BlockKind::Schedule, "Constant", "One rate.")
        },
        texts: None,
        acceptance: Acceptance::Passed {
            gradient: GradientCheck::NotApplicable,
            values: None,
        },
        file: None,
        refuses_tokens: false,
    }
}

/// A window with an area Design that `asks`, in front, and a project with `blocks`.
fn design_that(test: &str, asks: Asks, blocks: Vec<BlockInfo>) -> Lab {
    let setup = Setup {
        blocks,
        stand_in: Some(Box::new(asks)),
        ..Setup::default()
    };
    let mut lab = lab(test, setup, standard);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num2);
    lab
}

fn area_shown(lab: &Lab) -> Area {
    lab.harness.state().state().area
}

/// The person asked for one thing, a model that learns: nothing is left for them to press.
#[test]
fn a_project_made_to_be_trained_starts_without_a_second_click() {
    let asks = Asks {
        request: ShellRequest::TrainNow,
        unsaved: false,
    };
    let mut lab = design_that("asked-now", asks, vec![constant()]);
    lab.click(ASK);
    assert_eq!(area_shown(&lab), Area::Train);
    let started: Vec<_> = lab
        .calls()
        .starts
        .iter()
        .map(|(it, _)| it.clone())
        .collect();
    assert_eq!(started, [recipe(100)], "one run, of the recipe as it is");
    lab.expect("Run run-1: running");
}

/// Until the project is read nothing starts, and nothing starts behind the back of somebody who
/// has gone on meanwhile.
#[test]
fn a_start_asked_for_lapses_when_the_person_goes_on_before_it() {
    let asks = Asks {
        request: ShellRequest::TrainNow,
        unsaved: false,
    };
    // A project whose blocks are not read yet has none.
    let mut lab = design_that("asked-left", asks, Vec::new());
    lab.click(ASK);
    assert_eq!(area_shown(&lab), Area::Train);
    assert!(lab.calls().starts.is_empty());
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num3);
    lab.expect("because you left “Train” before everything was ready");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    assert!(lab.calls().starts.is_empty(), "the wish had lapsed");
}

/// Until it starts, the window says that the training begins by itself, and lets the person say
/// no.
#[test]
fn a_start_asked_for_says_that_it_waits_and_can_be_taken_back() {
    let asks = Asks {
        request: ShellRequest::TrainNow,
        unsaved: false,
    };
    // A project whose blocks are not read yet has none.
    let mut lab = design_that("asked-taken-back", asks, Vec::new());
    lab.click(ASK);
    lab.expect(WAITS);
    lab.click(TAKE_BACK);
    lab.expect("No run starts now.");
    assert!(!lab.shows(WAITS) && !lab.shows(TAKE_BACK));
    assert!(lab.calls().starts.is_empty());
}

/// Steps frames until `done` says so, without waiting for the window to rest: blocks that are
/// held back keep it busy.
#[track_caller]
fn step_until(lab: &mut Lab, what: &str, done: impl Fn(&Lab) -> bool) {
    let since = Instant::now();
    while !done(lab) {
        assert!(since.elapsed() < common::PATIENCE, "never: {what}");
        lab.harness.step();
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The area Train with a start that was asked for while the blocks of the project are read, which
/// takes as long as the test wants and ends with `failure`, if there is one.
fn waiting_for_blocks(test: &str, failure: Option<CoreFailure>) -> Lab {
    let asks = Asks {
        request: ShellRequest::TrainNow,
        unsaved: false,
    };
    let mut lab = design_that(test, asks, Vec::new());
    let core = Arc::clone(&lab.source.core);
    let before = core.calls(CoreMethod::Blocks);
    core.set_failure(CoreMethod::Blocks, failure);
    core.hold(CoreMethod::Blocks);
    for button in [READ, ASK] {
        lab.harness
            .get_by_role_and_label(Role::Button, button)
            .click_accesskit();
        lab.harness.step();
    }
    step_until(&mut lab, "the blocks are read", |_| {
        core.calls(CoreMethod::Blocks) > before
    });
    step_until(&mut lab, WAITS, |lab| lab.shows(WAITS));
    lab
}

/// Blocks that could not be read come only when somebody asks for them again. A run that began
/// then would come out of nowhere.
#[test]
fn a_start_asked_for_lapses_when_the_blocks_cannot_be_read() {
    let failure = CoreFailure::other("EL-BLOCKS-999", "the folder of the blocks is locked");
    let mut lab = waiting_for_blocks("asked-blocks-failed", Some(failure));
    lab.source.core.release(CoreMethod::Blocks);
    step_until(&mut lab, UNCHECKED, |lab| lab.shows(UNCHECKED));
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows(WAITS));
    assert!(lab.calls().starts.is_empty());
}

#[test]
fn a_start_asked_for_lapses_when_the_reading_of_the_blocks_is_stopped() {
    let mut lab = waiting_for_blocks("asked-blocks-stopped", None);
    // What else was read has ended: the only "Cancel" is that of the blocks.
    step_until(&mut lab, "only the blocks are still read", |lab| {
        lab.harness.state().running_tasks() == ["task.load_blocks"]
    });
    lab.harness.run_steps(3);
    lab.harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click_accesskit();
    step_until(&mut lab, UNCHECKED, |lab| lab.shows(UNCHECKED));
    lab.source.core.release(CoreMethod::Blocks);
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows(WAITS));
    assert!(lab.calls().starts.is_empty());
}

/// The run learns the graph on screen: what its file lacks is saved first. On Windows a name with
/// other capitals is the same file.
#[test]
fn the_graph_on_screen_is_saved_and_trained() {
    for graph in ["graphs/main.json", "graphs/Main.json"] {
        let asks = Asks {
            request: ShellRequest::TrainGraph {
                graph: graph.to_owned(),
            },
            unsaved: true,
        };
        let mut lab = design_that("asked-graph", asks, vec![constant()]);
        lab.click(ASK);
        assert_eq!(area_shown(&lab), Area::Train, "{graph}");
        assert_eq!(lab.calls().starts.len(), 1, "{graph}");
        let waits = lab
            .harness
            .query_by_role_and_label(Role::Button, "Save and start");
        assert!(waits.is_none(), "{graph}: nothing is left to save");
    }
}

/// A run of another graph would compute another model than the person looked at.
#[test]
fn a_recipe_of_another_graph_starts_nothing_and_says_so() {
    let asks = Asks {
        request: ShellRequest::TrainGraph {
            graph: "graphs/other.json".to_owned(),
        },
        unsaved: false,
    };
    let mut lab = design_that("asked-other-graph", asks, vec![constant()]);
    lab.click(ASK);
    assert_eq!(area_shown(&lab), Area::Train);
    assert!(lab.calls().starts.is_empty());
    lab.expect(OTHER);
}

/// The area Train with a start of the graph `graph`, which was asked for in the area Design while
/// the recipe is read. That takes as long as the test wants.
fn waiting_for_the_recipe(test: &str, graph: &str) -> Lab {
    let asks = Asks {
        request: ShellRequest::TrainGraph {
            graph: graph.to_owned(),
        },
        unsaved: true,
    };
    let mut lab = design_that(test, asks, vec![constant()]);
    // A project that is opened once more is read anew.
    let before = lab.source.recipe_reads.load(Ordering::SeqCst);
    lab.source.hold_reads();
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    step_until(&mut lab, "the recipe is read", |lab| {
        lab.source.recipe_reads.load(Ordering::SeqCst) > before
    });
    lab.harness
        .get_by_role_and_label(Role::Button, ASK)
        .click_accesskit();
    step_until(&mut lab, WAITS, |lab| lab.shows(WAITS));
    assert_eq!(area_shown(&lab), Area::Train);
    assert!(lab.calls().starts.is_empty());
    lab
}

/// Whoever is quick clicks while the project is still being read. The click counts all the same,
/// and as ever the graph on screen is saved first.
#[test]
fn the_graph_on_screen_is_trained_once_the_recipe_is_read() {
    let mut lab = waiting_for_the_recipe("asked-graph-early", "graphs/main.json");
    lab.source.let_reads_go();
    step_until(&mut lab, "a run starts", |lab| {
        !lab.calls().starts.is_empty()
    });
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.calls().starts.len(), 1);
    assert!(!lab.shows(WAITS));
    let waits = lab
        .harness
        .query_by_role_and_label(Role::Button, "Save and start");
    assert!(waits.is_none(), "nothing is left to save");
}

/// Which graph the recipe trains shows only once it is read.
#[test]
fn a_recipe_of_another_graph_starts_nothing_however_late_it_comes() {
    let mut lab = waiting_for_the_recipe("asked-other-graph-early", "graphs/other.json");
    lab.source.let_reads_go();
    step_until(&mut lab, OTHER, |lab| lab.shows(OTHER));
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows(WAITS));
    assert!(lab.calls().starts.is_empty());
}

/// Once the runs are read, the pane of the run says what the start waits for, and the line above
/// that button goes. It is the same button all the while: it keeps the keyboard, and no click on
/// it is lost.
#[test]
fn the_way_back_from_a_start_that_waits_stays_the_same_button() {
    let asks = Asks {
        request: ShellRequest::TrainNow,
        unsaved: true,
    };
    // A project whose blocks are not read yet has none: that is what the start waits for.
    let mut lab = design_that("asked-same-button", asks, Vec::new());
    // A project that is opened once more is read anew.
    let before = lab.source.recipe_reads.load(Ordering::SeqCst);
    lab.source.hold_runs();
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    step_until(&mut lab, "the recipe is read", |lab| {
        lab.source.recipe_reads.load(Ordering::SeqCst) > before
    });
    lab.harness
        .get_by_role_and_label(Role::Button, ASK)
        .click_accesskit();
    let saved_first = "They are saved first, then the run starts.";
    step_until(&mut lab, saved_first, |lab| lab.shows(saved_first));
    lab.expect(WAITS);

    lab.harness
        .get_by_role_and_label(Role::Button, TAKE_BACK)
        .focus();
    lab.harness.step();
    let has_keyboard = |lab: &Lab| {
        let button = lab.harness.get_by_role_and_label(Role::Button, TAKE_BACK);
        button.is_focused()
    };
    assert!(has_keyboard(&lab));

    lab.source.let_runs_go();
    step_until(&mut lab, "the runs are read", |lab| !lab.shows(saved_first));
    lab.harness.run_steps(3);
    lab.expect(WAITS);
    assert!(has_keyboard(&lab));
    assert!(lab.calls().starts.is_empty());
}

#[test]
fn a_start_that_waits_for_the_recipe_can_be_taken_back() {
    let mut lab = waiting_for_the_recipe("asked-graph-taken-back", "graphs/main.json");
    lab.harness
        .get_by_role_and_label(Role::Button, TAKE_BACK)
        .click_accesskit();
    let none = "No run starts now.";
    step_until(&mut lab, none, |lab| lab.shows(none));
    lab.source.let_reads_go();
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows(WAITS));
    assert!(lab.calls().starts.is_empty());
}

/// The window then shows values of its own making. Nobody asked for a run of those.
#[test]
fn a_start_asked_for_lapses_when_the_recipe_cannot_be_read() {
    let mut lab = waiting_for_the_recipe("asked-recipe-failed", "graphs/main.json");
    lab.source.recipes.lock().unwrap().clear();
    lab.source.let_reads_go();
    step_until(&mut lab, UNCHECKED, |lab| lab.shows(UNCHECKED));
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows(WAITS));
    lab.expect("The recipe file could not be read");
    assert!(lab.calls().starts.is_empty());
}

/// The recipe may have failed to be read long before the click. The area Train was not on screen
/// then, so nobody saw that its values are not those of the file.
#[test]
fn a_recipe_that_was_not_read_starts_nothing_from_the_graph() {
    let asks = Asks {
        request: ShellRequest::TrainGraph {
            graph: "graphs/main.json".to_owned(),
        },
        unsaved: false,
    };
    let mut lab = design_that("asked-recipe-unread", asks, vec![constant()]);
    // A project that is opened once more is read anew.
    let before = lab.source.recipe_reads.load(Ordering::SeqCst);
    lab.source.recipes.lock().unwrap().clear();
    common::press(&mut lab.harness, Modifiers::CTRL, Key::O);
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.source.recipe_reads.load(Ordering::SeqCst) > before);
    assert_eq!(area_shown(&lab), Area::Design);
    lab.click(ASK);
    assert_eq!(area_shown(&lab), Area::Train);
    lab.expect(UNCHECKED);
    lab.expect("The recipe file could not be read");
    assert!(lab.calls().starts.is_empty());
}

#[test]
fn a_start_asked_for_lapses_when_the_reading_of_the_recipe_is_stopped() {
    let mut lab = waiting_for_the_recipe("asked-recipe-stopped", "graphs/main.json");
    // The runs are still being read too, with a "Cancel" of their own.
    let reads = lab
        .harness
        .get_all_by_role_and_label(Role::Button, "Cancel");
    for cancel in reads {
        cancel.click_accesskit();
    }
    step_until(&mut lab, UNCHECKED, |lab| lab.shows(UNCHECKED));
    lab.source.let_reads_go();
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows(WAITS));
    lab.expect("The recipe was not read");
    assert!(lab.calls().starts.is_empty());
}

/// A block the project describes itself.
fn own(id: &str, kind: BlockKind, title: &str, params: Vec<ParamSpec>) -> BlockInfo {
    BlockInfo {
        spec: BlockSpec {
            params,
            ..BlockSpec::native(id, kind, title, "Written by hand.")
        },
        file: Some(format!("blocks/{id}.toml").into()),
        ..constant()
    }
}

/// The blocks of the recipe of the tests, and one block of the project for each place it has.
fn blocks_with_own_ones() -> Vec<BlockInfo> {
    let built_in = |id: &str, kind: BlockKind, title: &str| BlockInfo {
        file: None,
        ..own(id, kind, title, Vec::new())
    };
    let rate = ParamSpec::required("lr", ParamKind::Float, "The learning rate.");
    vec![
        built_in("std.cross_entropy", BlockKind::Loss, "Cross entropy"),
        built_in("std.sgd", BlockKind::Optimizer, "SGD"),
        constant(),
        own("my_loss", BlockKind::Loss, "My loss", Vec::new()),
        own("my_sgd", BlockKind::Optimizer, "My SGD", Vec::new()),
        own(
            "my_fall",
            BlockKind::Schedule,
            "My falling rate",
            vec![rate],
        ),
        own("my_layer", BlockKind::Layer, "My layer", Vec::new()),
    ]
}

/// A window with a button that wants the block `id` in the next run, and a project with `blocks`
/// whose recipe is the usual one with `change`.
fn wants_block(
    test: &str,
    id: &str,
    blocks: Vec<BlockInfo>,
    change: impl FnOnce(&mut Recipe),
) -> Lab {
    let asks = Asks {
        request: ShellRequest::UseInTraining {
            block: BlockId::new(id),
        },
        unsaved: false,
    };
    let setup = Setup {
        blocks,
        stand_in: Some(Box::new(asks)),
        ..Setup::default()
    };
    let mut lab = lab(test, setup, |core, mut recipe| {
        change(&mut recipe);
        TestSource::new(core, recipe)
    });
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num2);
    lab
}

/// The recipe of the run that starts with a click now.
fn started_recipe(lab: &mut Lab) -> Recipe {
    lab.click("Start training");
    let calls = lab.calls();
    calls.starts.last().expect("a run starts").0.clone()
}

/// Whoever wrote a block and wants to train with it finds it in the recipe, in sight and with the
/// keyboard on it, though its place there is folded away. Nothing starts by itself.
#[test]
fn an_own_block_goes_into_the_recipe_and_is_shown_there() {
    for (id, list, title) in [
        ("my_loss", "Loss", "My loss"),
        ("my_sgd", "Optimizer", "My SGD"),
        ("my_fall", "Learning rate schedule", "My falling rate"),
    ] {
        let test = format!("asked-block-{id}");
        let mut lab = wants_block(&test, id, blocks_with_own_ones(), |_| {});
        lab.click(ASK);
        assert_eq!(area_shown(&lab), Area::Train, "{id}");
        lab.expect(&format!("The next run learns with “{title}”."));
        lab.expect(&format!("More settings: {title}"));
        let choice = lab.harness.get_by_role_and_label(Role::ComboBox, list);
        assert_eq!(choice.value().as_deref(), Some(title), "{id}");
        assert!(choice.accesskit_node().is_focused(), "{id}");
        let window = lab.harness.ctx.content_rect();
        assert!(window.contains_rect(choice.rect()), "{id} is in sight");
        assert!(lab.calls().starts.is_empty(), "{id}");

        let recipe = started_recipe(&mut lab);
        let used = [&recipe.loss, &recipe.optimizer, &recipe.schedule];
        assert_eq!(used.iter().filter(|used| used.id.as_str() == id).count(), 1);
        // Another schedule does not change the learning rate.
        let rate = recipe.schedule.params.get("lr");
        assert_eq!(rate, Some(&ParamValue::Float(0.01)), "{id}");
    }
}

#[test]
fn an_own_block_that_is_in_use_keeps_its_settings() {
    let blocks = blocks_with_own_ones();
    let mut lab = wants_block("asked-block-again", "my_fall", blocks, |recipe| {
        recipe.schedule.id = BlockId::new("my_fall");
        let rate = ParamValue::Float(0.5);
        recipe.schedule.params.insert("lr".to_owned(), rate);
    });
    lab.click(ASK);
    lab.expect("The next run learns with “My falling rate”.");
    let schedule = started_recipe(&mut lab).schedule;
    assert_eq!(schedule.params.get("lr"), Some(&ParamValue::Float(0.5)));
}

/// While the blocks of the project are read nobody knows what a run can learn with.
#[test]
fn an_own_block_waits_until_the_blocks_are_read() {
    let mut lab = wants_block("asked-block-early", "my_loss", Vec::new(), |_| {});
    let core = Arc::clone(&lab.source.core);
    for block in blocks_with_own_ones() {
        assert!(core.add_own_block(&lab.folder, block));
    }
    let before = core.calls(CoreMethod::Blocks);
    core.hold(CoreMethod::Blocks);
    for button in [READ, ASK] {
        lab.harness
            .get_by_role_and_label(Role::Button, button)
            .click_accesskit();
        lab.harness.step();
    }
    step_until(&mut lab, "the blocks are read", |_| {
        core.calls(CoreMethod::Blocks) > before
    });
    lab.harness.run_steps(3);
    assert!(!lab.shows("My loss") && !lab.shows("my_loss"));
    core.release(CoreMethod::Blocks);
    let taken = "The next run learns with “My loss”.";
    step_until(&mut lab, taken, |lab| lab.shows(taken));
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(started_recipe(&mut lab).loss.id.as_str(), "my_loss");
}

/// What no run can learn with is said, and the recipe stays as it is.
#[test]
fn a_block_no_run_learns_with_is_not_put_into_the_recipe() {
    let mut draft = own("my_draft", BlockKind::Loss, "My draft", Vec::new());
    draft.acceptance = Acceptance::NotChecked;
    let mut blocks = blocks_with_own_ones();
    blocks.push(draft);
    for (id, said) in [
        ("my_draft", "No run can use “My draft” now."),
        ("my_gone", "No run can use “my_gone” now."),
        (
            "my_layer",
            "“My layer” belongs into a graph, not into the recipe.",
        ),
    ] {
        let test = format!("asked-block-{id}");
        let mut lab = wants_block(&test, id, blocks.clone(), |_| {});
        lab.click(ASK);
        lab.expect(said);
        assert_eq!(started_recipe(&mut lab), recipe(100), "{id}");
    }
}

/// Preference pairs bring a loss of their own: another one beside them would do nothing. What
/// helps, the kind of training, is in sight.
#[test]
fn an_own_loss_does_not_go_beside_preference_pairs() {
    let blocks = blocks_with_own_ones();
    let mut lab = wants_block("asked-block-pairs", "my_loss", blocks, |recipe| {
        recipe.preference = Some(PreferenceSpec { beta: 0.1 });
    });
    lab.click(ASK);
    lab.expect("“Adapt with preferences (DPO)” brings a loss of its own.");
    let kind = lab
        .harness
        .get_by_role_and_label(Role::RadioButton, "Adapt with preferences (DPO)");
    assert!(kind.accesskit_node().is_focused());
}

/// Whoever wrote a block looks for it: it stands first, and the list says whose it is.
#[test]
fn own_blocks_stand_first_in_the_lists_of_the_recipe() {
    let blocks = blocks_with_own_ones();
    let mut lab = wants_block("asked-block-list", "my_loss", blocks, |_| {});
    lab.click(ASK);
    lab.harness
        .get_by_role_and_label(Role::ComboBox, "Loss")
        .click();
    lab.harness.run();
    let top = |name: &str| {
        let entry = lab.harness.get_by_role_and_label(Role::Button, name);
        entry.rect().top()
    };
    assert!(top("My loss · your own") < top("Cross entropy"));
}

/// An area that wants a run of the recipe [`earlier`] with each of `seeds`.
fn wants_runs(seeds: Vec<u64>, unsaved: bool) -> Asks {
    Asks {
        request: ShellRequest::TrainRecipe {
            recipe: Box::new(earlier()),
            seeds,
        },
        unsaved,
    }
}

/// The recipe of earlier runs, with other values than the one in the form.
fn earlier() -> Recipe {
    let mut earlier = recipe(40);
    let rate = ParamValue::Float(0.05);
    earlier.schedule.params.insert("lr".to_owned(), rate);
    earlier
}

/// One run is missing beside earlier ones: it learns with their recipe and its own seed. The
/// recipe that stood in the form is one step back.
#[test]
fn a_missing_run_starts_with_the_recipe_of_the_earlier_ones() {
    let asks = wants_runs(vec![9], false);
    let mut lab = design_that("asked-seed", asks, vec![constant()]);
    lab.click(ASK);
    assert_eq!(area_shown(&lab), Area::Train);
    let started: Vec<_> = lab
        .calls()
        .starts
        .iter()
        .map(|(it, _)| it.clone())
        .collect();
    let mut wanted = earlier();
    wanted.seed = 9;
    assert_eq!(started, [wanted]);
    let steps = |lab: &Lab| {
        let field = lab.harness.get_by_role_and_label(Role::TextInput, "Steps");
        field.value().unwrap_or_default()
    };
    assert_eq!(steps(&lab), "40");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
    assert_eq!(steps(&lab), "100");
}

/// The messages of a run that does a step and finishes.
fn finishing() -> Vec<(u64, JobMessage)> {
    let started = Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: "played".to_owned(),
        step: 0,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    };
    let step = Event::Step {
        step: 1,
        loss: 2.0,
        learning_rate: 0.05,
    };
    let finished = Event::Finished { step: 1, loss: 2.0 };
    let events = [started, step, finished].map(|event| (0, JobMessage::Event(event)));
    let mut messages = Vec::from(events);
    messages.push((0, JobMessage::Ended(JobEnd::Finished)));
    messages
}

/// Several runs are missing: they are one group. The next start repeats nothing again, because
/// nobody turned the switch on.
#[test]
fn missing_runs_start_as_one_group_of_their_seeds() {
    let setup = Setup {
        blocks: vec![constant()],
        stand_in: Some(Box::new(wants_runs(vec![8, 9], false))),
        core: Some(Box::new(|core| {
            core.fake_seed_groups(FakeSeedGroups {
                groups: Some(Vec::new()),
            })
            .run_script(finishing())
            .run_script(finishing())
        })),
        ..Setup::default()
    };
    let mut lab = lab("asked-seeds", setup, standard);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num2);
    lab.click(ASK);
    lab.expect("More settings: 2 seeds");
    let made: Vec<(u64, Vec<u64>)> = lab.source.core.fake_seed_groups(|groups| {
        let groups = groups.groups.iter().flatten();
        groups
            .map(|group| {
                let seeds = group.members.iter().map(|(seed, _)| *seed);
                (group.recipe.steps, seeds.collect())
            })
            .collect()
    });
    assert_eq!(made, [(40, vec![8, 9])]);
    let over = "All 2 runs of group-1 are finished.";
    step_until(&mut lab, over, |lab| {
        lab.source.core.pump();
        lab.shows(over)
    });
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows("More settings: "), "the switch is off again");
}

/// The earlier runs did not have what is not saved: a run beside them may not have it either.
#[test]
fn a_missing_run_does_not_learn_what_the_earlier_ones_did_not_have() {
    let asks = wants_runs(vec![9], true);
    let mut lab = design_that("asked-seed-unsaved", asks, vec![constant()]);
    lab.click(ASK);
    lab.expect("the graph in “Design” has changes that the earlier runs did not have");
    assert!(lab.calls().starts.is_empty());
}

/// It is a start like any other: whoever goes on to something else before it finds no run, and
/// their own recipe as it was.
#[test]
fn a_missing_run_lapses_when_the_person_goes_on_before_it() {
    // A project whose blocks are not read yet has none.
    let mut lab = design_that("asked-seed-left", wants_runs(vec![9], false), Vec::new());
    lab.click(ASK);
    lab.expect(WAITS);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num3);
    lab.expect("because you left “Train” before everything was ready");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    assert!(lab.calls().starts.is_empty());
    assert_eq!(started_recipe(&mut lab), recipe(100));
}
