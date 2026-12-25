//! Every control of the area has a name, the expert view shows every field, and a resting
//! window asks for no frames: empty, while a run goes on without news, and after it ended.

mod common;
mod train_support;

use easylabs_api::{BlockKind, BlockSpec, GradientCheck, ParamKind, ParamSpec};
use easylabs_egui_kit::testing::{assert_idle, assert_named};
use easylabs_egui_kit::theme_of;
use easylabs_gui::areas::{RunEntry, RunPhase};
use easylabs_i18n::Language;
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, DeviceChoice, Event, EventLog, LoraSpec,
    LoraTarget, ParamValue, Recipe, SCHEMA_VERSION, StartWeights,
};
use easylabs_theme::Role as ColorRole;
use easylabs_workbench::{
    Acceptance, Area, BlockInfo, Core as _, CoreFailure, DatasetInfo, DockLayout, JobEnd,
    JobMessage, LeftThere, PaneKind, RunPlace, SplitDir, SplitIntegrity,
};
use egui::accesskit::Role;
use egui::{Color32, Key, Modifiers, Rect, Shape, Vec2, vec2};
use egui_kittest::Node;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::path::Path;
use train_support::{Lab, Setup, checkpoint, interrupted, lab, standard, started, step};

#[test]
fn every_control_is_named_in_the_simple_and_the_expert_view() {
    let lab_simple = lab("train-named", Setup::default(), standard);
    assert_named(&lab_simple.harness);
    assert!(
        !lab_simple.shows("Batch size"),
        "the simple view stays short"
    );

    let expert = Setup {
        expert: true,
        ..Setup::default()
    };
    let lab_expert = lab("train-named-expert", expert, standard);
    assert_named(&lab_expert.harness);
    for field in [
        "Batch size",
        "Checkpoint every",
        "Graph file",
        "Dataset file",
        "Optimizer",
    ] {
        lab_expert.expect(field);
    }
}

/// The line of the recipe that folds away what few people change, as it reads.
fn more_line(lab: &Lab) -> Option<String> {
    lab.harness
        .query_all_by_role(Role::DisclosureTriangle)
        .filter_map(|line| line.accesskit_node().label())
        .find(|line| line.starts_with("More settings"))
}

/// Whoever trains for the first time sees what the model learns from and for how long. The rest
/// is one click away.
#[test]
fn the_simple_view_shows_the_data_the_steps_and_one_line_for_the_rest() {
    let rest = [
        "Kind of training: Train normally",
        "Processor (CPU)",
        "Advanced: learning rate, loss and more",
        "steps, a batch of at most",
    ];
    let mut simple = lab("train-more-simple", with_a_text(), standard);
    simple.expect("What the model learns from");
    assert!(in_pane(&simple, "Recipe", Role::TextInput, "Steps").is_some());
    for folded in rest {
        assert!(!simple.shows(folded), "{folded}");
    }
    simple.open_more();
    for unfolded in rest {
        simple.expect(unfolded);
    }

    let experts = Setup {
        expert: true,
        ..with_a_text()
    };
    let experts = lab("train-more-experts", experts, standard);
    for shown in rest {
        experts.expect(shown);
    }
}

/// A recipe that asks for a graphics card nobody has cannot be trained as it is. That is said in
/// sight, with the way out.
#[test]
fn a_missing_graphics_card_is_not_folded_away() {
    let mut lab = lab("train-more-card", with_a_text(), |core, mut recipe| {
        recipe.device = DeviceChoice::Gpu;
        standard(core, recipe)
    });
    lab.expect("No graphics card found");
    lab.click("Use the processor");
    assert!(!lab.shows("No graphics card found"));
    assert_eq!(more_line(&lab).as_deref(), Some("More settings"));
}

/// What is set behind the line to something else than usual is named by it: nobody trains with
/// LoRA or on the graphics card without seeing it.
#[test]
fn the_line_for_the_rest_names_what_is_not_as_usual() {
    let named = |change: fn(&mut Recipe)| {
        let lab = lab("train-more-named", with_a_text(), |core, mut recipe| {
            change(&mut recipe);
            standard(core, recipe)
        });
        more_line(&lab).unwrap_or_default()
    };
    let from_a_run = |recipe: &mut Recipe| {
        recipe.start = Some(StartWeights::Run {
            run: "old".to_owned(),
            step: None,
        });
    };
    assert_eq!(named(|_| {}), "More settings");
    assert_eq!(
        named(|recipe| recipe.device = DeviceChoice::Gpu),
        "More settings: graphics card"
    );
    assert_eq!(named(from_a_run), "More settings: from a run");
    // A run with an addition always builds on another one: that goes without saying.
    let with_an_addition = |recipe: &mut Recipe| {
        recipe.start = Some(StartWeights::Run {
            run: "old".to_owned(),
            step: None,
        });
        recipe.adapter = Some(an_addition());
        recipe.device = DeviceChoice::Gpu;
    };
    assert_eq!(
        named(with_an_addition),
        "More settings: with LoRA, graphics card"
    );
}

