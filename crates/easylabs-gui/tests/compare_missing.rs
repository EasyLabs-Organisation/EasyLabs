//! What a verdict still lacks, and the button that gets it: runs of the variant that are in the
//! project already are chosen, the others start in the area Train with the recipe of their
//! variant and are chosen once they are there, and nothing starts that would not repeat the
//! earlier runs.

mod common;
mod compare_support;

use common::press;
use compare_support::{MadeRun, RunsCore, Setup, choose, graph, open, recipe, run, shows, variant};
use easylabs_gui::{App, AreaContext, AreaView};
use easylabs_ir::Recipe;
use easylabs_workbench::{Area, ChangedInput, PaneKind, RunState};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::{Arc, Mutex};

/// The button that gets what is missing.
const START: &str = "Start the missing runs";

/// Recipes to start, each with the seeds of its runs.
type Starts = Vec<(Recipe, Vec<u64>)>;

/// An area Train that only keeps what it is asked to start.
#[derive(Clone, Default)]
struct Asked(Arc<Mutex<Starts>>);

impl Asked {
    /// What it was asked to start since the last look.
    fn take(&self) -> Starts {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl AreaView for Asked {
    fn area(&self) -> Area {
        Area::Train
    }

    fn pane_ui(&mut self, _ui: &mut Ui, _pane: PaneKind, _ctx: &mut AreaContext<'_>) {}

    fn train_recipe(&mut self, recipe: Recipe, seeds: Vec<u64>, _ctx: &mut AreaContext<'_>) {
        self.0.lock().unwrap().push((recipe, seeds));
    }
}

/// A window on a project with `runs`, with `chosen` ticked.
fn window(
    test: &str,
    runs: Vec<MadeRun>,
    chosen: &[&str],
) -> (Harness<'static, App>, Arc<RunsCore>, Asked) {
    let asked = Asked::default();
    let mut setup = Setup::new(runs);
    setup.train = Some(Box::new(asked.clone()));
    // Runs that come later were computed from the graph of the project.
    setup.core = Box::new(|core| core.set_project_graph(graph()));
    let (mut harness, core) = open(test, setup);
    for name in chosen {
        choose(&mut harness, name);
    }
    (harness, core, asked)
}

/// Whether the result offers to start the runs that are missing.
fn offers(harness: &Harness<'_, App>) -> bool {
    harness
        .query_by_role_and_label(Role::Button, START)
        .is_some()
}

/// Whether the button that starts them is there and cannot be pressed.
fn waits(harness: &Harness<'_, App>) -> bool {
    let button = harness.query_by_role_and_label(Role::Button, START);
    button.is_some_and(|button| button.accesskit_node().is_disabled())
}

#[track_caller]
fn start_missing(harness: &mut Harness<'_, App>) {
    harness
        .get_by_role_and_label(Role::Button, START)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, START).click();
    compare_support::wait(harness);
}

fn in_front(harness: &Harness<'_, App>) -> Area {
    harness.state().state().area
}

/// The variant with too few runs gets the seeds of the other one, with its own recipe, and
/// checking on unseen data stays possible.
#[test]
fn the_missing_runs_start_with_the_recipe_of_their_variant() {
    let mut runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
    let fast = variant("b", 0.003, &[2.0]);
    let expected = fast[0].detail.recipe.clone();
    runs.extend(fast);
    let (mut harness, _core, asked) = window("missing-start", runs, &["a-1", "a-2", "a-3", "b-1"]);
    assert!(shows(
        &harness,
        "With 3 runs per variant you will know more."
    ));
    assert!(shows(
        &harness,
        "This trains “Learning rate 0.003” 2 more times, with the seeds 2, 3."
    ));
    assert!(!shows(&harness, "After that it is the turn of"));
    harness.get_by_role_and_label(Role::Button, "Check on unseen data");
    start_missing(&mut harness);
    assert_eq!(asked.take(), [(expected, vec![2, 3])]);
    assert_eq!(in_front(&harness), Area::Train);
}

/// Several variants with too few runs take their turns, and that is said.
#[test]
fn several_variants_with_too_few_runs_take_turns() {
    let mut runs = variant("a", 0.001, &[1.0]);
    runs.extend(variant("b", 0.003, &[2.0]));
    runs.extend(variant("c", 0.01, &[3.0]));
    let (mut harness, _core, asked) = window("missing-turns", runs, &["a-1", "b-1"]);
    assert!(shows(
        &harness,
        "This trains “Learning rate 0.001” 2 more times, with the seeds 2, 3. After that it is the \
         turn of “Learning rate 0.003”."
    ));
    choose(&mut harness, "c-1");
    assert!(shows(
        &harness,
        "After that it is the turn of the other variants."
    ));
    start_missing(&mut harness);
    let asked = asked.take();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, [2, 3]);
}

/// A run of the variant that is only not ticked is not computed once more. One with the same
/// seed and another setting is none of them.
#[test]
fn runs_that_are_there_already_are_chosen_instead() {
    let mut runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
    runs.push(run("other", recipe(2, 0.01), &[4.0, 3.0, 2.5, 3.5]));
    runs.extend(variant("b", 0.003, &[2.0, 2.2, 1.95]));
    let (mut harness, _core, asked) = window("missing-there", runs, &["a-1", "a-2", "a-3", "b-1"]);
    start_missing(&mut harness);
    assert!(asked.take().is_empty());
    assert_eq!(in_front(&harness), Area::Compare);
    assert!(shows(
        &harness,
        "The missing runs are there and are selected now: 2."
    ));
    assert!(shows(&harness, "6 of 7 selected"));
    assert!(shows(&harness, "Learning rate 0.001 does better"));
    assert!(!offers(&harness));
}

/// Whoever comes back finds the runs in the comparison they were started for, as far as they are
/// finished, and only those.
#[test]
fn the_runs_that_were_started_are_chosen_once_they_are_there() {
    let mut runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
    let mut fast = variant("b", 0.003, &[2.0, 2.2, 1.95]);
    let later = fast.split_off(1);
    runs.extend(fast);
    let (mut harness, core, asked) = window("missing-later", runs, &["a-1", "a-2", "a-3", "b-1"]);
    start_missing(&mut harness);
    assert_eq!(asked.take().len(), 1);

    let mut later = later.into_iter();
    core.add(run("other", recipe(2, 0.01), &[4.0, 3.0, 2.5, 3.5]));
    core.add(later.next().unwrap());
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    compare_support::wait(&mut harness);
    assert_eq!(in_front(&harness), Area::Compare);
    assert!(shows(&harness, "5 of 6 selected"));
    assert!(shows(
        &harness,
        "This trains “Learning rate 0.003” once more, with the seed 3."
    ));

    press(&mut harness, Modifiers::CTRL, Key::Num4);
    compare_support::wait(&mut harness);
    assert_eq!(in_front(&harness), Area::Train);
    core.add(later.next().unwrap());
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    compare_support::wait(&mut harness);
    assert!(shows(&harness, "6 of 7 selected"));
    assert!(shows(&harness, "Learning rate 0.001 does better"));
    assert!(asked.take().is_empty());
}

/// The runs may end while the person waits here, before the table says so. Another click takes them
/// and computes none of them once more.
#[test]
fn runs_that_ended_meanwhile_are_not_started_again() {
    let mut runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
    let mut fast = variant("b", 0.003, &[2.0, 2.2, 1.95]);
    let later = fast.split_off(1);
    runs.extend(fast);
    let (mut harness, core, asked) = window("missing-ended", runs, &["a-1", "a-2", "a-3", "b-1"]);
    start_missing(&mut harness);
    assert_eq!(asked.take().len(), 1);
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    compare_support::wait(&mut harness);
    for run in later {
        core.add(run);
    }
    start_missing(&mut harness);
    assert!(asked.take().is_empty());
    assert_eq!(in_front(&harness), Area::Compare);
    assert!(shows(&harness, "6 of 6 selected"));
    assert!(shows(&harness, "Learning rate 0.001 does better"));
}

/// While a missing run is computed no other one can start. The card says what the person waits for
/// instead of sending them to pause that run, and takes it in by itself once it is finished.
#[test]
fn the_card_waits_for_a_run_and_takes_it_in_by_itself() {
    let mut runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
    let mut fast = variant("b", 0.003, &[2.0, 2.2]);
    let finished = fast.split_off(1).remove(0);
    runs.extend(fast);
    let (mut harness, core, asked) =
        window("missing-computed", runs, &["a-1", "a-2", "a-3", "b-1"]);
    start_missing(&mut harness);
    assert_eq!(asked.take().len(), 1);
    let mut computed = finished.clone();
    computed.summary.state = RunState::Running;
    core.add(computed);
    core.compute(Some("b-2"));
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    compare_support::wait(&mut harness);
    assert!(waits(&harness));
    assert!(shows(
        &harness,
        "The missing runs are being trained right now."
    ));

    core.replace(finished);
    core.compute(None);
    compare_support::wait(&mut harness);
    assert_eq!(in_front(&harness), Area::Compare);
    assert!(shows(&harness, "5 of 5 selected"));
    assert!(shows(
        &harness,
        "This trains “Learning rate 0.003” once more, with the seed 3."
    ));
    assert!(offers(&harness) && !waits(&harness));
    assert!(asked.take().is_empty());
}

#[test]
fn the_missing_runs_wait_for_a_run_of_something_else() {
    let mut runs = variant("a", 0.001, &[1.0]);
    runs.extend(variant("b", 0.003, &[2.0]));
    let mut other = run("other", recipe(9, 0.01), &[4.0, 3.0, 2.5, 3.5]);
    other.summary.state = RunState::Running;
    runs.push(other);
    let (mut harness, core, _asked) = window("missing-busy", runs, &["a-1", "b-1"]);
    core.compute(Some("other"));
    compare_support::wait(&mut harness);
    assert!(waits(&harness));
    assert!(shows(&harness, "A run is being trained right now."));
    core.compute(None);
    compare_support::wait(&mut harness);
    assert!(offers(&harness) && !waits(&harness));
}

/// A run that was paused, or stopped with the program, goes on. A new one with its seed would
/// compute the same once more. One that failed does not get further, so another one starts.
#[test]
fn a_missing_run_that_has_begun_goes_on_instead_of_a_new_one() {
    for (state, begun) in [
        (RunState::Cancelled, true),
        (RunState::Interrupted, true),
        (RunState::Failed, false),
    ] {
        let mut runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
        let mut fast = variant("b", 0.003, &[2.0, 2.2]);
        fast[1].summary.state = state;
        fast[1].summary.resumable = true;
        runs.extend(fast);
        let test = format!("missing-begun-{state:?}");
        let (mut harness, _core, asked) = window(&test, runs, &["a-1", "a-2", "a-3", "b-1"]);
        start_missing(&mut harness);
        assert_eq!(asked.take().is_empty(), begun, "{state:?}");
        assert_eq!(in_front(&harness), Area::Train, "{state:?}");
        let said = "run b-2 has begun already. “Continue” goes on with it.";
        assert_eq!(shows(&harness, said), begun, "{state:?}");
    }
}

/// A run made from something else would be another variant, after all the time it takes.
#[test]
fn nothing_starts_that_would_not_repeat_the_earlier_runs() {
    for (changed, said) in [
        (ChangedInput::Graph, "the graph is no longer the one"),
        (ChangedInput::Data, "the data is no longer the data"),
        (ChangedInput::Block, "a block of the project is no longer"),
        (
            ChangedInput::Start,
            "the weights the earlier runs started from",
        ),
    ] {
        let mut runs = variant("a", 0.001, &[1.0]);
        runs.extend(variant("b", 0.003, &[2.0]));
        let test = format!("missing-changed-{changed:?}");
        let (mut harness, core, asked) = window(&test, runs, &["a-1", "b-1"]);
        core.set_changed(changed);
        start_missing(&mut harness);
        assert!(asked.take().is_empty(), "{changed:?}");
        assert_eq!(in_front(&harness), Area::Train, "{changed:?}");
        assert!(shows(&harness, said), "{changed:?}");
    }
}

/// Only so many runs can be compared at once: getting the missing ones of six variants one after
/// the other would end without a verdict.
#[test]
fn more_runs_than_can_be_compared_are_not_started() {
    let rates = [0.001, 0.002, 0.003, 0.004, 0.005, 0.006];
    let runs = rates
        .iter()
        .enumerate()
        .map(|(index, rate)| {
            let last = 1.0 + index as f64;
            run(&format!("r-{index}"), recipe(1, *rate), &[8.0, last])
        })
        .collect();
    let names = ["r-0", "r-1", "r-2", "r-3", "r-4", "r-5"];
    let (mut harness, _core, _asked) = window("missing-too-many", runs, &names[..5]);
    assert!(offers(&harness));
    choose(&mut harness, names[5]);
    assert!(!offers(&harness));
    assert!(shows(
        &harness,
        "For 6 variants these are more runs than can be compared at once."
    ));
}

/// Two runs of a variant with one seed are the same run twice. More runs do not help there.
#[test]
fn a_seed_that_is_there_twice_is_no_missing_run() {
    let mut runs = variant("a", 0.001, &[1.0]);
    runs.push(run("again", recipe(1, 0.001), &[4.0, 3.0, 2.5, 1.0]));
    runs.extend(variant("b", 0.003, &[2.0]));
    let (harness, _core, _asked) = window("missing-twice", runs, &["a-1", "again", "b-1"]);
    assert!(shows(&harness, "Not decided yet"));
    assert!(!offers(&harness));
}