#[test]
fn a_resting_window_asks_for_no_frames() {
    let mut lab = lab("train-idle", Setup::default(), standard);
    assert_idle(&mut lab.harness);

    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    assert_idle(&mut lab.harness);

    lab.send(0, vec![JobMessage::Ended(JobEnd::Finished)]);
    common::wait_until_idle(&mut lab.harness);
    assert_idle(&mut lab.harness);
}

#[test]
fn a_refused_learning_rate_stays_in_its_field_and_blocks_the_start() {
    let mut lab = lab("train-lr", Setup::default(), standard);
    let folded = "Advanced: learning rate, loss and more";
    lab.open_more();
    lab.unfold(folded);
    lab.expect("Learning rate");
    let field = lab
        .harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "Learning rate");
    field.focus();
    field.type_text("x");
    lab.harness.run();
    lab.expect("is not a learning rate");
    lab.expect("Some fields need a fix");
    // What keeps the start back cannot be folded away.
    lab.unfold(folded);
    lab.expect("is not a learning rate");
}

/// The rate comes from the file of the recipe, and nobody opened the fold with its field.
#[test]
fn a_rate_no_run_can_learn_with_opens_the_fold_it_stands_in() {
    let lab = lab("train-lr-file", Setup::default(), |core, mut recipe| {
        let rate = ParamValue::Float(-1.0);
        recipe.schedule.params.insert("lr".to_owned(), rate);
        standard(core, recipe)
    });
    lab.expect("is not a learning rate");
    let start = lab
        .harness
        .get_by_role_and_label(Role::Button, "Start training");
    assert!(start.accesskit_node().is_disabled());
}

/// Whether `shape` fills all of `place` with `color`.
fn fills(shape: &Shape, place: Rect, color: Color32) -> bool {
    match shape {
        Shape::Rect(shape) => {
            shape.fill == color && shape.rect.expand(1.0).contains_rect(place.shrink(1.0))
        }
        Shape::Vec(shapes) => shapes.iter().any(|shape| fills(shape, place, color)),
        _ => false,
    }
}

/// After a run that reached its end the next step is to try the model. The button for it stands
/// out then, like the one that starts a training, and not while the run goes on.
#[test]
fn trying_the_model_stands_out_once_its_run_has_finished() {
    let mut lab = lab("train-next-step", Setup::default(), standard);
    let stands_out = |lab: &Lab| {
        // The header has a button of the same name; the one of the pane is below it.
        let buttons = lab
            .harness
            .get_all_by_role_and_label(Role::Button, "Try it");
        let place = buttons
            .map(|button| button.rect())
            .max_by(|one, other| one.top().total_cmp(&other.top()))
            .expect("the pane has the button");
        let accent = theme_of(&lab.harness.ctx).color(ColorRole::Accent);
        let shapes = &lab.harness.output().shapes;
        shapes
            .iter()
            .any(|drawn| fills(&drawn.shape, place, accent))
    };
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    let in_its_pane = |lab: &Lab| in_pane(lab, RUN, Role::Button, "Try it").is_some();
    assert!(!in_its_pane(&lab), "there is nothing to try yet");
    lab.send(0, vec![checkpoint(1)]);
    assert!(in_its_pane(&lab));
    assert!(!stands_out(&lab));
    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Finished { step: 1, loss: 2.0 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Finished after 1 step");
    assert!(stands_out(&lab));
}

/// Whether the button at `place` stands out.
fn stands_out(lab: &Lab, place: Rect) -> bool {
    let accent = theme_of(&lab.harness.ctx).color(ColorRole::Accent);
    let shapes = &lab.harness.output().shapes;
    shapes
        .iter()
        .any(|drawn| fills(&drawn.shape, place, accent))
}

/// The names of the buttons that stand out.
fn that_stand_out(lab: &Lab) -> Vec<String> {
    lab.harness
        .query_all_by_role(Role::Button)
        .filter(|button| stands_out(lab, button.rect()))
        .filter_map(|button| button.accesskit_node().label())
        .collect()
}

/// A project with a text to learn from. Without one, adding it comes before everything else.
fn with_a_text() -> Setup {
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
    Setup {
        core: Some(Box::new(move |builder| builder.dataset(text))),
        ..Setup::default()
    }
}

/// The area Train with a project that has a text to learn from and the run `entry`, which comes
/// on screen by itself. The window is high enough for the whole pane of the run.
fn with_the_run(test: &str, entry: RunEntry, log: EventLog) -> Lab {
    with_the_run_in(with_a_text(), test, entry, log)
}

/// [`with_the_run`] with another project.
fn with_the_run_in(setup: Setup, test: &str, entry: RunEntry, log: EventLog) -> Lab {
    let mut lab = lab(test, setup, |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(100))
    });
    lab.harness.set_size(vec2(1280.0, 1200.0));
    common::wait_until_idle(&mut lab.harness);
    lab
}

/// Replaces the number of steps of the recipe with the keyboard alone: a button under the pointer
/// has another colour.
fn type_steps(lab: &mut Lab, steps: &str) {
    let name = "Steps";
    lab.harness
        .get_by_role_and_label(Role::TextInput, name)
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, name)
        .focus();
    lab.harness.run();
    lab.harness.key_press_modifiers(common::CTRL, Key::A);
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, name)
        .type_text(steps);
    lab.harness.run();
    common::press(&mut lab.harness, Modifiers::NONE, Key::Tab);
}

/// The end of a run that stopped with an error at `step`.
fn broken(step: u64) -> Event {
    Event::Failed {
        step,
        code: "EL-ENGINE-999".to_owned(),
        message: "out of memory".to_owned(),
    }
}

/// One button of the area stands out, and it is what comes next: with the run on screen, or once
/// the recipe is changed, a run of that. For a run that broke, its card says what may help.
#[test]
fn one_button_stands_out_for_what_comes_next() {
    let finished = Event::Finished {
        step: 20,
        loss: 1.0,
    };
    for (phase, last, comes_next) in [
        (RunPhase::Interrupted, None, "Continue"),
        (RunPhase::Finished, Some(finished), "Try it"),
        (
            RunPhase::Failed,
            Some(broken(20)),
            "Continue from the checkpoint",
        ),
    ] {
        let (mut entry, mut log) = interrupted("run-1", 20);
        entry.phase = phase;
        entry.resumable = phase.can_resume();
        log.events.extend(last);
        let mut lab = with_the_run("train-one-next-step", entry, log);
        assert_eq!(that_stand_out(&lab), [comes_next], "{phase:?}");
        type_steps(&mut lab, "200");
        assert_eq!(that_stand_out(&lab), ["Start training"], "{phase:?}");
    }
}

/// The start button, and the panes it stands in.
const START: &str = "Start training";
const RECIPE: &str = "Recipe";
const RUN: &str = "Loss curve";

/// Takes the pointer out of the window: a button under it has another colour.
fn without_the_pointer(lab: &mut Lab) {
    lab.harness.remove_cursor();
    lab.harness.run();
}

/// Whether the start in the pane `title` stands out.
fn start_stands_out_in(lab: &Lab, title: &str) -> bool {
    in_pane(lab, title, Role::Button, START).is_some_and(|start| stands_out(lab, start.rect()))
}

/// Whether the field `label` of the recipe has the keyboard.
fn is_typed_into(lab: &Lab, label: &str) -> bool {
    lab.harness
        .query_by_role_and_label(Role::TextInput, label)
        .is_some_and(|field| field.is_focused())
}

/// As long as the project has no run, the start stands where the run will be, and nowhere else.
/// After that it stands in the recipe. What a changed recipe needs stands there all the time.
#[test]
fn without_a_run_the_start_stands_where_the_run_will_be() {
    let save = "Save recipe";
    let mut lab = lab("train-offer-start", with_a_text(), standard);
    lab.expect("No run yet");
    assert!(start_stands_out_in(&lab, RUN));
    assert_eq!(that_stand_out(&lab), [START]);
    assert!(in_pane(&lab, RECIPE, Role::Button, START).is_none());
    assert!(in_pane(&lab, RECIPE, Role::Button, save).is_none());
    assert_named(&lab.harness);
    // It is the only one, so it names the key that does the same.
    let start = in_pane(&lab, RUN, Role::Button, START).expect("the start is there");
    let told = start.accesskit_node().description().unwrap_or_default();
    assert!(told.starts_with("Shortcut: "), "{told}");
    type_steps(&mut lab, "200");
    without_the_pointer(&mut lab);
    assert!(in_pane(&lab, RECIPE, Role::Button, save).is_some());
    assert!(in_pane(&lab, RECIPE, Role::Button, START).is_none());
    let start = in_pane(&lab, RUN, Role::Button, START).expect("the start is there");
    start.click();
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.calls().starts.len(), 1);
    lab.send(
        0,
        vec![
            started("run-1", 0),
            step(1, 2.0),
            checkpoint(1),
            JobMessage::Event(Event::Finished { step: 1, loss: 2.0 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    assert!(in_pane(&lab, RUN, Role::Button, START).is_none());
    assert!(in_pane(&lab, RECIPE, Role::Button, START).is_some());
}

/// Where the first start stands hangs on whether the project has a run. Until the list of the runs
/// is read nobody knows, and for a moment it stands nowhere: in the recipe it would come and go
/// again at once. A list that takes long keeps nobody from starting.
#[test]
fn the_first_start_does_not_come_and_go_in_the_recipe_while_the_runs_are_read() {
    let mut lab = lab("train-offer-reading", with_a_text(), standard);
    let starts_in_recipe = |lab: &Lab| in_pane(lab, RECIPE, Role::Button, START).is_some();
    let recipe_is_read = |lab: &Lab| in_pane(lab, RECIPE, Role::TextInput, "Steps").is_some();
    lab.source.hold_runs();
    // A project that is opened once more is read anew.
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    let since = std::time::Instant::now();
    while !(lab.shows("Reading the runs…") && recipe_is_read(&lab)) {
        assert!(since.elapsed() < common::PATIENCE, "the recipe is not read");
        lab.harness.step();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    lab.harness.run_steps(3);
    assert!(!starts_in_recipe(&lab), "nobody knows its place yet");
    lab.clock.advance(1_000);
    lab.harness.run_steps(3);
    assert!(starts_in_recipe(&lab), "it does not wait for a long list");

    lab.source.let_runs_go();
    common::wait_until_idle(&mut lab.harness);
    assert!(!starts_in_recipe(&lab));
    assert!(start_stands_out_in(&lab, RUN));
}

/// Where the panes are tabs only one of the two buttons is in sight: it stands out.
#[test]
fn in_a_small_window_the_first_start_stands_out_in_the_pane_in_front() {
    let mut lab = lab("train-offer-tabs", with_a_text(), standard);
    lab.harness.set_size(vec2(480.0, 720.0));
    common::wait_until_idle(&mut lab.harness);
    assert!(start_stands_out_in(&lab, RECIPE));
    lab.click(RUN);
    assert!(start_stands_out_in(&lab, RUN));
    lab.click(RECIPE);
    assert!(start_stands_out_in(&lab, RECIPE));
}

/// In an arrangement of one's own the pane of the run may be too low for its button. The start
/// then stands in the recipe as well: there is always one to see.
#[test]
fn a_first_start_out_of_view_stands_in_the_recipe_too() {
    let low = DockLayout::Split {
        dir: SplitDir::Vertical,
        children: vec![
            (DockLayout::Pane(PaneKind::LossChart), 1.0),
            (DockLayout::Pane(PaneKind::JobList), 9.0),
        ],
    };
    let layout = DockLayout::Split {
        dir: SplitDir::Horizontal,
        children: vec![(DockLayout::Pane(PaneKind::RecipeForm), 1.0), (low, 1.0)],
    };
    let setup = Setup {
        expert: true,
        look: Some(Box::new(move |settings| {
            settings.layouts.set_expert(Area::Train, layout).unwrap();
        })),
        ..with_a_text()
    };
    let lab = lab("train-offer-low", setup, standard);
    lab.expect("No run yet");
    assert!(start_stands_out_in(&lab, RECIPE));
}

/// What keeps the first start off is said once, where the run will be, and the button there leads
/// to the field.
#[test]
fn what_keeps_the_first_start_off_is_said_there_with_the_way_to_it() {
    let show = "Show in the recipe";
    let once = |lab: &Lab| {
        let reason = "Some fields need a fix before the run can start.";
        lab.harness.query_all_by_label_contains(reason).count() == 1
    };
    let mut steps = lab("train-offer-steps", with_a_text(), standard);
    type_steps(&mut steps, "none");
    assert!(once(&steps));
    assert_eq!(that_stand_out(&steps), [show]);
    assert!(!is_typed_into(&steps, "Steps"));
    steps.click(show);
    assert!(is_typed_into(&steps, "Steps"));
    // Set right, the start is back.
    type_steps(&mut steps, "200");
    without_the_pointer(&mut steps);
    assert!(start_stands_out_in(&steps, RUN));

    // It stands in a fold, which the way there opens.
    let mut rate = lab("train-offer-rate", with_a_text(), |core, mut recipe| {
        let rate = ParamValue::Float(-1.0);
        recipe.schedule.params.insert("lr".to_owned(), rate);
        standard(core, recipe)
    });
    assert!(once(&rate));
    rate.click(show);
    assert!(is_typed_into(&rate, "Learning rate"));
}

/// A small addition beside each matrix of a model.
fn an_addition() -> LoraSpec {
    LoraSpec {
        rank: 8,
        alpha: 16.0,
        targets: vec![LoraTarget {
            tensor: "*/weight".to_owned(),
            block: None,
        }],
    }
}

/// Without a run there is none the other kinds of training could go on from. The way out is one
/// click away.
#[test]
fn a_first_run_that_would_need_another_one_is_offered_as_a_normal_one() {
    let mut lab = lab("train-offer-plain", with_a_text(), |core, mut recipe| {
        recipe.adapter = Some(an_addition());
        standard(core, recipe)
    });
    lab.expect("Train one normally first.");
    let plainly = "Train normally";
    assert_eq!(that_stand_out(&lab), [plainly]);
    lab.click(plainly);
    without_the_pointer(&mut lab);
    assert_eq!(that_stand_out(&lab), [START]);
    lab.click(START);
    let calls = lab.calls();
    assert!(calls.starts[0].0.adapter.is_none());
}

/// Without a text to learn from, adding one comes before the next run of the recipe. Beside a run
/// on screen that can go on or be tried out, that comes first, and nothing else stands out.
#[test]
fn adding_a_text_stands_out_only_where_nothing_can_be_done_with_a_run() {
    let add = "Add a text file…";
    let without_a_run = lab("train-next-no-text", Setup::default(), standard);
    assert_eq!(that_stand_out(&without_a_run), [add]);
    let finished = Event::Finished {
        step: 20,
        loss: 1.0,
    };
    for (phase, last, comes_next) in [
        (RunPhase::Interrupted, None, "Continue"),
        (RunPhase::Finished, Some(finished), "Try it"),
    ] {
        let (mut entry, mut log) = interrupted("run-1", 20);
        entry.phase = phase;
        entry.resumable = phase.can_resume();
        log.events.extend(last);
        let mut lab = with_the_run_in(Setup::default(), "train-next-text-or-run", entry, log);
        assert_eq!(that_stand_out(&lab), [comes_next], "{phase:?}");
        // Once the recipe is changed, a run of it is next, and that needs a text.
        type_steps(&mut lab, "200");
        assert_eq!(that_stand_out(&lab), [add], "{phase:?}");
    }
}

/// A run that was to go on and could not has two cards: why it did not go on, and how it broke
/// before. The first one is only there to be dismissed, the way on is in the second.
#[test]
fn a_card_that_can_only_be_dismissed_does_not_stand_out() {
    let (mut entry, mut log) = interrupted("run-1", 20);
    entry.phase = RunPhase::Failed;
    log.events.push(broken(20));
    let mut lab = with_the_run("train-next-dismiss", entry, log);
    let failure = CoreFailure::other("EL-CORE-003", "the worker did not start");
    *lab.source.start_failure.lock().unwrap() = Some(failure);
    let way_on = "Continue from the checkpoint";
    lab.click(way_on);
    without_the_pointer(&mut lab);
    lab.expect("Dismiss");
    assert_eq!(that_stand_out(&lab), [way_on]);
}

/// A run whose loss broke before it stopped with an error has two cards, and one way out helps
/// with both. It is offered once, on the card about the end.
#[test]
fn a_way_out_that_helps_with_two_cards_is_offered_once() {
    let (mut entry, mut log) = interrupted("run-1", 20);
    entry.phase = RunPhase::Failed;
    log.events.push(Event::Step {
        step: 21,
        loss: f64::NAN,
        learning_rate: 0.01,
    });
    log.events.push(broken(21));
    let lab = with_the_run("train-next-two-cards", entry, log);
    lab.expect("The run stopped with an error at step 21");
    lab.expect("The loss is not a number");
    let way_out = "Restart with a lower learning rate";
    let buttons = lab
        .harness
        .query_all_by_role_and_label(Role::Button, way_out);
    assert_eq!(buttons.count(), 1);
    assert_eq!(that_stand_out(&lab), [way_out]);
}

/// Why the recipe was not saved stands above it. To save it again comes before a run of it.
#[test]
fn a_recipe_that_was_not_saved_is_saved_again_first() {
    // The title of the card. A screen reader keeps what the window said last, with a full stop.
    let says_why = |lab: &Lab| {
        let title = "The recipe was not saved";
        lab.harness.query_all_by_label(title).next().is_some()
    };
    let mut lab = lab("train-next-not-saved", with_a_text(), standard);
    let failure = CoreFailure::other("EL-IR-223", "the disk is full");
    *lab.source.save_failure.lock().unwrap() = Some(failure);
    type_steps(&mut lab, "200");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::S);
    // What is out of view is not painted, whatever it looks like.
    lab.harness
        .get_by_role_and_label(Role::Button, "Save again")
        .scroll_to_me();
    common::wait_until_idle(&mut lab.harness);
    assert!(says_why(&lab));
    assert_eq!(that_stand_out(&lab), ["Save again"]);
    lab.expect("The recipe is not saved. The message at the top of it says why.");

    // Taking the change back settles it too: the file holds what is on screen.
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Z);
    common::wait_until_idle(&mut lab.harness);
    assert!(!says_why(&lab));
    assert_eq!(that_stand_out(&lab), [START]);
}

/// A run on another machine goes on there, or files of it wait there. To connect to it comes
/// before another run.
#[test]
fn a_run_on_another_machine_is_connected_to_first() {
    for left in [LeftThere::Run, LeftThere::Files] {
        let (mut entry, log) = interrupted("run-1", 20);
        entry.resumable = false;
        entry.place = Some(RunPlace {
            machine: Some("Attic".to_owned()),
            left,
        });
        let lab = with_the_run("train-next-elsewhere", entry, log);
        assert_eq!(that_stand_out(&lab), ["Connect to the run"], "{left:?}");
    }
}

/// Without a text, adding one comes first. Not while a run computes: it has all it needs.
#[test]
fn adding_a_text_does_not_stand_out_while_a_run_computes() {
    let mut lab = lab("train-next-computing", Setup::default(), standard);
    let add = lab.harness.state().texts().text("train_data.add");
    assert_eq!(that_stand_out(&lab), [add.as_str()]);
    lab.click(START);
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    common::wait_until_idle(&mut lab.harness);
    without_the_pointer(&mut lab);
    lab.expect("There is nothing to learn from yet.");
    assert!(!that_stand_out(&lab).contains(&add));
}

/// Going on with a run whose loss is no number any more does not help: it keeps its settings.
#[test]
fn a_run_with_a_broken_loss_is_not_to_be_continued_first() {
    let (entry, mut log) = interrupted("run-1", 20);
    log.events.push(Event::Step {
        step: 21,
        loss: f64::NAN,
        learning_rate: 0.01,
    });
    let lab = with_the_run("train-next-broken-loss", entry, log);
    assert_eq!(that_stand_out(&lab), ["Restart with a lower learning rate"]);
}

/// The area Train with a run that did its two steps, the loss falling from 2.0 to 0.5, and the
/// place of its curve before and after it ended. With `recorded` the core knows what the run was
/// made with: it began anew. `expert` is the view it is looked at in.
fn finished_run(test: &str, recorded: bool, expert: bool) -> (Lab, [Rect; 2]) {
    const FOLDER: &str = "Q:/nowhere/demo";
    let setup = Setup {
        folder: Some(FOLDER.into()),
        expert,
        ..Setup::default()
    };
    let mut lab = lab(test, setup, move |core, recipe| {
        if recorded {
            let project = core.open_project(Path::new(FOLDER)).unwrap();
            let run = core.start_run(&project, &recipe, false).unwrap().run;
            assert_eq!(run.as_str(), "run-1");
            core.pump();
        }
        standard(core, recipe)
    });
    let curve = |lab: &Lab| {
        let curve = lab.harness.get_by_role_and_label(Role::Image, "Loss curve");
        curve.rect()
    };
    lab.click("Start training");
    lab.send(
        0,
        vec![
            started("run-1", 0),
            step(1, 2.0),
            step(2, 0.5),
            checkpoint(2),
        ],
    );
    lab.expect("Step 2 of 100 · ");
    let before = curve(&lab);
    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Finished { step: 2, loss: 0.5 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    let after = curve(&lab);
    (lab, [before, after])
}

/// What came of a run stands above its curve in one sentence, with what may help next. It takes
/// the place of the progress, so the curve stays where it is.
#[test]
fn a_finished_run_says_what_came_of_it_and_its_curve_stays() {
    let (lab, [before, after]) = finished_run("train-result", true, false);
    lab.expect("The loss fell from 2.000 to 0.5000: your model has learned.");
    lab.expect("It was still falling at the end: more steps may make your model better.");
    assert!(!lab.shows("Step 2 of 100"), "the full bar says nothing new");
    let moved = (after.top() - before.top()).abs() + (after.bottom() - before.bottom()).abs();
    assert!(moved < 1.0, "the curve moved from {before:?} to {after:?}");
}

/// Beginners read what the loss means. Experts read what was measured and on what, and what the
/// run was computed with; for everybody else that stands in the recipe.
#[test]
fn experts_read_what_was_measured_and_with_what() {
    let facts = ["Device: cpu", "Learning rate at the last step: ", "Seed: 1"];
    let (experts, _) = finished_run("train-result-expert", true, true);
    let measured = "Training loss fell from 2.000 to 0.5000. That is not a check on unseen data.";
    experts.expect(measured);
    assert!(!experts.shows("your model has learned"));
    let (simple, _) = finished_run("train-result-simple", true, false);
    simple.expect("your model has learned");
    for fact in facts {
        experts.expect(fact);
        assert!(!simple.shows(fact), "{fact}");
    }
}

/// As long as nobody knows what a run was built on, it is not judged by its loss.
#[test]
fn a_run_of_which_nothing_is_recorded_only_says_how_its_loss_changed() {
    let (lab, _) = finished_run("train-result-unknown", false, false);
    lab.expect("The loss went from 2.000 to 0.5000.");
    assert!(!lab.shows("your model has learned"));
}

/// In a small window the panes are tabs. Whoever starts a run wants to see it, so its pane comes
/// to the front, one time: where the person goes after that, the window stays.
#[test]
fn in_a_small_window_the_run_comes_to_the_front_when_it_starts_and_not_again() {
    let mut lab = lab("train-tabs", Setup::default(), standard);
    lab.harness.set_size(vec2(480.0, 720.0));
    common::wait_until_idle(&mut lab.harness);
    let sees_the_curve = |lab: &Lab| {
        let curve = lab
            .harness
            .query_by_role_and_label(Role::Image, "Loss curve");
        curve.is_some()
    };
    assert!(!sees_the_curve(&lab), "the recipe is in front");
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0), step(2, 1.5)]);
    common::wait_until_idle(&mut lab.harness);
    assert!(sees_the_curve(&lab));

    lab.click("Recipe");
    assert!(!sees_the_curve(&lab));
    lab.send(0, vec![step(3, 1.0)]);
    common::wait_until_idle(&mut lab.harness);
    assert!(!sees_the_curve(&lab), "a step takes nobody away");
}

/// A start that fails says so in the pane of the run, which a small window has to bring forward
/// as well: else nothing would answer the click.
#[test]
fn in_a_small_window_a_start_that_fails_is_seen() {
    let mut lab = lab("train-tabs-failed", Setup::default(), standard);
    lab.harness.set_size(vec2(480.0, 720.0));
    common::wait_until_idle(&mut lab.harness);
    let failure = CoreFailure::other("EL-CORE-003", "the worker did not start");
    *lab.source.start_failure.lock().unwrap() = Some(failure);
    lab.click("Start training");
    lab.expect("The run could not start");
}

/// The sizes of the window and of its text the panes are looked at in.
const SIZES: [(Vec2, u16); 4] = [
    (vec2(800.0, 600.0), 100),
    (vec2(800.0, 600.0), 200),
    (vec2(640.0, 480.0), 100),
    (vec2(640.0, 480.0), 200),
];

/// The titles of the panes of the area, the one of the recipe first.
const PANES: [&str; 3] = ["pane.recipe_form", "pane.loss_chart", "pane.job_list"];

/// What a person reads or acts on in a pane.
const SHOWN: [Role; 8] = [
    Role::Label,
    Role::Button,
    Role::CheckBox,
    Role::RadioButton,
    Role::ComboBox,
    Role::TextInput,
    Role::DisclosureTriangle,
    Role::Link,
];

/// The settings of the blocks of [`with_settings`] whose names are looked at.
const SETTINGS: [&str; 2] = ["momentum", "warmup"];

fn block(id: &str, title: &str, kind: BlockKind, params: Vec<ParamSpec>) -> BlockInfo {
    BlockInfo {
        spec: BlockSpec {
            params,
            ..BlockSpec::native(id, kind, title, "What it does.")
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

/// The blocks of the recipe with settings of their own, so that the choices and the rows of
/// the recipe are all there.
fn with_settings() -> Vec<BlockInfo> {
    let momentum = ParamSpec::optional(
        "momentum",
        ParamKind::Float,
        ParamValue::Float(0.0),
        "About momentum.",
    );
    let warmup = ParamSpec::optional(
        "warmup",
        ParamKind::Int,
        ParamValue::Int(0),
        "How long the rate rises.",
    );
    let rate = ParamSpec::required("lr", ParamKind::Float, "The learning rate.");
    vec![
        block(
            "std.cross_entropy",
            "Cross entropy",
            BlockKind::Loss,
            Vec::new(),
        ),
        block("std.sgd", "SGD", BlockKind::Optimizer, vec![momentum]),
        block(
            "std.constant",
            "Constant rate",
            BlockKind::Schedule,
            vec![rate, warmup],
        ),
    ]
}

/// The area Train for experts, in `language` with text at `percent` of its size, after a run
/// that did its two steps and ended.
fn finished_for_experts(language: Language, percent: u16) -> Lab {
    let setup = Setup {
        expert: true,
        language,
        blocks: with_settings(),
        look: Some(Box::new(move |settings| {
            settings.appearance.text_size_percent = percent;
        })),
        ..Setup::default()
    };
    let mut lab = lab("train-sizes", setup, standard);
    let start = lab.harness.state().texts().text("train.recipe.start");
    lab.click(&start);
    let steps = vec![
        started("run-1", 0),
        step(1, 2.0),
        step(2, 0.5),
        checkpoint(2),
    ];
    lab.send(0, steps);
    let ended = vec![
        JobMessage::Event(Event::Finished { step: 2, loss: 0.5 }),
        JobMessage::Ended(JobEnd::Finished),
    ];
    lab.send(0, ended);
    common::wait_until_idle(&mut lab.harness);
    lab
}

fn region<'a>(lab: &'a Lab, name: &'a str) -> Option<Node<'a>> {
    lab.harness.query_by_role_and_label(Role::Region, name)
}

/// What a node is called. AccessKit keeps the text of a label as its value.
fn name_of(node: &Node<'_>) -> String {
    let node = node.accesskit_node();
    let name = if node.role() == Role::Label {
        node.value()
    } else {
        node.label()
    };
    name.unwrap_or_default()
}

/// The node of `role` named `label` in the pane `title`.
fn in_pane<'a>(lab: &'a Lab, title: &'a str, role: Role, label: &'a str) -> Option<Node<'a>> {
    region(lab, title)?
        .children_recursive()
        .find(|node| node.accesskit_node().role() == role && name_of(node) == label)
}

/// What sticks out of the pane `title` at a side, into its padding or beyond. A pane ends
/// where the one to its right begins, else at the edge of the window.
fn outside(lab: &Lab, title: &str, titles: &[String], case: &str) -> Vec<String> {
    let Some(pane) = region(lab, title) else {
        return vec![format!("{case}: no pane “{title}”")];
    };
    let window = lab.harness.ctx.content_rect();
    let room = theme_of(&lab.harness.ctx).metrics().pane_padding / 2.0;
    let left = pane.rect().left();
    let right = titles
        .iter()
        .filter_map(|other| region(lab, other).map(|other| other.rect().left()))
        .filter(|other| *other > left + 1.0)
        .fold(window.right(), f32::min);
    let (left, right) = (left + room, right - room);
    pane.children_recursive()
        .filter(|node| SHOWN.contains(&node.accesskit_node().role()))
        .filter(|node| node.accesskit_node().bounding_box().is_some())
        .filter(|node| node.rect().left() < left - 0.5 || node.rect().right() > right + 0.5)
        .map(|node| {
            let role = node.accesskit_node().role();
            let label = name_of(&node);
            let rect = node.rect();
            format!("{case}: {title}: {role:?} “{label}” at {rect:?} leaves {left} to {right}")
        })
        .collect()
}

/// What in the pane `title` cannot be scrolled into view.
fn unreached(lab: &mut Lab, title: &str, case: &str) -> Vec<String> {
    let Some(pane) = region(lab, title) else {
        return Vec::new();
    };
    let controls: Vec<(Role, String)> = pane
        .children_recursive()
        .map(|node| {
            let label = name_of(&node);
            (node.accesskit_node().role(), label)
        })
        .filter(|(role, _)| *role != Role::Label && SHOWN.contains(role))
        .collect();
    let mut found = Vec::new();
    for (role, label) in controls {
        let Some(node) = in_pane(lab, title, role, &label) else {
            continue;
        };
        node.scroll_to_me();
        lab.harness.run();
        let (Some(pane), Some(node)) = (region(lab, title), in_pane(lab, title, role, &label))
        else {
            continue;
        };
        let (pane, rect) = (pane.rect(), node.rect());
        if rect.top() < pane.top() - 0.5 || rect.bottom() > pane.bottom() + 0.5 {
            found.push(format!(
                "{case}: {title}: {role:?} “{label}” at {rect:?} stays out of view in {pane:?}"
            ));
        }
    }
    found
}

/// After a run has ended, everything of the three panes stays within its pane at each size of
/// the window and of its text: nothing is cut off at a side, every control can be scrolled
/// into view, and the names of the settings stay readable.
#[test]
fn after_a_finished_run_everything_of_the_area_stays_within_its_panes() {
    let mut found = Vec::new();
    for language in [Language::En, Language::De] {
        for (size, percent) in SIZES {
            let mut lab = finished_for_experts(language, percent);
            lab.harness.set_size(size);
            common::wait_until_idle(&mut lab.harness);
            let case = format!("{language:?} {size:?} at {percent} %");
            let titles: Vec<String> = PANES
                .iter()
                .map(|key| lab.harness.state().texts().text(key))
                .collect();
            // In a narrow window the panes are tabs: each is brought to the front.
            let tabs = lab
                .harness
                .query_by_role_and_label(Role::Button, &titles[0])
                .is_some();
            for (index, title) in titles.iter().enumerate() {
                if tabs {
                    lab.click(title);
                }
                found.extend(outside(&lab, title, &titles, &case));
                if index == 0 {
                    for name in SETTINGS {
                        let Some(label) = in_pane(&lab, title, Role::Label, name) else {
                            found.push(format!("{case}: the name “{name}” is not there"));
                            continue;
                        };
                        // Narrower than two of its lines, a name no longer tells its setting.
                        let rect = label.rect();
                        if rect.width() < 2.0 * rect.height() {
                            let width = rect.width();
                            found.push(format!("{case}: the name “{name}” gets {width} points"));
                        }
                    }
                }
                found.extend(unreached(&mut lab, title, &case));
            }
        }
    }
    assert!(
        found.is_empty(),
        "{} problems:\n{}",
        found.len(),
        found.join("\n")
    );
}
